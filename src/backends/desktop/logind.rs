//! `org.freedesktop.login1.Session.SetBrightness`, also offered by elogind: the
//! seat's active user may set a backlight without privileges.

use super::{CallError, Link, Unavailable};
use crate::backends::backlight::{
    percent_to_raw, raw_to_percent, read_attribute, resolve_device_in,
};
use crate::backends::{BackendKind, BackendWrite};
use crate::config::MonitorConfig;

const SERVICE: &str = "org.freedesktop.login1";
const SESSION_PATH: &str = "/org/freedesktop/login1/session/auto";
const SESSION: &str = "org.freedesktop.login1.Session";

impl Link {
    /// The panel's device name and highest raw step.
    pub(super) fn panel(&self, monitor: &MonitorConfig) -> Result<(String, u64), Unavailable> {
        let device = resolve_device_in(&monitor.selector, &self.drm_root, &self.backlight_root)
            .map_err(|error| Unavailable::new(error.to_string()))?;
        let max = read_attribute(&self.backlight_root.join(&device), "max_brightness")
            .map_err(|error| Unavailable::new(error.to_string()))?;
        Ok((device, max))
    }

    /// Whether a write would go through logind, without writing.
    pub(crate) fn logind_check(&self, monitor: &MonitorConfig) -> Result<(), Unavailable> {
        self.panel(monitor)?;
        self.system
            .call::<_, zbus::zvariant::OwnedValue>(
                SERVICE,
                SESSION_PATH,
                "org.freedesktop.DBus.Properties",
                "Get",
                &(SESSION, "Active"),
            )
            .map_err(|error| Unavailable::new(format!("logind: {error}")))?;
        Ok(())
    }

    pub(crate) fn logind_write(
        &self,
        monitor: &MonitorConfig,
        percent: u8,
    ) -> Result<BackendWrite, Unavailable> {
        let (device, max) = self.panel(monitor)?;
        let raw = percent_to_raw(percent, max);
        let value =
            u32::try_from(raw).map_err(|_| Unavailable::new("backlight range too large"))?;
        self.system
            .call::<_, ()>(
                SERVICE,
                SESSION_PATH,
                SESSION,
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
}
