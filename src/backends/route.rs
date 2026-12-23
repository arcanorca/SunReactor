//! Picks the brightness path per monitor, at every use:
//! the desktop where it drives the hardware, then for panels logind, sysfs and
//! brightnessctl, and for monitors ddcutil. `control_path` pins one of them.

use std::time::Duration;

use super::{
    backlight, ddc, BackendError, BackendKind, BackendObservation, BackendWrite, ProcessRunner,
};
use crate::config::{ControlPath, MonitorConfig};

/// Why a path cannot serve a monitor now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Unavailable {
    pub(crate) why: String,
    /// Writes that may have reached the hardware.
    pub(crate) attempts: u8,
}

impl Unavailable {
    pub(crate) fn new(why: impl Into<String>) -> Self {
        Self {
            why: why.into(),
            attempts: 0,
        }
    }
}

/// A path through whoever else owns the brightness (desktop or logind).
pub(crate) trait DesktopPath {
    fn name(&self) -> &'static str;
    /// Whether a write would go this way, without writing.
    fn check(&self, runner: &dyn ProcessRunner, monitor: &MonitorConfig)
        -> Result<(), Unavailable>;
    fn write(
        &self,
        runner: &dyn ProcessRunner,
        monitor: &MonitorConfig,
        percent: u8,
    ) -> Result<BackendWrite, Unavailable>;
    fn read(
        &self,
        runner: &dyn ProcessRunner,
        monitor: &MonitorConfig,
    ) -> Result<BackendObservation, Unavailable>;
}

/// The paths without the desktop, which the existing backends serve.
fn direct_name(monitor: &MonitorConfig) -> &'static str {
    match (monitor.backend, monitor.control_path) {
        (BackendKind::Ddc, _) => "ddcutil",
        (BackendKind::Backlight, Some(ControlPath::Brightnessctl)) => "brightnessctl",
        (BackendKind::Backlight, _) => "sysfs",
    }
}

fn pinned_to_desktop(monitor: &MonitorConfig) -> bool {
    matches!(
        monitor.control_path,
        Some(ControlPath::Desktop | ControlPath::Logind)
    )
}

/// A desktop path that served a call, or why they were all passed over.
enum Desktop<T> {
    Served {
        value: T,
        path: &'static str,
        /// Why the paths before this one were passed over.
        why: String,
    },
    Passed {
        why: String,
        /// Writes that may have reached the hardware.
        attempts: u8,
    },
}

/// Tries the desktop paths in order.
fn through_desktop<T>(
    runner: &dyn ProcessRunner,
    monitor: &MonitorConfig,
    mut attempt: impl FnMut(&dyn DesktopPath) -> Result<T, Unavailable>,
) -> Result<Desktop<T>, BackendError> {
    let mut skipped = Vec::new();
    let mut attempts = 0_u8;
    #[cfg(target_os = "linux")]
    if let Some(link) = runner.desktop() {
        for path in link.paths(monitor) {
            match attempt(path.as_ref()) {
                Ok(value) => {
                    return Ok(Desktop::Served {
                        value,
                        path: path.name(),
                        why: skipped.join("; "),
                    });
                }
                Err(unavailable) => {
                    attempts = attempts.saturating_add(unavailable.attempts);
                    skipped.push(unavailable.why);
                }
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (runner, &mut attempt);
    let why = skipped.join("; ");
    if pinned_to_desktop(monitor) {
        return Err(BackendError::Io {
            backend: monitor.backend,
            program: String::from("control_path"),
            message: if why.is_empty() {
                String::from("the pinned path is only available in the daemon")
            } else {
                why
            },
            attempts,
        });
    }
    Ok(Desktop::Passed { why, attempts })
}

/// Makes the path a write took visible. Reads do not report: a panel is read
/// from sysfs whichever path writes it.
fn report(runner: &dyn ProcessRunner, monitor: &MonitorConfig, path: &'static str, why: String) {
    #[cfg(target_os = "linux")]
    if let Some(link) = runner.desktop() {
        link.report(monitor, path, why);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (runner, monitor, path, why);
}

pub(crate) fn apply<R: ProcessRunner>(
    runner: &R,
    monitor: &MonitorConfig,
    percent: u8,
    ddc_timeout: Duration,
    backlight_timeout: Duration,
) -> Result<BackendWrite, BackendError> {
    let desktop = through_desktop(runner, monitor, |path| path.write(runner, monitor, percent))?;
    let (why, earlier) = match desktop {
        Desktop::Served { value, path, why } => {
            report(runner, monitor, path, why);
            return Ok(value);
        }
        Desktop::Passed { why, attempts } => (why, attempts),
    };
    let why = if monitor.control_path.is_some() {
        String::from("pinned by control_path")
    } else {
        why
    };
    let mut result = match monitor.backend {
        BackendKind::Ddc => ddc::apply_with_runner(runner, monitor, percent, ddc_timeout),
        BackendKind::Backlight => {
            backlight::apply_with_runner(runner, monitor, percent, backlight_timeout)
        }
    };
    let mut path = direct_name(monitor);
    if let Ok(write) = &mut result {
        write.attempts = write.attempts.saturating_add(earlier);
        if monitor.backend == BackendKind::Backlight
            && !write.detail.starts_with(backlight::SYSFS_DETAIL)
        {
            path = "brightnessctl";
        }
    }
    report(runner, monitor, path, why);
    result
}

pub(crate) fn read<R: ProcessRunner>(
    runner: &R,
    monitor: &MonitorConfig,
    ddc_timeout: Duration,
    backlight_timeout: Duration,
) -> Result<BackendObservation, BackendError> {
    if let Desktop::Served { value, .. } =
        through_desktop(runner, monitor, |path| path.read(runner, monitor))?
    {
        return Ok(value);
    }
    match monitor.backend {
        BackendKind::Ddc => ddc::read_with_runner(runner, monitor, ddc_timeout),
        BackendKind::Backlight => backlight::read_with_runner(runner, monitor, backlight_timeout),
    }
}

/// [`read`] for wake probes: a DDC monitor only over its verified bus.
pub(crate) fn probe<R: ProcessRunner>(
    runner: &R,
    monitor: &MonitorConfig,
    ddc_timeout: Duration,
    backlight_timeout: Duration,
) -> Result<Option<BackendObservation>, BackendError> {
    if let Desktop::Served { value, .. } =
        through_desktop(runner, monitor, |path| path.read(runner, monitor))?
    {
        return Ok(Some(value));
    }
    match monitor.backend {
        BackendKind::Ddc => ddc::read_verified_bus_with_runner(runner, monitor, ddc_timeout),
        BackendKind::Backlight => {
            backlight::read_with_runner(runner, monitor, backlight_timeout).map(Some)
        }
    }
}

/// The path a write would take now and why, without writing.
pub(crate) fn explain<R: ProcessRunner>(
    runner: &R,
    monitor: &MonitorConfig,
) -> (&'static str, String) {
    match through_desktop(runner, monitor, |path| path.check(runner, monitor)) {
        Ok(Desktop::Served { path, why, .. }) => (path, why),
        Ok(Desktop::Passed { why, .. }) => (direct_name(monitor), why),
        Err(error) => ("unavailable", error.to_string()),
    }
}
