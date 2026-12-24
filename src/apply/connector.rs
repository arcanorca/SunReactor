//! What the kernel says about a monitor's connector.

use crate::config::MonitorConfig;

#[cfg(test)]
thread_local! {
    static POWERED_OFF_OVERRIDE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Test hook: forces what the connector reports on this thread.
#[cfg(test)]
pub(crate) fn set_powered_off_for_test(value: Option<bool>) {
    POWERED_OFF_OVERRIDE.with(|cell| cell.set(value));
}

/// Whether the kernel sees the monitor: `Some(false)` when it proves that
/// nothing is plugged in, `None` when it cannot tell.
pub(crate) fn connection(monitor: &MonitorConfig) -> Option<bool> {
    #[cfg(test)]
    if let Some(value) = POWERED_OFF_OVERRIDE.with(std::cell::Cell::get) {
        return Some(!value);
    }
    #[cfg(test)]
    if let Some(value) = super::bench::unplugged(monitor) {
        return Some(!value);
    }
    #[cfg(target_os = "linux")]
    {
        if monitor.backend == crate::backends::BackendKind::Ddc {
            return crate::backends::ddc::connection(&monitor.selector);
        }
        // A `ddcci` backlight goes with its monitor; a panel stays.
        let path = monitor.selector.sysfs_path.as_deref()?;
        (path.contains("ddcci") && !std::path::Path::new(path).exists()).then_some(false)
    }
    #[cfg(target_os = "windows")]
    {
        crate::platform::windows::topology::cached_connection(monitor)
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        let _ = monitor;
        None
    }
}

/// Whether the connector is disconnected (the sysfs `dpms` file is ignored,
/// see `backends::ddc::connector_powered_off`). Reads sysfs only, never DDC.
pub(crate) fn connector_off(monitor: &MonitorConfig) -> bool {
    #[cfg(test)]
    if let Some(value) = POWERED_OFF_OVERRIDE.with(std::cell::Cell::get) {
        return value;
    }
    #[cfg(test)]
    if let Some(value) = super::bench::unplugged(monitor) {
        return value;
    }
    #[cfg(target_os = "linux")]
    {
        crate::backends::ddc::connector_powered_off(&monitor.selector)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = monitor;
        false
    }
}
