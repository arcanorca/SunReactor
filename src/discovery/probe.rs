use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::Duration;

use super::model::{
    build_backlight_stable_id, BackendStatus, BackendStatusKind, BacklightDeviceDiscovery,
    DdcDetect, DdcMonitorDiscovery, DiscoveryBackends, DiscoverySnapshot, DiscoverySummary,
};
use super::runner::{command_failure_detail, CommandError, ProcessRunner};
use crate::ddcutil::DdcutilClient;
use crate::diagnosis::classify_ddcutil_output;
use crate::ipc::ProblemCode;
use crate::process::CommandOutput;

// `ddcutil detect` probes every I2C bus and routinely takes five seconds or
// more on multi-output GPUs, so the limit leaves generous headroom.
const DDCUTIL_DETECT_TIMEOUT: Duration = Duration::from_secs(15);
const DDCUTIL_CAPABILITIES_TIMEOUT: Duration = Duration::from_secs(6);
const DDCUTIL_GETVCP_TIMEOUT: Duration = Duration::from_secs(8);
const BRIGHTNESSCTL_LIST_TIMEOUT: Duration = Duration::from_secs(2);

pub(crate) fn discover_with_runner<R: ProcessRunner>(
    runner: &R,
    sysfs_root: &Path,
) -> DiscoverySnapshot {
    discover_with_roots(runner, sysfs_root, Path::new("/sys/class/drm"))
}

pub(crate) fn discover_with_roots<R: ProcessRunner>(
    runner: &R,
    sysfs_root: &Path,
    drm_root: &Path,
) -> DiscoverySnapshot {
    // Every ddcutil call (detect, capabilities, getvcp) takes the DDC process
    // lock for its own duration, so discovery serializes with setvcp traffic
    // without holding the bus between calls.
    #[cfg(all(unix, not(test)))]
    let locked_runner = crate::backends::ddc::DdcLockedRunner::new(runner);
    #[cfg(all(unix, not(test)))]
    let runner = &locked_runner;
    let DdcDiscovery {
        status: ddc_status,
        monitors: ddc_monitors,
        complete: ddc_observation_complete,
        problem: ddc_problem,
        detect: ddc_detect,
    } = discover_ddc_monitors(runner);
    let (brightnessctl_status, brightnessctl_devices) =
        discover_brightnessctl_backlights(runner, sysfs_root);
    let (sysfs_status, sysfs_devices) = discover_sysfs_backlights(sysfs_root);
    let mut backlight_devices = merge_backlight_devices(brightnessctl_devices, sysfs_devices);
    annotate_ddcci_connector_evidence(&mut backlight_devices, drm_root);

    backlight_devices.sort_by(|left, right| left.device_name.cmp(&right.device_name));

    let summary = DiscoverySummary {
        ddc_monitors: ddc_monitors.len(),
        backlight_devices: backlight_devices.len(),
        viable_targets: ddc_monitors
            .iter()
            .filter(|monitor| monitor.backend_viable)
            .count()
            + backlight_devices
                .iter()
                .filter(|device| {
                    device.backend_viable
                        && !super::is_ddcci_alias_of_viable_ddc(device, &ddc_monitors)
                })
                .count(),
    };

    DiscoverySnapshot {
        summary,
        backends: DiscoveryBackends {
            ddcutil: ddc_status,
            brightnessctl: brightnessctl_status,
            sysfs: sysfs_status,
        },
        ddc_observation_complete,
        ddc_problem,
        ddc_detect,
        ddc_monitors,
        backlight_devices,
    }
}

struct DdcDiscovery {
    status: BackendStatus,
    monitors: Vec<DdcMonitorDiscovery>,
    complete: bool,
    problem: Option<ProblemCode>,
    detect: DdcDetect,
}

fn discover_ddc_monitors<R: ProcessRunner>(runner: &R) -> DdcDiscovery {
    let client = DdcutilClient::probe(
        runner,
        crate::ddcutil::DdcutilTimeouts {
            detect: DDCUTIL_DETECT_TIMEOUT,
            capabilities: DDCUTIL_CAPABILITIES_TIMEOUT,
            getvcp: DDCUTIL_GETVCP_TIMEOUT,
        },
    );

    match client.detect_output() {
        Ok(output) => {
            let mut found = if output.success() {
                probe_detected_monitors(&client, &output)
            } else {
                ddc_detect_failed(&output)
            };
            found.detect = DdcDetect {
                invalid: undetected_displays(&output.stdout)
                    .into_iter()
                    .filter(|display| !display.busy)
                    .map(|display| display.connector)
                    .collect(),
                said: scrubbed_reply(&format!("{}\n{}", output.stdout, output.stderr)),
            };
            found
        }
        Err(CommandError::Missing { .. }) => ddc_unavailable(
            BackendStatusKind::Missing,
            false,
            String::from("ddcutil is not installed."),
            ProblemCode::DdcutilMissing,
            "Install `ddcutil` to discover external monitors and verify VCP 0x10 brightness support.",
        ),
        Err(CommandError::Timeout { after, .. }) => ddc_unavailable(
            BackendStatusKind::Timeout,
            true,
            format!("ddcutil detect timed out after {}s.", after.as_secs()),
            ProblemCode::DdcTimeout,
            "Retry when the I2C bus is idle; busy or wedged DDC busses can stall discovery.",
        ),
        Err(error) => ddc_unavailable(
            BackendStatusKind::Error,
            true,
            error.to_string(),
            ProblemCode::DdcNotResponding,
            "Check ddcutil access and monitor cabling, then rerun discovery.",
        ),
    }
}

/// A failed ddcutil detection: no monitors, and an incomplete observation.
fn ddc_unavailable(
    status: BackendStatusKind,
    available: bool,
    message: String,
    problem: ProblemCode,
    guidance: &str,
) -> DdcDiscovery {
    DdcDiscovery {
        status: BackendStatus {
            backend: String::from("ddcutil"),
            status,
            available,
            message,
            guidance: Some(String::from(guidance)),
        },
        monitors: Vec::new(),
        complete: false,
        problem: Some(problem),
        detect: DdcDetect::default(),
    }
}

/// The sentence and fix command for an access failure.
fn access_guidance(code: ProblemCode) -> (String, String) {
    let problem = crate::diagnosis::problem(code);
    let guidance = match problem.fix {
        Some(fix) => format!("{} Fix: `{fix}`", problem.message),
        None => problem.message.clone(),
    };
    (problem.message, guidance)
}

/// `ddcutil detect` ran but exited non-zero: map the output to guidance.
fn ddc_detect_failed(output: &CommandOutput) -> DdcDiscovery {
    let detail = command_failure_detail(output);
    let text = format!("{}\n{}", output.stdout, output.stderr);
    let problem = classify_ddcutil_output(&text, false).or_else(|| {
        if text.contains("i2c-dev") {
            Some(ProblemCode::I2cDevMissing)
        } else if text.contains("Permission denied") {
            Some(ProblemCode::I2cPermissionDenied)
        } else {
            None
        }
    });
    let (problem, guidance) = problem.map_or_else(
        || {
            (
                ProblemCode::DdcNotResponding,
                String::from(
                    "Ensure the user can access the relevant /dev/i2c-* devices and rerun discovery.",
                ),
            )
        },
        |code| (code, access_guidance(code).1),
    );
    ddc_unavailable(
        BackendStatusKind::Error,
        true,
        format!("ddcutil detect failed: {detail}"),
        problem,
        &guidance,
    )
}

/// Parses a successful `ddcutil detect` and probes each monitor in turn.
fn probe_detected_monitors<R: ProcessRunner>(
    client: &DdcutilClient<'_, R>,
    output: &CommandOutput,
) -> DdcDiscovery {
    let mut monitors = crate::ddcutil::parser::parse_ddc_detect(&output.stdout)
        .into_iter()
        .map(super::model::RawDdcMonitor::into_discovery)
        .collect::<Vec<_>>();
    let observation_complete = undetected_displays(&output.stdout).is_empty();
    super::assign_ddc_occurrence_ids(&mut monitors);
    let mut capability_failures = 0usize;

    for monitor in &mut monitors {
        // `--display N` makes ddcutil repeat the full bus scan; the bus
        // reported by `detect` addresses the same display directly.
        let (selector_flag, selector_value) = monitor.bus_number.map_or_else(
            || ("--display", monitor.display_number.to_string()),
            |bus| ("--bus", bus.to_string()),
        );
        let selection_args = vec![String::from(selector_flag), selector_value];
        capability_failures += probe_monitor_capabilities(client, monitor, &selection_args);
        if monitor.brightness_vcp_supported != Some(true) {
            capability_failures += probe_monitor_getvcp(client, monitor, &selection_args);
        }
    }

    let message = if monitors.is_empty() {
        String::from("No external monitors were reported by ddcutil.")
    } else if capability_failures == 0 {
        format!("Detected {} external monitor(s).", monitors.len())
    } else {
        format!(
            "Detected {} external monitor(s); {} capability probe(s) failed.",
            monitors.len(),
            capability_failures
        )
    };

    // ddcutil 3 reports denied or missing buses on exit status 0.
    let text = format!("{}\n{}", output.stdout, output.stderr);
    let problem = classify_ddcutil_output(&text, !monitors.is_empty());
    if monitors.is_empty() && problem.is_none() && !is_detect_report(&output.stdout) {
        return not_ddcutil(&output.stdout);
    }
    let mut status = BackendStatus {
        backend: String::from("ddcutil"),
        status: BackendStatusKind::Ok,
        available: true,
        message,
        guidance: None,
    };
    if let Some(code) = problem {
        let (sentence, guidance) = access_guidance(code);
        status.status = BackendStatusKind::Error;
        status.message = if monitors.is_empty() {
            sentence
        } else {
            format!("{} {sentence}", status.message)
        };
        status.guidance = Some(guidance);
    }

    DdcDiscovery {
        status,
        monitors,
        complete: observation_complete && problem.is_none(),
        problem,
        detect: DdcDetect::default(),
    }
}

/// Whether the text is something `ddcutil detect` prints, so that naming no
/// display means there is none.
fn is_detect_report(output: &str) -> bool {
    const HEADERS: &[&str] = &[
        "Display ",
        "Invalid display",
        "Busy display",
        "Phantom display",
        "Removed display",
        "DDC disabled",
        "No displays found",
    ];
    output.trim().is_empty()
        || output.lines().map(str::trim).any(|line| {
            HEADERS.iter().any(|header| line.starts_with(header)) || line.contains("/dev/i2c")
        })
}

fn not_ddcutil(output: &str) -> DdcDiscovery {
    let start: String = output
        .trim_start()
        .chars()
        .filter(|c| !c.is_control() && *c != char::REPLACEMENT_CHARACTER)
        .take(48)
        .collect();
    ddc_unavailable(
        BackendStatusKind::Error,
        true,
        format!("`ddcutil detect` printed something that is not its report: \"{start}\"."),
        ProblemCode::Unknown,
        "Check which program runs: `command -v ddcutil` and `ddcutil --version`.",
    )
}

/// Runs the capabilities probe; returns the number of failures (0 or 1).
fn probe_monitor_capabilities<R: ProcessRunner>(
    client: &DdcutilClient<'_, R>,
    monitor: &mut DdcMonitorDiscovery,
    selection_args: &[String],
) -> usize {
    match client.capabilities_output_for_selection(selection_args) {
        Ok(capabilities) if capabilities.success() => {
            let supported =
                crate::ddcutil::parser::parse_brightness_vcp_support(&capabilities.stdout);
            monitor.brightness_vcp_supported = Some(supported);
            monitor.backend_viable = supported;
            0
        }
        Ok(capabilities) => {
            monitor.note = Some(format!(
                "capabilities probe failed: {}",
                command_failure_detail(&capabilities)
            ));
            1
        }
        Err(CommandError::Timeout { after, .. }) => {
            monitor.note = Some(format!(
                "capabilities probe timed out after {}s",
                after.as_secs()
            ));
            1
        }
        Err(error) => {
            monitor.note = Some(error.to_string());
            1
        }
    }
}

/// Falls back to a direct `getvcp` read; returns the number of failures (0 or 1).
fn probe_monitor_getvcp<R: ProcessRunner>(
    client: &DdcutilClient<'_, R>,
    monitor: &mut DdcMonitorDiscovery,
    selection_args: &[String],
) -> usize {
    match client.get_brightness_for_selection(selection_args) {
        Ok(_) => {
            monitor.brightness_vcp_supported = Some(true);
            monitor.backend_viable = true;
            monitor.note = Some(match monitor.note.take() {
                Some(detail) => format!("{detail} (recovered via getvcp)"),
                None => String::from("brightness confirmed via getvcp"),
            });
            0
        }
        Err(error) => {
            monitor.note = Some(match monitor.note.take() {
                Some(detail) => format!("{detail}; getvcp fallback failed: {error}"),
                None => format!("getvcp fallback failed: {error}"),
            });
            1
        }
    }
}

/// A display `ddcutil detect` saw and could not talk to.
struct Undetected {
    connector: Option<String>,
    /// Another program holds it; otherwise it did not answer.
    busy: bool,
}

/// The displays reported as `Invalid` (other than an internal panel, which
/// never speaks DDC/CI) or `Busy`. `Phantom`, `Removed` and `DDC_disabled`
/// records are not waited for.
fn undetected_displays(output: &str) -> Vec<Undetected> {
    let mut found = Vec::new();
    // The open record, and whether it is of an internal panel.
    let mut record: Option<(Undetected, bool)> = None;

    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || !line.starts_with(char::is_whitespace) {
            found.extend(record.take().filter(|(_, internal)| !internal).map(|r| r.0));
            let busy = trimmed.eq_ignore_ascii_case("Busy display");
            if busy || trimmed.eq_ignore_ascii_case("Invalid display") {
                let connector = None;
                record = Some((Undetected { connector, busy }, false));
            }
        } else if let Some((display, internal)) = record.as_mut() {
            if let Some((key, value)) = trimmed.split_once(':') {
                // `DRM_connector` in the normal format, `DRM connector` in terse.
                if key
                    .trim()
                    .replace('_', " ")
                    .eq_ignore_ascii_case("DRM connector")
                {
                    *internal |= is_internal_panel_connector(value.trim());
                    display.connector = Some(value.trim().to_owned()).filter(|v| !v.is_empty());
                }
            }
            *internal |= trimmed.to_ascii_lowercase().contains("laptop display");
        }
    }

    found.extend(record.filter(|(_, internal)| !internal).map(|r| r.0));
    found
}

const SAID_LINES: usize = 40;

/// The first lines of a `ddcutil` reply without what identifies the hardware:
/// serial numbers, the EDID dump and the third field of `Monitor:`.
fn scrubbed_reply(output: &str) -> Vec<String> {
    output
        .lines()
        .filter(|line| !line.trim().is_empty() && !is_hex_dump(line))
        .take(SAID_LINES)
        .map(|line| {
            let line: String = line.chars().filter(|c| !c.is_control()).take(160).collect();
            let Some((key, value)) = line.split_once(':') else {
                return line;
            };
            let name = key.trim().to_ascii_lowercase();
            if name.contains("serial") || name.contains("edid hex") {
                format!("{key}: <redacted>")
            } else if name == "monitor" {
                let mut fields = value.trim().splitn(3, ':');
                let (maker, model) = (fields.next(), fields.next());
                format!(
                    "{key}: {}:{}:<redacted>",
                    maker.unwrap_or_default(),
                    model.unwrap_or_default()
                )
            } else {
                line
            }
        })
        .collect()
}

/// A line of an EDID dump: mostly two-digit hex bytes.
fn is_hex_dump(line: &str) -> bool {
    let bytes = line
        .split_whitespace()
        .filter(|word| word.len() == 2 && word.bytes().all(|b| b.is_ascii_hexdigit()))
        .count();
    bytes >= 8
        || line
            .split_whitespace()
            .any(|word| word.len() >= 32 && word.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Returns `true` for internal panel DRM connectors (`eDP`, `LVDS`, `DSI`),
/// optionally prefixed by `card<digits>-`.
///
/// # Complexity
/// O(N) time and O(1) space in the length of `connector`.
///
/// # Safety
/// Safe Rust only.
///
/// # Allocations
/// 0 heap allocations.
pub(crate) fn is_internal_panel_connector(connector: &str) -> bool {
    let name = strip_drm_card_prefix(connector.trim());
    starts_with_connector_type(name, "edp")
        || starts_with_connector_type(name, "lvds")
        || starts_with_connector_type(name, "dsi")
}

fn strip_drm_card_prefix(connector: &str) -> &str {
    let Some(rest) = connector
        .get(..4)
        .filter(|prefix| prefix.eq_ignore_ascii_case("card"))
        .and_then(|_| connector.get(4..))
    else {
        return connector;
    };
    let digits_len = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits_len > 0 && rest.as_bytes().get(digits_len) == Some(&b'-') {
        &rest[digits_len + 1..]
    } else {
        connector
    }
}

fn starts_with_connector_type(connector: &str, kind: &str) -> bool {
    let len = kind.len();
    let Some(prefix) = connector.get(..len) else {
        return false;
    };
    prefix.eq_ignore_ascii_case(kind)
        && (connector.len() == len || connector.as_bytes().get(len) == Some(&b'-'))
}

fn discover_brightnessctl_backlights<R: ProcessRunner>(
    runner: &R,
    sysfs_root: &Path,
) -> (BackendStatus, Vec<BacklightDeviceDiscovery>) {
    let args = vec![
        String::from("--list"),
        String::from("--machine-readable"),
        String::from("--class"),
        String::from("backlight"),
    ];

    match runner.run("brightnessctl", &args, BRIGHTNESSCTL_LIST_TIMEOUT) {
        Ok(output) if output.success() => {
            let devices = parse_brightnessctl_backlights(&output.stdout, sysfs_root);
            let message = if devices.is_empty() {
                String::from("brightnessctl reported no backlight devices.")
            } else {
                format!("brightnessctl reported {} backlight device(s).", devices.len())
            };

            (
                BackendStatus {
                    backend: String::from("brightnessctl"),
                    status: BackendStatusKind::Ok,
                    available: true,
                    message,
                    guidance: None,
                },
                devices,
            )
        }
        Ok(output) => (
            BackendStatus {
                backend: String::from("brightnessctl"),
                status: BackendStatusKind::Error,
                available: true,
                message: format!(
                    "brightnessctl list failed: {}",
                    command_failure_detail(&output)
                ),
                guidance: Some(String::from(
                    "Check that `brightnessctl` can enumerate backlight devices for the current user.",
                )),
            },
            Vec::new(),
        ),
        Err(CommandError::Missing { .. }) => (
            BackendStatus {
                backend: String::from("brightnessctl"),
                status: BackendStatusKind::Missing,
                available: false,
                message: String::from("brightnessctl is not installed."),
                guidance: Some(String::from(
                    "Install `brightnessctl` to enumerate internal panels, or rely on sysfs fallback if available.",
                )),
            },
            Vec::new(),
        ),
        Err(CommandError::Timeout { after, .. }) => (
            BackendStatus {
                backend: String::from("brightnessctl"),
                status: BackendStatusKind::Timeout,
                available: true,
                message: format!("brightnessctl timed out after {}s.", after.as_secs()),
                guidance: Some(String::from(
                    "Retry discovery and inspect the local backlight stack if the command keeps hanging.",
                )),
            },
            Vec::new(),
        ),
        Err(error) => (
            BackendStatus {
                backend: String::from("brightnessctl"),
                status: BackendStatusKind::Error,
                available: true,
                message: error.to_string(),
                guidance: Some(String::from(
                    "Check that brightnessctl is functional for the current session, or use sysfs fallback.",
                )),
            },
            Vec::new(),
        ),
    }
}

fn discover_sysfs_backlights(sysfs_root: &Path) -> (BackendStatus, Vec<BacklightDeviceDiscovery>) {
    if !sysfs_root.exists() {
        return (
            BackendStatus {
                backend: String::from("sysfs"),
                status: BackendStatusKind::Unavailable,
                available: false,
                message: format!("{} does not exist.", sysfs_root.display()),
                guidance: Some(String::from(
                    "Expose a backlight device under `/sys/class/backlight` for sysfs fallback discovery.",
                )),
            },
            Vec::new(),
        );
    }

    let entries = match fs::read_dir(sysfs_root) {
        Ok(entries) => entries,
        Err(error) => {
            return (
                BackendStatus {
                    backend: String::from("sysfs"),
                    status: BackendStatusKind::Error,
                    available: true,
                    message: format!("failed to read {}: {error}", sysfs_root.display()),
                    guidance: Some(String::from(
                        "Check permissions on the sysfs backlight directory and rerun discovery.",
                    )),
                },
                Vec::new(),
            );
        }
    };

    let mut devices = Vec::new();

    for entry in entries {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }

        let Some(device_name) = entry.file_name().into_string().ok() else {
            continue;
        };

        let max_brightness = read_optional_u32(&path.join("max_brightness"));
        let backlight_type = read_optional_text(&path.join("type"));
        let brightness_exists = path.join("brightness").exists();
        let backend_viable = brightness_exists && max_brightness.unwrap_or(0) > 0;
        let note = if brightness_exists {
            None
        } else {
            Some(String::from("brightness file is missing"))
        };

        devices.push(BacklightDeviceDiscovery {
            stable_id: build_backlight_stable_id(&device_name),
            device_name,
            class: String::from("backlight"),
            max_brightness,
            backlight_type,
            probe_source: String::from("sysfs"),
            sysfs_path: path.display().to_string(),
            ddcci_connector: None,
            backend_viable,
            note,
        });
    }

    devices.sort_by(|left, right| left.device_name.cmp(&right.device_name));

    let message = if devices.is_empty() {
        format!("No backlight devices found under {}.", sysfs_root.display())
    } else {
        format!(
            "Found {} backlight device(s) under {}.",
            devices.len(),
            sysfs_root.display()
        )
    };

    (
        BackendStatus {
            backend: String::from("sysfs"),
            status: BackendStatusKind::Ok,
            available: true,
            message,
            guidance: None,
        },
        devices,
    )
}

fn annotate_ddcci_connector_evidence(
    backlight_devices: &mut [BacklightDeviceDiscovery],
    drm_root: &Path,
) {
    // Build a map: canonical hardware device path -> connector name.
    // Evidence = the kernel/driver-provided `ddcci_backlight` symlink inside
    // `/sys/class/drm/<connector>` that converges (via realpath) on the same
    // hardware device that owns a `/sys/class/backlight` class entry.
    let mut connectors_by_hw: BTreeMap<_, Vec<String>> = BTreeMap::new();
    if let Ok(entries) = fs::read_dir(drm_root) {
        for entry in entries.flatten() {
            let connector_name = entry.file_name().to_string_lossy().into_owned();
            let ddcci_link = entry.path().join("ddcci_backlight");
            if let Ok(hw) = fs::canonicalize(&ddcci_link) {
                connectors_by_hw.entry(hw).or_default().push(connector_name);
            }
        }
    }

    for device in backlight_devices.iter_mut() {
        // The `device` symlink on a backlight class entry points to the
        // hardware device; canonicalize so we compare resolved paths, never
        // names or ordering.
        let device_path = Path::new(&device.sysfs_path);
        let Ok(device_hw) = fs::canonicalize(device_path.join("device")) else {
            continue;
        };
        if let Some(connectors) = connectors_by_hw.get(&device_hw) {
            if connectors.len() == 1 {
                device.ddcci_connector = connectors.first().cloned();
            }
        }
    }
}

fn parse_brightnessctl_backlights(
    output: &str,
    sysfs_root: &Path,
) -> Vec<BacklightDeviceDiscovery> {
    let mut devices = Vec::new();

    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let fields = trimmed.splitn(5, ',').collect::<Vec<_>>();
        if fields.len() != 5 {
            continue;
        }

        let device_name = fields[0].trim();
        let class = fields[1].trim();
        if device_name.is_empty() || class != "backlight" {
            continue;
        }

        let max_brightness = fields[4].trim().parse::<u32>().ok();
        let sysfs_path = sysfs_root.join(device_name);

        devices.push(BacklightDeviceDiscovery {
            stable_id: build_backlight_stable_id(device_name),
            device_name: device_name.to_owned(),
            class: class.to_owned(),
            max_brightness,
            backlight_type: None,
            probe_source: String::from("brightnessctl"),
            sysfs_path: sysfs_path.display().to_string(),
            ddcci_connector: None,
            backend_viable: max_brightness.unwrap_or(0) > 0,
            note: None,
        });
    }

    devices.sort_by(|left, right| left.device_name.cmp(&right.device_name));
    devices
}

fn merge_backlight_devices(
    brightnessctl_devices: Vec<BacklightDeviceDiscovery>,
    sysfs_devices: Vec<BacklightDeviceDiscovery>,
) -> Vec<BacklightDeviceDiscovery> {
    let mut merged = BTreeMap::new();

    for device in sysfs_devices {
        merged.insert(device.device_name.clone(), device);
    }

    for mut device in brightnessctl_devices {
        if let Some(existing) = merged.remove(&device.device_name) {
            if device.max_brightness.is_none() {
                device.max_brightness = existing.max_brightness;
            }
            if device.backlight_type.is_none() {
                device.backlight_type = existing.backlight_type;
            }
            if device.sysfs_path.is_empty() {
                device.sysfs_path = existing.sysfs_path;
            }
            device.backend_viable = device.backend_viable || existing.backend_viable;
            if device.note.is_none() {
                device.note = existing.note;
            }
        }
        merged.insert(device.device_name.clone(), device);
    }

    merged.into_values().collect()
}

fn read_optional_u32(path: &Path) -> Option<u32> {
    let raw = fs::read_to_string(path).ok()?;
    raw.trim().parse::<u32>().ok()
}

fn read_optional_text(path: &Path) -> Option<String> {
    let raw = fs::read_to_string(path).ok()?;
    let value = raw.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::undetected_displays;

    fn has_unanswered_display(output: &str) -> bool {
        !undetected_displays(output).is_empty()
    }

    #[test]
    fn only_a_display_that_could_answer_leaves_the_observation_incomplete() {
        let fixture = |name: &str| {
            std::fs::read_to_string(format!(
                "{}/tests/fixtures/ddcutil/{name}",
                env!("CARGO_MANIFEST_DIR")
            ))
            .expect("fixture")
        };
        // A busy bus is a monitor still to be heard from.
        assert!(has_unanswered_display(&fixture(
            "source_3_0_2_detect_terse_busy.txt"
        )));
        for quiet in [
            "source_1_4_1_detect_terse.txt",
            "source_2_2_0_detect_terse.txt",
            "real_3_0_2_detect_terse.txt",
        ] {
            assert!(!has_unanswered_display(&fixture(quiet)), "{quiet}");
        }

        let external = "Invalid display\n   I2C bus:          /dev/i2c-3\n";
        assert!(has_unanswered_display(external));
        assert!(has_unanswered_display(&format!("{external}Display 1\n")));
        assert!(has_unanswered_display(&format!("{external}\n{external}")));
        for panel in [
            "Invalid display\n   DRM connector:    card1-LVDS-1\n",
            "Invalid display\n   DRM_connector:           DSI-1\n",
            "Invalid display\n   This is a laptop display.\n",
        ] {
            assert!(!has_unanswered_display(panel), "{panel}");
            assert!(has_unanswered_display(&format!("{panel}{external}")));
        }
        assert!(!has_unanswered_display(""));
    }

    #[test]
    fn hostile_probe_output_yields_no_unusable_device() {
        crate::fuzz::hostile_texts(
            &[
                "intel_backlight,backlight,4712,50%,9375\n",
                "a,backlight,0,0%,0\nb,leds,1,1%,1\n",
                "Invalid display\n   DRM connector:    card1-eDP-1\n",
            ],
            4000,
            |text| {
                let _ = has_unanswered_display(text);
                let _ = super::is_internal_panel_connector(text);
                for device in super::parse_brightnessctl_backlights(text, Path::new("/sys")) {
                    assert!(!device.device_name.is_empty(), "{text:?}");
                    assert_eq!(
                        device.backend_viable,
                        device.max_brightness.is_some_and(|max| max > 0),
                        "{text:?}"
                    );
                }
            },
        );
    }
}
