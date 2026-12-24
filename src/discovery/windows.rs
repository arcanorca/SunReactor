//! Windows display discovery: CCD/SetupAPI topology plus DXVA2 brightness
//! capability probes, mapped onto the platform-neutral discovery report.

use super::model::{
    self, BackendStatus, BackendStatusKind, BacklightDeviceDiscovery, DdcMonitorDiscovery,
    DiscoveryBackends, DiscoveryReport, DiscoverySummary, PhysicalIdentityStatus,
};
use crate::ipc::ProblemCode;
use crate::platform::windows::brightness::{
    probe_external_capability_with_api, ExternalBrightnessCapability, Win32MonitorConfigApi,
};
use crate::platform::windows::display::WindowsDisplayKind;
use crate::platform::windows::topology::{
    capture_topology_snapshot, IdentityQuality, WindowsMonitorObservation,
};
use crate::platform::windows::wmi_panel::{
    PanelBrightnessApi, Win32WmiPanelApi, DEFAULT_PANEL_MAX_PCT, DEFAULT_PANEL_MIN_PCT,
};

#[must_use]
pub fn windows_discover_report() -> DiscoveryReport {
    let snapshot = match capture_topology_snapshot() {
        Ok(s) => s,
        Err(e) => return topology_error_report(&e),
    };

    let mut ddc_monitors = Vec::new();
    let mut backlight_devices = Vec::new();
    let mut windows_displays = Vec::new();
    let wmi_panels = Win32WmiPanelApi.list_panels();

    for mon in &snapshot.monitors {
        let brightness = BrightnessView::probe(mon);
        windows_displays.push(display_discovery(mon, &brightness));
        if mon.kind == WindowsDisplayKind::ExternalMonitor {
            ddc_monitors.push(external_monitor_discovery(mon, brightness));
        } else if mon.kind == WindowsDisplayKind::InternalPanel {
            backlight_devices.push(internal_panel_discovery(mon, wmi_panels.as_ref().ok()));
        }
    }

    let summary = DiscoverySummary {
        ddc_monitors: ddc_monitors.len(),
        backlight_devices: backlight_devices.len(),
        viable_targets: ddc_monitors.iter().filter(|m| m.backend_viable).count()
            + backlight_devices
                .iter()
                .filter(|b| b.backend_viable)
                .count(),
    };

    let ddc_problem = ddc_monitors.iter().find_map(|m| m.problem);
    let mut notes = snapshot.notes;
    notes.push(String::from(
        "Windows discovery: CCD/SetupAPI topology, DXVA2 external monitors, and WMI internal panel.",
    ));

    let config_snippet = generate_candidate_windows_config(&snapshot.monitors);

    DiscoveryReport {
        summary,
        backends: active_backends(&wmi_panels),
        ddc_observation_complete: ddc_problem.is_none(),
        ddc_problem,
        ddc_monitors,
        backlight_devices,
        windows_displays,
        notes,
        config_snippet,
    }
}

/// The report returned when the topology snapshot itself fails: every backend
/// unavailable, no targets.
fn topology_error_report(e: &impl std::fmt::Display) -> DiscoveryReport {
    DiscoveryReport {
        summary: DiscoverySummary {
            ddc_monitors: 0,
            backlight_devices: 0,
            viable_targets: 0,
        },
        backends: DiscoveryBackends {
            ddcutil: BackendStatus {
                backend: String::from("DXVA2 / DDC"),
                available: false,
                status: BackendStatusKind::Error,
                message: format!("Topology query failed: {e}"),
                guidance: None,
            },
            brightnessctl: BackendStatus {
                backend: String::from("WMI"),
                available: false,
                status: BackendStatusKind::Unavailable,
                message: String::from(
                    "Internal panel brightness unavailable without display topology",
                ),
                guidance: None,
            },
            sysfs: BackendStatus {
                backend: String::from("CCD / SetupAPI"),
                available: false,
                status: BackendStatusKind::Error,
                message: format!("CCD failure: {e}"),
                guidance: None,
            },
        },
        ddc_monitors: Vec::new(),
        backlight_devices: Vec::new(),
        ddc_observation_complete: false,
        ddc_problem: None,
        windows_displays: Vec::new(),
        notes: vec![format!("Error discovering Windows display topology: {e}")],
        config_snippet: String::new(),
    }
}

fn active_backends(
    wmi_panels: &Result<
        Vec<crate::platform::windows::wmi_panel::PanelBrightnessState>,
        crate::platform::windows::wmi_panel::WmiPanelError,
    >,
) -> DiscoveryBackends {
    let brightnessctl = match wmi_panels {
        Ok(panels) if panels.iter().any(|p| p.active) => BackendStatus {
            backend: String::from("WMI"),
            available: true,
            status: BackendStatusKind::Ok,
            message: format!(
                "WMI WmiMonitorBrightness active ({} panel(s))",
                panels.iter().filter(|p| p.active).count()
            ),
            guidance: None,
        },
        Ok(_) => BackendStatus {
            backend: String::from("WMI"),
            available: false,
            status: BackendStatusKind::Unavailable,
            message: String::from("No active internal panel reported by WMI"),
            guidance: None,
        },
        Err(err) => BackendStatus {
            backend: String::from("WMI"),
            available: false,
            status: BackendStatusKind::Unavailable,
            message: err.to_string(),
            guidance: None,
        },
    };
    DiscoveryBackends {
        ddcutil: BackendStatus {
            backend: String::from("DXVA2 / DDC"),
            available: true,
            status: BackendStatusKind::Ok,
            message: String::from("Native Windows DXVA2 external monitor brightness active"),
            guidance: None,
        },
        brightnessctl,
        sysfs: BackendStatus {
            backend: String::from("CCD / SetupAPI"),
            available: true,
            status: BackendStatusKind::Ok,
            message: String::from("Native Windows CCD display topology & PnP devnodes active"),
            guidance: None,
        },
    }
}

/// What discovery reports about one display's brightness control.
struct BrightnessView {
    capable: bool,
    native_min: Option<u32>,
    native_current: Option<u32>,
    native_max: Option<u32>,
    normalized_pct: Option<u8>,
    problem: Option<ProblemCode>,
    note: String,
}

impl BrightnessView {
    fn unsupported(note: String) -> Self {
        Self {
            capable: false,
            native_min: None,
            native_current: None,
            native_max: None,
            normalized_pct: None,
            problem: None,
            note,
        }
    }

    /// Only external monitors with a canonical id are probed over DXVA2.
    fn probe(mon: &WindowsMonitorObservation) -> Self {
        match mon.kind {
            WindowsDisplayKind::ExternalMonitor => match mon.canonical_id {
                Some(ref cid) => Self::from_capability(probe_external_capability_with_api(
                    &Win32MonitorConfigApi,
                    cid,
                )),
                None => Self::unsupported(String::from("No canonical ID")),
            },
            WindowsDisplayKind::InternalPanel => Self::unsupported(String::from(
                "Internal panel controlled via WMI (WmiMonitorBrightness)",
            )),
            _ => Self::unsupported(format!("{} display (DDC unsupported)", mon.kind)),
        }
    }

    fn from_capability(capability: ExternalBrightnessCapability) -> Self {
        match capability {
            ExternalBrightnessCapability::Supported {
                range,
                normalized_current_pct,
            } => Self {
                capable: true,
                native_min: Some(range.min),
                native_current: Some(range.current),
                native_max: Some(range.max),
                normalized_pct: Some(normalized_current_pct),
                problem: None,
                note: String::from("DXVA2 High-Level API / Unique physical mapping"),
            },
            ExternalBrightnessCapability::Unsupported { reason }
            | ExternalBrightnessCapability::TemporarilyUnavailable { reason } => {
                Self::unsupported(reason)
            }
            ExternalBrightnessCapability::InvalidRange { min, current, max } => Self {
                native_min: Some(min),
                native_current: Some(current),
                native_max: Some(max),
                ..Self::unsupported(String::from("Invalid native brightness range"))
            },
            ExternalBrightnessCapability::AmbiguousPhysicalMapping { count } => Self {
                problem: Some(ProblemCode::PhysicalMonitorAmbiguous),
                ..Self::unsupported(format!(
                    "Mirrored displays: {count} physical monitor handles share one HMONITOR; staying closed"
                ))
            },
            ExternalBrightnessCapability::IdentityNotMutationEligible { quality } => {
                Self::unsupported(format!("Identity not mutation eligible ({quality})"))
            }
            ExternalBrightnessCapability::TopologyUnavailable => {
                Self::unsupported(String::from("Topology unavailable"))
            }
            ExternalBrightnessCapability::NativeApiFailure { operation, code } => {
                Self::unsupported(format!("{operation} failed with Win32 error {code}"))
            }
        }
    }
}

fn display_discovery(
    mon: &WindowsMonitorObservation,
    brightness: &BrightnessView,
) -> model::WindowsDisplayDiscovery {
    model::WindowsDisplayDiscovery {
        display_number: mon.display_number,
        canonical_id: mon.canonical_id.clone(),
        display_label: mon.display_label.clone(),
        stable_id: mon.canonical_id.clone(),
        identity_quality: mon.identity_quality.to_string(),
        mutation_eligibility: mon.mutation_eligibility.to_string(),
        name: mon.name.clone(),
        kind: mon.kind.to_string(),
        active: mon.active,
        target_available: mon.target_available,
        is_primary: mon.is_primary,
        output_technology: mon.output_technology.clone(),
        gdi_device_name: mon.gdi_device_name.clone(),
        adapter_luid: format!("{:x}_{:x}", mon.adapter_luid.0, mon.adapter_luid.1),
        source_id: mon.source_id,
        target_id: mon.target_id,
        connector_instance: mon.connector_instance,
        container_id: mon.container_id.clone(),
        device_instance_id: mon.device_instance_id.clone(),
        hardware_ids: mon.hardware_ids.clone(),
        edid_manufacturer: mon.edid_manufacturer.clone(),
        edid_product_code: mon.edid_product_code,
        physical_monitors_count: mon.physical_monitors_count,
        physical_monitor_description: mon.physical_monitor_description.clone(),
        desktop_rect: mon
            .desktop_rect
            .map(|(l, t, r, b)| format!("{}x{} @ {},{}", r - l, b - t, l, t)),
        note: mon.note.clone(),
        brightness_capable: Some(brightness.capable),
        native_min: brightness.native_min,
        native_current: brightness.native_current,
        native_max: brightness.native_max,
        normalized_current_percent: brightness.normalized_pct,
        capability_note: Some(brightness.note.clone()),
    }
}

fn external_monitor_discovery(
    mon: &WindowsMonitorObservation,
    brightness: BrightnessView,
) -> DdcMonitorDiscovery {
    let identity_status = match mon.identity_quality {
        IdentityQuality::Strong | IdentityQuality::StableDevice => PhysicalIdentityStatus::Unique,
        IdentityQuality::Ambiguous => PhysicalIdentityStatus::Ambiguous,
        IdentityQuality::PortBound => PhysicalIdentityStatus::TopologyBound,
        _ => PhysicalIdentityStatus::Insufficient,
    };
    let problem = brightness.problem.or_else(|| {
        (mon.physical_monitors_count > 1).then_some(ProblemCode::PhysicalMonitorAmbiguous)
    });
    DdcMonitorDiscovery {
        occurrence_id: format!("win-disp-{}", mon.display_number),
        stable_id: mon
            .stable_id
            .clone()
            .unwrap_or_else(|| format!("win-disp-{}", mon.display_number)),
        identity_status,
        manufacturer: mon.edid_manufacturer.clone(),
        model: mon.name.clone(),
        serial: mon.container_id.clone(),
        display_number: mon.display_number,
        bus_number: None,
        connector: Some(mon.output_technology.clone()),
        brightness_vcp_supported: Some(brightness.capable),
        backend_viable: brightness.capable
            && problem.is_none()
            && mon.active
            && mon.target_available,
        problem,
        // The capability note is always present, so it always wins over the
        // topology note.
        note: Some(brightness.note),
    }
}

fn internal_panel_discovery(
    mon: &WindowsMonitorObservation,
    wmi_panels: Option<&Vec<crate::platform::windows::wmi_panel::PanelBrightnessState>>,
) -> BacklightDeviceDiscovery {
    let active_wmi = wmi_panels.map_or(0, |panels| panels.iter().filter(|p| p.active).count());
    let instance_name = wmi_panels
        .filter(|_| active_wmi == 1)
        .and_then(|panels| panels.iter().find(|p| p.active))
        .map(|p| p.instance_name.clone());
    BacklightDeviceDiscovery {
        stable_id: mon
            .stable_id
            .clone()
            .unwrap_or_else(|| format!("win-panel-{}", mon.display_number)),
        device_name: mon
            .name
            .clone()
            .unwrap_or_else(|| format!("Internal Panel {}", mon.display_number)),
        class: String::from("internal_panel"),
        max_brightness: Some(100),
        backlight_type: Some(String::from("eDP/WMI")),
        probe_source: String::from("WMI"),
        sysfs_path: instance_name
            .or_else(|| mon.gdi_device_name.clone())
            .unwrap_or_default(),
        ddcci_connector: Some(mon.output_technology.clone()),
        backend_viable: mon.active && mon.target_available && active_wmi > 0,
        note: mon.note.clone(),
    }
}

fn generate_candidate_windows_config(
    monitors: &[crate::platform::windows::topology::WindowsMonitorObservation],
) -> String {
    use std::fmt::Write;
    let mut snippet = String::from(
        "# Candidate Windows monitor configuration generated by sunreactorctl discover\n",
    );
    let defaults = crate::config::MonitorConfig::default();
    let mut candidate_count = 0;
    for mon in monitors {
        if mon.kind == WindowsDisplayKind::InternalPanel {
            let id = mon.canonical_id.as_deref().unwrap_or("internal");
            let label = mon.name.as_deref().unwrap_or("Internal Panel");
            let _ = writeln!(
                snippet,
                "\n# [[monitors]]\n# id = \"{id}\"\n# backend = \"backlight\"\n# name = \"{label}\"\n# min_pct = {DEFAULT_PANEL_MIN_PCT}\n# max_pct = {DEFAULT_PANEL_MAX_PCT}"
            );
            candidate_count += 1;
            continue;
        }
        if mon.physical_monitors_count > 1 {
            let label = mon.name.as_deref().unwrap_or("Display");
            let _ = writeln!(
                snippet,
                "\n# Skipped {label}: {} physical monitor handles share one HMONITOR (mirrored screens).",
                mon.physical_monitors_count
            );
            continue;
        }
        match mon.identity_quality {
            crate::platform::windows::topology::IdentityQuality::Strong => {
                if let Some(ref id) = mon.canonical_id {
                    let label = mon.name.as_deref().unwrap_or("Display");
                    let _ = writeln!(
                        snippet,
                        "\n# [[monitors]]\n# id = \"{id}\"\n# name = \"{label}\"\n# min_pct = {}\n# max_pct = {}",
                        defaults.min_pct, defaults.max_pct
                    );
                    candidate_count += 1;
                }
            }
            crate::platform::windows::topology::IdentityQuality::StableDevice => {
                if let Some(ref id) = mon.canonical_id {
                    let label = mon.name.as_deref().unwrap_or("Display");
                    let _ = writeln!(
                        snippet,
                        "\n# Unique device-bound candidate (accepted when only one attached monitor matches):\n# [[monitors]]\n# id = \"{id}\"\n# name = \"{label}\"\n# min_pct = {}\n# max_pct = {}",
                        defaults.min_pct, defaults.max_pct
                    );
                    candidate_count += 1;
                }
            }
            _ => {}
        }
    }
    if candidate_count == 0 {
        snippet.push_str(
            "\n# No monitors with Strong or StableDevice identity detected.\n# Ineligible monitors (PortBound, Ambiguous, Virtual, Unknown) are excluded from candidate config.\n",
        );
    }
    snippet
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::windows::topology::W3MutationEligibility;

    fn sample_monitor(
        display_number: u32,
        canonical_id: &str,
        name: &str,
        kind: WindowsDisplayKind,
        identity_quality: IdentityQuality,
    ) -> WindowsMonitorObservation {
        WindowsMonitorObservation {
            display_number,
            canonical_id: Some(canonical_id.to_owned()),
            display_label: Some(name.to_owned()),
            stable_id: Some(canonical_id.to_owned()),
            identity_quality,
            mutation_eligibility: W3MutationEligibility::AutomaticEligible,
            name: Some(name.to_owned()),
            kind,
            active: true,
            target_available: true,
            is_primary: display_number == 1,
            output_technology: String::from("DisplayPort"),
            gdi_device_name: Some(format!(r"\\.\DISPLAY{display_number}")),
            adapter_luid: (1, 0),
            source_id: display_number,
            target_id: display_number,
            connector_instance: 0,
            container_id: None,
            device_instance_id: None,
            hardware_ids: Vec::new(),
            edid_manufacturer: None,
            edid_product_code: None,
            physical_monitors_count: 1,
            physical_monitor_description: None,
            desktop_rect: None,
            note: None,
        }
    }

    #[test]
    fn candidate_config_uses_config_defaults_for_external_and_panel_limits() {
        let defaults = crate::config::MonitorConfig::default();
        let monitors = vec![
            sample_monitor(
                1,
                "panel-1",
                "Built-in Panel",
                WindowsDisplayKind::InternalPanel,
                IdentityQuality::Strong,
            ),
            sample_monitor(
                2,
                "ext-strong",
                "Desk Strong",
                WindowsDisplayKind::ExternalMonitor,
                IdentityQuality::Strong,
            ),
            sample_monitor(
                3,
                "ext-stable",
                "Desk Stable",
                WindowsDisplayKind::ExternalMonitor,
                IdentityQuality::StableDevice,
            ),
        ];

        let snippet = generate_candidate_windows_config(&monitors);

        let panel_block = snippet
            .split("\n\n")
            .find(|b| b.contains("id = \"panel-1\""))
            .expect("panel block");
        assert!(panel_block.contains(&format!("min_pct = {DEFAULT_PANEL_MIN_PCT}")));
        assert!(panel_block.contains(&format!("max_pct = {DEFAULT_PANEL_MAX_PCT}")));
        assert_eq!((DEFAULT_PANEL_MIN_PCT, DEFAULT_PANEL_MAX_PCT), (15, 80));

        for id in ["ext-strong", "ext-stable"] {
            let block = snippet
                .split("\n\n")
                .find(|b| b.contains(&format!("id = \"{id}\"")))
                .expect("external block");
            assert!(block.contains(&format!("min_pct = {}", defaults.min_pct)));
            assert!(block.contains(&format!("max_pct = {}", defaults.max_pct)));
            assert!(!block.contains("min_pct = 10"));
            assert!(!block.contains("max_pct = 100"));
        }
        assert_eq!((defaults.min_pct, defaults.max_pct), (15, 50));
    }
}
