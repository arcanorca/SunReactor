pub(crate) mod model;
mod probe;
mod render;
mod runner;
#[cfg(target_os = "windows")]
mod windows;

use std::path::Path;

use crate::backends::BackendKind;
#[cfg(any(feature = "tui", test))]
use crate::config::MonitorConfig;

pub(crate) use model::DdcDetect;
pub use model::{
    BackendStatus, BackendStatusKind, BacklightDeviceDiscovery, DdcMonitorDiscovery,
    DiscoveryBackends, DiscoveryReport, DiscoverySummary, PhysicalIdentityStatus, TargetDescriptor,
    TargetKind,
};

#[cfg(any(unix, test))]
pub(crate) use probe::is_internal_panel_connector;
#[cfg(target_os = "linux")]
use runner::RealProcessRunner;
#[cfg(target_os = "windows")]
pub use windows::windows_discover_report;

#[cfg(target_os = "linux")]
const SYSFS_BACKLIGHT_ROOT: &str = "/sys/class/backlight";

/// [`discover`] with what `ddcutil detect` said besides.
pub(crate) fn discover_with_evidence() -> (DiscoveryReport, DdcDetect) {
    #[cfg(target_os = "linux")]
    {
        discover_detailed(&RealProcessRunner, Path::new(SYSFS_BACKLIGHT_ROOT))
    }
    #[cfg(not(target_os = "linux"))]
    {
        (discover(), DdcDetect::default())
    }
}

#[must_use]
pub fn discover() -> DiscoveryReport {
    #[cfg(target_os = "linux")]
    {
        discover_with_runner(&RealProcessRunner, Path::new(SYSFS_BACKLIGHT_ROOT))
    }
    #[cfg(target_os = "windows")]
    {
        windows_discover_report()
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        model::windows_discovery_deferred_report()
    }
}

impl DiscoveryReport {
    #[must_use]
    pub fn render_human(&self) -> String {
        render::render_human(self)
    }

    #[must_use]
    pub fn render_json(&self) -> String {
        render::render_json(self)
    }

    #[must_use]
    pub fn viable_targets(&self) -> Vec<TargetDescriptor> {
        let mut targets = Vec::new();

        for monitor in &self.ddc_monitors {
            if monitor.backend_viable {
                targets.push(TargetDescriptor {
                    id: monitor.occurrence_id.clone(),
                    label: monitor.target_label(),
                    kind: TargetKind::ExternalMonitor,
                    backend: BackendKind::Ddc,
                });
            }
        }

        for device in &self.backlight_devices {
            if device.backend_viable && !is_ddcci_alias_of_viable_ddc(device, &self.ddc_monitors) {
                targets.push(TargetDescriptor {
                    id: device.stable_id.clone(),
                    label: device.device_name.clone(),
                    kind: TargetKind::InternalPanel,
                    backend: BackendKind::Backlight,
                });
            }
        }

        targets
    }

    /// Candidates that can be added without enabling a bus-only selector or
    /// accepting an ambiguous DDC match. This is intentionally the same
    /// safety gate used by the generated config snippet.
    #[cfg(any(feature = "tui", test))]
    #[must_use]
    pub(crate) fn importable_monitor_configs(&self) -> Vec<MonitorConfig> {
        render::importable_monitor_configs(self)
    }

    /// `None` means ddcutil could not complete a VCP capability probe. A
    /// caller may retry that transient observation, but must not treat it as
    /// proof that the display lacks brightness support.
    #[cfg(any(feature = "tui", test))]
    #[must_use]
    pub(crate) fn has_incomplete_ddc_probe(&self) -> bool {
        let ddc_probe_incomplete = !self.ddc_observation_complete
            && self.backends.ddcutil.status != BackendStatusKind::Missing;
        ddc_probe_incomplete
            || self
                .ddc_monitors
                .iter()
                .any(|monitor| monitor.brightness_vcp_supported.is_none())
    }
}

/// Returns true when a backlight device is topology-aliased to the same
/// physical monitor as at least one *viable* DDC monitor.
///
/// This is the only cross-backend duplication signal SunReactor accepts.
/// It requires explicit evidence: `ddcci_connector` (the proven kernel/driver
/// `ddcci_backlight` symlink convergence) must match a DDC monitor's DRM
/// connector. Names, ordering, and backlight type are never evidence.
pub(crate) fn is_ddcci_alias_of_viable_ddc(
    backlight: &BacklightDeviceDiscovery,
    ddc_monitors: &[DdcMonitorDiscovery],
) -> bool {
    let Some(connector) = backlight.ddcci_connector.as_deref() else {
        return false;
    };
    ddc_monitors
        .iter()
        .any(|monitor| monitor.backend_viable && monitor.connector.as_deref() == Some(connector))
}

pub(crate) fn assign_ddc_occurrence_ids(monitors: &mut [DdcMonitorDiscovery]) {
    let selectors = monitors.iter().map(discovery_selector).collect::<Vec<_>>();

    for (index, monitor) in monitors.iter_mut().enumerate() {
        let topology = monitor
            .bus_number
            .map(|bus| format!("bus-{bus}"))
            .or_else(|| monitor.connector.as_deref().map(model::slugify))
            .unwrap_or_else(|| format!("display-{index}"));
        monitor.occurrence_id = format!("ddc-occurrence:{topology}:record-{index}");

        let ambiguous = selectors.iter().enumerate().any(|(other_index, other)| {
            other_index != index
                && crate::backends::ddc::selector_relation(&selectors[index], other)
                    != Ok(crate::backends::ddc::DdcSelectorRelation::ProvablyDisjoint)
        });

        let twin = selectors.iter().enumerate().any(|(other_index, other)| {
            other_index != index
                && other.serial == selectors[index].serial
                && other.model == selectors[index].model
        });
        monitor.identity_status = if ambiguous {
            PhysicalIdentityStatus::Ambiguous
        } else if twin {
            PhysicalIdentityStatus::TopologyBound
        } else if monitor.serial.is_some() || monitor.model.is_some() {
            PhysicalIdentityStatus::Unique
        } else if monitor.bus_number.is_some() || monitor.connector.is_some() {
            PhysicalIdentityStatus::TopologyBound
        } else {
            PhysicalIdentityStatus::Insufficient
        };
    }
}

fn discovery_selector(monitor: &DdcMonitorDiscovery) -> crate::config::MonitorSelector {
    crate::config::MonitorSelector {
        connector: monitor.connector.clone(),
        serial: monitor.serial.clone(),
        model: monitor.model.clone(),
        edid: None,
        sysfs_path: None,
        ddc_bus: if monitor.serial.is_none() && monitor.model.is_none() {
            monitor.bus_number.map(|bus| bus as u8)
        } else {
            None
        },
        ddc_address: None,
    }
}

pub(crate) fn discover_with_runner<R: runner::ProcessRunner>(
    runner: &R,
    sysfs_root: &Path,
) -> DiscoveryReport {
    let snapshot = probe::discover_with_runner(runner, sysfs_root);
    render::build_report(snapshot)
}

/// [`discover_with_runner`] with what `ddcutil detect` said besides.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn discover_detailed<R: runner::ProcessRunner>(
    runner: &R,
    sysfs_root: &Path,
) -> (DiscoveryReport, DdcDetect) {
    let mut snapshot = probe::discover_with_runner(runner, sysfs_root);
    let detect = std::mem::take(&mut snapshot.ddc_detect);
    (render::build_report(snapshot), detect)
}

#[cfg(all(test, unix))]
pub(crate) fn discover_with_roots<R: runner::ProcessRunner>(
    runner: &R,
    sysfs_root: &Path,
    drm_root: &Path,
) -> DiscoveryReport {
    let snapshot = probe::discover_with_roots(runner, sysfs_root, drm_root);
    render::build_report(snapshot)
}

#[cfg(test)]
pub(crate) use runner::{CommandError, CommandOutput, ProcessRunner};

#[cfg(test)]
mod tests;
