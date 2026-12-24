//! Which displays are known: in the config, seen before and left out by the
//! user, new, or too alike to tell. Pure comparison of selectors, so it holds
//! wherever discovery fills them in.

use std::fmt::Write as _;

use crate::backends::BackendKind;
use crate::config::{self, MonitorConfig, MonitorSelector};
use crate::discovery::DiscoveryReport;
use crate::state::SeenDisplay;

/// What one discovered display is to the daemon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Standing {
    /// The entry of this id drives it.
    Configured(String),
    /// Seen before and not in the list: the user took it out.
    LeftOut,
    /// May be the named entry, or a removed display, moved to another
    /// connector; nothing proves which.
    Unsure(Option<String>),
    New,
}

/// The displays `report` proves safe to drive, as entries for the config.
pub(crate) fn candidates(report: &DiscoveryReport) -> Vec<MonitorConfig> {
    config::parse_text(&report.config_snippet, std::path::Path::new("<discovery>"))
        .map(|parsed| parsed.monitors)
        .unwrap_or_default()
}

fn text(value: &Option<String>) -> Option<&str> {
    value.as_deref().map(str::trim).filter(|v| !v.is_empty())
}

/// Equal where both say something.
fn agree(left: &Option<String>, right: &Option<String>) -> bool {
    text(left)
        .zip(text(right))
        .is_none_or(|(left, right)| left == right)
}

fn same(left: &Option<String>, right: &Option<String>) -> bool {
    text(left).is_some() && text(left) == text(right)
}

/// Nothing says these are two different displays.
fn compatible(known: &SeenDisplay, found: &MonitorConfig) -> bool {
    let (a, b) = (&known.selector, &found.selector);
    known.backend == found.backend
        && match found.backend {
            BackendKind::Backlight => same(&a.sysfs_path, &b.sysfs_path),
            BackendKind::Ddc => agree(&a.serial, &b.serial) && agree(&a.model, &b.model),
        }
}

/// `found` is where `known` is to be expected.
pub(crate) fn at_home(known: &SeenDisplay, found: &MonitorConfig) -> bool {
    let (a, b) = (&known.selector, &found.selector);
    compatible(known, found)
        && match (found.backend, text(&a.connector)) {
            (BackendKind::Backlight, _) => true,
            (BackendKind::Ddc, Some(connector)) => text(&b.connector) == Some(connector),
            (BackendKind::Ddc, None) => same(&a.serial, &b.serial) || same(&a.model, &b.model),
        }
}

/// `known` is how `monitor` was told apart at some time.
pub(crate) fn is_memory_of(known: &SeenDisplay, monitor: &MonitorConfig) -> bool {
    at_home(known, monitor)
        || compatible(known, monitor) && same(&known.selector.serial, &monitor.selector.serial)
        || *known == SeenDisplay::of(monitor)
}

/// Where each of `found` stands against the configured entries and the
/// displays seen before. A display that moved to another connector is the old
/// one when its serial proves it.
pub(crate) fn standings(
    found: &[MonitorConfig],
    configured: &[MonitorConfig],
    seen: &[SeenDisplay],
) -> Vec<Standing> {
    let known: Vec<(Option<&str>, SeenDisplay)> = configured
        .iter()
        .map(|monitor| (Some(monitor.logical_id.as_str()), SeenDisplay::of(monitor)))
        .chain(seen.iter().map(|display| (None, display.clone())))
        .collect();
    let standing =
        |id: Option<&str>| id.map_or(Standing::LeftOut, |id| Standing::Configured(id.to_owned()));
    // Entries none of the displays is at: only these can have moved.
    let homeless: Vec<bool> = known
        .iter()
        .map(|(_, known)| !found.iter().any(|found| at_home(known, found)))
        .collect();
    found
        .iter()
        .map(|found| {
            let away = || {
                known
                    .iter()
                    .zip(&homeless)
                    .filter(|((_, known), homeless)| **homeless && compatible(known, found))
                    .map(|(entry, _)| entry)
            };
            if let Some((id, _)) = known.iter().find(|(_, known)| at_home(known, found)) {
                standing(*id)
            } else if let Some((id, _)) =
                away().find(|(_, known)| same(&known.selector.serial, &found.selector.serial))
            {
                standing(*id)
            } else if let Some((id, _)) = away().find(|(_, known)| {
                let (a, b) = (&known.selector, &found.selector);
                same(&a.model, &b.model) && (text(&a.serial).is_none() || text(&b.serial).is_none())
            }) {
                Standing::Unsure(id.map(str::to_owned))
            } else {
                Standing::New
            }
        })
        .collect()
}

/// Every display `report` names, usable or not: what was there when the daemon
/// first kept track.
pub(crate) fn everything(report: &DiscoveryReport) -> Vec<SeenDisplay> {
    let ddc = report.ddc_monitors.iter().map(|monitor| SeenDisplay {
        backend: BackendKind::Ddc,
        selector: MonitorSelector {
            connector: monitor.connector.clone(),
            serial: monitor.serial.clone(),
            model: monitor.model.clone(),
            ..MonitorSelector::default()
        },
    });
    let panels = report.backlight_devices.iter().map(|device| SeenDisplay {
        backend: BackendKind::Backlight,
        selector: MonitorSelector {
            sysfs_path: Some(device.sysfs_path.clone()),
            ..MonitorSelector::default()
        },
    });
    ddc.chain(panels)
        .chain(candidates(report).iter().map(SeenDisplay::of))
        .collect()
}

/// What `discover` says about each display and about saved ones that are away.
#[must_use]
pub fn describe(
    report: &DiscoveryReport,
    configured: &[MonitorConfig],
    seen: &[SeenDisplay],
) -> String {
    let found = candidates(report);
    let mut said = String::from("Displays");
    for (display, standing) in found.iter().zip(standings(&found, configured, seen)) {
        let name = text(&display.selector.model).unwrap_or(&display.logical_id);
        let at = text(&display.selector.connector)
            .map_or_else(String::new, |connector| format!(" on {connector}"));
        let line = match standing {
            Standing::Configured(id) => format!("in use as `{id}`"),
            Standing::New => String::from("new: the service adds it by itself"),
            Standing::LeftOut => String::from(
                "left out: you removed it (`sunreactorctl discover --apply` adds it back)",
            ),
            Standing::Unsure(id) => {
                let whom = id.map_or_else(
                    || String::from("a display you removed"),
                    |id| format!("`{id}`"),
                );
                format!(
                    "not added: may be {whom} on another connector, and there is no serial \
                     number to tell (`sunreactorctl discover --apply` adds it)"
                )
            }
        };
        let _ = write!(said, "\n{name}{at}: {line}");
    }
    for monitor in configured {
        let entry = SeenDisplay::of(monitor);
        let here = found.iter().any(|display| {
            at_home(&entry, display)
                || compatible(&entry, display)
                    && same(&entry.selector.serial, &display.selector.serial)
        });
        if !here && crate::apply::connection(monitor) != Some(true) {
            let id = &monitor.logical_id;
            let _ = write!(
                said,
                "\n`{id}`: saved, not connected (to forget it: `sunreactorctl forget {id}`)"
            );
        }
    }
    said
}
