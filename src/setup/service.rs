//! Start at login: the systemd user unit, or an XDG autostart entry where
//! there is no user manager. Another platform gives this its own body.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use super::files::Transaction;
use super::layout::{under, Layout};
use super::sys::{systemctl, Cmd, Ctx, Io};

const UNIT: &str = crate::SYSTEMD_USER_UNIT;
const TEMPLATE: &str = include_str!("../../contrib/systemd/sunreactord.service");

/// What the user manager was like before, and what setup asked of it since.
#[derive(Default)]
pub(super) struct Service {
    manager: bool,
    was_active: bool,
    was_enabled: bool,
    unit_written: bool,
    enable_attempted: bool,
    start_attempted: bool,
}

impl Service {
    pub fn probe(ctx: &Ctx) -> Self {
        let mut service = Self::default();
        if ctx.user_manager() {
            service.manager = true;
            service.was_active = ctx.ok(&systemctl(&["is-active", "--quiet", UNIT]));
            service.was_enabled = ctx.ok(&systemctl(&["is-enabled", "--quiet", UNIT]));
        }
        service
    }

    pub fn has_manager(&self) -> bool {
        self.manager
    }

    /// Whether the unit or the manager was changed, so must be put back.
    pub fn touched(&self) -> bool {
        self.unit_written || self.enable_attempted || self.start_attempted
    }

    pub fn write_unit(
        &mut self,
        ctx: &Ctx,
        layout: &Layout,
        transaction: &mut Transaction,
    ) -> anyhow::Result<()> {
        let destdir = ctx.var("DESTDIR").map(PathBuf::from);
        let directory = match &destdir {
            Some(stage) => under(stage, &layout.systemd_dir()),
            None => layout.systemd_dir(),
        };
        fs::create_dir_all(&directory).map_err(|e| {
            anyhow::anyhow!(
                "Failed to create the systemd user unit directory {}: {e}",
                directory.display()
            )
        })?;
        self.unit_written = true;
        let unit = directory.join(UNIT);
        transaction.replace(ctx, &unit, render_unit(layout).as_bytes(), 0o644)?;
        ctx.success(&format!("Service unit installed: {}", unit.display()));
        Ok(())
    }

    /// Enables and starts the unit, then waits for the daemon to answer.
    /// `unit` is where setup wrote it; a packaged unit has no expected path.
    pub fn start(&mut self, ctx: &Ctx, unit: Option<&Path>, ctl: &Path) -> anyhow::Result<()> {
        ctx.info("Setting up systemd service...");
        let ran = |args: &[&str], failure: &str| -> anyhow::Result<String> {
            ctx.checkpoint()?;
            match ctx.run(&systemctl(args)) {
                Ok(out) if out.success() => Ok(out.stdout),
                Ok(out) => anyhow::bail!("{failure} {}", out.stderr.trim()),
                Err(e) => anyhow::bail!("{failure} {e}"),
            }
        };
        ran(
            &["daemon-reload"],
            "Systemd user manager could not reload the installed unit.",
        )?;
        ctx.success("Systemd user manager reloaded.");
        if let Some(unit) = unit {
            // Another unit of the same name must not shadow ours.
            let found = ran(
                &["show", "--property=FragmentPath", "--value", UNIT],
                "Systemd user manager could not resolve sunreactord.service.",
            )?;
            anyhow::ensure!(
                Path::new(found.trim_end_matches('\n')) == unit,
                "Systemd user manager resolved sunreactord.service to an unexpected unit: {}",
                found.trim()
            );
        }
        ran(
            &["cat", UNIT],
            "Systemd user manager could not discover sunreactord.service by name.",
        )?;
        ctx.success("Service unit is discoverable by the systemd user manager.");
        self.enable_attempted = true;
        ran(
            &["enable", UNIT],
            "Systemd user manager could not enable sunreactord.service.",
        )?;
        ctx.success("Service enabled.");
        let action = if self.was_active { "restart" } else { "start" };
        self.start_attempted = true;
        ran(
            &[action, UNIT],
            &format!("Systemd user manager could not {action} sunreactord.service."),
        )?;
        if !wait_for_daemon(ctx, ctl) {
            if let Ok(out) = ctx.run(&systemctl(&["status", UNIT, "--no-pager"])) {
                ctx.detail(out.stdout.trim_end());
            }
            anyhow::bail!("The daemon did not become ready on IPC after installation.");
        }
        ctx.success("Service is ready and responding on IPC.");
        Ok(())
    }

    /// Before the files go back: the new daemon must not keep running.
    pub fn stop_replacement(&self, ctx: &Ctx) -> bool {
        if self.manager
            && self.start_attempted
            && ctx.ok(&systemctl(&["is-active", "--quiet", UNIT]))
            && !ctx.ok(&systemctl(&["stop", UNIT]))
        {
            ctx.error("Could not stop the replacement daemon during rollback.");
            return false;
        }
        true
    }

    /// After the files are back: the manager as it was.
    pub fn restore(&self, ctx: &Ctx) -> bool {
        if !self.manager {
            return true;
        }
        let mut complete = true;
        let mut check = |ok: bool, failure: &str| {
            if !ok {
                ctx.error(failure);
                complete = false;
            }
        };
        if self.unit_written {
            check(
                ctx.ok(&systemctl(&["daemon-reload"])),
                "Could not reload the restored systemd unit during rollback.",
            );
        }
        if self.enable_attempted {
            let restored = if self.was_enabled {
                ctx.ok(&systemctl(&["enable", UNIT]))
            } else {
                !ctx.ok(&systemctl(&["is-enabled", "--quiet", UNIT]))
                    || ctx.ok(&systemctl(&["disable", UNIT]))
            };
            check(
                restored,
                "Could not restore the previous service enablement state.",
            );
        }
        if self.start_attempted && self.was_active {
            check(
                ctx.ok(&systemctl(&["start", UNIT])),
                "Could not restart the previous daemon during rollback.",
            );
        }
        complete
    }
}

fn wait_for_daemon(ctx: &Ctx, ctl: &Path) -> bool {
    let attempts = ctx
        .var("SUNREACTOR_IPC_READY_ATTEMPTS")
        .and_then(|v| v.parse::<u32>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(100);
    for attempt in 1..=attempts {
        if ctx
            .run(&Cmd::new(ctl).args(["status"]))
            .is_ok_and(|out| out.stdout.lines().any(|line| line == "daemon_alive: true"))
        {
            return true;
        }
        if attempt < attempts && ctx.checkpoint().is_ok() {
            thread::sleep(Duration::from_millis(100));
        }
    }
    false
}

/// A value inside a unit file.
pub(super) fn escape(value: &Path) -> String {
    value
        .to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\'', "\\x27")
        .replace('%', "%%")
        .replace(' ', "\\x20")
        .replace('\t', "\\x09")
}

/// Whether the unit runs the per-user daemon. Any other unit of this name is
/// the user's own and is left to them.
pub(super) fn runs_user_daemon(unit: &Path, layout: &Layout) -> bool {
    let daemon = escape(&layout.bin.join(crate::DAEMON_BINARY));
    let through_env = daemon.replace('$', "$$");
    fs::read_to_string(unit).is_ok_and(|text| {
        [&daemon, &through_env, ".local/bin/sunreactord"]
            .iter()
            .any(|program| text.contains(*program))
    })
}

pub(super) fn render_unit(layout: &Layout) -> String {
    let mut template = String::from(TEMPLATE);
    // systemd refuses a quote or a backslash in the program it executes, not in
    // an argument; an argument is where it expands `$`.
    let through_env = layout.bin.to_string_lossy().contains(['\'', '"', '\\']);
    if through_env {
        for key in ["ExecStart=", "ExecReload="] {
            template = template.replace(key, &format!("{key}/usr/bin/env "));
        }
    }
    let mut bin = escape(&layout.bin);
    if through_env {
        bin = bin.replace('$', "$$");
    }
    template
        .replace("@CONFIG_HOME@", &escape(&layout.config_home))
        .replace("@STATE_HOME@", &escape(&layout.state_home))
        .replace("@CACHE_HOME@", &escape(&layout.cache_home))
        .replace("@BIN_DIR@", &bin)
}

pub(super) fn write_autostart(
    ctx: &Ctx,
    layout: &Layout,
    daemon: &Path,
    transaction: &mut Transaction,
) -> anyhow::Result<()> {
    let file = layout.autostart_file();
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir).map_err(|e| {
            anyhow::anyhow!(
                "Failed to create the XDG autostart directory {}: {e}",
                dir.display()
            )
        })?;
    }
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName=SunReactor daemon\n\
         Comment=SunReactor adaptive display brightness daemon\nExec={}\n\
         X-GNOME-Autostart-enabled=true\nNoDisplay=true\n",
        exec_value(daemon)
    );
    transaction.replace(ctx, &file, entry.as_bytes(), 0o644)?;
    ctx.success(&format!(
        "XDG autostart entry installed: {}",
        file.display()
    ));
    ctx.info(&format!("Start the daemon now with: {}", daemon.display()));
    Ok(())
}

/// The program as an `Exec=` value: quoted as the Desktop Entry
/// Specification asks, then escaped as any string value.
pub(super) fn exec_value(program: &Path) -> String {
    const RESERVED: &str = " \t\n\"'\\><~|&;$*?#()`";
    let text = program.to_string_lossy();
    let mut quoted = String::new();
    for c in text.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    if text.contains(|c| RESERVED.contains(c)) {
        quoted = format!("\"{quoted}\"");
    }
    quoted
        .replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace('\t', "\\t")
        .replace('%', "%%")
}

/// Processes of this user whose `/proc/<pid>/exe` satisfies `matches`.
fn processes(ctx: &Ctx, matches: impl Fn(&Path) -> bool) -> Vec<i32> {
    let Ok(entries) = fs::read_dir(ctx.root.join("proc")) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let pid: i32 = entry.file_name().to_str()?.parse().ok()?;
            matches(&entry.path().join("exe")).then_some(pid)
        })
        .collect()
}

fn terminate(pid: i32) -> bool {
    rustix::process::Pid::from_raw(pid).is_some_and(|pid| {
        rustix::process::kill_process(pid, rustix::process::Signal::Term).is_ok()
    })
}

/// Stops a daemon started from `bin` by hand or by XDG autostart; without a
/// user manager nothing else would.
pub(super) fn stop_running_daemon(ctx: &Ctx, bin: &Path) {
    use std::os::unix::fs::MetadataExt;
    let Ok(installed) = fs::metadata(bin.join(crate::DAEMON_BINARY)) else {
        return;
    };
    for pid in processes(ctx, |exe| {
        fs::metadata(exe).is_ok_and(|m| (m.dev(), m.ino()) == (installed.dev(), installed.ino()))
    }) {
        terminate(pid);
    }
}

/// After an upgrade without systemd the replaced daemon would run until the
/// next login. Restarts the one that was running; the unit does this elsewhere.
pub(super) fn restart_replaced_daemon(ctx: &Ctx, bin: &Path) {
    let Ok(dir) = fs::canonicalize(bin) else {
        return;
    };
    let deleted = format!("{}/{} (deleted)", dir.display(), crate::DAEMON_BINARY);
    let old: Vec<i32> = processes(ctx, |exe| {
        fs::read_link(exe).is_ok_and(|link| link.as_os_str() == deleted.as_str())
    })
    .into_iter()
    .filter(|pid| terminate(*pid))
    .collect();
    if old.is_empty() {
        return;
    }
    // The new one refuses to start while the old one holds the instance lock.
    // An exited process has no `exe` link, reaped or not.
    for pid in old {
        let exe = ctx.root.join(format!("proc/{pid}/exe"));
        for _ in 0..50 {
            if fs::read_link(&exe).is_err() {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
    if ctx.ok(&Cmd::new(bin.join(crate::DAEMON_BINARY)).io(Io::Detach)) {
        ctx.success("Restarted the running daemon on the new version.");
    }
}
