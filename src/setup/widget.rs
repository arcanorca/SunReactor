//! The KDE Plasma 6 widget (C++ plugin and QML package) under `~/.local`: the
//! release's prebuilt archive when it fits this system, otherwise a source
//! build. It never restarts plasmashell and never fails the installation.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use anyhow::{bail, ensure, Context as _};

use super::layout::{under, Layout, PLASMA_ID};
use super::plasma;
use super::release::{self, Release};
use super::sys::{Cmd, Ctx};
use super::{PlasmaMode, Setup};

const RESTART: &str = "systemctl --user restart plasma-plasmashell.service";
const REPLACE: &str = "plasmashell --replace";
const DOMAIN_FILE: &str = "plasma_applet_org.sunreactor.plasma.mo";

fn is_source(dir: &Path) -> bool {
    dir.join("CMakeLists.txt").is_file() && dir.join("package/metadata.json").is_file()
}

fn local_source(setup: &Setup) -> Option<&Path> {
    setup
        .options
        .plasma_source
        .as_deref()
        .filter(|dir| is_source(dir))
}

/// `Err` says why the widget is skipped.
pub(super) fn decision(ctx: &Ctx, setup: &Setup) -> Result<(), &'static str> {
    let has = |program| ctx.runner.find(program).is_some();
    match setup.options.plasma {
        PlasmaMode::Off => Err("disabled by --no-plasma"),
        _ if local_source(setup).is_none() && !has("curl") => {
            Err("curl is needed to download the widget")
        }
        PlasmaMode::Auto if !(has("plasmashell") && has("kpackagetool6")) => {
            Err("plasmashell or kpackagetool6 not found (--with-plasma tries anyway)")
        }
        _ => Ok(()),
    }
}

pub(super) fn plan(ctx: &Ctx, layout: &Layout, setup: &Setup) {
    let decided =
        decision(ctx, setup).map_or_else(|why| format!("skip: {why}"), |()| "install".to_string());
    let tools: Vec<String> = ["cmake", "plasmashell", "kpackagetool6"]
        .iter()
        .map(|tool| {
            let found = ctx.runner.find(tool).map_or("missing", |_| "found");
            format!("{tool}={found}")
        })
        .collect();
    let system = plasma::system_qml_dir(ctx);
    let relative = plasma::relative_qml_dir(&system);
    let prefix = layout.plasma_prefix();
    let qml_dir = prefix.join(&relative);
    ctx.print("Plasma widget plan (dry run: nothing is built, copied or restarted)");
    ctx.print(&format!("  decision: {decided}"));
    ctx.print(&format!("  tools:    {}", tools.join(" ")));
    match local_source(setup) {
        Some(source) => ctx.print(&format!("  source:   {}", source.display())),
        None => ctx.print(&format!(
            "  source:   prebuilt sunreactor-widget-<version>-linux-<arch>.tar.gz (Qt here: {}), \
             else a build of https://github.com/{}/archive/refs/tags/<version>.tar.gz -> \
             plasma/{PLASMA_ID}",
            qt_version(ctx).unwrap_or_else(|| "unknown".into()),
            release::REPO
        )),
    }
    ctx.print(&format!(
        "  plugin:   CMake install layout under {} (lib/, {}/org/sunreactor/plasma/)",
        prefix.display(),
        relative.display()
    ));
    ctx.print(&format!(
        "  qml-dir:  {} (system Qt path: {})",
        qml_dir.display(),
        system.display()
    ));
    ctx.print(&format!(
        "  package:  {}",
        layout.plasma_package().display()
    ));
    let backups = layout.backup_root();
    ctx.print(&format!(
        "  backups:  {}/plasma-widget-<timestamp>-<pid>/",
        backups.display()
    ));
    ctx.print(&format!(
        "  stale:    org/sunreactor/plasma copies in these roots move to \
         {}/stale-plugin-<timestamp>-<pid>/",
        backups.display()
    ));
    for root in plasma::stale_scan_roots(ctx, layout, &qml_dir) {
        ctx.print(&format!("            scan: {}", root.display()));
    }
    ctx.print(&format!(
        "  qmlcache: {} (cleared after install)",
        layout.qmlcache().display()
    ));
    ctx.print(&format!(
        "  restart:  {RESTART} (never run by the installer)"
    ));
    if setup.options.no_service {
        ctx.print("  service:  disabled by --no-service");
    } else {
        let daemon = setup.bin.join(crate::DAEMON_BINARY);
        ctx.print(
            "  service:  systemd user manager when systemctl --user show-environment succeeds",
        );
        ctx.print(&format!(
            "  fallback: XDG autostart entry {} (Exec={})",
            layout.autostart_file().display(),
            daemon.display()
        ));
        ctx.print(&format!("  start:    {}", daemon.display()));
    }
}

/// The installed Qt 6 runtime version, without any devel package.
pub(super) fn qt_version(ctx: &Ctx) -> Option<String> {
    let usr = ctx.root.join("usr");
    let mut dirs = vec![usr.join("lib64"), usr.join("lib")];
    for entry in fs::read_dir(usr.join("lib"))
        .into_iter()
        .flatten()
        .flatten()
    {
        if entry.file_name().to_string_lossy().ends_with("-linux-gnu") {
            dirs.push(entry.path());
        }
    }
    let installed = dirs
        .iter()
        .filter_map(|dir| fs::read_dir(dir).ok())
        .flatten()
        .flatten()
        .find_map(|entry| {
            let name = entry.file_name();
            let version = name.to_str()?.strip_prefix("libQt6Core.so.")?;
            (version.starts_with("6.") && release::parts(version).is_some())
                .then(|| version.to_string())
        });
    installed.or_else(|| {
        ctx.runner.find("qtpaths6")?;
        let out = ctx.run(&Cmd::new("qtpaths6").args(["--qt-version"])).ok()?;
        out.success().then(|| out.stdout.trim().to_string())
    })
}

fn musl_system(ctx: &Ctx) -> bool {
    // musl's ldd names itself on stderr and fails.
    ctx.run(&Cmd::new("ldd").args(["--version"]))
        .is_ok_and(|out| format!("{}{}", out.stdout, out.stderr).contains("musl"))
}

/// Downloads the release's prebuilt widget into `work/widget`. `None` when no
/// archive fits this system, so it is built from source; an error when the
/// download is not what the release signed.
fn fetch_prebuilt(ctx: &Ctx, release: &Release, work: &Path) -> anyhow::Result<Option<PathBuf>> {
    let arch = std::env::consts::ARCH;
    // The prebuilt plugin needs a glibc system, whatever setup was built for.
    if !matches!(arch, "x86_64" | "aarch64") || musl_system(ctx) {
        return Ok(None);
    }
    let archive = format!(
        "sunreactor-widget-{}-linux-{arch}.tar.gz",
        release.version()
    );
    let Some(required) = release.widget_qt_floor(ctx, work, &archive) else {
        ctx.info(&format!("This release has no prebuilt widget for {arch}."));
        return Ok(None);
    };
    let found = qt_version(ctx);
    if !found
        .as_deref()
        .is_some_and(|host| release::version_at_least(&required, host))
    {
        ctx.info(&format!(
            "The prebuilt widget needs Qt {required} or newer (found: {}).",
            found.as_deref().unwrap_or("none")
        ));
        return Ok(None);
    }

    ctx.info("Downloading the prebuilt Plasma widget...");
    let downloaded = work.join(&archive);
    if !release.download(ctx, &archive, &downloaded) {
        ctx.info(&format!("Could not download {archive}."));
        return Ok(None);
    }
    release.verify(ctx, work, &downloaded, &archive)?;
    release::check_members(ctx, &downloaded)?;
    let widget = work.join("widget");
    release::extract(ctx, &downloaded, &widget)?;
    ensure!(
        has_translations(&widget.join("package")),
        "The prebuilt widget has no translations (contents/locale)."
    );
    // ldd reports missing libraries and too old GLIBC/GLIBCXX/Qt symbols.
    let plugins = widget.join("qml/org/sunreactor/plasma");
    let libraries: Vec<PathBuf> = fs::read_dir(&plugins)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "so"))
        .collect();
    let loads = !libraries.is_empty()
        && libraries.iter().all(|library| {
            ctx.run(&Cmd::new("ldd").args([library]))
                .is_ok_and(|o| !format!("{}{}", o.stdout, o.stderr).contains("not found"))
        });
    if !loads {
        ctx.info("The prebuilt widget does not load on this system.");
        return Ok(None);
    }
    Ok(Some(widget))
}

fn has_translations(package: &Path) -> bool {
    fs::read_dir(package.join("contents/locale"))
        .into_iter()
        .flatten()
        .flatten()
        .any(|language| {
            language
                .path()
                .join("LC_MESSAGES")
                .join(DOMAIN_FILE)
                .is_file()
        })
}

fn download_source(ctx: &Ctx, release: &Release, work: &Path) -> anyhow::Result<PathBuf> {
    ctx.info(&format!(
        "Downloading Plasma widget source for {}...",
        release.version()
    ));
    let archive = work.join("plasma-source.tar.gz");
    let url = format!(
        "https://github.com/{}/archive/refs/tags/{}.tar.gz",
        release::REPO,
        release.tag
    );
    ensure!(
        release::fetch(ctx, &url, &archive),
        "Could not download Plasma widget source archive: {url}"
    );
    release::check_members(ctx, &archive)?;
    let unpacked = work.join("source");
    release::extract(ctx, &archive, &unpacked)
        .context("Could not extract Plasma widget source archive.")?;
    fs::read_dir(&unpacked)?
        .flatten()
        .map(|top| top.path().join("plasma").join(PLASMA_ID))
        .find(|dir| is_source(dir))
        .with_context(|| format!("Downloaded source archive does not contain plasma/{PLASMA_ID}."))
}

/// Builds the plugin from `source` and stages it below `stage`.
fn build(
    ctx: &Ctx,
    source: &Path,
    work: &Path,
    prefix: &Path,
    relative: &Path,
    log: &Path,
) -> anyhow::Result<()> {
    match ctx.system.widget_build_command() {
        Some(command) => ctx.info(&format!("Building the widget needs: {command}")),
        None => ctx.info(
            "Building the widget needs CMake, extra-cmake-modules, a C++20 compiler and the Qt 6 \
             Core, Gui, Qml, Quick and Network development files.",
        ),
    }
    let has = |program| ctx.runner.find(program).is_some();
    ensure!(
        has("cmake") && (has("c++") || has("g++") || has("clang++")),
        "CMake or a C++ compiler is missing. Install the packages above, then rerun with \
         --with-plasma."
    );
    ctx.info("Building the Plasma widget plugin (usually under a minute)...");
    let jobs = std::thread::available_parallelism().map_or(2, std::num::NonZero::get);
    let build = work.join("build");
    let mut define = std::ffi::OsString::from("-DCMAKE_INSTALL_PREFIX=");
    define.push(prefix);
    let mut qml = std::ffi::OsString::from("-DKDE_INSTALL_QMLDIR=");
    qml.push(relative);
    let steps = [
        Cmd::new("cmake")
            .args(["-S"])
            .args([source])
            .args(["-B"])
            .args([&build])
            .args(["-DCMAKE_BUILD_TYPE=Release", "-DBUILD_TESTING=OFF"])
            .args([define, qml]),
        Cmd::new("cmake")
            .args(["--build"])
            .args([&build])
            .args(["--target", "sunreactorplugin", "sunreactorpluginplugin"])
            .args([format!("-j{jobs}")]),
        Cmd::new("cmake")
            .args(["--install"])
            .args([&build])
            .env("DESTDIR", work.join("stage")),
    ];
    for step in &steps {
        ctx.checkpoint()?;
        if !logged(ctx, step, log) {
            bail!("The widget build failed.");
        }
    }
    Ok(())
}

fn logged(ctx: &Ctx, cmd: &Cmd, log: &Path) -> bool {
    use std::io::Write as _;
    let result = ctx.run(cmd);
    let text = match &result {
        Ok(out) => format!("{}{}", out.stdout, out.stderr),
        Err(error) => format!("{error}\n"),
    };
    let _ = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
        .and_then(|mut file| file.write_all(text.as_bytes()));
    result.is_ok_and(|out| out.success())
}

/// Copies a file or a tree, keeping modes and links.
pub(super) fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    let kind = from.symlink_metadata()?;
    if kind.is_symlink() {
        return std::os::unix::fs::symlink(fs::read_link(from)?, to);
    }
    if !kind.is_dir() {
        return fs::copy(from, to).map(drop);
    }
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        copy_tree(&entry.path(), &to.join(entry.file_name()))?;
    }
    Ok(())
}

/// The files below `dir`, relative to it.
fn files(dir: &Path, below: &Path, found: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir.join(below))? {
        let entry = entry?;
        let relative = below.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            files(dir, &relative, found)?;
        } else {
            found.push(relative);
        }
    }
    Ok(())
}

fn stage_prebuilt(widget: &Path, staged: &Path, relative: &Path) -> io::Result<()> {
    copy_tree(
        &widget.join("qml/org/sunreactor/plasma"),
        &staged.join(relative).join("org/sunreactor/plasma"),
    )?;
    let icons = staged.join("share/icons/hicolor/scalable/apps");
    fs::create_dir_all(&icons)?;
    for entry in fs::read_dir(widget.join("package/contents/icons"))?.flatten() {
        let name = entry.file_name();
        if name.to_string_lossy().starts_with("org.sunreactor.plasma") {
            fs::copy(entry.path(), icons.join(name))?;
        }
    }
    Ok(())
}

fn timestamp(ctx: &Ctx) -> String {
    let date = ctx
        .run(&Cmd::new("date").args(["+%Y%m%d-%H%M%S"]))
        .map(|out| out.stdout.trim().to_string())
        .unwrap_or_default();
    format!("{date}-{}", std::process::id())
}

/// Swaps the plasmoid package: the new one is copied next to the old first, so
/// a failed copy never leaves the widget half-written.
fn swap_package(new: &Path, installed: &Path, backup: &Path) -> io::Result<()> {
    if let Some(parent) = installed.parent() {
        fs::create_dir_all(parent)?;
    }
    let beside = PathBuf::from(format!(
        "{}.new-{}",
        installed.display(),
        std::process::id()
    ));
    let result = copy_tree(new, &beside).and_then(|()| {
        fs::create_dir_all(backup)?;
        let kept = backup.join("package");
        let existed = installed.symlink_metadata().is_ok();
        if existed {
            fs::rename(installed, &kept)?;
        }
        fs::rename(&beside, installed).inspect_err(|_| {
            if existed {
                let _ = fs::rename(&kept, installed);
            }
        })
    });
    if result.is_err() {
        let _ = fs::remove_dir_all(&beside);
    }
    result
}

/// Copies each staged plugin file to a sibling and renames it over the old
/// one, which goes to the backup first. `replaced` lists what was done, and
/// whether a file was there before.
fn install_plugin(
    staged: &Path,
    prefix: &Path,
    backup: &Path,
    replaced: &mut Vec<(PathBuf, bool)>,
) -> anyhow::Result<()> {
    let mut list = Vec::new();
    files(staged, Path::new(""), &mut list)?;
    list.sort();
    for relative in list.iter().filter(|path| !path.starts_with("share/plasma")) {
        let destination = prefix.join(relative);
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        let existed = destination.symlink_metadata().is_ok();
        if existed {
            let kept = backup.join("files").join(relative);
            if let Some(parent) = kept.parent() {
                fs::create_dir_all(parent)?;
            }
            copy_tree(&destination, &kept)?;
        }
        let beside = PathBuf::from(format!("{}.sunreactor-new", destination.display()));
        let _ = fs::remove_file(&beside);
        let moved = copy_tree(&staged.join(relative), &beside)
            .and_then(|()| fs::rename(&beside, &destination));
        if let Err(error) = moved {
            let _ = fs::remove_file(&beside);
            bail!("Could not install {}: {error}.", destination.display());
        }
        replaced.push((relative.clone(), existed));
    }
    Ok(())
}

/// Puts the previous package and plugin files back.
fn put_back(
    prefix: &Path,
    backup: &Path,
    replaced: &[(PathBuf, bool)],
    installed: &Path,
    had_package: bool,
) -> io::Result<()> {
    for (relative, existed) in replaced.iter().rev() {
        let destination = prefix.join(relative);
        fs::remove_file(&destination)?;
        if *existed {
            copy_tree(&backup.join("files").join(relative), &destination)?;
        }
    }
    fs::remove_dir_all(installed)?;
    if had_package {
        fs::rename(backup.join("package"), installed)?;
    }
    Ok(())
}

/// The package and the plugin change together or not at all.
fn replace_widget(
    package: &Path,
    staged: &Path,
    prefix: &Path,
    installed: &Path,
    backup: &Path,
) -> anyhow::Result<()> {
    let had_package = installed.symlink_metadata().is_ok();
    swap_package(package, installed, backup)?;
    let mut replaced = Vec::new();
    let Err(error) = install_plugin(staged, prefix, backup, &mut replaced) else {
        return Ok(());
    };
    match put_back(prefix, backup, &replaced, installed, had_package) {
        Ok(()) => bail!("{error:#} The previous widget was put back."),
        Err(undo) => bail!(
            "{error:#} Putting the previous widget back failed ({undo}); its files are in {}.",
            backup.display()
        ),
    }
}

/// Keeps the newest two backups of each kind; updates would pile them up.
fn prune_backups(root: &Path) {
    for kind in ["plasma-widget-", "stale-plugin-"] {
        let Ok(entries) = fs::read_dir(root) else {
            return;
        };
        let mut found: Vec<PathBuf> = entries
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with(kind))
            .map(|entry| entry.path())
            .collect();
        // The names carry the time, so they sort by age.
        found.sort();
        for old in found.iter().rev().skip(2) {
            let _ = fs::remove_dir_all(old);
        }
    }
}

fn contains(dir: &Path, name: &str) -> bool {
    let mut list = Vec::new();
    files(dir, Path::new(""), &mut list).is_ok()
        && list.iter().any(|path| {
            path.file_name()
                .is_some_and(|f| f.to_string_lossy().starts_with(name))
        })
}

/// Gets, stages and installs the widget. Every step before the first change to
/// the user's files is a check, so a failure leaves the previous widget alone.
fn install(
    ctx: &Ctx,
    layout: &Layout,
    setup: &Setup,
    log: &Path,
    work: &Path,
) -> anyhow::Result<()> {
    let prefix = layout.plasma_prefix();
    let stage = work.join("stage");
    let staged = under(&stage, &prefix);
    let system = plasma::system_qml_dir(ctx);
    let relative = plasma::relative_qml_dir(&system);
    let qml_dir = prefix.join(&relative);
    ctx.info(&format!(
        "Using Qt QML layout: {} -> {}",
        system.display(),
        relative.display()
    ));

    let source = local_source(setup);
    let release = &setup.release;
    let prebuilt = match source {
        Some(_) => None,
        None => fetch_prebuilt(ctx, release, work)?,
    };
    let package = if let Some(widget) = prebuilt {
        stage_prebuilt(&widget, &staged, &relative)?;
        widget.join("package")
    } else {
        let source = match source {
            Some(local) => local.to_path_buf(),
            None => download_source(ctx, release, work)?,
        };
        build(ctx, &source, work, &prefix, &relative, log)?;
        // The source may be read-only: the translations join a copy of it.
        let package = work.join("package");
        copy_tree(&source.join("package"), &package)?;
        let locale = work.join("build/locale");
        if locale.is_dir() {
            copy_tree(&locale, &package.join("contents/locale"))?;
        }
        package
    };

    ensure!(
        contains(&staged, "qmldir") && contains(&staged, "libsunreactorplugin.so"),
        "The widget is missing plugin files (libsunreactorplugin.so, qmldir)."
    );
    if ctx.runner.find("kpackagetool6").is_some() {
        let validate = work.join("validate");
        fs::create_dir_all(&validate)?;
        let cmd = Cmd::new("kpackagetool6")
            .args(["--type", "Plasma/Applet", "--packageroot"])
            .args([&validate])
            .args(["--install"])
            .args([&package]);
        ensure!(
            logged(ctx, &cmd, log),
            "kpackagetool6 rejected the widget package."
        );
    } else {
        ctx.info("kpackagetool6 not found: the widget package was not validated.");
    }
    ctx.checkpoint()?;

    let stamp = timestamp(ctx);
    let backup = layout.backup_root().join(format!("plasma-widget-{stamp}"));
    let installed = layout.plasma_package();
    replace_widget(&package, &staged, &prefix, &installed, &backup)?;
    plasma::sweep_stale_copies(ctx, layout, &qml_dir, &stamp);
    let _ = fs::remove_dir(&backup);
    prune_backups(&layout.backup_root());
    ctx.success(&format!("Plasma widget installed: {}", installed.display()));
    if backup.is_dir() {
        ctx.info(&format!(
            "The previous widget files are kept in {}",
            backup.display()
        ));
    }

    plasma::write_environment(ctx, layout, &qml_dir)?;
    plasma::refresh_caches(ctx, layout);

    let running = ctx.runner.find("pgrep").is_some()
        && ctx.ok(&Cmd::new("pgrep")
            .args(["-u", &rustix::process::getuid().as_raw().to_string()])
            .args(["-x", "plasmashell"]));
    if running {
        ctx.warn("plasmashell is currently running with the previous QML/plugin in memory.");
        ctx.warn("Restart it to load the updated widget (the installer does not restart it automatically):");
    } else {
        ctx.info("Restart plasmashell to load the widget (the installer does not restart it):");
    }
    ctx.info(&format!("    {RESTART}"));
    ctx.info(&format!("    or: {REPLACE}"));
    Ok(())
}

/// Runs after the daemon is committed: a widget problem is reported and the
/// installation still succeeds.
pub(super) fn step(ctx: &Ctx, layout: &Layout, setup: &Setup) {
    if let Err(why) = decision(ctx, setup) {
        ctx.info(&format!("Plasma widget skipped: {why}."));
        return;
    }
    let result = tempfile::Builder::new()
        .prefix("sunreactor-plasma.")
        .tempdir()
        .map_err(anyhow::Error::from)
        .and_then(|work| {
            let log = work.path().join("build.log");
            install(ctx, layout, setup, &log, work.path()).map_err(|error| {
                // Keep the log after the temporary directory is gone.
                if !log.is_file() {
                    return error;
                }
                let kept = layout.cache_dir().join("plasma-widget-build.log");
                let saved =
                    fs::create_dir_all(layout.cache_dir()).and_then(|()| fs::copy(&log, &kept));
                let kept = saved.map_or_else(
                    |_| "(log could not be saved)".to_string(),
                    |_| kept.display().to_string(),
                );
                anyhow::anyhow!("{error:#} Full log: {kept}")
            })
        });
    if let Err(error) = result {
        ctx.error(&format!("{error:#}"));
        ctx.error(
            "The programs are installed; the Plasma widget is not. Fix the error above, then run \
             `sunreactorctl setup --with-plasma`.",
        );
    }
}
