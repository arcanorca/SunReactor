mod access;

use std::fs;
use std::path::Path;
use std::time::Duration;

use serde::Serialize;

use crate::backends::BackendKind;
use crate::config::{MonitorConfig, MonitorSelector};
use crate::diagnosis::System;
use crate::discovery::{self, BackendStatusKind, DiscoveryReport};
use crate::ipc::{
    ControlSocket, ProblemCode, Request, RequestEnvelope, Response, ResponseEnvelope,
};
use crate::process::{CommandError, ProcessRunner, RealProcessRunner};

pub use access::{BacklightAccessState, I2cAccessState};

#[derive(Debug, Clone, Serialize)]
pub struct DoctorReport {
    pub checks: Vec<CheckResult>,
    pub overall_healthy: bool,
    pub blocking_errors: usize,
    pub i2c_access: I2cAccessState,
    pub backlight_access: BacklightAccessState,
}

#[derive(Debug, Clone, Serialize)]
pub struct CheckResult {
    pub code: String,
    pub status: CheckStatus,
    pub message: String,
    /// How it was found; set on every warning and error.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub found_by: Option<String>,
    /// One command or step that resolves it on this system; set on every
    /// warning and error.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CheckStatus {
    Pass,
    Warn,
    Error,
}

pub fn run_diagnostics() -> DoctorReport {
    #[cfg(target_os = "linux")]
    crate::backends::desktop::connect();
    let runner = RealProcessRunner;
    let discovery = discovery::discover();
    let system = System::detect();
    let etc_group = fs::read_to_string("/etc/group").unwrap_or_default();
    let user = std::env::var("USER").unwrap_or_default();
    let roots = Roots {
        dev: Path::new("/dev"),
        i2c_sysfs: Path::new("/sys/class/i2c-dev"),
        drm: Path::new("/sys/class/drm"),
        etc_group: &etc_group,
        user: &user,
    };
    let mut hardware = hardware_checks(&runner, &discovery, &roots, system);
    hardware.checks.extend(session_checks(&runner, system));
    summarize(hardware)
}

/// Which brightness path each enabled monitor would use from this session, why
/// a better one is passed over, and whether KDE is kept in step. Nothing is
/// written.
fn path_checks<R: ProcessRunner>(
    runner: &R,
    monitors: &[crate::config::MonitorConfig],
) -> Vec<CheckResult> {
    let mut checks = Vec::new();
    for monitor in monitors.iter().filter(|monitor| monitor.enabled) {
        let (path, why) = crate::backends::route::explain(runner, monitor);
        let id = &monitor.logical_id;
        let message = if why.is_empty() {
            format!("{id} is driven through {path}.")
        } else {
            format!("{id} is driven through {path}: {why}.")
        };
        checks.push(if path == "unavailable" {
            CheckResult::warn(
                "SR-PATH-UNAVAILABLE",
                message,
                "asking each brightness path of this session without writing",
                format!("Remove control_path from [[monitors]] `{id}` in config.toml"),
            )
        } else {
            CheckResult::pass("SR-PATH", message)
        });
        checks.extend(desktop_check(runner, monitor));
    }
    checks
}

fn desktop_check<R: ProcessRunner>(
    runner: &R,
    monitor: &crate::config::MonitorConfig,
) -> Option<CheckResult> {
    use crate::backends::desktop::Mirror;
    let id = &monitor.logical_id;
    Some(match runner.desktop()?.inspect(runner, monitor)? {
        Mirror::InStep => CheckResult::pass(
            "SR-KDE-IN-STEP",
            format!("KDE is told what is written to {id}."),
        ),
        Mirror::PictureOnly(why) => {
            CheckResult::pass("SR-KDE-PICTURE-ONLY", format!("{id}: {why}."))
        }
        Mirror::Ambiguous(why) | Mirror::Failed(why) => CheckResult::warn(
            "SR-KDE-NOT-IN-STEP",
            format!("KDE is not told what is written to {id}: {why}."),
            "asking PowerDevil over D-Bus and `kscreen-doctor -j`",
            "Run `kscreen-doctor -o` in the Plasma session and check that output is listed \
             with DDC/CI allowed",
        ),
    })
}

/// Where the hardware checks look.
struct Roots<'a> {
    dev: &'a Path,
    i2c_sysfs: &'a Path,
    drm: &'a Path,
    etc_group: &'a str,
    user: &'a str,
}

struct Hardware {
    checks: Vec<CheckResult>,
    i2c_access: I2cAccessState,
    backlight_access: BacklightAccessState,
}

/// Whether the monitors and the panel can be reached.
fn hardware_checks<R: ProcessRunner>(
    runner: &R,
    discovery: &DiscoveryReport,
    roots: &Roots<'_>,
    system: System,
) -> Hardware {
    let mut checks = Vec::new();
    if system.root {
        checks.push(CheckResult::warn(
            "SR-ROOT",
            "doctor runs as root, so it describes root's access and configuration, not yours.",
            "the effective user id is 0",
            "Run `sunreactorctl doctor` as your own user",
        ));
    }

    let groups = current_group_names(runner);
    let connectors = access::connectors(roots.drm);
    let external = connectors
        .external
        .as_ref()
        .map(|external| !external.is_empty() || !discovery.ddc_monitors.is_empty());

    let i2c = access::classify_i2c(
        &access::I2cInputs {
            dev_root: roots.dev,
            sysfs_root: roots.i2c_sysfs,
            session_groups: groups.as_deref(),
            etc_group: roots.etc_group,
            user: roots.user,
        },
        &connectors,
        discovery,
    );
    let i2c_access = i2c.0;
    checks.push(access::i2c_check(i2c, external == Some(true), system));

    // A ddcci backlight is an external monitor, not the panel.
    let panel = discovery
        .backlight_devices
        .iter()
        .find(|device| !device.device_name.starts_with("ddcci"));
    let logind = panel.zip(runner.desktop()).map(|(device, link)| {
        let monitor = MonitorConfig {
            backend: BackendKind::Backlight,
            selector: MonitorSelector {
                sysfs_path: Some(device.sysfs_path.clone()),
                ..MonitorSelector::default()
            },
            ..MonitorConfig::default()
        };
        link.logind_check(&monitor)
            .map_err(|unavailable| unavailable.why)
    });
    let backlight =
        access::classify_backlight(panel, connectors.internal_panel, groups.as_deref(), logind);
    let backlight_access = backlight.0;
    checks.push(access::backlight_check(backlight, system));

    checks.push(ddcutil_check(discovery, external, system));
    checks.extend(sysfs_check(discovery));

    Hardware {
        checks,
        i2c_access,
        backlight_access,
    }
}

/// Errors about the user's own files and daemon are only warnings to root, who
/// has neither.
fn as_seen_by(system: System, mut check: CheckResult) -> CheckResult {
    if system.root && check.status == CheckStatus::Error {
        check.status = CheckStatus::Warn;
    }
    check
}

/// The configuration, what it drives, and the daemon.
fn session_checks<R: ProcessRunner>(runner: &R, system: System) -> Vec<CheckResult> {
    let mut checks = Vec::new();
    let config = crate::config::load();
    checks.push(match &config {
        Ok(report) => CheckResult::pass(
            "SR-CONFIG-OK",
            format!(
                "Configuration is valid at {} ({} monitor(s)).",
                report.path.display(),
                report.config.monitors.len()
            ),
        ),
        Err(error) => as_seen_by(
            system,
            CheckResult::error(
                "SR-CONFIG-ERR",
                error.to_string(),
                "loading the configuration file",
                "Fix what the message names in ~/.config/sunreactor/config.toml",
            ),
        ),
    });
    if let Ok(report) = &config {
        checks.extend(path_checks(runner, &report.config.monitors));
    }
    checks.extend(theme_checks(
        &crate::theme::registry(),
        config.as_ref().ok().map(|report| &report.config.tui.theme),
    ));
    checks.push(as_seen_by(
        system,
        daemon_check(runner, &daemon_executable()),
    ));
    checks.push(as_seen_by(system, check_ipc(system)));
    checks
}

fn summarize(hardware: Hardware) -> DoctorReport {
    let blocking_errors = hardware
        .checks
        .iter()
        .filter(|check| check.status == CheckStatus::Error)
        .count();
    DoctorReport {
        checks: hardware.checks,
        overall_healthy: blocking_errors == 0,
        blocking_errors,
        i2c_access: hardware.i2c_access,
        backlight_access: hardware.backlight_access,
    }
}

fn daemon_check<R: ProcessRunner>(runner: &R, program: &str) -> CheckResult {
    let how = format!("running `{program} --help`");
    let reinstall = "Run SunReactor's install.sh again";
    match runner.run(program, &[String::from("--help")], Duration::from_secs(3)) {
        Ok(output) if output.success() => CheckResult::pass(
            "SR-DAEMON-EXEC-OK",
            format!("sunreactord launches from {program}."),
        ),
        Ok(output) => CheckResult::error(
            "SR-DAEMON-EXEC-ERR",
            format!("sunreactord launch returned {:?}.", output.exit_code),
            how,
            reinstall,
        ),
        Err(CommandError::Missing { .. }) => CheckResult::error(
            "SR-DAEMON-EXEC-MISSING",
            "sunreactord is not installed where it can be found.",
            how,
            reinstall,
        ),
        Err(error) => CheckResult::error("SR-DAEMON-EXEC-ERR", error.to_string(), how, reinstall),
    }
}

/// External monitors need ddcutil; without one connected nothing does.
fn ddcutil_check(
    discovery: &DiscoveryReport,
    external: Option<bool>,
    system: System,
) -> CheckResult {
    let status = &discovery.backends.ddcutil;
    let how = "running `ddcutil detect`";
    if external == Some(false) {
        return CheckResult::pass(
            "SR-DDCUTIL-OPTIONAL",
            "No external monitor is connected, so ddcutil is not needed.",
        );
    }
    match status.status {
        BackendStatusKind::Ok => CheckResult::pass("SR-DDCUTIL-OK", status.message.clone()),
        BackendStatusKind::Missing | BackendStatusKind::Unavailable => {
            let fix = system
                .fix_command(ProblemCode::DdcutilMissing)
                .unwrap_or_else(|| String::from("Install ddcutil"));
            let (code, message) = ("SR-DDCUTIL-UNAVAILABLE", status.message.clone());
            if external == Some(true) {
                CheckResult::error(code, message, how, fix)
            } else {
                CheckResult::warn(code, message, how, fix)
            }
        }
        BackendStatusKind::Timeout | BackendStatusKind::Error => {
            let fix = discovery
                .ddc_problem
                .and_then(|code| system.fix_command(code))
                .unwrap_or_else(|| {
                    String::from(
                        "Check the monitor's DDC/CI setting and cable, then run `ddcutil detect`",
                    )
                });
            let message = status.message.clone();
            // A refusal that left no monitor at all means nothing can be set.
            if discovery.ddc_problem == Some(ProblemCode::I2cPermissionDenied)
                && discovery.ddc_monitors.is_empty()
            {
                CheckResult::error("SR-DDCUTIL-DENIED", message, how, fix)
            } else {
                CheckResult::warn("SR-DDCUTIL-WARN", message, how, fix)
            }
        }
    }
}

fn sysfs_check(discovery: &DiscoveryReport) -> Option<CheckResult> {
    let status = &discovery.backends.sysfs;
    match status.status {
        BackendStatusKind::Ok => (!discovery.backlight_devices.is_empty())
            .then(|| CheckResult::pass("SR-BACKLIGHT-OK", status.message.clone())),
        // Whether that matters is the backlight access check's business.
        BackendStatusKind::Missing | BackendStatusKind::Unavailable => None,
        BackendStatusKind::Timeout | BackendStatusKind::Error => Some(CheckResult::warn(
            "SR-BACKLIGHT-WARN",
            status.message.clone(),
            "listing /sys/class/backlight",
            "Run `ls -l /sys/class/backlight`",
        )),
    }
}

/// Theme health: the configured theme must resolve as-is (error otherwise;
/// the daemon keeps running on a fallback), and every skipped user theme
/// file is reported with its path and reason.
fn theme_checks(
    registry: &crate::theme::Registry,
    configured: Option<&crate::config::ThemeId>,
) -> Vec<CheckResult> {
    let mut checks = Vec::new();
    if let Some(configured) = configured {
        let (theme, warning) = registry.resolve_or_fallback(configured.as_str());
        checks.push(match warning {
            None => CheckResult::pass(
                "SR-THEME-OK",
                format!("tui.theme `{}` resolves ({}).", theme.id, theme.name),
            ),
            Some(warning) => CheckResult::error(
                "SR-THEME-UNRESOLVED",
                format!(
                    "tui.theme `{configured}`: {} (the daemon uses `{}` meanwhile).",
                    warning.replace('\n', " "),
                    theme.id
                ),
                "resolving tui.theme against the built-in and user themes",
                "Set tui.theme to a name that `sunreactorctl theme list` shows",
            ),
        });
    }
    for diagnostic in registry.diagnostics() {
        checks.push(CheckResult::warn(
            "SR-THEME-FILE-INVALID",
            diagnostic.to_string().replace('\n', " "),
            "reading the user theme folder",
            "Fix or remove the theme file named above",
        ));
    }
    checks
}

fn daemon_executable() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|executable| executable.parent().map(|parent| parent.join("sunreactord")))
        .filter(|candidate| candidate.is_file())
        .map_or_else(
            || String::from("sunreactord"),
            |candidate| candidate.to_string_lossy().into_owned(),
        )
}

impl CheckResult {
    fn pass(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            status: CheckStatus::Pass,
            message: message.into(),
            found_by: None,
            fix: None,
        }
    }

    fn warn(
        code: impl Into<String>,
        message: impl Into<String>,
        found_by: impl Into<String>,
        fix: impl Into<String>,
    ) -> Self {
        Self {
            status: CheckStatus::Warn,
            found_by: Some(found_by.into()),
            fix: Some(fix.into()),
            ..Self::pass(code, message)
        }
    }

    fn error(
        code: impl Into<String>,
        message: impl Into<String>,
        found_by: impl Into<String>,
        fix: impl Into<String>,
    ) -> Self {
        Self {
            status: CheckStatus::Error,
            ..Self::warn(code, message, found_by, fix)
        }
    }
}

fn check_ipc(system: System) -> CheckResult {
    let socket = match ControlSocket::from_runtime() {
        Ok(socket) => socket,
        Err(error) => {
            return CheckResult::error(
                "SR-IPC-PATH-ERR",
                error.to_string(),
                "resolving the control socket path",
                "Run it inside your login session, where XDG_RUNTIME_DIR is set",
            )
        }
    };
    let reply = socket
        .send_request(&RequestEnvelope::new(Request::Ping))
        .map_err(|error| error.to_string());
    ping_check(system, reply)
}

fn ping_check(system: System, reply: Result<ResponseEnvelope, String>) -> CheckResult {
    let how = "pinging the daemon's control socket";
    let start = system.start_daemon_command();
    let restart = if system.systemd {
        "systemctl --user restart sunreactord.service"
    } else {
        "Stop sunreactord and start it again"
    };
    match reply {
        Ok(envelope) if matches!(envelope.response, Response::Pong { .. }) => {
            CheckResult::pass("SR-IPC-OK", "Daemon IPC responded to ping.")
        }
        Ok(response) => CheckResult::error(
            "SR-IPC-PROTOCOL-ERR",
            format!("Unexpected IPC response: {}.", response.kind_name()),
            how,
            restart,
        ),
        Err(error) => CheckResult::error("SR-IPC-ERR", error, how, start),
    }
}

fn current_group_names<R: ProcessRunner>(runner: &R) -> Option<Vec<String>> {
    let output = runner
        .run("id", &[String::from("-nG")], Duration::from_secs(2))
        .ok()?;
    output.success().then(|| {
        output
            .stdout
            .split_whitespace()
            .map(str::to_owned)
            .collect()
    })
}

#[cfg(test)]
mod tests;
