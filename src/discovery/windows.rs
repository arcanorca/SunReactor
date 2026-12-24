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
    capture_topology_snapshot, current_change_seq, mark_topology_failed, store_topology_snapshot,
    IdentityQuality, WindowsMonitorObservation, WindowsTopologySnapshot,
};
use crate::platform::windows::wmi_panel::{
    PanelBrightnessApi, Win32WmiPanelApi, DEFAULT_PANEL_MAX_PCT, DEFAULT_PANEL_MIN_PCT,
};

#[must_use]
pub fn windows_discover_report() -> DiscoveryReport {
    let seq = current_change_seq();
    let snapshot = match capture_topology_snapshot() {
        Ok(s) => s,
        Err(e) => {
            mark_topology_failed(seq);
            return topology_error_report(&e);
        }
    };
    let report = report_from_snapshot(&snapshot, BrightnessView::probe, || {
        Win32WmiPanelApi.list_panels()
    });
    store_topology_snapshot(snapshot, seq);
    report
}

/// Builds a [`DiscoveryReport`] from a captured snapshot without touching
/// Win32 APIs directly (shared by production discovery and fake-topology tests).
fn report_from_snapshot(
    snapshot: &WindowsTopologySnapshot,
    mut probe_brightness: impl FnMut(&WindowsMonitorObservation) -> BrightnessView,
    list_wmi_panels: impl FnOnce() -> Result<
        Vec<crate::platform::windows::wmi_panel::PanelBrightnessState>,
        crate::platform::windows::wmi_panel::WmiPanelError,
    >,
) -> DiscoveryReport {
    if snapshot.remote_session {
        let mut notes = snapshot.notes.clone();
        notes.push(String::from(
            "Remote desktop session detected; display observation is incomplete and nothing is added or forgotten.",
        ));
        return DiscoveryReport {
            summary: DiscoverySummary {
                ddc_monitors: 0,
                backlight_devices: 0,
                viable_targets: 0,
            },
            backends: DiscoveryBackends {
                ddcutil: BackendStatus {
                    backend: String::from("DXVA2 / DDC"),
                    available: false,
                    status: BackendStatusKind::Unavailable,
                    message: String::from("Skipped inside a remote desktop session"),
                    guidance: None,
                },
                brightnessctl: BackendStatus {
                    backend: String::from("WMI"),
                    available: false,
                    status: BackendStatusKind::Unavailable,
                    message: String::from("Skipped inside a remote desktop session"),
                    guidance: None,
                },
                sysfs: BackendStatus {
                    backend: String::from("CCD / SetupAPI"),
                    available: true,
                    status: BackendStatusKind::Ok,
                    message: String::from("Remote desktop session active"),
                    guidance: None,
                },
            },
            ddc_monitors: Vec::new(),
            backlight_devices: Vec::new(),
            ddc_observation_complete: false,
            ddc_problem: None,
            windows_displays: Vec::new(),
            notes,
            config_snippet: String::new(),
        };
    }

    let mut ddc_monitors = Vec::new();
    let mut backlight_devices = Vec::new();
    let mut windows_displays = Vec::new();
    let wmi_panels = list_wmi_panels();

    for mon in &snapshot.monitors {
        let brightness = probe_brightness(mon);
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

    let ddc_problem = ddc_monitors
        .iter()
        .find_map(|m| m.problem)
        .or_else(|| (summary.viable_targets == 0).then_some(ProblemCode::DisplayNotFound));
    let mut notes = snapshot.notes.clone();
    notes.push(String::from(
        "Windows discovery: CCD/SetupAPI topology, DXVA2 external monitors, and WMI internal panel.",
    ));

    let config_snippet = generate_candidate_windows_config(&ddc_monitors, &backlight_devices);

    DiscoveryReport {
        summary,
        backends: active_backends(&wmi_panels),
        ddc_observation_complete: snapshot.complete
            && !matches!(ddc_problem, Some(ProblemCode::PhysicalMonitorAmbiguous)),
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
    let stable_id = mon
        .stable_id
        .clone()
        .unwrap_or_else(|| format!("win-disp-{}", mon.display_number));
    // Only unique hardware/device identities become `serial`, matching the
    // candidate config entry verbatim; port-bound/ambiguous displays stay
    // without a serial so `runtime::known` never guesses across ports.
    let serial = (identity_status == PhysicalIdentityStatus::Unique)
        .then(|| mon.stable_id.clone())
        .flatten();
    DdcMonitorDiscovery {
        occurrence_id: format!("win-disp-{}", mon.display_number),
        stable_id,
        identity_status,
        manufacturer: mon.edid_manufacturer.clone(),
        model: mon.name.clone(),
        serial,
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
    ddc_monitors: &[DdcMonitorDiscovery],
    backlight_devices: &[BacklightDeviceDiscovery],
) -> String {
    use crate::backends::BackendKind;
    use crate::config::{MonitorConfig, MonitorSelector};

    #[derive(serde::Serialize)]
    struct MonitorBlocks<'a> {
        monitors: &'a [MonitorConfig],
    }

    let defaults = MonitorConfig::default();
    let mut monitors = Vec::new();

    for panel in backlight_devices {
        if !panel.backend_viable {
            continue;
        }
        let sysfs_path = if panel.sysfs_path.trim().is_empty() {
            panel.stable_id.clone()
        } else {
            panel.sysfs_path.clone()
        };
        monitors.push(MonitorConfig {
            logical_id: panel.stable_id.clone(),
            backend: BackendKind::Backlight,
            enabled: true,
            min_pct: DEFAULT_PANEL_MIN_PCT,
            max_pct: DEFAULT_PANEL_MAX_PCT,
            gain: 1.0,
            selector: MonitorSelector {
                sysfs_path: Some(sysfs_path),
                ..MonitorSelector::default()
            },
            ..MonitorConfig::default()
        });
    }

    for mon in ddc_monitors {
        if !mon.backend_viable || mon.problem.is_some() {
            continue;
        }
        if mon.identity_status != PhysicalIdentityStatus::Unique {
            continue;
        }
        let Some(serial) = mon.serial.clone() else {
            continue;
        };
        monitors.push(MonitorConfig {
            logical_id: mon.stable_id.clone(),
            backend: BackendKind::Ddc,
            enabled: true,
            min_pct: defaults.min_pct,
            max_pct: defaults.max_pct,
            gain: 1.0,
            selector: MonitorSelector {
                serial: Some(serial),
                ..MonitorSelector::default()
            },
            ..MonitorConfig::default()
        });
    }

    if monitors.is_empty() {
        return String::from(
            "# No viable Windows displays detected.\n# Ineligible monitors (PortBound, Ambiguous, Virtual, Mirrored, Unknown) are excluded.\n",
        );
    }

    toml::to_string_pretty(&MonitorBlocks {
        monitors: &monitors,
    })
    .unwrap_or_else(|_| String::from("# Failed to serialize Windows monitor candidates.\n"))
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
    fn candidate_config_uses_config_defaults_and_parses_for_first_run_adoption() {
        let defaults = crate::config::MonitorConfig::default();
        let panel_obs = sample_monitor(
            1,
            "panel-1",
            "Built-in Panel",
            WindowsDisplayKind::InternalPanel,
            IdentityQuality::Strong,
        );
        let strong_obs = sample_monitor(
            2,
            "ext-strong",
            "Desk Strong",
            WindowsDisplayKind::ExternalMonitor,
            IdentityQuality::Strong,
        );
        let stable_obs = sample_monitor(
            3,
            "ext-stable",
            "Desk Stable",
            WindowsDisplayKind::ExternalMonitor,
            IdentityQuality::StableDevice,
        );
        let capable = BrightnessView {
            capable: true,
            native_min: Some(0),
            native_current: Some(50),
            native_max: Some(100),
            normalized_pct: Some(50),
            problem: None,
            note: String::from("ok"),
        };
        let capable2 = BrightnessView {
            note: String::from("ok"),
            ..capable
        };
        let wmi = vec![crate::platform::windows::wmi_panel::PanelBrightnessState {
            instance_name: String::from(r"DISPLAY\AUO203D\4&12345&0&UID265988_0"),
            active: true,
            current_level: 50,
            supported_levels: (1..=100).collect(),
        }];
        let backlights = vec![internal_panel_discovery(&panel_obs, Some(&wmi))];
        let ddc = vec![
            external_monitor_discovery(&strong_obs, capable),
            external_monitor_discovery(&stable_obs, capable2),
        ];

        let snippet = generate_candidate_windows_config(&ddc, &backlights);
        let parsed = crate::config::parse_text(&snippet, std::path::Path::new("<test>"))
            .expect("generated Windows snippet must be valid TOML");
        assert_eq!(parsed.monitors.len(), 3);

        let panel = parsed
            .monitors
            .iter()
            .find(|m| m.logical_id == "panel-1")
            .expect("panel");
        assert_eq!(panel.backend, crate::backends::BackendKind::Backlight);
        assert_eq!(
            (panel.min_pct, panel.max_pct),
            (DEFAULT_PANEL_MIN_PCT, DEFAULT_PANEL_MAX_PCT)
        );
        assert_eq!((DEFAULT_PANEL_MIN_PCT, DEFAULT_PANEL_MAX_PCT), (15, 80));
        assert!(panel
            .selector
            .sysfs_path
            .as_deref()
            .is_some_and(|p| p.contains("AUO203D")));

        for id in ["ext-strong", "ext-stable"] {
            let mon = parsed
                .monitors
                .iter()
                .find(|m| m.logical_id == id)
                .expect(id);
            assert_eq!(mon.backend, crate::backends::BackendKind::Ddc);
            assert_eq!(
                (mon.min_pct, mon.max_pct),
                (defaults.min_pct, defaults.max_pct)
            );
            assert_eq!(mon.selector.serial.as_deref(), Some(id));
        }
        assert_eq!((defaults.min_pct, defaults.max_pct), (15, 50));
    }

    fn capable_view() -> BrightnessView {
        BrightnessView {
            capable: true,
            native_min: Some(0),
            native_current: Some(50),
            native_max: Some(100),
            normalized_pct: Some(50),
            problem: None,
            note: String::from("ok"),
        }
    }

    fn snap(monitors: Vec<WindowsMonitorObservation>, remote: bool) -> WindowsTopologySnapshot {
        WindowsTopologySnapshot {
            gdi_count: monitors.len(),
            ccd_paths_count: monitors.len(),
            complete: !remote,
            remote_session: remote,
            monitors,
            notes: Vec::new(),
        }
    }

    fn make_report(monitors: Vec<WindowsMonitorObservation>, remote: bool) -> DiscoveryReport {
        report_from_snapshot(
            &snap(monitors, remote),
            |_| capable_view(),
            || Ok(Vec::new()),
        )
    }

    #[test]
    fn everything_and_candidates_share_stable_id_not_container_id() {
        let mut mon = sample_monitor(
            1,
            "win-del-4198-8c7ed206-3f8a-4827-b3ab-ae9e1faefc6c",
            "Dell U2723QE",
            WindowsDisplayKind::ExternalMonitor,
            IdentityQuality::Strong,
        );
        mon.container_id = Some(String::from("{8c7ed206-3f8a-4827-b3ab-ae9e1faefc6c}"));
        let report = make_report(vec![mon], false);
        assert_eq!(
            report.ddc_monitors[0].serial.as_deref(),
            Some("win-del-4198-8c7ed206-3f8a-4827-b3ab-ae9e1faefc6c")
        );
        let candidates = crate::runtime::known::candidates(&report);
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].selector.serial, report.ddc_monitors[0].serial);
        assert_eq!((candidates[0].min_pct, candidates[0].max_pct), (15, 50));
        // First observation after an update records the exact matching identity.
        let seen = crate::runtime::known::everything(&report);
        assert!(seen.iter().all(|s| {
            s.selector.serial.as_deref()
                == Some("win-del-4198-8c7ed206-3f8a-4827-b3ab-ae9e1faefc6c")
        }));
    }

    fn strong_dell(display_number: u32, id: &str, guid: &str) -> WindowsMonitorObservation {
        let mut mon = sample_monitor(
            display_number,
            id,
            "Dell U2723QE",
            WindowsDisplayKind::ExternalMonitor,
            IdentityQuality::Strong,
        );
        mon.container_id = Some(guid.to_owned());
        mon
    }

    #[test]
    fn fake_topologies_cover_unplug_move_and_port_bound() {
        use crate::runtime::known::{self, Standing};

        let id_a = "win-del-4198-aaaaaaaa-1111-2222-3333-444444444444";
        let a = strong_dell(1, id_a, "{aaaaaaaa-1111-2222-3333-444444444444}");
        let r_a = make_report(vec![a.clone()], false);
        let configured = known::candidates(&r_a);
        let seen = known::everything(&r_a);

        // Unplugged and back on the same port: still configured.
        assert!(known::candidates(&make_report(Vec::new(), false)).is_empty());
        assert_eq!(
            known::standings(&known::candidates(&r_a), &configured, &seen),
            vec![Standing::Configured(id_a.to_owned())]
        );

        // Strong id moved to another port / behind a dock: recognized as the old one.
        let mut a_dock = a;
        a_dock.output_technology = String::from("HDMI");
        let r_dock = make_report(vec![a_dock], false);
        assert_eq!(
            known::standings(&known::candidates(&r_dock), &configured, &seen),
            vec![Standing::Configured(id_a.to_owned())]
        );

        // Port-bound id has no serial, so moving ports is never guessed or added.
        let port_old = sample_monitor(
            1,
            "win-port-1_0-1",
            "Generic Monitor",
            WindowsDisplayKind::ExternalMonitor,
            IdentityQuality::PortBound,
        );
        let r_port = make_report(vec![port_old], false);
        assert!(r_port.ddc_monitors[0].serial.is_none());
        assert!(known::candidates(&r_port).is_empty());
        let port_cfg = crate::config::MonitorConfig {
            logical_id: String::from("generic"),
            backend: crate::backends::BackendKind::Ddc,
            selector: crate::config::MonitorSelector {
                model: Some(String::from("Generic Monitor")),
                connector: Some(String::from("DisplayPort")),
                ..crate::config::MonitorSelector::default()
            },
            ..crate::config::MonitorConfig::default()
        };
        let port_moved = crate::config::MonitorConfig {
            logical_id: String::from("generic-moved"),
            backend: crate::backends::BackendKind::Ddc,
            selector: crate::config::MonitorSelector {
                model: Some(String::from("Generic Monitor")),
                connector: Some(String::from("HDMI")),
                ..crate::config::MonitorSelector::default()
            },
            ..crate::config::MonitorConfig::default()
        };
        assert_eq!(
            known::standings(&[port_moved], &[port_cfg], &[]),
            vec![Standing::Unsure(Some(String::from("generic")))]
        );
    }

    #[test]
    fn fake_topologies_cover_twins_removed_new_clone_and_rdp() {
        use crate::runtime::known::{self, Standing};

        let id_a = "win-del-4198-aaaaaaaa-1111-2222-3333-444444444444";
        let id_b = "win-del-4198-bbbbbbbb-1111-2222-3333-444444444444";
        let id_new = "win-len-2200-cccccccc-1111-2222-3333-444444444444";
        let a = strong_dell(1, id_a, "{aaaaaaaa-1111-2222-3333-444444444444}");
        let b = strong_dell(2, id_b, "{bbbbbbbb-1111-2222-3333-444444444444}");
        let r_a = make_report(vec![a.clone()], false);
        let configured = known::candidates(&r_a);
        let seen = known::everything(&r_a);

        // Two identical models: distinct Container IDs stay separate; colliding ones fail closed.
        assert_eq!(
            known::candidates(&make_report(vec![a.clone(), b], false)).len(),
            2
        );
        let mut twin_ambig = a.clone();
        twin_ambig.identity_quality = IdentityQuality::Ambiguous;
        let r_ambig = make_report(vec![twin_ambig], false);
        assert!(r_ambig.ddc_monitors[0].serial.is_none());
        assert!(known::candidates(&r_ambig).is_empty());

        // Removed display stays out; new display gets 15-50%.
        assert_eq!(
            known::standings(&known::candidates(&r_a), &[], &seen),
            vec![Standing::LeftOut]
        );
        let mon_new = sample_monitor(
            2,
            id_new,
            "Lenovo P24h",
            WindowsDisplayKind::ExternalMonitor,
            IdentityQuality::Strong,
        );
        let new_candidates = known::candidates(&make_report(vec![mon_new], false));
        assert_eq!(
            known::standings(&new_candidates, &configured, &seen),
            vec![Standing::New]
        );
        assert_eq!(
            (new_candidates[0].min_pct, new_candidates[0].max_pct),
            (15, 50)
        );

        // Duplicate/clone mode: >1 physical monitor handle -> ambiguous, incomplete, nothing added.
        let mut cloned = a.clone();
        cloned.physical_monitors_count = 2;
        let r_clone = make_report(vec![cloned], false);
        assert!(!r_clone.ddc_observation_complete);
        assert_eq!(
            r_clone.ddc_problem,
            Some(ProblemCode::PhysicalMonitorAmbiguous)
        );
        assert!(known::candidates(&r_clone).is_empty());

        // Remote desktop session: incomplete, empty candidates, adds and forgets nothing.
        let r_rdp = make_report(vec![a], true);
        assert!(!r_rdp.ddc_observation_complete);
        assert!(known::candidates(&r_rdp).is_empty());
        assert!(known::everything(&r_rdp).is_empty());
    }
}
