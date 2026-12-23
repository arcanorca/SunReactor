//! `org.freedesktop.login1.Session.SetBrightness`, also offered by elogind: the
//! seat's active user may set a backlight without privileges.

use super::{CallError, Link};
use crate::backends::backlight::{percent_to_raw, raw_to_percent, read_attribute};
use crate::backends::route::{DesktopPath, Unavailable};
use crate::backends::{BackendKind, BackendObservation, BackendWrite, ProcessRunner};
use crate::config::MonitorConfig;

pub(super) const NAME: &str = "logind";

pub(super) struct Logind<'a>(pub(super) &'a Link);

impl Logind<'_> {
    fn device(&self, monitor: &MonitorConfig) -> Result<(String, u64), Unavailable> {
        let device = crate::backends::backlight::resolve_device_in(
            &monitor.selector,
            &self.0.drm_root,
            &self.0.backlight_root,
        )
        .map_err(|error| Unavailable::new(error.to_string()))?;
        let max = read_attribute(&self.0.backlight_root.join(&device), "max_brightness")
            .map_err(|error| Unavailable::new(error.to_string()))?;
        Ok((device, max))
    }
}

impl DesktopPath for Logind<'_> {
    fn name(&self) -> &'static str {
        NAME
    }

    fn check(
        &self,
        _runner: &dyn ProcessRunner,
        monitor: &MonitorConfig,
    ) -> Result<(), Unavailable> {
        self.device(monitor)?;
        self.0
            .system
            .call::<_, zbus::zvariant::OwnedValue>(
                "org.freedesktop.login1",
                "/org/freedesktop/login1/session/auto",
                "org.freedesktop.DBus.Properties",
                "Get",
                &("org.freedesktop.login1.Session", "Active"),
            )
            .map_err(|error| Unavailable::new(format!("logind: {error}")))?;
        Ok(())
    }

    fn write(
        &self,
        _runner: &dyn ProcessRunner,
        monitor: &MonitorConfig,
        percent: u8,
    ) -> Result<BackendWrite, Unavailable> {
        let (device, max) = self.device(monitor)?;
        let raw = percent_to_raw(percent, max);
        let value =
            u32::try_from(raw).map_err(|_| Unavailable::new("backlight range too large"))?;
        self.0
            .system
            .call::<_, ()>(
                "org.freedesktop.login1",
                "/org/freedesktop/login1/session/auto",
                "org.freedesktop.login1.Session",
                "SetBrightness",
                &("backlight", device.as_str(), value),
            )
            .map_err(|error| Unavailable {
                why: format!("logind refused: {error}"),
                attempts: u8::from(error == CallError::Timeout),
            })?;
        Ok(BackendWrite {
            backend: BackendKind::Backlight,
            applied_percent: raw_to_percent(raw, max),
            attempts: 1,
            detail: format!("applied via logind to {device}"),
        })
    }

    /// logind only writes; sysfs holds the value.
    fn read(
        &self,
        _runner: &dyn ProcessRunner,
        monitor: &MonitorConfig,
    ) -> Result<BackendObservation, Unavailable> {
        crate::backends::backlight::read_with_roots(
            monitor,
            &self.0.drm_root,
            &self.0.backlight_root,
        )
        .map_err(|error| Unavailable::new(error.to_string()))
    }
}
