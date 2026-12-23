//! `PowerDevil`'s `org.kde.ScreenBrightness` (Plasma 6.2+).
//!
//! It holds a stored value per display, which `KWin` writes back when a monitor
//! returns. The daemon writes the hardware itself and then tells KDE the same
//! value, so both agree; `PowerDevil` reads a monitor before writing it and
//! skips an equal value. Nothing is read from here as the truth.
//!
//! The service also lists outputs `KWin` only dims in software, where telling
//! it would dim twice, so `kscreen-doctor` decides whether the hardware is
//! really behind an output.

use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::time::{Duration, Instant};

use zbus::zvariant::OwnedValue;

use super::{lock, CallError, Link, OWN_CONTEXT};
use crate::backends::backlight::{percent_to_raw, raw_to_percent};
use crate::backends::ddc::{connected_displays, ConnectedDisplay};
use crate::backends::{BackendKind, ProcessRunner};
use crate::config::MonitorConfig;

const SERVICE: &str = "org.kde.ScreenBrightness";
pub(super) const INTERFACE: &str = "org.kde.ScreenBrightness";
const PATH: &str = "/org/kde/ScreenBrightness";
const DISPLAY_INTERFACE: &str = "org.kde.ScreenBrightness.Display";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// `SetBrightnessWithContext` flag: no on-screen indicator.
const SUPPRESS_INDICATOR: u32 = 0x1;
/// How long a hung service is left alone.
const HUNG_PAUSE: Duration = Duration::from_mins(1);
const KSCREEN_TIMEOUT: Duration = Duration::from_secs(5);

/// Where KDE stands with one monitor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Mirror {
    /// KDE drives the same hardware and holds the same value.
    InStep,
    /// KDE only dims the picture here, so it is left alone.
    PictureOnly(String),
    /// Which KDE display this monitor is cannot be proven.
    Ambiguous(String),
    /// KDE did not take the value this time.
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Display {
    name: String,
    label: String,
    internal: bool,
    max: i32,
}

/// `value` out of `max`, as a fraction rounded to the percent.
fn percent_of(value: i32, max: i32) -> u8 {
    let max = i64::from(max.max(1));
    let value = i64::from(value).clamp(0, max);
    u8::try_from((value * 100 + max / 2) / max).unwrap_or(100)
}

/// KDE's value for a panel's raw step, and back. `KWin` maps 0..1 onto raw
/// `1..=max`, because raw 0 switches many panels off.
fn panel_value(raw: u64, max: u64, kde_max: i32) -> i32 {
    let span = max.saturating_sub(1).max(1);
    let value = raw
        .saturating_sub(1)
        .saturating_mul(u64::from(kde_max.unsigned_abs()))
        .saturating_add(span / 2)
        / span;
    i32::try_from(value).unwrap_or(kde_max).min(kde_max)
}

fn panel_step(value: i32, max: u64, kde_max: i32) -> u64 {
    let kde_max = u64::from(kde_max.max(1).unsigned_abs());
    let value = u64::from(value.max(0).unsigned_abs()).min(kde_max);
    let scaled = value
        .saturating_mul(max.saturating_sub(1))
        .saturating_add(kde_max / 2);
    (scaled / kde_max).saturating_add(1)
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

fn note_hang(link: &Link, error: &CallError) {
    if *error == CallError::Timeout {
        *lock(&link.kde_paused_until) = Some(Instant::now() + HUNG_PAUSE);
    }
}

fn property<T: TryFrom<OwnedValue>>(
    properties: &HashMap<String, OwnedValue>,
    name: &str,
) -> Option<T> {
    T::try_from(properties.get(name)?.try_clone().ok()?).ok()
}

/// The displays KDE lists; `None` when there is no KDE to talk to.
fn displays(link: &Link) -> Option<Vec<Display>> {
    if lock(&link.kde_paused_until).is_some_and(|until| Instant::now() < until) {
        return None;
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
        .map_err(|error| note_hang(link, &error))
        .ok()?;
    let names = Vec::<String>::try_from(names).ok()?;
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
            .map_err(|error| note_hang(link, &error))
            .ok()?;
        displays.push(Display {
            label: property(&properties, "Label")?,
            internal: property(&properties, "IsInternal")?,
            max: property(&properties, "MaxBrightness")?,
            name,
        });
    }
    Some(displays)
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
) -> Result<&'a ConnectedDisplay, String> {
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
        .ok_or_else(|| String::from("cannot prove which connector this monitor is on"))
}

/// The KDE display that is `monitor`, with its connector name. Identity comes
/// from the EDID, never from list order, and anything ambiguous is refused.
fn find(
    link: &Link,
    monitor: &MonitorConfig,
    displays: &[Display],
) -> Result<(Display, String), String> {
    let connected = connected_displays(&monitor.selector, &link.drm_root);
    if monitor.backend == BackendKind::Backlight {
        let (device, _) = link.panel(monitor).map_err(|unavailable| unavailable.why)?;
        if device.starts_with("ddcci") {
            return Err(String::from("this backlight is an external monitor"));
        }
        let panels: Vec<_> = connected
            .iter()
            .filter(|display| is_internal(&display.output))
            .collect();
        let shown: Vec<_> = displays.iter().filter(|display| display.internal).collect();
        return match (panels.as_slice(), shown.as_slice()) {
            ([panel], [display]) => Ok(((*display).clone(), panel.output.clone())),
            _ => Err(String::from("cannot tell which KDE display is this panel")),
        };
    }

    let target = external_connector(monitor, &connected)?;
    let model = target
        .model
        .as_deref()
        .ok_or_else(|| String::from("the monitor reports no name to find it by"))?;
    let externals = connected.iter().filter(|other| !is_internal(&other.output));
    if externals
        .clone()
        .filter(|other| other.model.as_deref() == Some(model))
        .count()
        != 1
    {
        return Err(format!("several connected monitors are called {model}"));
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
        [] => Err(format!("KDE lists no display called {model}")),
        _ => Err(format!("cannot tell which KDE display is {model}")),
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

fn layout(link: &Link, runner: &dyn ProcessRunner) -> Result<String, String> {
    let display = wayland_display(link)
        .ok_or_else(|| String::from("no Wayland session to ask KDE about the monitor"))?;
    let args = [
        format!("WAYLAND_DISPLAY={display}"),
        String::from("kscreen-doctor"),
        String::from("-j"),
    ];
    let output = runner
        .run("env", &args, KSCREEN_TIMEOUT)
        .map_err(|error| format!("kscreen-doctor: {error}"))?;
    if !output.success() {
        return Err(String::from("kscreen-doctor failed or is not installed"));
    }
    Ok(output.stdout)
}

/// Proves that `KWin` drives the hardware of `output` rather than dimming the
/// picture: DDC/CI allowed for a monitor, and never in HDR.
fn check_hardware(json: &str, output: &str, internal: bool) -> Result<(), Mirror> {
    let failed = |why: &str| Mirror::Failed(why.to_owned());
    let layout: serde_json::Value =
        serde_json::from_str(json).map_err(|_| failed("kscreen-doctor answered with no JSON"))?;
    let entry = layout["outputs"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|entry| entry["name"] == output)
        .filter(|entry| entry["enabled"] == true)
        .ok_or_else(|| failed(&format!("KDE does not show anything on {output}")))?;
    let software = |why: String| Err(Mirror::PictureOnly(why));
    if !entry["brightness"].is_number() {
        return software(format!("KDE has no brightness control for {output}"));
    }
    if entry["hdr"] == true {
        return software(format!(
            "{output} is in HDR, where KDE only dims the picture"
        ));
    }
    if !internal && entry["ddcCiAllowed"] != true {
        return software(format!(
            "KDE does not use DDC/CI on {output}, so its slider only dims the picture"
        ));
    }
    Ok(())
}

/// One conversation with KDE: the display list and the output layout are asked
/// once, however many monitors are told.
pub(super) struct Pass<'a> {
    link: &'a Link,
    runner: &'a dyn ProcessRunner,
    displays: Vec<Display>,
    layout: OnceCell<Result<String, String>>,
}

impl<'a> Pass<'a> {
    /// `None` when there is no KDE to talk to.
    pub(super) fn open(link: &'a Link, runner: &'a dyn ProcessRunner) -> Option<Self> {
        Some(Self {
            link,
            runner,
            displays: displays(link)?,
            layout: OnceCell::new(),
        })
    }

    /// The KDE display of `monitor`, if KDE drives its hardware.
    fn locate(&self, monitor: &MonitorConfig) -> Result<Display, Mirror> {
        let (display, output) =
            find(self.link, monitor, &self.displays).map_err(Mirror::Ambiguous)?;
        let json = self
            .layout
            .get_or_init(|| layout(self.link, self.runner))
            .as_ref()
            .map_err(|why| Mirror::Failed(why.clone()))?;
        check_hardware(json, &output, monitor.backend == BackendKind::Backlight)?;
        Ok(display)
    }

    /// Where `monitor` stands, without writing.
    pub(super) fn inspect(&self, monitor: &MonitorConfig) -> Mirror {
        self.locate(monitor)
            .map_or_else(|why| why, |_| Mirror::InStep)
    }

    /// Stores in KDE the `percent` the hardware was just given.
    pub(super) fn tell(&self, monitor: &MonitorConfig, percent: u8) -> Mirror {
        let display = match self.locate(monitor) {
            Ok(display) => display,
            Err(why) => return why,
        };
        let value = if monitor.backend == BackendKind::Backlight {
            let Ok((_, max)) = self.link.panel(monitor) else {
                return Mirror::Failed(String::from("the panel cannot be read"));
            };
            panel_value(percent_to_raw(percent, max), max, display.max)
        } else {
            i32::try_from((i64::from(percent.min(100)) * i64::from(display.max) + 50) / 100)
                .unwrap_or(display.max)
        };
        let told = self.link.session.call::<_, ()>(
            SERVICE,
            &format!("{PATH}/{}", display.name),
            DISPLAY_INTERFACE,
            "SetBrightnessWithContext",
            &(value, SUPPRESS_INDICATOR, OWN_CONTEXT),
        );
        match told {
            Ok(()) => Mirror::InStep,
            Err(error) => {
                note_hang(self.link, &error);
                Mirror::Failed(error.to_string())
            }
        }
    }

    /// The hardware percent `monitor`'s display was set to, if one of
    /// `announced` is it.
    pub(super) fn announced_percent(
        &self,
        monitor: &MonitorConfig,
        announced: &BTreeMap<String, i32>,
    ) -> Option<u8> {
        let (display, _) = find(self.link, monitor, &self.displays).ok()?;
        let value = *announced.get(&display.name)?;
        if monitor.backend == BackendKind::Backlight {
            let (_, max) = self.link.panel(monitor).ok()?;
            Some(raw_to_percent(panel_step(value, max, display.max), max))
        } else {
            Some(percent_of(value, display.max))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_values_name_the_step_kwin_would_write() {
        // Exact up to KDE's own resolution; finer panels are off by a step.
        for (max, slack) in [(2, 0), (7, 0), (15, 0), (100, 0), (937, 0), (19_200, 1)] {
            for raw in [1, 2, max / 2, max - 1, max] {
                let raw = raw.clamp(1, max);
                let value = panel_value(raw, max, 10_000);
                let step = panel_step(value, max, 10_000);
                assert!(step.abs_diff(raw) <= slack, "raw {raw} of {max}: {step}");
            }
        }
        assert_eq!(panel_value(0, 100, 10_000), 0);
    }

    #[test]
    fn hostile_kde_numbers_and_layouts_never_panic() {
        for max in [0, 1, 2, u64::MAX] {
            for kde_max in [i32::MIN, -1, 0, 1, i32::MAX] {
                for value in [i32::MIN, 0, i32::MAX] {
                    let _ = (panel_step(value, max, kde_max), percent_of(value, kde_max));
                    let _ = panel_value(max, max, kde_max);
                }
            }
        }
        let layout = r#"{"outputs":[{"name":"DP-1","enabled":true,"brightness":1,"hdr":false,"ddcCiAllowed":true}]}"#;
        assert!(check_hardware(layout, "DP-1", false).is_ok());
        crate::fuzz::hostile_texts(&[layout, "{}", "[1]", "null"], 3000, |text| {
            if check_hardware(text, "DP-1", false).is_ok() {
                assert!(text.contains("ddcCiAllowed"), "{text:?}");
            }
        });
    }

    #[test]
    fn kde_values_round_to_the_nearest() {
        assert_eq!(percent_of(1, 200), 1);
        assert_eq!(percent_of(1, 201), 0);
        // Raw 2 of 201 is half a KDE percent.
        assert_eq!(panel_value(2, 201, 100), 1);
    }

    #[test]
    fn the_connector_is_the_configured_one_or_the_only_match() {
        let display = |directory: &str, matches| ConnectedDisplay {
            directory: directory.to_owned(),
            output: String::new(),
            model: None,
            matches,
        };
        let mut monitor = MonitorConfig::default();
        monitor.selector.connector = Some(String::from(" card1-DP-2 "));
        let found = |monitor: &MonitorConfig, connected: &[ConnectedDisplay]| {
            external_connector(monitor, connected)
                .map(|display| display.directory.clone())
                .ok()
        };
        let both = [display("card1-DP-1", true), display("card1-DP-2", true)];
        assert_eq!(found(&monitor, &both).as_deref(), Some("card1-DP-2"));
        // Elsewhere than configured, it is followed only when it is the one match.
        let moved = [display("card1-DP-3", true), display("card1-DP-2", false)];
        assert_eq!(found(&monitor, &moved).as_deref(), Some("card1-DP-3"));
        monitor.selector.connector = None;
        assert_eq!(found(&monitor, &both), None);
    }

    #[test]
    fn a_kde_name_that_fits_two_monitors_is_not_guessed() {
        use crate::backends::desktop::testkit::{external, Machine, NOWHERE};

        let machine = Machine::new();
        machine.connect("card1-DP-1", "U27", 4);
        machine.connect("card1-DP-2", "Pro U27", 5);
        let link = machine.link(NOWHERE, NOWHERE);
        let monitor = external("U27", "card1-DP-1");
        let listed = |label: &str| {
            let display = Display {
                name: String::from("display1"),
                label: label.to_owned(),
                internal: false,
                max: 100,
            };
            find(&link, &monitor, &[display]).map(|(display, output)| (display.name, output))
        };
        assert_eq!(
            listed("Acme U27").expect("found"),
            (String::from("display1"), String::from("DP-1"))
        );
        let refused = listed("Acme Pro U27").expect_err("two monitors fit");
        assert_eq!(refused, "cannot tell which KDE display is U27");
        let refused = listed("Acme Other").expect_err("not listed");
        assert_eq!(refused, "KDE lists no display called U27");
    }
}
