//! The hardware write path per monitor, decided at every write: ddcutil for
//! monitors; logind, then sysfs, then brightnessctl for panels. `control_path`
//! pins one. Reads never come this way: they go to the hardware over ddcutil or
//! sysfs, whoever else holds a stored value.

use std::time::Duration;

use super::{backlight, ddc, BackendError, BackendKind, BackendWrite, ProcessRunner};
use crate::config::{ControlPath, MonitorConfig};

/// Records the path a write took, so `status` can name it.
fn report(runner: &dyn ProcessRunner, monitor: &MonitorConfig, path: &'static str, why: String) {
    #[cfg(target_os = "linux")]
    if let Some(link) = runner.desktop() {
        link.report(monitor, path, why);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (runner, monitor, path, why);
}

/// Why logind was not used for a panel, and how many writes it attempted.
struct Passed {
    why: String,
    attempts: u8,
}

/// `Ok(Ok(..))` when logind wrote the panel; `Ok(Err(..))` to go on to the
/// direct paths.
fn through_logind(
    runner: &dyn ProcessRunner,
    monitor: &MonitorConfig,
    percent: u8,
) -> Result<Result<BackendWrite, Passed>, BackendError> {
    let mut passed = Passed {
        why: String::new(),
        attempts: 0,
    };
    #[cfg(target_os = "linux")]
    if matches!(monitor.control_path, None | Some(ControlPath::Logind)) {
        if let Some(link) = runner.desktop() {
            match link.logind_write(monitor, percent) {
                Ok(write) => return Ok(Ok(write)),
                Err(unavailable) => {
                    passed = Passed {
                        why: unavailable.why,
                        attempts: unavailable.attempts,
                    };
                }
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (runner, percent);
    if monitor.control_path == Some(ControlPath::Logind) {
        return Err(BackendError::Io {
            backend: monitor.backend,
            program: String::from("logind"),
            message: if passed.why.is_empty() {
                String::from("logind is only available in the daemon")
            } else {
                passed.why
            },
            attempts: passed.attempts,
        });
    }
    Ok(Err(passed))
}

pub(crate) fn apply<R: ProcessRunner>(
    runner: &R,
    monitor: &MonitorConfig,
    percent: u8,
    ddc_timeout: Duration,
    backlight_timeout: Duration,
) -> Result<BackendWrite, BackendError> {
    if monitor.backend == BackendKind::Ddc {
        report(runner, monitor, "ddcutil", String::new());
        return ddc::apply_with_runner(runner, monitor, percent, ddc_timeout);
    }
    let passed = match through_logind(runner, monitor, percent)? {
        Ok(write) => {
            report(runner, monitor, "logind", String::new());
            return Ok(write);
        }
        Err(passed) => passed,
    };
    let mut result = backlight::apply_with_runner(runner, monitor, percent, backlight_timeout);
    let mut path = "sysfs";
    match &mut result {
        Ok(write) => {
            write.attempts = write.attempts.saturating_add(passed.attempts);
            if !write.detail.starts_with(backlight::SYSFS_DETAIL) {
                path = "brightnessctl";
            }
        }
        Err(_) if monitor.control_path == Some(ControlPath::Brightnessctl) => {
            path = "brightnessctl";
        }
        Err(_) => {}
    }
    report(runner, monitor, path, passed.why);
    result
}

/// The path a write would take now and why, without writing.
pub(crate) fn explain<R: ProcessRunner>(
    runner: &R,
    monitor: &MonitorConfig,
) -> (&'static str, String) {
    if monitor.backend == BackendKind::Ddc {
        return ("ddcutil", String::new());
    }
    let mut why = String::new();
    #[cfg(target_os = "linux")]
    if matches!(monitor.control_path, None | Some(ControlPath::Logind)) {
        if let Some(link) = runner.desktop() {
            match link.logind_check(monitor) {
                Ok(()) => return ("logind", why),
                Err(unavailable) => why = unavailable.why,
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = runner;
    match monitor.control_path {
        Some(ControlPath::Logind) => ("unavailable", why),
        Some(ControlPath::Brightnessctl) => ("brightnessctl", why),
        _ => ("sysfs", why),
    }
}
