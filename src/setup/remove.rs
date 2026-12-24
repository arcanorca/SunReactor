//! `setup --remove`: the uninstaller.

use std::fs;
use std::path::Path;

use super::layout::{Layout, PLASMA_ID};
use super::plasma;
use super::service;
use super::sys::{systemctl, Ctx};
use super::Setup;

const UNIT: &str = crate::SYSTEMD_USER_UNIT;

fn file(ctx: &Ctx, path: &Path) -> anyhow::Result<()> {
    if path.symlink_metadata().is_err() {
        return Ok(());
    }
    fs::remove_file(path)
        .map_err(|e| anyhow::anyhow!("Could not remove {}: {e}", path.display()))?;
    ctx.info(&format!("Removed {}", path.display()));
    Ok(())
}

fn tree(ctx: &Ctx, path: &Path) -> anyhow::Result<()> {
    if path.symlink_metadata().is_err() {
        return Ok(());
    }
    fs::remove_dir_all(path)
        .map_err(|e| anyhow::anyhow!("Could not remove {}: {e}", path.display()))?;
    ctx.info(&format!("Removed {}", path.display()));
    Ok(())
}

/// Deletes a folder of SunReactor's own name, and nothing else. `dir` is
/// below HOME or an absolute XDG directory (`Layout::new`).
fn purge(ctx: &Ctx, dir: &Path) -> anyhow::Result<()> {
    let own = dir
        .file_name()
        .is_some_and(|name| name == "sunreactor" || name == "sunreactor-backups");
    anyhow::ensure!(
        own && dir.is_absolute(),
        "Refusing to delete {}",
        dir.display()
    );
    tree(ctx, dir)
}

/// Removes a file only while it still holds exactly what setup wrote.
fn own_file(ctx: &Ctx, path: &Path, content: &str) -> anyhow::Result<()> {
    if fs::read_to_string(path).is_ok_and(|found| found == content) {
        file(ctx, path)?;
    }
    Ok(())
}

fn widget(ctx: &Ctx, layout: &Layout) -> anyhow::Result<()> {
    let prefix = layout.plasma_prefix();
    let recorded = fs::read_to_string(layout.config_dir().join("plasma-qml-dir"))
        .map(|text| Path::new(text.trim_end_matches('\n')).to_path_buf())
        .ok()
        .filter(|dir| dir.starts_with(&layout.home));
    let mut qml_dirs = vec![prefix.join("lib/qt6/qml"), prefix.join("lib64/qt6/qml")];
    qml_dirs.extend(recorded);

    let found = layout.plasma_package().exists()
        || qml_dirs
            .iter()
            .any(|dir| dir.join("org/sunreactor/plasma").exists());
    tree(ctx, &layout.plasma_package())?;
    for dir in &qml_dirs {
        tree(ctx, &dir.join("org/sunreactor/plasma"))?;
        // The import directory and its parents stay if anything else uses them.
        let _ = fs::remove_dir(dir.join("org/sunreactor"));
        let text = dir.to_string_lossy();
        own_file(
            ctx,
            &layout
                .config_home
                .join("environment.d/10-qml-import-path.conf"),
            &plasma::environment_conf(&text),
        )?;
    }
    for lib in ["lib", "lib64"] {
        file(ctx, &prefix.join(lib).join("libsunreactorplugin.so"))?;
    }
    let icons = layout.data_home.join("icons/hicolor/scalable/apps");
    for icon in [
        "org.sunreactor.plasma.svg",
        "org.sunreactor.plasma-symbolic.svg",
    ] {
        file(ctx, &icons.join(icon))?;
    }
    file(
        ctx,
        &layout
            .config_home
            .join("plasma-workspace/env/sunreactor.sh"),
    )?;
    file(
        ctx,
        &layout
            .config_home
            .join("environment.d/sunreactor-plasma.conf"),
    )?;
    file(ctx, &layout.config_dir().join("plasma-qml-dir"))?;
    if found {
        tree(ctx, &layout.qmlcache())?;
        plasma::remove_icon_caches(layout);
        ctx.info("KDE Plasma widget and plugin removed. Restart plasmashell if it is running:");
        ctx.info("    systemctl --user restart plasma-plasmashell.service");
    }
    Ok(())
}

pub(super) fn remove(ctx: &Ctx, layout: &Layout, setup: &Setup) -> anyhow::Result<()> {
    let unit = layout.systemd_dir().join(UNIT);
    // A package's setup never writes a unit, so one that does not run the
    // per-user daemon is the user's own.
    let theirs = setup.packaged && unit.is_file() && !service::runs_user_daemon(&unit, layout);
    if theirs {
        ctx.info(&format!("Left your own unit in place: {}", unit.display()));
    } else {
        let manager = ctx.user_manager();
        if manager {
            if ctx.ok(&systemctl(&["is-active", "--quiet", UNIT])) {
                ctx.ok(&systemctl(&["stop", UNIT]));
            }
            if ctx.ok(&systemctl(&["is-enabled", "--quiet", UNIT])) {
                ctx.ok(&systemctl(&["disable", UNIT]));
            }
        }
        if unit.is_file() {
            file(ctx, &unit)?;
            if manager {
                ctx.ok(&systemctl(&["daemon-reload"]));
            }
        }
        service::stop_running_daemon(ctx, &setup.bin);
    }
    // The per-user programs, also beside a package; a package's own files are
    // its package manager's to remove.
    if setup.packaged {
        service::stop_running_daemon(ctx, &layout.bin);
    }
    for binary in [crate::DAEMON_BINARY, crate::CLI_BINARY] {
        file(ctx, &layout.bin.join(binary))?;
    }
    file(ctx, &layout.autostart_file())?;

    if setup.options.widget {
        widget(ctx, layout)?;
    }
    if setup.options.purge {
        for dir in [
            layout.config_dir(),
            layout.state_dir(),
            layout.cache_dir(),
            layout.backup_root(),
        ] {
            purge(ctx, &dir)?;
        }
        ctx.success("SunReactor has been successfully uninstalled (purged).");
        ctx.info("All configuration and state data have been wiped clean.");
    } else {
        ctx.success("SunReactor has been successfully uninstalled.");
        ctx.info(&format!(
            "Configuration ({}) and state ({}) have been preserved.",
            layout.config_dir().display(),
            layout.state_dir().display()
        ));
        ctx.info("(Pass --purge to also remove all configuration and state.)");
    }
    if !setup.options.widget && layout.plasma_package().exists() {
        ctx.info(&format!(
            "The Plasma widget was left in place. Remove it with: kpackagetool6 --type \
             Plasma/Applet --remove {PLASMA_ID}"
        ));
    }
    if setup.packaged {
        ctx.info("The programs belong to a package: remove it with your package manager.");
    }
    Ok(())
}
