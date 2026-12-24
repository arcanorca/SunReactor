mod access;

#[cfg(not(target_os = "windows"))]
use std::fs;
#[cfg(not(target_os = "windows"))]
use std::path::Path;
use std::time::Duration;

use serde::Serialize;

#[cfg(not(target_os = "windows"))]
use crate::config::{MonitorConfig, MonitorSelector};
#[cfg(not(target_os = "windows"))]
use crate::diagnosis::System;
#[cfg(not(target_os = "windows"))]
use crate::discovery::DdcDetect;
use crate::discovery::{self, BackendStatusKind, DiscoveryReport};
use crate::ipc::{ControlSocket, Request, RequestEnvelope, Response};
#[cfg(not(target_os = "windows"))]
use crate::ipc::{ProblemCode, ResponseEnvelope};
use crate::process::{CommandError, ProcessRunner, RealProcessRunner};

pub use access::{BacklightAccessState, I2cAccessState};

/// The connectors the kernel says something is plugged into, panel included.
#[cfg(unix)]
pub(crate) fn connected_connectors(drm: &std::path::Path) -> Vec<String> {
    access::connected(drm)
}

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
    #[cfg(target_os = "windows")]
    {
        windows_diagnostics(&discovery::discover())
    }
    #[cfg(not(target_os = "windows"))]
    {
        #[cfg(target_os = "linux")]
        crate::backends::desktop::connect();
        let runner = RealProcessRunner;
        let (discovery, detect) = discovery::discover_with_evidence();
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
        let mut hardware = hardware_checks(&runner, &discovery, &detect, &roots, system);
        hardware.checks.extend(session_checks(&runner, system));
        summarize(hardware)
    }
}

#[cfg(target_os = "windows")]
fn windows_diagnostics(discovery: &DiscoveryReport) -> DoctorReport {
    let mut checks = windows_display_checks(discovery);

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
        Err(error) => CheckResult::error(
            "SR-CONFIG-ERR",
            error.to_string(),
            "loading the Windows configuration file",
            r"Fix what the message names in %LOCALAPPDATA%\SunReactor\config.toml",
        ),
    });

    checks.extend(theme_checks(
        &crate::theme::registry(),
        config.as_ref().ok().map(|report| &report.config.tui.theme),
    ));

    let runner = RealProcessRunner;
    checks.push(daemon_check(&runner, &daemon_executable()));
    checks.push(windows_ipc_check());
    checks.push(windows_autostart_check());

    let i2c_access = if discovery.ddc_monitors.is_empty() {
        I2cAccessState::NotNeeded
    } else if discovery.ddc_monitors.iter().any(|m| m.backend_viable) {
        I2cAccessState::AccessGrantedByUaccess
    } else {
        I2cAccessState::DdcCiDisabledOrUnavailable
    };
    let backlight_access = if discovery.backlight_devices.is_empty() {
        BacklightAccessState::NoInternalPanel
    } else if discovery.backends.brightnessctl.status == BackendStatusKind::Ok {
        BacklightAccessState::SysfsWritable
    } else {
        BacklightAccessState::NoBacklightDevice
    };

    summarize(Hardware {
        checks,
        i2c_access,
        backlight_access,
    })
}

#[cfg(any(target_os = "windows", test))]
fn windows_display_checks(discovery: &DiscoveryReport) -> Vec<CheckResult> {
    let mut checks = Vec::new();
    let mirrored: Vec<_> = discovery
        .windows_displays
        .iter()
        .filter(|d| d.physical_monitors_count > 1)
        .collect();
    for disp in &mirrored {
        let label = disp
            .name
            .as_deref()
            .or(disp.display_label.as_deref())
            .unwrap_or("Display");
        checks.push(CheckResult::warn(
            "SR-WIN-MIRRORED",
            format!(
                "{label} has {} physical monitor handles behind one HMONITOR (mirrored screens); \
                 brightness control stays closed to avoid writing the wrong screen.",
                disp.physical_monitors_count
            ),
            "enumerating DXVA2 physical monitors per HMONITOR",
            "Switch Windows Display Settings from Duplicate to Extend these displays",
        ));
    }

    let viable_ext = discovery
        .ddc_monitors
        .iter()
        .filter(|m| m.backend_viable)
        .count();
    if discovery.ddc_monitors.is_empty() {
        checks.push(CheckResult::pass(
            "SR-DXVA2-NONE",
            "No external monitor detected.",
        ));
    } else if viable_ext > 0 {
        checks.push(CheckResult::pass(
            "SR-DXVA2-OK",
            format!(
                "{viable_ext} of {} external monitor(s) support DXVA2 brightness control.",
                discovery.ddc_monitors.len()
            ),
        ));
    } else if mirrored.is_empty() {
        checks.push(CheckResult::warn(
            "SR-DXVA2-UNAVAILABLE",
            "External monitor(s) found, but none report DXVA2 brightness support.",
            "probing DXVA2 GetMonitorCapabilities and GetMonitorBrightness",
            "Enable DDC/CI in the monitor's on-screen menu and avoid passive adapters",
        ));
    }

    if discovery.backlight_devices.is_empty() {
        checks.push(CheckResult::pass(
            "SR-WMI-NONE",
            "No internal laptop panel detected.",
        ));
    } else if discovery.backends.brightnessctl.status == BackendStatusKind::Ok {
        checks.push(CheckResult::pass(
            "SR-WMI-OK",
            discovery.backends.brightnessctl.message.clone(),
        ));
    } else {
        checks.push(CheckResult::warn(
            "SR-WMI-UNAVAILABLE",
            discovery.backends.brightnessctl.message.clone(),
            "querying ROOT\\WMI WmiMonitorBrightness",
            "Update the laptop graphics/display driver or verify Windows brightness slider works",
        ));
    }
    checks
}

#[cfg(target_os = "windows")]
fn windows_ipc_check() -> CheckResult {
    let socket = match ControlSocket::from_runtime() {
        Ok(socket) => socket,
        Err(error) => {
            return CheckResult::error(
                "SR-IPC-PATH-ERR",
                error.to_string(),
                "resolving the Windows named pipe path",
                "Check that your Windows user SID can be queried",
            );
        }
    };
    match socket.send_request(&RequestEnvelope::new(Request::Ping)) {
        Ok(envelope) if matches!(envelope.response, Response::Pong { .. }) => {
            CheckResult::pass("SR-IPC-OK", "Daemon named pipe responded to ping.")
        }
        Ok(response) => CheckResult::error(
            "SR-IPC-PROTOCOL-ERR",
            format!("Unexpected IPC response: {}.", response.kind_name()),
            "pinging the daemon's named pipe",
            "Restart sunreactord.exe",
        ),
        Err(error) => CheckResult::error(
            "SR-IPC-ERR",
            error.to_string(),
            "pinging the daemon's named pipe",
            "Start sunreactord.exe",
        ),
    }
}

#[cfg(target_os = "windows")]
fn windows_autostart_check() -> CheckResult {
    use crate::platform::windows::autostart::{is_autostart_enabled, AUTOSTART_VALUE_NAME};
    match is_autostart_enabled(AUTOSTART_VALUE_NAME) {
        Ok(true) => CheckResult::pass(
            "SR-AUTOSTART-OK",
            r"Per-user login autostart is registered in HKCU\Software\Microsoft\Windows\CurrentVersion\Run.",
        ),
        Ok(false) => CheckResult::pass(
            "SR-AUTOSTART-OFF",
            "Per-user login autostart is not enabled (no admin rights needed when enabled).",
        ),
        Err(err) => CheckResult::warn(
            "SR-AUTOSTART-WARN",
            err.to_string(),
            r"reading HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
            "Check registry permissions for the current user account",
        ),
    }
}

/// Which brightness path each enabled monitor would use from this session, why
/// a better one is passed over, and whether KDE is kept in step. Nothing is
/// written.
#[cfg(not(target_os = "windows"))]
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

#[cfg(not(target_os = "windows"))]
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
#[cfg(not(target_os = "windows"))]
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
#[cfg(not(target_os = "windows"))]
fn hardware_checks<R: ProcessRunner>(
    runner: &R,
    discovery: &DiscoveryReport,
    detect: &DdcDetect,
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
    let backlight = access::or_stale_video_session(
        access::backlight_check(backlight, system),
        groups.as_deref(),
        roots.etc_group,
        roots.user,
    );
    let panel_works = panel.is_some() && backlight.status == CheckStatus::Pass;
    checks.push(backlight);

    // With a display that does not answer, "no monitor was reported" is no pass.
    checks.extend(
        Some(ddcutil_check(discovery, external, system)).filter(|check| {
            detect.invalid.is_empty()
                || check.status != CheckStatus::Pass
                || !discovery.ddc_monitors.is_empty()
        }),
    );
    checks.extend(detect.invalid.iter().map(not_answering));
    checks.extend(sysfs_check(discovery));
    if discovery.summary.viable_targets == 0 && !panel_works {
        checks.push(as_seen_by(
            system,
            no_display_check(
                discovery,
                detect.invalid.len(),
                external,
                panel.is_some(),
                system,
            ),
        ));
    }

    Hardware {
        checks,
        i2c_access,
        backlight_access,
    }
}

/// A display ddcutil sees and cannot talk to.
#[cfg(not(target_os = "windows"))]
fn not_answering(connector: &Option<String>) -> CheckResult {
    let name = connector.as_deref().unwrap_or("A monitor");
    CheckResult::warn(
        "SR-DDC-NOT-ANSWERING",
        format!("{name}: found, but does not answer over DDC/CI."),
        "running `ddcutil detect`",
        "Switch DDC/CI on in the monitor's on-screen menu. If it is on, try without the dock \
         or adapter, then another cable, and run `sunreactorctl discover`",
    )
}

/// Nothing can be set: says why, and the next step.
#[cfg(not(target_os = "windows"))]
fn no_display_check(
    discovery: &DiscoveryReport,
    not_answering: usize,
    external: Option<bool>,
    panel: bool,
    system: System,
) -> CheckResult {
    let ddcutil = &discovery.backends.ddcutil;
    let monitors = discovery.ddc_monitors.len();
    let panel_only = panel && external == Some(false);
    let (why, fix) = if monitors > 0 {
        (
            format!("{monitors} monitor(s) found, but none answers brightness control."),
            None,
        )
    } else if not_answering > 0 {
        (
            format!("{not_answering} monitor(s) found, but none answers over DDC/CI."),
            None,
        )
    } else if !panel_only && ddcutil.status != BackendStatusKind::Ok {
        let fix = discovery
            .ddc_problem
            .and_then(|code| system.fix_command(code))
            .or_else(|| ddcutil.guidance.clone());
        (ddcutil.message.clone(), fix)
    } else if panel {
        (
            String::from("The laptop panel cannot be written."),
            system.fix_command(ProblemCode::BacklightNotWritable),
        )
    } else {
        (String::from("No monitor or laptop panel was found."), None)
    };
    CheckResult::error(
        "SR-NO-DISPLAY",
        format!("No display can be driven. {why}"),
        "probing every monitor and backlight without writing",
        fix.unwrap_or_else(|| {
            String::from(
                "Enable DDC/CI in the monitor's menu, check the cable, then run \
                 `sunreactorctl discover`",
            )
        }),
    )
}

/// Errors about the user's own files and daemon are only warnings to root, who
/// has neither.
#[cfg(not(target_os = "windows"))]
fn as_seen_by(system: System, mut check: CheckResult) -> CheckResult {
    if system.root && check.status == CheckStatus::Error {
        check.status = CheckStatus::Warn;
    }
    check
}

/// The configuration, what it drives, and the daemon.
#[cfg(not(target_os = "windows"))]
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

fn summarize(mut hardware: Hardware) -> DoctorReport {
    crate::diagnosis::one_fix_per_cause(&mut hardware.checks);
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
#[cfg(not(target_os = "windows"))]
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

#[cfg(not(target_os = "windows"))]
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
    let exe_name = if cfg!(windows) {
        "sunreactord.exe"
    } else {
        "sunreactord"
    };
    std::env::current_exe()
        .ok()
        .and_then(|executable| executable.parent().map(|parent| parent.join(exe_name)))
        .filter(|candidate| candidate.is_file())
        .map_or_else(
            || String::from(exe_name),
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

#[cfg(not(target_os = "windows"))]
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

#[cfg(not(target_os = "windows"))]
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

#[cfg(not(target_os = "windows"))]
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

#[cfg(all(test, target_os = "linux"))]
mod tests;

#[cfg(all(test, target_os = "windows"))]
mod windows_tests {
    use super::*;

    #[test]
    fn windows_doctor_reports_mirrored_screens_and_wmi_panel() {
        let report = DiscoveryReport {
            summary: discovery::DiscoverySummary {
                ddc_monitors: 1,
                backlight_devices: 1,
                viable_targets: 1,
            },
            backends: discovery::DiscoveryBackends {
                ddcutil: discovery::BackendStatus {
                    backend: String::from("DXVA2 / DDC"),
                    status: BackendStatusKind::Ok,
                    available: true,
                    message: String::from("ok"),
                    guidance: None,
                },
                brightnessctl: discovery::BackendStatus {
                    backend: String::from("WMI"),
                    status: BackendStatusKind::Ok,
                    available: true,
                    message: String::from("WMI WmiMonitorBrightness active (1 panel(s))"),
                    guidance: None,
                },
                sysfs: discovery::BackendStatus {
                    backend: String::from("CCD / SetupAPI"),
                    status: BackendStatusKind::Ok,
                    available: true,
                    message: String::from("ok"),
                    guidance: None,
                },
            },
            ddc_observation_complete: false,
            ddc_problem: Some(crate::ipc::ProblemCode::PhysicalMonitorAmbiguous),
            ddc_monitors: Vec::new(),
            backlight_devices: vec![discovery::BacklightDeviceDiscovery {
                stable_id: String::from("win-panel"),
                device_name: String::from("Internal"),
                class: String::from("internal_panel"),
                max_brightness: Some(100),
                backlight_type: Some(String::from("eDP/WMI")),
                probe_source: String::from("WMI"),
                sysfs_path: String::from(r"DISPLAY\PANEL\0"),
                ddcci_connector: None,
                backend_viable: true,
                note: None,
            }],
            windows_displays: vec![discovery::model::WindowsDisplayDiscovery {
                display_number: 1,
                canonical_id: Some(String::from("win-del-4198-test")),
                display_label: Some(String::from("win-del-4198")),
                stable_id: Some(String::from("win-del-4198-test")),
                identity_quality: String::from("Strong"),
                mutation_eligibility: String::from("AutomaticEligible"),
                name: Some(String::from("Dell U2720Q")),
                kind: String::from("ExternalMonitor"),
                active: true,
                target_available: true,
                is_primary: true,
                output_technology: String::from("HDMI"),
                gdi_device_name: Some(String::from(r"\\.\DISPLAY1")),
                adapter_luid: String::from("1000_0"),
                source_id: 0,
                target_id: 1,
                connector_instance: 0,
                container_id: None,
                device_instance_id: None,
                hardware_ids: Vec::new(),
                edid_manufacturer: Some(String::from("DEL")),
                edid_product_code: Some(0x4198),
                physical_monitors_count: 2,
                physical_monitor_description: None,
                desktop_rect: None,
                note: None,
                brightness_capable: Some(false),
                native_min: None,
                native_current: None,
                native_max: None,
                normalized_current_percent: None,
                capability_note: None,
            }],
            notes: Vec::new(),
            config_snippet: String::new(),
        };

        let checks = windows_display_checks(&report);
        let mirrored = checks
            .iter()
            .find(|c| c.code == "SR-WIN-MIRRORED")
            .expect("mirrored screen warning");
        assert_eq!(mirrored.status, CheckStatus::Warn);
        assert!(mirrored.message.contains("2 physical monitor handles"));
        assert!(checks.iter().any(|c| c.code == "SR-WMI-OK"));
    }
}
