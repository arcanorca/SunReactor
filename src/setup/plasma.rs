//! What Plasma needs around the widget: the QML import path, a clean cache and
//! no older copy of the plugin shadowing the new one.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use super::layout::{under, Layout};
use super::sys::{systemctl, Cmd, Ctx};

pub(super) fn system_qml_dir(ctx: &Ctx) -> PathBuf {
    for (program, args) in [
        ("qtpaths6", ["--query", "QT_INSTALL_QML"]),
        ("qmake6", ["-query", "QT_INSTALL_QML"]),
    ] {
        if ctx.runner.find(program).is_none() {
            continue;
        }
        if let Ok(out) = ctx.run(&Cmd::new(program).args(args)) {
            let dir = out.stdout.trim_end_matches('\n');
            if out.success() && dir.starts_with('/') && !dir.contains('\n') {
                return PathBuf::from(dir);
            }
        }
    }
    [
        "/usr/lib64/qt6/qml",
        "/usr/lib/qt6/qml",
        "/lib64/qt6/qml",
        "/lib/qt6/qml",
    ]
    .into_iter()
    .map(PathBuf::from)
    .find(|dir| under(&ctx.root, dir).is_dir())
    // Keep the conventional Qt layout when the distro has no Qt tools yet.
    .unwrap_or_else(|| PathBuf::from("/usr/lib/qt6/qml"))
}

/// The same layout below `~/.local`.
pub(super) fn relative_qml_dir(system: &Path) -> PathBuf {
    let relative = system
        .strip_prefix("/usr")
        .or_else(|_| system.strip_prefix("/"))
        .unwrap_or(Path::new("lib/qt6/qml"));
    if relative.as_os_str().is_empty() {
        PathBuf::from("lib/qt6/qml")
    } else {
        relative.to_path_buf()
    }
}

fn prepend(directory: &str, existing: &str) -> String {
    if existing.is_empty() {
        directory.to_string()
    } else if existing.split(':').any(|entry| entry == directory) {
        existing.to_string()
    } else {
        format!("{directory}:{existing}")
    }
}

/// The user-owned QML import roots that may hold a stale plugin, without the
/// one it was just installed to.
pub(super) fn stale_scan_roots(ctx: &Ctx, layout: &Layout, installed: &Path) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    let listed = ["QML_IMPORT_PATH", "QML2_IMPORT_PATH"]
        .iter()
        .flat_map(|name| ctx.var(name).unwrap_or_default().split(':'))
        .map(PathBuf::from);
    let local = ["lib/qt6/qml", "lib/qml"].map(|dir| layout.plasma_prefix().join(dir));
    // One directory has many spellings (`..`, links): compare what they name.
    let home = real(&layout.home);
    let mut seen = vec![home.clone(), real(installed)];
    for root in listed.chain(local) {
        // `components` drops the trailing slash and doubled separators.
        let root: PathBuf = root.components().collect();
        let target = real(&root);
        if target.starts_with(&home) && !seen.contains(&target) {
            seen.push(target);
            roots.push(root);
        }
    }
    roots
}

fn real(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Moves `org/sunreactor/plasma` copies found in the other roots into a
/// backup. Problems are warnings: the installation stays.
pub(super) fn sweep_stale_copies(ctx: &Ctx, layout: &Layout, installed: &Path, stamp: &str) {
    let backup = layout.backup_root().join(format!("stale-plugin-{stamp}"));
    for root in stale_scan_roots(ctx, layout, installed) {
        let stale = root.join("org/sunreactor/plasma");
        // A linked `org` folder can lead back to the copy just installed.
        if !stale.symlink_metadata().is_ok_and(|m| m.is_dir())
            || real(&stale) == real(&installed.join("org/sunreactor/plasma"))
        {
            continue;
        }
        let destination = under(&backup, &stale);
        let moved = destination
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::rename(&stale, &destination));
        match moved {
            Ok(()) => ctx.warn(&format!(
                "Moved stale SunReactor plugin copy out of the QML import path: {} (backup: {})",
                stale.display(),
                destination.display()
            )),
            Err(error) => ctx.warn(&format!(
                "Could not move stale SunReactor plugin copy: {} ({error})",
                stale.display()
            )),
        }
    }
}

fn single_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

pub(super) fn environment_script(qml_dir: &str) -> String {
    let mut script = format!("#!/bin/sh\nsunreactor_qml_dir={}\n", single_quote(qml_dir));
    for name in ["QML2_IMPORT_PATH", "QML_IMPORT_PATH"] {
        let _ = writeln!(
            script,
            "case \":${{{name}:-}}:\" in\n    *\":$sunreactor_qml_dir:\"*) ;;\n    \
             *) {name}=\"$sunreactor_qml_dir${{{name}:+:${name}}}\" ;;\nesac"
        );
    }
    script.push_str("export QML_IMPORT_PATH QML2_IMPORT_PATH\n");
    script
}

/// Quotes a value for systemd `environment.d(5)` double-quoted assignments.
fn double_quote_env(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        if matches!(c, '\\' | '"' | '$' | '`') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

/// The login-manager drop-in setup writes when the user has none.
pub(super) fn environment_conf(qml_dir: &str) -> String {
    let quoted = double_quote_env(qml_dir);
    format!("QML2_IMPORT_PATH={quoted}\nQML_IMPORT_PATH={quoted}\n")
}

/// Records the QML directory for the next Plasma session and the running one.
pub(super) fn write_environment(ctx: &Ctx, layout: &Layout, qml_dir: &Path) -> anyhow::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let env_d = layout.config_home.join("environment.d");
    let plasma_env = layout.config_home.join("plasma-workspace/env");
    for dir in [&env_d, &plasma_env, &layout.config_dir()] {
        fs::create_dir_all(dir)?;
    }
    let text = qml_dir.to_string_lossy().into_owned();
    // Never overwrite a file owned by the user or another package.
    let conf = env_d.join("10-qml-import-path.conf");
    if !conf.is_file() {
        fs::write(conf, environment_conf(&text))?;
    }
    let script = plasma_env.join("sunreactor.sh");
    fs::write(&script, environment_script(&text))?;
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755))?;
    fs::write(
        layout.config_dir().join("plasma-qml-dir"),
        format!("{text}\n"),
    )?;
    ctx.info(&format!("Qt QML import directory recorded: {text}"));

    if ctx.user_manager() {
        for name in ["QML2_IMPORT_PATH", "QML_IMPORT_PATH"] {
            let value = prepend(&text, ctx.var(name).unwrap_or_default());
            if !ctx.ok(&systemctl(&["set-environment", &format!("{name}={value}")])) {
                ctx.warn(&format!(
                    "systemctl --user set-environment {name} failed; log in again to load the \
                     Plasma QML path."
                ));
            }
        }
    }
    Ok(())
}

pub(super) fn remove_icon_caches(layout: &Layout) {
    for entry in fs::read_dir(&layout.cache_home)
        .into_iter()
        .flatten()
        .flatten()
    {
        if entry
            .file_name()
            .to_string_lossy()
            .starts_with("icon-cache.kcache")
        {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Clears what Plasma cached of the previous widget.
pub(super) fn refresh_caches(ctx: &Ctx, layout: &Layout) {
    let qmlcache = layout.qmlcache();
    if qmlcache.is_dir() && fs::remove_dir_all(&qmlcache).is_ok() {
        ctx.info(&format!("Cleared Plasma QML cache: {}", qmlcache.display()));
    }
    let hicolor = layout.data_home.join("icons/hicolor");
    if ctx.runner.find("gtk-update-icon-cache").is_some() && hicolor.is_dir() {
        ctx.ok(&Cmd::new("gtk-update-icon-cache")
            .args(["-f", "-t"])
            .args([hicolor]));
    }
    remove_icon_caches(layout);
    if ctx.runner.find("kbuildsycoca6").is_some() {
        ctx.ok(&Cmd::new("kbuildsycoca6").args(["--noincremental"]));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_listed_directory_is_not_listed_again() {
        assert_eq!(super::prepend("/a", ""), "/a");
        assert_eq!(super::prepend("/a", "/b:/a"), "/b:/a");
        assert_eq!(super::prepend("/a", "/b"), "/a:/b");
    }

    #[test]
    fn environment_conf_escapes_special_characters() {
        let conf = super::environment_conf("/home/O'Brien & Söhne 100%/$x/\"q\"/\\b");
        assert!(
            conf.contains(r#"QML_IMPORT_PATH="/home/O'Brien & Söhne 100%/\$x/\"q\"/\\b""#),
            "{conf}"
        );
    }
}
