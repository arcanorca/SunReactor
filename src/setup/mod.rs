//! `sunreactorctl setup`: everything an installation does after the release is
//! unpacked, and its removal.

mod displays;
mod files;
mod layout;
mod plasma;
mod release;
mod remove;
mod service;
mod sys;
mod widget;

#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, ensure, Context as _};

use crate::{CLI_BINARY, DAEMON_BINARY};
use files::Transaction;
use layout::{under, Layout};
use release::Release;
use service::Service;
use sys::{Cmd, Ctx, Io};

const USAGE: &str = "\
Usage: sunreactorctl setup [OPTIONS]

Install or uninstall SunReactor for the current user.

Options:
  -h, --help       Show this help and exit without changing anything.
  -q, --quiet      Suppress informational and success messages.
      --uninstall  Remove the installed binaries and service integration.
      --remove     The same as --uninstall.
      --widget     With --uninstall, also remove the Plasma widget.
      --purge      With --uninstall, also remove configuration and state data.
      --no-service Install files without configuring or starting a service.
      --with-plasma Install the KDE Plasma widget even if Plasma is not detected.
      --no-plasma  Skip the KDE Plasma widget.
      --dry-run    Print the Plasma widget installation plan without changing files.";

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum PlasmaMode {
    #[default]
    Auto,
    On,
    Off,
}

#[derive(Debug, Default)]
#[allow(clippy::struct_excessive_bools)]
struct Options {
    help: bool,
    quiet: bool,
    remove: bool,
    widget: bool,
    purge: bool,
    no_service: bool,
    dry_run: bool,
    plasma: PlasmaMode,
    /// What `install.sh` knows and passes on.
    release: Option<String>,
    manifests: Option<PathBuf>,
    plasma_source: Option<PathBuf>,
}

impl Options {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut options = Self::default();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let mut value = || {
                args.next()
                    .cloned()
                    .ok_or_else(|| format!("{arg} needs a value"))
            };
            match arg.as_str() {
                "-h" | "--help" => options.help = true,
                "-q" | "--quiet" => options.quiet = true,
                "--uninstall" | "--remove" => options.remove = true,
                "--widget" => options.widget = true,
                "--purge" => options.purge = true,
                "--no-service" => options.no_service = true,
                "--with-plasma" => options.plasma = PlasmaMode::On,
                "--no-plasma" => options.plasma = PlasmaMode::Off,
                "--dry-run" => options.dry_run = true,
                "--release" => options.release = Some(value()?),
                "--manifests" => options.manifests = Some(value()?.into()),
                "--plasma-source" => options.plasma_source = Some(value()?.into()),
                other => return Err(format!("Unknown option: {other}")),
            }
        }
        if options.purge && !options.remove && !options.help {
            return Err("--purge only works when uninstalling: add --uninstall".into());
        }
        Ok(options)
    }
}

/// One run: what was asked and where the programs end up.
struct Setup {
    options: Options,
    release: Release,
    /// A package owns the programs: only the per-user part is done.
    packaged: bool,
    /// The directory the installed daemon runs from.
    bin: PathBuf,
}

impl Setup {
    fn new(ctx: &Ctx, layout: &Layout, options: Options) -> anyhow::Result<Self> {
        let tag = options
            .release
            .clone()
            .unwrap_or_else(|| format!("v{}", env!("CARGO_PKG_VERSION")));
        release::normalize(&tag)?;
        let packaged = ["usr/bin", "usr/lib", "nix/store"]
            .iter()
            .any(|dir| ctx.source.starts_with(ctx.root.join(dir)));
        let bin = if packaged {
            ctx.source.clone()
        } else {
            layout.bin.clone()
        };
        Ok(Self {
            release: Release {
                tag,
                manifests: options.manifests.clone(),
            },
            options,
            packaged,
            bin,
        })
    }
}

/// Both programs run and report the release that is being installed.
fn verify_versions(ctx: &Ctx, directory: &Path, version: &str) -> anyhow::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    for binary in [DAEMON_BINARY, CLI_BINARY] {
        let path = directory.join(binary);
        ensure!(
            path.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0),
            "Release archive is missing executable {binary}."
        );
        let out = ctx
            .run(&Cmd::new(&path).args(["--version"]))
            .ok()
            .filter(sys::Output::success)
            .with_context(|| format!("Could not read the version reported by {binary}."))?;
        let reported = format!("{}{}", out.stdout, out.stderr);
        let reported = reported.trim_end_matches('\n');
        let exact = format!("{binary} {version}");
        // `name version` or `name version (commit)` of a clean tree.
        let matches = reported == exact
            || reported
                .strip_prefix(&format!("{exact} ("))
                .and_then(|rest| rest.strip_suffix(')'))
                .is_some_and(|hash| {
                    !hash.is_empty() && hash.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f'))
                });
        ensure!(
            matches,
            "Release {binary} reports '{reported}'; expected '{exact}'."
        );
        ensure!(
            ctx.ok(&Cmd::new(&path).args(["--help"])),
            "Release {binary} failed its --help smoke test."
        );
    }
    Ok(())
}

/// The part that is undone as a whole if any of it fails.
fn transact(
    ctx: &Ctx,
    layout: &Layout,
    setup: &Setup,
    service: &mut Service,
    files: &mut Transaction,
) -> anyhow::Result<()> {
    let version = release::normalize(&setup.release.tag)?;
    let destdir = ctx.var("DESTDIR").map(PathBuf::from);
    if !setup.packaged {
        let target = destdir
            .as_deref()
            .map_or_else(|| layout.bin.clone(), |stage| under(stage, &layout.bin));
        ctx.info(&format!("Installing binaries to {}...", target.display()));
        fs::create_dir_all(&target)?;
        for binary in [DAEMON_BINARY, CLI_BINARY] {
            let content = fs::read(ctx.source.join(binary))
                .with_context(|| format!("Release archive is missing executable {binary}."))?;
            files.replace(ctx, &target.join(binary), &content, 0o755)?;
        }
        verify_versions(ctx, &target, version)?;
    }
    if destdir.is_some() {
        if !setup.packaged {
            service.write_unit(ctx, layout, files)?;
        }
        return Ok(());
    }
    if setup.options.no_service {
        ctx.info(&format!(
            "Files installed. Service setup disabled (--no-service); run {} manually.",
            setup.bin.join(DAEMON_BINARY).display()
        ));
        return Ok(());
    }
    if !setup.packaged {
        service.write_unit(ctx, layout, files)?;
    }
    if service.has_manager() {
        let unit = layout.systemd_dir().join(crate::SYSTEMD_USER_UNIT);
        service.start(
            ctx,
            (!setup.packaged).then_some(unit.as_path()),
            &setup.bin.join(CLI_BINARY),
        )?;
        ctx.success("Systemd user service installed and verified.");
    } else {
        service::write_autostart(ctx, layout, &setup.bin.join(DAEMON_BINARY), files)?;
        ctx.info(
            "No usable systemd user manager found; XDG autostart will start the daemon in the \
             next graphical session.",
        );
        service::restart_replaced_daemon(ctx, &setup.bin);
    }
    ctx.checkpoint()
}

fn banner(ctx: &Ctx, removing: bool) {
    if ctx.quiet {
        return;
    }
    let (colors, motto) = if removing {
        (
            [246, 243, 240, 238, 236],
            "\x1b[1;3;38;5;242mSun sets forever. rm -rf taking over.",
        )
    } else {
        (
            [220, 214, 208, 202, 196],
            "\x1b[1;3mAutomate Monitor Brightness, Synced with the Sun",
        )
    };
    ctx.print("");
    for (line, color) in include_str!("banner.txt").lines().zip(colors) {
        ctx.print(&format!("\x1b[38;5;{color}m{line}\x1b[0m"));
    }
    ctx.print(&format!("   {motto}\x1b[0m\n"));
}

fn dashboard(ctx: &Ctx, layout: &Layout, setup: &Setup) {
    ctx.success("Files installed successfully.");
    let ctl = setup.bin.join(CLI_BINARY);
    let found = displays::report(ctx, layout, &ctl);
    if found && ctx.tty && !ctx.quiet {
        ctx.print("Launching dashboard in 3 seconds...");
        std::thread::sleep(Duration::from_secs(3));
        if ctx.checkpoint().is_err() {
            return;
        }
        let _ = ctx.run(&Cmd::new(&ctl).args(["tui"]).io(Io::Inherit));
    } else if !ctx.quiet {
        ctx.print("You can open the dashboard by running: \x1b[1;36msunreactorctl\x1b[0m");
        ctx.print(&format!(
            "\x1b[1;33mNote:\x1b[0m Make sure \x1b[1m{}\x1b[0m is in your $PATH.\n",
            setup.bin.display()
        ));
    }
}

fn packaged_widget(ctx: &Ctx) -> bool {
    ctx.root
        .join("usr/share/plasma/plasmoids")
        .join(layout::PLASMA_ID)
        .is_dir()
}

/// A per-user installation left beside a package wins over it: its unit, its
/// programs and its widget come first. Nothing is removed without being asked.
fn refuse_shadowed(ctx: &Ctx, layout: &Layout, setup: &Setup) -> anyhow::Result<()> {
    let mut found = Vec::new();
    let daemon = layout.bin.join(DAEMON_BINARY);
    if daemon.symlink_metadata().is_ok() {
        found.push(daemon.clone());
    }
    // A unit of the user's own that runs something else is left to them.
    let unit = layout.systemd_dir().join(crate::SYSTEMD_USER_UNIT);
    if service::runs_user_daemon(&unit, layout) {
        found.push(unit);
    }
    let mut widget = "";
    if packaged_widget(ctx) && layout.plasma_package().is_dir() {
        found.push(layout.plasma_package());
        widget = " --widget";
    }
    if found.is_empty() {
        return Ok(());
    }
    ctx.error("An earlier per-user installation takes precedence over the installed package:");
    for path in &found {
        ctx.detail(&format!("  {}", path.display()));
    }
    ctx.error("Remove it (configuration and state are kept), then run setup again:");
    ctx.detail(&format!(
        "    {} setup --remove{widget}",
        setup.bin.join(CLI_BINARY).display()
    ));
    bail!("Nothing was changed.");
}

fn install(ctx: &Ctx, layout: &Layout, setup: &Setup) -> anyhow::Result<()> {
    layout.validate()?;
    banner(ctx, false);
    if !setup.packaged {
        let version = release::normalize(&setup.release.tag)?;
        verify_versions(ctx, &ctx.source, version)?;
    }
    let staging = ctx.var("DESTDIR").is_some();
    if setup.packaged && !staging {
        refuse_shadowed(ctx, layout, setup)?;
    }
    let mut service = if staging || setup.options.no_service {
        Service::default()
    } else {
        Service::probe(ctx)
    };
    let mut files = Transaction::begin().context("Could not create a backup directory.")?;
    if let Err(error) = transact(ctx, layout, setup, &mut service, &mut files) {
        ctx.error(&format!("{error:#}"));
        if files.changed() || service.touched() {
            let mut complete = service.stop_replacement(ctx);
            complete &= files.restore(ctx);
            complete &= service.restore(ctx);
            if complete {
                bail!("The previous installation was restored.");
            }
            bail!(
                "Installation rollback was incomplete; recovery files were retained at {}.",
                files.keep().display()
            );
        }
        bail!("Nothing was changed.");
    }
    if staging {
        ctx.success(&format!(
            "Staged installation into DESTDIR={} complete.",
            ctx.var("DESTDIR").unwrap_or_default()
        ));
        return Ok(());
    }
    if !(setup.packaged && packaged_widget(ctx)) {
        widget::step(ctx, layout, setup);
    }
    ctx.checkpoint()?;
    dashboard(ctx, layout, setup);
    Ok(())
}

/// The exit status: 0 done, 1 failed, 2 bad options, 130 interrupted.
fn run(ctx: &mut Ctx, args: &[String]) -> u8 {
    let options = match Options::parse(args) {
        Ok(options) => options,
        Err(error) => {
            ctx.error(&error);
            let _ = std::io::Write::write_all(
                &mut *ctx.err.borrow_mut(),
                format!("{USAGE}\n").as_bytes(),
            );
            return 2;
        }
    };
    if options.help {
        ctx.print(USAGE);
        return 0;
    }
    ctx.quiet = options.quiet;
    let ctx = &*ctx;
    let result = Layout::new(ctx).and_then(|layout| {
        let setup = Setup::new(ctx, &layout, options)?;
        if setup.options.dry_run {
            widget::plan(ctx, &layout, &setup);
            Ok(())
        } else if setup.options.remove {
            banner(ctx, true);
            remove::remove(ctx, &layout, &setup)
        } else {
            install(ctx, &layout, &setup)
        }
    });
    match result {
        Ok(()) => 0,
        Err(error) => {
            ctx.error(&format!("{error:#}"));
            if ctx.interrupted.load(Ordering::SeqCst) {
                130
            } else {
                1
            }
        }
    }
}

/// Runs `sunreactorctl setup <args>` against this system.
#[must_use]
pub fn main(args: &[String]) -> u8 {
    use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
    use std::io::IsTerminal;
    let interrupted = Arc::new(AtomicBool::new(false));
    for signal in [SIGHUP, SIGINT, SIGTERM] {
        if let Err(error) = signal_hook::flag::register(signal, Arc::clone(&interrupted)) {
            eprintln!("Cannot watch for signals: {error}");
            return 1;
        }
    }
    let source = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
        .unwrap_or_default();
    let mut ctx = Ctx {
        vars: std::env::vars_os()
            .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
            .collect(),
        root: PathBuf::from("/"),
        source,
        runner: &sys::RealRunner,
        system: crate::diagnosis::System::detect(),
        tty: std::io::stdout().is_terminal(),
        quiet: false,
        interrupted,
        out: RefCell::new(Box::new(std::io::stdout())),
        err: RefCell::new(Box::new(std::io::stderr())),
    };
    run(&mut ctx, args)
}
