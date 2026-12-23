//! `PowerDevil`'s `org.kde.ScreenBrightness` (Plasma 6.2+).
//!
//! It lists every `KWin` output that has a brightness, including outputs `KWin`
//! only dims in software, so `kscreen-doctor` decides whether the hardware is
//! really behind it.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use zbus::zvariant::OwnedValue;

use super::{lock, CallError, Link, OWN_CONTEXT};
use crate::backends::ddc::{connected_displays, ConnectedDisplay};
use crate::backends::route::{DesktopPath, Unavailable};
use crate::backends::{BackendKind, BackendObservation, BackendWrite, ProcessRunner};
use crate::config::MonitorConfig;

pub(super) const NAME: &str = "kde";
const SERVICE: &str = "org.kde.ScreenBrightness";
pub(super) const INTERFACE: &str = "org.kde.ScreenBrightness";
const PATH: &str = "/org/kde/ScreenBrightness";
const DISPLAY_INTERFACE: &str = "org.kde.ScreenBrightness.Display";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// `SetBrightnessWithContext` flag: no on-screen indicator.
const SUPPRESS_INDICATOR: u32 = 0x1;
/// How long a hung service is left alone.
const HUNG_PAUSE: Duration = Duration::from_mins(1);
/// Age a `kscreen-doctor` answer may have for reads. Writes always ask again,
/// so a monitor is never dimmed in software because of a stale answer.
const LAYOUT_TTL: Duration = Duration::from_secs(30);
const KSCREEN_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(super) struct State {
    paused_until: Mutex<Option<Instant>>,
    layout: Mutex<Option<(Instant, String)>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Display {
    name: String,
    label: String,
    internal: bool,
    brightness: i32,
    max: i32,
}

impl Display {
    fn percent_of(&self, raw: i32) -> u8 {
        let max = i64::from(self.max.max(1));
        let raw = i64::from(raw).clamp(0, max);
        u8::try_from((raw * 100 + max / 2) / max).unwrap_or(100)
    }

    fn raw_of(&self, percent: u8) -> i32 {
        let max = i64::from(self.max.max(1));
        let raw = (i64::from(percent.min(100)) * max + 50) / 100;
        let floor = i64::from(percent > 0);
        i32::try_from(raw.max(floor)).unwrap_or(self.max)
    }
}

/// True for a change the user made: not ours, not a power-profile switch, and
/// not what `KWin` itself restored or observed (no sender).
pub(super) fn is_user_change(sender: &str, context: &str, own: Option<&str>) -> bool {
    match sender {
        "" => false,
        "(internal)" => context == "brightness_key",
        _ => context != OWN_CONTEXT && own != Some(sender),
    }
}

fn pause_on_hang(link: &Link, error: &CallError) -> Unavailable {
    if *error == CallError::Timeout {
        *lock(&link.kde.paused_until) = Some(Instant::now() + HUNG_PAUSE);
        Unavailable::new("KDE brightness service did not answer")
    } else {
        Unavailable::new(format!("no KDE brightness service ({error})"))
    }
}

fn property<T: TryFrom<OwnedValue>>(
    properties: &HashMap<String, OwnedValue>,
    name: &str,
) -> Option<T> {
    T::try_from(properties.get(name)?.try_clone().ok()?).ok()
}

fn displays(link: &Link) -> Result<Vec<Display>, Unavailable> {
    if lock(&link.kde.paused_until).is_some_and(|until| Instant::now() < until) {
        return Err(Unavailable::new("KDE brightness service did not answer"));
    }
    let names: OwnedValue = link
        .session
        .call(
            SERVICE,
            PATH,
            PROPERTIES,
            "Get",
            &(INTERFACE, "DisplaysDBusNames"),
        )
        .map_err(|error| pause_on_hang(link, &error))?;
    let names = Vec::<String>::try_from(names)
        .map_err(|_| Unavailable::new("unexpected KDE display list"))?;
    let mut displays = Vec::new();
    for name in names {
        let properties: HashMap<String, OwnedValue> = link
            .session
            .call(
                SERVICE,
                &format!("{PATH}/{name}"),
                PROPERTIES,
                "GetAll",
                &(DISPLAY_INTERFACE,),
            )
            .map_err(|error| pause_on_hang(link, &error))?;
        let display = (|| {
            Some(Display {
                label: property(&properties, "Label")?,
                internal: property(&properties, "IsInternal")?,
                brightness: property(&properties, "Brightness")?,
                max: property(&properties, "MaxBrightness")?,
                name: name.clone(),
            })
        })()
        .ok_or_else(|| Unavailable::new("unexpected KDE display properties"))?;
        displays.push(display);
    }
    Ok(displays)
}

fn is_internal(connector: &str) -> bool {
    ["eDP-", "LVDS-", "DSI-"]
        .iter()
        .any(|prefix| connector.starts_with(prefix))
}

fn labels(label: &str, model: &str) -> bool {
    label == model || label.ends_with(&format!(" {model}"))
}

/// The configured external monitor's connector, proven by EDID.
fn external_connector<'a>(
    monitor: &MonitorConfig,
    connected: &'a [ConnectedDisplay],
) -> Result<&'a ConnectedDisplay, Unavailable> {
    let selector = &monitor.selector;
    let matching: Vec<_> = connected.iter().filter(|display| display.matches).collect();
    let configured = |display: &ConnectedDisplay| {
        selector.connector.as_deref().map(str::trim) == Some(display.directory.as_str())
    };
    matching
        .iter()
        .copied()
        .find(|display| configured(display))
        .or(match matching.as_slice() {
            [only] => Some(*only),
            _ => None,
        })
        .ok_or_else(|| Unavailable::new("cannot prove which connector this monitor is on"))
}

/// The KDE display that is `monitor`, with its connector name. Identity comes
/// from the EDID, never from list order, and anything ambiguous is refused.
fn find(link: &Link, monitor: &MonitorConfig) -> Result<(Display, String), Unavailable> {
    let displays = displays(link)?;
    let connected = connected_displays(&monitor.selector, &link.drm_root);
    if monitor.backend == BackendKind::Backlight {
        let device = crate::backends::backlight::resolve_device_in(
            &monitor.selector,
            &link.drm_root,
            &link.backlight_root,
        )
        .map_err(|error| Unavailable::new(error.to_string()))?;
        if device.starts_with("ddcci") {
            return Err(Unavailable::new("this backlight is an external monitor"));
        }
        let panels: Vec<_> = connected
            .iter()
            .filter(|display| is_internal(&display.output))
            .collect();
        let shown: Vec<_> = displays.iter().filter(|display| display.internal).collect();
        return match (panels.as_slice(), shown.as_slice()) {
            ([panel], [display]) => Ok(((*display).clone(), panel.output.clone())),
            _ => Err(Unavailable::new(
                "cannot tell which KDE display is this panel",
            )),
        };
    }

    let target = external_connector(monitor, &connected)?;
    let model = target
        .model
        .as_deref()
        .ok_or_else(|| Unavailable::new("monitor reports no name to find it by"))?;
    let externals = connected.iter().filter(|other| !is_internal(&other.output));
    if externals
        .clone()
        .filter(|other| other.model.as_deref() == Some(model))
        .count()
        != 1
    {
        return Err(Unavailable::new(format!(
            "several connected monitors are called {model}"
        )));
    }
    let named: Vec<_> = displays
        .iter()
        .filter(|display| !display.internal && labels(&display.label, model))
        .collect();
    match named.as_slice() {
        [display]
            if externals
                .filter_map(|other| other.model.as_deref())
                .filter(|other| labels(&display.label, other))
                .count()
                == 1 =>
        {
            Ok(((*display).clone(), target.output.clone()))
        }
        [] => Err(Unavailable::new(format!(
            "KDE lists no display called {model}"
        ))),
        _ => Err(Unavailable::new(format!(
            "cannot tell which KDE display is {model}"
        ))),
    }
}

/// `$WAYLAND_DISPLAY`, from this process or, for a daemon started before the
/// desktop, from the systemd user manager the desktop exports it to. Without a
/// live socket `kscreen-doctor` aborts, so it is not run.
fn wayland_display(link: &Link) -> Option<String> {
    let runtime_dir = link.runtime_dir.as_deref()?;
    let name = link.wayland_display.clone().or_else(|| {
        let environment: OwnedValue = link
            .session
            .call(
                "org.freedesktop.systemd1",
                "/org/freedesktop/systemd1",
                PROPERTIES,
                "Get",
                &("org.freedesktop.systemd1.Manager", "Environment"),
            )
            .ok()?;
        Vec::<String>::try_from(environment)
            .ok()?
            .into_iter()
            .find_map(|entry| entry.strip_prefix("WAYLAND_DISPLAY=").map(str::to_owned))
    })?;
    // `join` keeps an absolute socket path as it is.
    Path::new(runtime_dir).join(&name).exists().then_some(name)
}

fn layout(
    link: &Link,
    runner: &dyn ProcessRunner,
    max_age: Duration,
) -> Result<String, Unavailable> {
    let mut cache = lock(&link.kde.layout);
    if let Some((at, json)) = cache.as_ref() {
        if at.elapsed() < max_age {
            return Ok(json.clone());
        }
    }
    // A failed question must not leave an old answer for later reads.
    *cache = None;
    let display = wayland_display(link)
        .ok_or_else(|| Unavailable::new("no Wayland session to ask KDE about the monitor"))?;
    let args = [
        format!("WAYLAND_DISPLAY={display}"),
        String::from("kscreen-doctor"),
        String::from("-j"),
    ];
    let output = runner
        .run("env", &args, KSCREEN_TIMEOUT)
        .map_err(|error| Unavailable::new(format!("kscreen-doctor: {error}")))?;
    if !output.success() {
        return Err(Unavailable::new(
            "kscreen-doctor failed or is not installed",
        ));
    }
    *cache = Some((Instant::now(), output.stdout.clone()));
    Ok(output.stdout)
}

/// Proves that `KWin` drives the hardware of `output` rather than dimming the
/// picture: DDC/CI allowed for a monitor, and never in HDR.
fn check_hardware(json: &str, output: &str, internal: bool) -> Result<(), Unavailable> {
    let layout: serde_json::Value = serde_json::from_str(json)
        .map_err(|_| Unavailable::new("kscreen-doctor answered with no JSON"))?;
    let entry = layout["outputs"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|entry| entry["name"] == output)
        .filter(|entry| entry["enabled"] == true)
        .ok_or_else(|| Unavailable::new(format!("KDE does not show anything on {output}")))?;
    if !entry["brightness"].is_number() {
        return Err(Unavailable::new(format!(
            "KDE has no brightness control for {output}"
        )));
    }
    if entry["hdr"] == true {
        return Err(Unavailable::new(format!(
            "{output} is in HDR, where KDE only dims the picture"
        )));
    }
    if !internal && entry["ddcCiAllowed"] != true {
        return Err(Unavailable::new(format!(
            "KDE does not use DDC/CI on {output} (it would only dim the picture)"
        )));
    }
    Ok(())
}

pub(super) struct Kde<'a>(pub(super) &'a Link);

impl Kde<'_> {
    fn display(
        &self,
        runner: &dyn ProcessRunner,
        monitor: &MonitorConfig,
        max_age: Duration,
    ) -> Result<Display, Unavailable> {
        let (display, output) = find(self.0, monitor)?;
        let json = layout(self.0, runner, max_age)?;
        check_hardware(&json, &output, monitor.backend == BackendKind::Backlight)?;
        Ok(display)
    }
}

impl DesktopPath for Kde<'_> {
    fn name(&self) -> &'static str {
        NAME
    }

    fn check(
        &self,
        runner: &dyn ProcessRunner,
        monitor: &MonitorConfig,
    ) -> Result<(), Unavailable> {
        self.display(runner, monitor, Duration::ZERO).map(drop)
    }

    fn write(
        &self,
        runner: &dyn ProcessRunner,
        monitor: &MonitorConfig,
        percent: u8,
    ) -> Result<BackendWrite, Unavailable> {
        let display = self.display(runner, monitor, Duration::ZERO)?;
        let raw = display.raw_of(percent);
        self.0
            .session
            .call::<_, ()>(
                SERVICE,
                &format!("{PATH}/{}", display.name),
                DISPLAY_INTERFACE,
                "SetBrightnessWithContext",
                &(raw, SUPPRESS_INDICATOR, OWN_CONTEXT),
            )
            .map_err(|error| Unavailable {
                attempts: u8::from(error == CallError::Timeout),
                ..pause_on_hang(self.0, &error)
            })?;
        Ok(BackendWrite {
            backend: monitor.backend,
            applied_percent: display.percent_of(raw),
            attempts: 1,
            detail: format!("applied via KDE to {}", display.label),
        })
    }

    fn read(
        &self,
        runner: &dyn ProcessRunner,
        monitor: &MonitorConfig,
    ) -> Result<BackendObservation, Unavailable> {
        let display = self.display(runner, monitor, LAYOUT_TTL)?;
        Ok(BackendObservation {
            percent: display.percent_of(display.brightness),
        })
    }
}

/// The percent `monitor`'s display was set to, if one of `announced` is it.
pub(super) fn announced_percent(
    link: &Link,
    monitor: &MonitorConfig,
    announced: &BTreeMap<String, i32>,
) -> Option<u8> {
    let (display, _) = find(link, monitor).ok()?;
    announced
        .get(&display.name)
        .map(|raw| display.percent_of(*raw))
}
