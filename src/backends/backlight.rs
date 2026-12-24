// The sysfs/brightnessctl backend only drives hardware on Linux; Windows
// builds compile it for shared selector types but never dispatch to it.
#![cfg_attr(target_os = "windows", allow(dead_code))]

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::config::{ControlPath, MonitorConfig, MonitorSelector};

use super::{
    clamp_percent, command_failure, map_command_error, BackendError, BackendKind, BackendWrite,
    ProcessRunner,
};

const SYSFS_BACKLIGHT_ROOT: &str = "/sys/class/backlight";
/// How the detail of a direct sysfs write starts.
pub(crate) const SYSFS_DETAIL: &str = "applied via sysfs";

/// Where the kernel lists backlight devices.
fn backlight_root() -> &'static Path {
    if cfg!(test) {
        // Unit tests must never read or write the host's panel.
        Path::new("/nonexistent/sunreactor-test-backlight")
    } else {
        Path::new(SYSFS_BACKLIGHT_ROOT)
    }
}

/// Raw backlight step for a percent: the nearest step, and never 0. Raw 0
/// switches many panels off, and the control to undo it with; 0% is the same
/// as 1%, the lowest that is lit.
pub(crate) fn percent_to_raw(percent: u8, max: u64) -> u64 {
    let percent = u64::from(clamp_percent(percent).max(1));
    (percent.saturating_mul(max).saturating_add(50) / 100).clamp(1.min(max), max)
}

/// Percent for a raw backlight step, rounded like [`percent_to_raw`]. On a
/// coarse panel (7 or 15 steps) this differs from the percent that was asked
/// for, so writes report it rather than the wish.
pub(crate) fn raw_to_percent(raw: u64, max: u64) -> u8 {
    if max == 0 {
        return 0;
    }
    let percent = raw.min(max).saturating_mul(100).saturating_add(max / 2) / max;
    u8::try_from(percent).unwrap_or(100)
}

/// Selects the stable control interface for a backlight monitor.
///
/// Accepts:
/// - the canonical `path` emitted by discovery (default), or
/// - a relative device directory name (for hand-written configs), or
/// - a normalized absolute `/sys/class/backlight/<device>` path.
///
/// This is the singular place where a backlight target is pinned to a
/// device.  It never falls back to "first device in `/sys/class/backlight`":
/// that historical implicit selection can target the wrong panel when
/// multiple backlight devices exist and has no encoding in the generated
/// config, so callers cannot detect ambiguous pins.  Discovery always
/// writes an explicit `sysfs_path`, so real users never lose a panel.
/// The device `selector` pins, looked up under the given sysfs roots.
#[cfg(target_os = "linux")]
pub(crate) fn resolve_device_in(
    selector: &MonitorSelector,
    drm_root: &Path,
    backlight_root: &Path,
) -> Result<String, BackendError> {
    resolve_backlight_device_name_with_roots(selector, drm_root, backlight_root)
        .map(|(device_name, _)| device_name)
}

#[cfg(test)]
pub(crate) fn resolve_backlight_device_name(
    selector: &MonitorSelector,
) -> Result<String, BackendError> {
    resolve_backlight_device_name_with_diagnostic(selector).map(|(device_name, _)| device_name)
}

/// Core resolver: returns the stable backlight device name and, for legacy
/// connector-only targeting, a deprecation diagnostic the caller should
/// surface.
///
/// Dispatch order (fail-closed contract):
/// 1. DDC fields on a backlight target are always invalid.
/// 2. An explicit `sysfs_path` pin wins and ignores other selector fields.
/// 3. A connector-only legacy selector resolves ONLY through authoritative
///    kernel/driver topology evidence (`/sys/class/drm/<connector>/ddcci_backlight`),
///    never through heuristics.
/// 4. Anything else (loose serial/model/edid, or nothing) fails closed.
#[cfg(test)]
fn resolve_backlight_device_name_with_diagnostic(
    selector: &MonitorSelector,
) -> Result<(String, Option<String>), BackendError> {
    resolve_backlight_device_name_with_roots(
        selector,
        Path::new("/sys/class/drm"),
        Path::new(SYSFS_BACKLIGHT_ROOT),
    )
}

fn resolve_backlight_device_name_with_roots(
    selector: &MonitorSelector,
    drm_root: &Path,
    backlight_root: &Path,
) -> Result<(String, Option<String>), BackendError> {
    if selector.ddc_bus.is_some() || selector.ddc_address.is_some() {
        return Err(BackendError::InvalidSelector {
            backend: BackendKind::Backlight,
            field: "ddc_bus/ddc_address",
            message: String::from("DDC selectors do not apply to backlight devices"),
        });
    }

    if let Some(path_value) = normalized(&selector.sysfs_path) {
        // The explicit pin wins; extra identity fields cannot improve a pin
        // and are deliberately ignored (they were accepted historically).
        let path = Path::new(&path_value);
        let device_name = if path.is_absolute() {
            resolve_explicit_sysfs_path(&path_value)?
        } else {
            resolve_relative_device_name(&path_value)?
        };
        return Ok((device_name, None));
    }

    let connector = normalized(&selector.connector);
    let has_loose_identity = normalized(&selector.serial).is_some()
        || normalized(&selector.model).is_some()
        || normalized(&selector.edid).is_some();

    match connector {
        Some(_) if !has_loose_identity => {
            let (device_name, diagnostic) =
                resolve_connector_backlight_legacy(selector, drm_root, backlight_root)?;
            Ok((device_name, Some(diagnostic)))
        }
        _ => Err(BackendError::MissingSelector {
            backend: BackendKind::Backlight,
            expected: "sysfs_path (an explicit /sys/class/backlight/<device> path)",
        }),
    }
}

/// Resolves a legacy connector-only backlight selector using authoritative
/// kernel/driver topology evidence.
///
/// # Contract (owner decision, Phase 8 Option 1)
///
/// A connector-only selector is resolved ONLY when SunReactor can produce
/// direct, non-heuristic evidence linking the connector to exactly one
/// `/sys/class/backlight` device.
///
/// The only accepted evidence today is the kernel/driver-provided
/// ``ddcci_backlight`` symlink created by ddcci-driver-linux on the DRM
/// connector directory (`/sys/class/drm/<connector>/ddcci_backlight`), which
/// points to the same hardware device that owns the backlight class entry
/// (`/sys/class/backlight/<device>/device`).  When both links converge on one
/// hardware device the topology is proven and unambiguous.
///
/// Deliberately rejected as insufficient: filename ordering, "first device",
/// device-name similarity, GPU vendor, backlight type, and the mere
/// existence of a single backlight entry. All such heuristics can target the
/// wrong physical panel when multiple backlight devices exist.
///
/// Returns `(device_name, diagnostics)`. Zero or multiple proven mappings
/// fail closed with `MissingSelector`.
///
/// The diagnostic string is a legacy/deprecation notice: this syntactic form
/// was accepted historically but never provided safe physical targeting
/// (the connector was effectively ignored by the old first-device fallback).
fn resolve_connector_backlight_legacy(
    selector: &MonitorSelector,
    drm_root: &Path,
    backlight_root: &Path,
) -> Result<(String, String), BackendError> {
    let connector_name = normalized(&selector.connector).ok_or(BackendError::MissingSelector {
        backend: BackendKind::Backlight,
        expected: "connector (for legacy connector-only backlight configs)",
    })?;

    // Connector path: /sys/class/drm/<connector>/ddcci_backlight ->
    //   the hardware device that owns the backlight class entry.
    let connector_link = drm_root.join(&connector_name).join("ddcci_backlight");
    let hw_device = canonicalize(&connector_link).ok_or_else(|| BackendError::InvalidSelector {
        backend: BackendKind::Backlight,
        field: "connector",
        message: format!(
            "no authoritative kernel/driver connector→backlight link at {} (legacy \
             connector-only targeting cannot be resolved without direct topology evidence)",
            connector_link.display()
        ),
    })?;

    // Enumerate backlight class entries and keep only those whose `device`
    // link converges on the same hardware device.
    let mut candidates: Vec<String> = Vec::new();
    let entries = fs::read_dir(backlight_root);
    if let Ok(entries) = entries {
        for entry in entries.flatten() {
            let device_path = entry.path();
            let name = device_path.file_name().and_then(|v| v.to_str());
            let Some(name) = name else { continue };
            let device_link = device_path.join("device");
            if canonicalize(&device_link).as_deref() == Some(hw_device.as_path()) {
                candidates.push(String::from(name));
            }
        }
    }

    match candidates.len() {
        1 => {
            let device_name = candidates.into_iter().next().expect("invariant: this arm matched candidates.len() == 1");
            let diagnostic = format!(
                "connector-only backlight targeting via `connector=\"{connector_name}\"` is \
                 deprecated: it resolved through the kernel/driver `ddcci_backlight` link; \
                 pin an explicit `sysfs_path` in config.toml to make targeting stable"
            );
            Ok((device_name, diagnostic))
        }
        0 => Err(BackendError::InvalidSelector {
            backend: BackendKind::Backlight,
            field: "connector",
            message: format!(
                "no proven backlight device for connector `{connector_name}`: zero \
                 /sys/class/backlight entries link to the connector's driver device \
                 (no heuristic connector-to-panel mapping is available for ordinary internal panels)"
            ),
        }),
        n => Err(BackendError::InvalidSelector {
            backend: BackendKind::Backlight,
            field: "connector",
            message: format!(
                "connector `{connector_name}` maps to {n} proven backlight devices; \
                 refusing ambiguous targeting — pin an explicit sysfs_path"
            ),
        }),
    }
}

/// Canonicalizes `path` (following symlinks) and returns the absolute path,
/// or `None` on any I/O failure.
fn canonicalize(path: &Path) -> Option<PathBuf> {
    fs::canonicalize(path).ok()
}

/// Converts a configured backlight pin to discovery's absolute representation.
///
/// This is deliberately lexical: it does not probe or canonicalize the
/// filesystem. A normalized path is not proof that hardware exists; topology
/// still requires an observed, viable device with the same normalized path.
pub(crate) fn canonical_configured_sysfs_path(raw_path: &str) -> Option<String> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return None;
    }

    let path = Path::new(trimmed);
    if path.is_absolute() || trimmed.starts_with('/') {
        let root = Path::new(SYSFS_BACKLIGHT_ROOT);
        let relative = path.strip_prefix(root).ok()?;
        if relative.components().count() != 1 {
            return None;
        }
        let name = relative.as_os_str().to_str()?.trim();
        if name.is_empty() || name == "." || name == ".." || name.contains('/') {
            return None;
        }
        return Some(format!("{}/{name}", root.display()));
    }

    if trimmed.contains('/') || trimmed.contains('\\') || trimmed == "." || trimmed == ".." {
        return None;
    }
    Some(format!("{SYSFS_BACKLIGHT_ROOT}/{trimmed}"))
}

fn resolve_relative_device_name(device_name: &str) -> Result<String, BackendError> {
    let path = canonical_configured_sysfs_path(device_name).ok_or_else(|| {
        BackendError::InvalidSelector {
            backend: BackendKind::Backlight,
            field: "sysfs_path",
            message: format!("invalid backlight device name `{device_name}`"),
        }
    })?;
    Ok(Path::new(&path)
        .file_name()
        .and_then(|value| value.to_str())
        .expect("invariant: canonical_configured_sysfs_path yields a UTF-8 device component")
        .to_owned())
}

/// Validates an explicit absolute `sysfs_path` and extracts the device name component.
pub(crate) fn resolve_explicit_sysfs_path(raw_path: &str) -> Result<String, BackendError> {
    let raw = Path::new(raw_path.trim());
    if raw.is_absolute() {
        let root = Path::new(SYSFS_BACKLIGHT_ROOT);
        if let Ok(relative) = raw.strip_prefix(root) {
            if relative.components().count() > 1 {
                return Err(BackendError::InvalidSelector {
                    backend: BackendKind::Backlight,
                    field: "sysfs_path",
                    message: String::from(
                        "expected the backlight device directory, not a nested file",
                    ),
                });
            }
        }
    }

    let path =
        canonical_configured_sysfs_path(raw_path).ok_or_else(|| BackendError::InvalidSelector {
            backend: BackendKind::Backlight,
            field: "sysfs_path",
            message: String::from("expected one backlight device under /sys/class/backlight"),
        })?;

    Path::new(&path)
        .file_name()
        .and_then(|value| value.to_str())
        .map(str::to_owned)
        .ok_or_else(|| BackendError::InvalidSelector {
            backend: BackendKind::Backlight,
            field: "sysfs_path",
            message: String::from("could not derive a device name from the path"),
        })
}

pub(crate) fn apply_with_runner<R: ProcessRunner>(
    runner: &R,
    monitor: &MonitorConfig,
    percent: u8,
    timeout: Duration,
) -> Result<BackendWrite, BackendError> {
    apply_with_runner_roots(
        runner,
        monitor,
        percent,
        timeout,
        drm_root(),
        backlight_root(),
    )
}

fn drm_root() -> &'static Path {
    if cfg!(test) {
        Path::new("/nonexistent/sunreactor-test-drm")
    } else {
        Path::new("/sys/class/drm")
    }
}

#[cfg(all(test, target_os = "linux"))]
pub(crate) fn apply_with_runner_roots_for_test<R: ProcessRunner>(
    runner: &R,
    monitor: &MonitorConfig,
    percent: u8,
    timeout: Duration,
    drm_root: &Path,
    backlight_root: &Path,
) -> Result<BackendWrite, BackendError> {
    apply_with_runner_roots(runner, monitor, percent, timeout, drm_root, backlight_root)
}

#[cfg(target_os = "linux")]
pub(crate) fn read_with_runner<R: ProcessRunner>(
    _runner: &R,
    monitor: &MonitorConfig,
    _timeout: Duration,
) -> Result<super::BackendObservation, BackendError> {
    read_with_roots(monitor, drm_root(), backlight_root())
}

#[cfg(target_os = "linux")]
pub(crate) fn read_with_roots(
    monitor: &MonitorConfig,
    drm_root: &Path,
    backlight_root: &Path,
) -> Result<super::BackendObservation, BackendError> {
    let (device_name, _) =
        resolve_backlight_device_name_with_roots(&monitor.selector, drm_root, backlight_root)?;
    let device_dir = backlight_root.join(device_name);
    let max = read_attribute(&device_dir, "max_brightness")?;
    let current = read_attribute(&device_dir, "brightness")?;
    Ok(super::BackendObservation {
        percent: raw_to_percent(current, max),
    })
}

fn apply_with_runner_roots<R: ProcessRunner>(
    runner: &R,
    monitor: &MonitorConfig,
    percent: u8,
    timeout: Duration,
    drm_root: &Path,
    backlight_root: &Path,
) -> Result<BackendWrite, BackendError> {
    let sysfs = || apply_sysfs_with_roots(monitor, percent, drm_root, backlight_root);
    let brightnessctl = || {
        apply_brightnessctl_with_roots(runner, monitor, percent, timeout, drm_root, backlight_root)
    };
    match monitor.control_path {
        Some(ControlPath::Sysfs) => sysfs(),
        Some(ControlPath::Brightnessctl) => brightnessctl(),
        // sysfs is writable with a udev rule; brightnessctl may manage where it
        // is not (it asks logind itself). Without it, the sysfs error says more.
        _ => sysfs().or_else(|sysfs_error| match brightnessctl() {
            Err(BackendError::MissingProgram { .. }) => Err(sysfs_error),
            other => other,
        }),
    }
}

fn apply_brightnessctl_with_roots<R: ProcessRunner>(
    runner: &R,
    monitor: &MonitorConfig,
    percent: u8,
    timeout: Duration,
    drm_root: &Path,
    backlight_root: &Path,
) -> Result<BackendWrite, BackendError> {
    let percent = clamp_percent(percent);
    let (device_name, diagnostic) =
        resolve_backlight_device_name_with_roots(&monitor.selector, drm_root, backlight_root)?;
    // brightnessctl gets the raw step whenever the device's range is known, so
    // its own rounding cannot disagree with ours or land on 0.
    let step = read_attribute(&backlight_root.join(&device_name), "max_brightness")
        .ok()
        .filter(|max| *max > 0)
        .map(|max| (percent_to_raw(percent, max), max));
    let applied_percent = step.map_or(percent, |(raw, max)| raw_to_percent(raw, max));
    let args = vec![
        String::from("--quiet"),
        String::from("--class"),
        String::from("backlight"),
        String::from("--device"),
        device_name.clone(),
        String::from("set"),
        step.map_or_else(
            || format!("{}%", percent.max(1)),
            |(raw, _)| raw.to_string(),
        ),
    ];

    match runner.run("brightnessctl", &args, timeout) {
        Ok(output) if output.success() => Ok(BackendWrite {
            backend: BackendKind::Backlight,
            applied_percent,
            attempts: 1,
            detail: format!(
                "applied via brightnessctl device `{device_name}`{suffix}",
                suffix = diagnostic.map(|d| format!("; {d}")).unwrap_or_default(),
            ),
        }),
        Ok(output) => Err(command_failure(
            BackendKind::Backlight,
            "brightnessctl",
            &output,
        )),
        Err(error) => Err(map_command_error(BackendKind::Backlight, error)),
    }
}

/// Writes the nearest raw step to the device's `brightness` file.
fn apply_sysfs_with_roots(
    monitor: &MonitorConfig,
    percent: u8,
    drm_root: &Path,
    backlight_root: &Path,
) -> Result<BackendWrite, BackendError> {
    let percent = clamp_percent(percent);
    let (device_name, diagnostic) =
        resolve_backlight_device_name_with_roots(&monitor.selector, drm_root, backlight_root)?;
    let device_dir = backlight_root.join(&device_name);

    let max_brightness = read_attribute(&device_dir, "max_brightness")?;
    let raw_value = percent_to_raw(percent, max_brightness);
    write_brightness(&device_dir, raw_value)?;

    Ok(BackendWrite {
        backend: BackendKind::Backlight,
        applied_percent: raw_to_percent(raw_value, max_brightness),
        attempts: 1,
        detail: format!(
            "{SYSFS_DETAIL} direct write to {device_name}{suffix}",
            suffix = diagnostic.map(|d| format!("; {d}")).unwrap_or_default(),
        ),
    })
}

/// Reads one numeric attribute of a backlight device.
pub(crate) fn read_attribute(device_dir: &Path, name: &str) -> Result<u64, BackendError> {
    let path = device_dir.join(name);
    let failed = |message: String| BackendError::Io {
        backend: BackendKind::Backlight,
        program: String::from("sysfs"),
        message,
        attempts: 1,
    };
    let content = fs::read_to_string(&path).map_err(|err| {
        failed(format!(
            "failed to read {}: {}",
            path.display(),
            classify_io_error(&err),
        ))
    })?;
    content.trim().parse::<u64>().map_err(|_| {
        failed(format!(
            "invalid {name} value '{}' in {}",
            content.trim(),
            path.display(),
        ))
    })
}

/// Writes a raw brightness value to the sysfs `brightness` file.
fn write_brightness(device_dir: &Path, raw_value: u64) -> Result<(), BackendError> {
    let path = device_dir.join("brightness");
    fs::write(&path, raw_value.to_string()).map_err(|err| BackendError::Io {
        backend: BackendKind::Backlight,
        program: String::from("sysfs"),
        message: format!(
            "failed to write brightness {} to {}: {}",
            raw_value,
            path.display(),
            classify_io_error(&err),
        ),
        attempts: 1,
    })
}

/// Maps std::io::ErrorKind to a human-readable label for sysfs errors.
fn classify_io_error(err: &std::io::Error) -> &'static str {
    match err.kind() {
        std::io::ErrorKind::NotFound => "file not found",
        std::io::ErrorKind::PermissionDenied => "permission denied",
        _ => "I/O error",
    }
}

fn normalized(value: &Option<String>) -> Option<String> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::fs;
    use std::path::Path;

    use crate::backends::testutil::FakeRunner;
    use crate::backends::BackendError;
    use crate::config::{MonitorConfig, MonitorSelector};
    use crate::process::CommandError;

    use super::{apply_with_runner, apply_with_runner_roots_for_test};

    #[test]
    fn applies_absolute_percentage_to_specific_device() {
        let monitor = backlight_monitor(Some(String::from("/sys/class/backlight/intel_backlight")));
        let runner = FakeRunner::new().with_success(
            "brightnessctl",
            &[
                "--quiet",
                "--class",
                "backlight",
                "--device",
                "intel_backlight",
                "set",
                "37%",
            ],
            "",
        );

        let result = apply_with_runner(&runner, &monitor, 37, std::time::Duration::from_secs(2))
            .expect("backlight write should succeed");

        assert_eq!(result.applied_percent, 37);
        assert_eq!(result.attempts, 1);
        assert!(result.detail.contains("intel_backlight"));
    }

    #[test]
    fn rejects_unpinned_backlight_before_invoking_brightnessctl() {
        let monitor = backlight_monitor(None);
        let runner = FakeRunner::new();

        let error = apply_with_runner(&runner, &monitor, 50, std::time::Duration::from_secs(2))
            .expect_err("an unpinned backlight must fail closed");

        assert!(
            matches!(error, super::BackendError::MissingSelector { .. }),
            "expected MissingSelector, got: {error:?}",
        );
        assert!(runner.calls().is_empty(), "must not invoke brightnessctl");
    }

    #[test]
    fn legacy_two_device_fixture_fails_closed_instead_of_sorting_names() {
        // A pair of viable class entries is intentionally ambiguous: neither
        // filename proves which physical panel should be controlled.
        let tmpdir = tempfile::tempdir().expect("tempdir");
        for name in ["acpi_video0", "intel_backlight"] {
            let device_dir = tmpdir.path().join(name);
            fs::create_dir_all(&device_dir).expect("mkdir");
            fs::write(device_dir.join("max_brightness"), "100").expect("write max");
        }

        let monitor = backlight_monitor(None);
        let error = apply_with_runner(
            &FakeRunner::new(),
            &monitor,
            50,
            std::time::Duration::from_secs(2),
        )
        .expect_err("ambiguous legacy selection must fail closed");

        assert!(matches!(error, super::BackendError::MissingSelector { .. }));
    }

    #[test]
    fn explicit_pins_are_not_selected_by_device_name_order() {
        let acpi = backlight_monitor(Some(String::from("/sys/class/backlight/acpi_video0")));
        let intel = backlight_monitor(Some(String::from("/sys/class/backlight/intel_backlight")));

        // Backend resolves the PIN, never a device picked by filename order.
        assert_eq!(
            super::resolve_backlight_device_name(&acpi.selector).unwrap(),
            "acpi_video0"
        );
        assert_eq!(
            super::resolve_backlight_device_name(&intel.selector).unwrap(),
            "intel_backlight"
        );
    }

    #[test]
    fn rejects_ddc_selectors_on_backlight() {
        // Backlight targets may not be pinned via DDC-only selectors.
        let mut monitor =
            backlight_monitor(Some(String::from("/sys/class/backlight/intel_backlight")));
        monitor.selector.ddc_bus = Some(1);
        let error = apply_with_runner(
            &FakeRunner::new(),
            &monitor,
            50,
            std::time::Duration::from_secs(2),
        )
        .expect_err("DDC selectors are invalid on a backlight target");

        assert!(
            matches!(error, super::BackendError::InvalidSelector { .. }),
            "expected InvalidSelector, got: {error:?}",
        );
    }

    #[test]
    fn legacy_connector_only_resolves_via_ddcci_symlink_and_emits_diagnostic() {
        // Option 1: a legacy connector-only config resolves ONLY when an
        // authoritative kernel/driver symlink on the DRM connector directory
        // (e.g. ddcci-driver-linux's `ddcci_backlight`) points to the device
        // that also owns a /sys/class/backlight entry. No heuristics.
        let tmpdir = tempfile::tempdir().expect("tempdir");
        let drm_root = tmpdir.path().join("drm");
        let conn = drm_root.join("card1-DP-1");
        fs::create_dir_all(&conn).expect("mkdir connector dir");
        let backlight_root = tmpdir.path().join("backlight");
        let hw_device = tmpdir.path().join("hwdd");
        fs::create_dir_all(&hw_device).expect("mkdir hw device");
        let device = backlight_root.join("ddcci_backlight_0");
        fs::create_dir_all(&device).expect("mkdir device");
        fs::write(device.join("max_brightness"), "100").expect("write max");
        fs::write(device.join("type"), "raw\n").expect("write type");
        // Kernel/driver topology: connector ->
        //   ddcci device; backlight class -> same ddcci device.
        #[cfg(unix)]
        std::os::unix::fs::symlink(&hw_device, conn.join("ddcci_backlight")).expect("symlink");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&hw_device, device.join("device")).expect("device symlink");

        let mut monitor = backlight_monitor(None);
        monitor.selector.connector = Some(String::from("card1-DP-1"));

        let (resolved, diag) = super::resolve_connector_backlight_legacy(
            &monitor.selector,
            &drm_root,
            &backlight_root,
        )
        .expect("exactly one proven mapping must resolve");

        assert_eq!(resolved, "ddcci_backlight_0");
        assert!(
            diag.to_lowercase().contains("deprecat"),
            "diagnostic must be a legacy/deprecation diagnostic, got {diag}"
        );
    }

    #[test]
    fn legacy_connector_without_proven_mapping_fails_closed() {
        // Same connector, but no authoritative symlink: zero proven mappings.
        let tmpdir = tempfile::tempdir().expect("tempdir");
        let drm_root = tmpdir.path().join("drm");
        let conn = drm_root.join("card1-eDP-1");
        fs::create_dir_all(&conn).expect("create connector dir");
        let backlight_root = tmpdir.path().join("backlight");
        let device = backlight_root.join("intel_backlight");
        fs::create_dir_all(&device).expect("mkdir");
        fs::write(device.join("max_brightness"), "100").expect("max");
        fs::write(device.join("type"), "raw\n").expect("type");

        let mut monitor = backlight_monitor(None);
        monitor.selector.connector = Some(String::from("card1-eDP-1"));

        super::resolve_connector_backlight_legacy(&monitor.selector, &drm_root, &backlight_root)
            .expect_err("zero proven mappings must fail closed");
    }

    #[test]
    fn never_selects_backlight_by_alphabetical_first_name_without_evidence() {
        // Regression for the historical first-device / lexicographic fallback:
        // a connector-only selector must NOT pick `aa_backlight` merely
        // because it sorts first when no authoritative link exists.
        //
        // Both class entries exist and are identical in every observable
        // attribute except their names. Neither has a `device` symlink that
        // converges on the connector's hardware device. Zero proven mappings
        // must fail closed — never fall back to name ordering.
        let tmpdir = tempfile::tempdir().expect("tempdir");
        let drm_root = tmpdir.path().join("drm");
        let conn = drm_root.join("card1-eDP-1");
        fs::create_dir_all(&conn).expect("mkdir connector dir");
        let backlight_root = tmpdir.path().join("backlight");

        // Names deliberately arranged so the lexicographically FIRST name
        // (`aa_backlight`) is the one a historical fallback would pick,
        // while the connector belongs to a different panel.
        for name in ["aa_backlight", "zz_backlight"] {
            let device = backlight_root.join(name);
            fs::create_dir_all(&device).expect("mkdir device");
            fs::write(device.join("max_brightness"), "100").expect("max");
            fs::write(device.join("type"), "raw\n").expect("type");
            // No connector/driver symlink on the connector dir and no
            // `device` link in the class entry: unproven candidates.
        }

        let mut monitor = backlight_monitor(None);
        monitor.selector.connector = Some(String::from("card1-eDP-1"));

        let result = super::resolve_connector_backlight_legacy(
            &monitor.selector,
            &drm_root,
            &backlight_root,
        );
        assert!(
            result.is_err(),
            "unproven connector must fail closed; never select by name order (got {result:?})"
        );
    }

    #[test]
    fn picks_proven_device_despite_alphabetically_first_unproven_candidate() {
        // Strong ordering guarantee: even when the lexicographically FIRST
        // backlight entry has no proof and a LATER entry has authoritative
        // convergence, only the later (proven) device may be selected.
        let tmpdir = tempfile::tempdir().expect("tempdir");
        let drm_root = tmpdir.path().join("drm");
        let conn = drm_root.join("card1-DP-1");
        fs::create_dir_all(&conn).expect("mkdir connector dir");
        let backlight_root = tmpdir.path().join("backlight");
        let hw_device = tmpdir
            .path()
            .join("devices")
            .join("pci0000:00")
            .join("0000:00:02.0")
            .join("card0");
        fs::create_dir_all(&hw_device).expect("mkdir hw device");

        // Unproven candidate that sorts first (has a device dir but NO `device` symlink)
        let unproven = backlight_root.join("aa_backlight");
        fs::create_dir_all(&unproven).expect("mkdir");
        fs::write(unproven.join("max_brightness"), "100").expect("max");

        // Proven candidate that sorts later (its `device` link converges with
        // the connector's ddcci symlink on the same hw device)
        let proven = backlight_root.join("zz_backlight");
        fs::create_dir_all(&proven).expect("mkdir");
        fs::write(proven.join("max_brightness"), "100").expect("max");
        fs::write(proven.join("type"), "raw\n").expect("type");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&hw_device, proven.join("device")).expect("device symlink");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&hw_device, conn.join("ddcci_backlight"))
            .expect("connector symlink");

        let mut monitor = backlight_monitor(None);
        monitor.selector.connector = Some(String::from("card1-DP-1"));

        let (resolved, _diag) = super::resolve_connector_backlight_legacy(
            &monitor.selector,
            &drm_root,
            &backlight_root,
        )
        .expect("exactly one proven mapping");

        assert_eq!(
            resolved, "zz_backlight",
            "resolver must select the proven device, never an unproven alphabetically-first one"
        );
    }

    #[test]
    fn realistic_sysfs_devices_symlink_chain_is_followed_not_plain_dirs() {
        // Exercises the exact `/sys/class/backlight/<dev>/device ->
        // /sys/devices/...` topology that a real machine exposes: the
        // symlink target is itself a multi-component directory tree that
        // canonicalizes to the same path the connector's `ddcci_backlight`
        // link resolves to. Canonicalisation (not name comparison) is what
        // proves identity.
        let tmpdir = tempfile::tempdir().expect("tempdir");
        let drm_root = tmpdir.path().join("class").join("drm");
        let conn = drm_root.join("card1-DP-1");
        fs::create_dir_all(&conn).expect("mkdir connector dir");
        let backlight_root = tmpdir.path().join("class").join("backlight");

        // A realistic hardware-device tree under /sys/devices/pci.../drm/...
        let hw_dir = tmpdir
            .path()
            .join("devices")
            .join("pci0000:00")
            .join("0000:00:02.0")
            .join("drm")
            .join("card0")
            .join("card0-DP-1")
            .join("backlight")
            .join("ddcci_backlight");
        fs::create_dir_all(&hw_dir).expect("mkdir hw tree");

        let device = backlight_root.join("ddcci_backlight_0");
        fs::create_dir_all(&device).expect("mkdir device");
        fs::write(device.join("max_brightness"), "100").expect("max");
        // The backlight's `device` symlink points at the same hw tree that
        // the connector driver symlink targets.
        #[cfg(unix)]
        std::os::unix::fs::symlink(&hw_dir, device.join("device")).expect("device symlink");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&hw_dir, conn.join("ddcci_backlight"))
            .expect("connector symlink");

        let mut monitor = backlight_monitor(None);
        monitor.selector.connector = Some(String::from("card1-DP-1"));

        let (resolved, diag) = super::resolve_connector_backlight_legacy(
            &monitor.selector,
            &drm_root,
            &backlight_root,
        )
        .expect("realistic devices-tree convergence must resolve");

        assert_eq!(resolved, "ddcci_backlight_0");
        assert!(diag.to_lowercase().contains("deprecat"));
    }

    #[test]
    fn legacy_connector_multiple_proven_candidates_fails_closed() {
        // Two backlight class entries whose `device` links both resolve to the
        // same connector-linked ddcci device: ambiguous, fail closed.
        let tmpdir = tempfile::tempdir().expect("tempdir");
        let drm_root = tmpdir.path().join("drm");
        let conn = drm_root.join("card1-HDMI-A-1");
        fs::create_dir_all(&conn).expect("mkdir connector dir");
        let backlight_root = tmpdir.path().join("backlight");
        let hw_device = tmpdir.path().join("hwdd2");
        fs::create_dir_all(&hw_device).expect("mkdir hw device");
        for name in ["ddcci_backlight_0", "ddcci_backlight_1"] {
            let device = backlight_root.join(name);
            fs::create_dir_all(&device).expect("mkdir device");
            fs::write(device.join("max_brightness"), "100").expect("max");
            fs::write(device.join("type"), "raw\n").expect("type");
            #[cfg(unix)]
            std::os::unix::fs::symlink(&hw_device, device.join("device")).expect("device symlink");
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(&hw_device, conn.join("ddcci_backlight")).expect("symlink");

        let mut monitor = backlight_monitor(None);
        monitor.selector.connector = Some(String::from("card1-HDMI-A-1"));

        super::resolve_connector_backlight_legacy(&monitor.selector, &drm_root, &backlight_root)
            .expect_err("multiple proven mappings must fail closed");
    }

    #[test]
    fn rejects_nested_sysfs_paths() {
        let monitor = backlight_monitor(Some(String::from(
            "/sys/class/backlight/intel_backlight/brightness",
        )));
        let runner = FakeRunner::new();

        let error = apply_with_runner(&runner, &monitor, 50, std::time::Duration::from_secs(2))
            .expect_err("nested sysfs path must fail");

        assert!(error
            .to_string()
            .contains("expected the backlight device directory"));
    }

    // --- percentage-to-raw conversion ---

    #[test]
    fn sysfs_fallback_writes_correct_raw_value() {
        let tmpdir = tempdir_with_backlight("test_bl", 1000);
        let sysfs_path = tmpdir.path().join("test_bl");
        let monitor = backlight_monitor_with_root(
            sysfs_path.to_str().unwrap(),
            tmpdir.path().to_str().unwrap(),
        );

        let result = apply_sysfs_fallback_with_root(&monitor, 50, tmpdir.path().to_str().unwrap())
            .expect("sysfs fallback should succeed");

        assert_eq!(result.applied_percent, 50);
        assert_eq!(result.detail, "applied via sysfs direct write to test_bl");

        let written = fs::read_to_string(sysfs_path.join("brightness"))
            .expect("brightness file should exist");
        assert_eq!(written, "500");
    }

    #[test]
    fn zero_percent_leaves_the_panel_lit() {
        let tmpdir = tempdir_with_backlight("panel0", 255);
        let sysfs_path = tmpdir.path().join("panel0");
        let monitor = backlight_monitor_with_root(
            sysfs_path.to_str().unwrap(),
            tmpdir.path().to_str().unwrap(),
        );

        apply_sysfs_fallback_with_root(&monitor, 0, tmpdir.path().to_str().unwrap())
            .expect("sysfs fallback at 0% should succeed");

        let written = fs::read_to_string(sysfs_path.join("brightness"))
            .expect("brightness file should exist");
        assert_eq!(written, "3");
    }

    #[test]
    fn sysfs_fallback_full_percent_writes_max() {
        let tmpdir = tempdir_with_backlight("panel0", 255);
        let sysfs_path = tmpdir.path().join("panel0");
        let monitor = backlight_monitor_with_root(
            sysfs_path.to_str().unwrap(),
            tmpdir.path().to_str().unwrap(),
        );

        apply_sysfs_fallback_with_root(&monitor, 100, tmpdir.path().to_str().unwrap())
            .expect("sysfs fallback at 100% should succeed");

        let written = fs::read_to_string(sysfs_path.join("brightness"))
            .expect("brightness file should exist");
        assert_eq!(written, "255");
    }

    #[test]
    fn sysfs_fallback_rounds_to_the_nearest_step() {
        // 33% of 255 = 84.15, the nearest step is 84
        let tmpdir = tempdir_with_backlight("panel0", 255);
        let sysfs_path = tmpdir.path().join("panel0");
        let monitor = backlight_monitor_with_root(
            sysfs_path.to_str().unwrap(),
            tmpdir.path().to_str().unwrap(),
        );

        apply_sysfs_fallback_with_root(&monitor, 33, tmpdir.path().to_str().unwrap())
            .expect("sysfs fallback at 33% should succeed");

        let written = fs::read_to_string(sysfs_path.join("brightness"))
            .expect("brightness file should exist");
        assert_eq!(written, "84");
    }

    // --- sysfs error handling ---

    #[test]
    fn sysfs_fallback_reports_missing_max_brightness() {
        let tmpdir = tempfile::tempdir().expect("tempdir");
        let device_dir = tmpdir.path().join("ghost_bl");
        fs::create_dir_all(&device_dir).expect("mkdir");
        // No max_brightness file created

        let monitor = backlight_monitor_with_root(
            device_dir.to_str().unwrap(),
            tmpdir.path().to_str().unwrap(),
        );

        let err = apply_sysfs_fallback_with_root(&monitor, 50, tmpdir.path().to_str().unwrap())
            .expect_err("should fail without max_brightness");

        match &err {
            BackendError::Io {
                program, message, ..
            } => {
                assert_eq!(program, "sysfs");
                assert!(message.contains("file not found"), "got: {message}");
            }
            other => panic!("expected Io error, got: {other:?}"),
        }
    }

    #[test]
    fn sysfs_fallback_reports_invalid_max_brightness() {
        let tmpdir = tempfile::tempdir().expect("tempdir");
        let device_dir = tmpdir.path().join("bad_bl");
        fs::create_dir_all(&device_dir).expect("mkdir");
        fs::write(device_dir.join("max_brightness"), "not_a_number").expect("write max_brightness");

        let monitor = backlight_monitor_with_root(
            device_dir.to_str().unwrap(),
            tmpdir.path().to_str().unwrap(),
        );

        let err = apply_sysfs_fallback_with_root(&monitor, 50, tmpdir.path().to_str().unwrap())
            .expect_err("should fail with invalid max_brightness");

        match &err {
            BackendError::Io {
                program, message, ..
            } => {
                assert_eq!(program, "sysfs");
                assert!(message.contains("invalid max_brightness"), "got: {message}");
            }
            other => panic!("expected Io error, got: {other:?}"),
        }
    }

    // --- coarse panels ---

    #[test]
    fn a_coarse_panel_reports_and_reads_back_the_step_it_really_holds() {
        for (max, percent, raw, held) in [
            (7_u64, 50_u8, "4", 57_u8),
            (15, 50, "8", 53),
            // 10% of 7 rounds to step 1, never to 0 (panel off).
            (7, 10, "1", 14),
            (7, 1, "1", 14),
            (7, 0, "1", 14),
            (255, 50, "128", 50),
        ] {
            let root = tempdir_with_backlight("panel0", max);
            let monitor = backlight_monitor(Some(String::from("panel0")));

            let write =
                apply_sysfs_fallback_with_root(&monitor, percent, root.path().to_str().unwrap())
                    .expect("sysfs write");
            let read = super::read_with_roots(&monitor, Path::new("/nonexistent/drm"), root.path())
                .expect("sysfs read through a relative sysfs_path");

            assert_eq!(
                fs::read_to_string(root.path().join("panel0/brightness")).unwrap(),
                raw,
                "raw step for {percent}% of max {max}"
            );
            assert_eq!(write.applied_percent, held, "{percent}% of max {max}");
            assert_eq!(read.percent, held, "{percent}% of max {max}");
        }
    }

    #[test]
    fn brightnessctl_is_given_the_raw_step_when_the_range_is_known() {
        let root = tempdir_with_backlight("intel_backlight", 7);
        let monitor = backlight_monitor(Some(String::from("intel_backlight")));
        let runner = FakeRunner::new().with_success(
            "brightnessctl",
            &[
                "--quiet",
                "--class",
                "backlight",
                "--device",
                "intel_backlight",
                "set",
                "1",
            ],
            "",
        );

        let write = apply_with_runner_roots_for_test(
            &runner,
            &monitor,
            10,
            std::time::Duration::from_secs(2),
            Path::new("/nonexistent/drm"),
            root.path(),
        )
        .expect("brightnessctl write");

        assert_eq!(write.applied_percent, 14);
    }

    // --- apply() fallback behavior ---

    #[test]
    fn a_writable_sysfs_is_written_without_brightnessctl() {
        let root = tempdir_with_backlight("intel_backlight", 1000);
        let monitor = backlight_monitor(Some(String::from("intel_backlight")));
        let runner = FakeRunner::new();

        let result = apply_with_runner_roots_for_test(
            &runner,
            &monitor,
            70,
            std::time::Duration::from_secs(2),
            Path::new("/nonexistent/drm"),
            root.path(),
        )
        .expect("sysfs write");

        assert!(result.detail.starts_with(super::SYSFS_DETAIL));
        assert!(runner.calls().is_empty());
    }

    #[test]
    fn brightnessctl_takes_over_when_sysfs_is_not_writable() {
        let root = tempdir_with_backlight("intel_backlight", 1000);
        // A directory where the attribute should be makes the write fail.
        fs::create_dir(root.path().join("intel_backlight/brightness")).expect("mkdir");
        let mut monitor = backlight_monitor(Some(String::from("intel_backlight")));
        let args = [
            "--quiet",
            "--class",
            "backlight",
            "--device",
            "intel_backlight",
            "set",
            "700",
        ];
        let apply = |runner: &FakeRunner, monitor: &MonitorConfig| {
            apply_with_runner_roots_for_test(
                runner,
                monitor,
                70,
                std::time::Duration::from_secs(2),
                Path::new("/nonexistent/drm"),
                root.path(),
            )
        };

        let runner = FakeRunner::new().with_success("brightnessctl", &args, "");
        let result = apply(&runner, &monitor).expect("brightnessctl write");
        assert!(result.detail.contains("brightnessctl"));

        // Without brightnessctl the sysfs error is the one worth showing.
        let runner = FakeRunner::new();
        runner.push_response(
            "brightnessctl",
            &args,
            Err(CommandError::Missing {
                program: String::from("brightnessctl"),
            }),
        );
        let error = apply(&runner, &monitor).expect_err("nothing can write");
        assert!(matches!(&error, BackendError::Io { program, .. } if program == "sysfs"));

        // A pinned path has no second choice.
        monitor.control_path = Some(crate::config::ControlPath::Sysfs);
        let runner = FakeRunner::new();
        apply(&runner, &monitor).expect_err("pinned to sysfs");
        assert!(runner.calls().is_empty());
    }

    // --- test helpers ---

    /// Creates a temp directory simulating `/sys/class/backlight/{name}/`
    /// with a valid `max_brightness` file.
    fn tempdir_with_backlight(name: &str, max: u64) -> tempfile::TempDir {
        let tmpdir = tempfile::tempdir().expect("tempdir");
        let device_dir = tmpdir.path().join(name);
        fs::create_dir_all(&device_dir).expect("mkdir");
        fs::write(device_dir.join("max_brightness"), max.to_string())
            .expect("write max_brightness");
        tmpdir
    }

    /// The sysfs write against a temp root instead of the real `/sys`.
    fn apply_sysfs_fallback_with_root(
        monitor: &MonitorConfig,
        percent: u8,
        root: &str,
    ) -> Result<super::BackendWrite, BackendError> {
        super::apply_sysfs_with_roots(
            monitor,
            percent,
            Path::new("/nonexistent/drm"),
            Path::new(root),
        )
    }

    /// Helper to create a monitor config targeting a given sysfs path.
    /// When `root` differs from SYSFS_BACKLIGHT_ROOT, use
    /// `backlight_monitor_with_root()` instead.
    fn backlight_monitor(sysfs_path: Option<String>) -> MonitorConfig {
        MonitorConfig {
            logical_id: String::from("internal"),
            backend: crate::backends::BackendKind::Backlight,
            enabled: true,
            allow_topology_retargeting: false,
            min_pct: 0,
            max_pct: 100,
            gain: 1.0,
            transition_gamma: 1.4,
            milestone_adjustments: Vec::new(),
            control_path: None,
            selector: MonitorSelector {
                connector: None,
                serial: None,
                model: None,
                edid: None,
                sysfs_path,
                ddc_bus: None,
                ddc_address: None,
            },
        }
    }

    /// Creates a monitor config pointing at a temp dir sysfs path.
    /// `resolve_device_name()` requires paths under SYSFS_BACKLIGHT_ROOT,
    /// so this builds the path within the given `root` and sets sysfs_path
    /// accordingly. Used by sysfs fallback tests.
    fn backlight_monitor_with_root(device_path: &str, _root: &str) -> MonitorConfig {
        // Extract just the device name from the full device_path
        let device_name = Path::new(device_path)
            .file_name()
            .unwrap()
            .to_str()
            .unwrap();
        // Construct the canonical /sys/class/backlight/{name} path so that
        // resolve_device_name() validation passes.
        let canonical_path = format!("/sys/class/backlight/{device_name}");
        backlight_monitor(Some(canonical_path))
    }

    #[test]
    fn percent_of_a_raw_step_rounds_to_the_nearest() {
        for (raw, max, percent) in [(1, 8, 13), (1, 3, 33), (2, 3, 67), (9, 8, 100), (0, 0, 0)] {
            assert_eq!(super::raw_to_percent(raw, max), percent, "{raw} of {max}");
        }
    }

    #[test]
    fn a_selector_that_names_anything_else_is_refused() {
        let refused = |change: fn(&mut MonitorSelector)| {
            let mut monitor = backlight_monitor(None);
            change(&mut monitor.selector);
            super::resolve_backlight_device_name(&monitor.selector).expect_err("refused")
        };
        for change in [
            (|selector| selector.ddc_bus = Some(4)) as fn(&mut MonitorSelector),
            |selector| selector.ddc_address = Some(0x37),
        ] {
            assert!(refused(change).to_string().contains("DDC selectors"));
        }
        // A connector with a loose identity next to it proves nothing.
        for change in [
            (|selector| selector.serial = Some(String::from("S1"))) as fn(&mut MonitorSelector),
            |selector| selector.model = Some(String::from("M")),
            |selector| selector.edid = Some(String::from("00")),
        ] {
            let mut monitor = backlight_monitor(None);
            monitor.selector.connector = Some(String::from("card1-eDP-1"));
            change(&mut monitor.selector);
            assert!(matches!(
                super::resolve_backlight_device_name(&monitor.selector),
                Err(BackendError::MissingSelector { .. })
            ));
        }
    }

    #[test]
    fn only_a_single_device_name_pins_a_backlight() {
        let canonical = super::canonical_configured_sysfs_path;
        let expected = Some(String::from("/sys/class/backlight/panel"));
        assert_eq!(canonical("panel"), expected);
        assert_eq!(canonical(" /sys/class/backlight/panel "), expected);
        for hostile in [
            "",
            "   ",
            ".",
            "..",
            "a/b",
            "a\\b",
            "/sys/class/backlight",
            "/sys/class/backlight/ ",
            "/sys/class/backlight/..",
            "/sys/class/backlight/a/b",
            "/sys/class/leds/panel",
        ] {
            assert_eq!(canonical(hostile), None, "{hostile:?}");
        }
    }

    #[test]
    fn a_pinned_brightnessctl_path_leaves_sysfs_alone() {
        let tmpdir = tempdir_with_backlight("panel0", 100);
        let mut monitor = backlight_monitor(Some(String::from("/sys/class/backlight/panel0")));
        monitor.control_path = Some(crate::config::ControlPath::Brightnessctl);
        let runner = FakeRunner::new().with_success(
            "brightnessctl",
            &[
                "--quiet",
                "--class",
                "backlight",
                "--device",
                "panel0",
                "set",
                "40",
            ],
            "",
        );

        let written = apply_with_runner_roots_for_test(
            &runner,
            &monitor,
            40,
            std::time::Duration::from_secs(2),
            Path::new("/nonexistent/sunreactor-test-drm"),
            tmpdir.path(),
        )
        .expect("brightnessctl write");

        assert!(written.detail.starts_with("applied via brightnessctl"));
        assert_eq!(runner.calls().len(), 1);
    }

    #[test]
    fn brightnessctl_is_given_a_percent_when_the_range_reads_zero() {
        let tmpdir = tempdir_with_backlight("panel0", 0);
        let mut monitor = backlight_monitor(Some(String::from("/sys/class/backlight/panel0")));
        monitor.control_path = Some(crate::config::ControlPath::Brightnessctl);
        let runner = FakeRunner::new().with_success(
            "brightnessctl",
            &[
                "--quiet",
                "--class",
                "backlight",
                "--device",
                "panel0",
                "set",
                "40%",
            ],
            "",
        );

        let written = apply_with_runner_roots_for_test(
            &runner,
            &monitor,
            40,
            std::time::Duration::from_secs(2),
            Path::new("/nonexistent/sunreactor-test-drm"),
            tmpdir.path(),
        )
        .expect("brightnessctl write");

        assert_eq!(written.applied_percent, 40);
    }

    #[test]
    fn sysfs_errors_name_their_kind() {
        use std::io::{Error, ErrorKind};
        for (kind, label) in [
            (ErrorKind::PermissionDenied, "permission denied"),
            (ErrorKind::NotFound, "file not found"),
            (ErrorKind::Other, "I/O error"),
        ] {
            assert_eq!(super::classify_io_error(&Error::from(kind)), label);
        }
    }

    #[test]
    fn a_blank_device_name_is_no_path() {
        assert_eq!(
            super::canonical_configured_sysfs_path("/sys/class/backlight/ /"),
            None
        );
    }
}
