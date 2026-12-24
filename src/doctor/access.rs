//! Whether this session may reach the hardware: the I2C buses of external
//! monitors and the backlight of an internal panel.

#[cfg(unix)]
use std::fs::{self, OpenOptions};
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
#[cfg(unix)]
use std::path::Path;

use serde::Serialize;

#[cfg(unix)]
use super::CheckResult;
#[cfg(unix)]
use crate::diagnosis::System;
#[cfg(unix)]
use crate::discovery::{self, BackendStatusKind, BacklightDeviceDiscovery, DiscoveryReport};
#[cfg(unix)]
use crate::ipc::ProblemCode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum I2cAccessState {
    /// No external monitor is connected.
    NotNeeded,
    AccessGrantedByUaccess,
    AccessGrantedByI2cGroup,
    I2cGroupConfiguredButSessionStale,
    DeviceExistsButPermissionDenied,
    I2cDevModuleMissing,
    NoRelevantI2cDevice,
    DdcCiDisabledOrUnavailable,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum BacklightAccessState {
    /// There is no internal panel to drive.
    NoInternalPanel,
    SysfsWritable,
    VideoGroupAccess,
    Logind,
    PermissionDenied,
    /// A panel is connected but the kernel offers no backlight for it.
    NoBacklightDevice,
}

/// A state and how it was found.
#[cfg(unix)]
pub(super) type Finding<State> = (State, String);

/// A connected external connector and the i2c adapters behind it.
#[cfg(unix)]
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Connector {
    pub(super) name: String,
    pub(super) buses: Vec<String>,
}

/// What the kernel says is plugged in.
#[cfg(unix)]
#[derive(Debug, Default)]
pub(super) struct Connectors {
    /// Connected external displays; `None` when no connector is listed at all.
    pub(super) external: Option<Vec<Connector>>,
    pub(super) internal_panel: bool,
}

/// Names of the connected connectors, panel included.
#[cfg(unix)]
pub(super) fn connected(drm_root: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(drm_root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            fs::read_to_string(entry.path().join("status"))
                .is_ok_and(|status| status.trim() == "connected")
        })
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// The connected connectors under `drm_root`, each with its `ddc` link and,
/// for DisplayPort, the AUX adapter below it. Only `status` is trusted;
/// `enabled` and `dpms` lie for lit monitors.
#[cfg(unix)]
pub(super) fn connectors(drm_root: &Path) -> Connectors {
    let is_bus = |name: &str| {
        name.strip_prefix("i2c-")
            .is_some_and(|number| number.parse::<u32>().is_ok())
    };
    let mut found = Connectors::default();
    for entry in fs::read_dir(drm_root).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        let Ok(status) = fs::read_to_string(path.join("status")) else {
            continue;
        };
        let external = found.external.get_or_insert_default();
        if status.trim() != "connected" {
            continue;
        }
        if discovery::is_internal_panel_connector(&name) {
            found.internal_panel = true;
            continue;
        }
        let ddc = fs::read_link(path.join("ddc"))
            .ok()
            .and_then(|target| Some(target.file_name()?.to_string_lossy().into_owned()));
        let mut buses = fs::read_dir(&path)
            .into_iter()
            .flatten()
            .flatten()
            .map(|child| child.file_name().to_string_lossy().into_owned())
            .chain(ddc)
            .filter(|bus| is_bus(bus))
            .collect::<Vec<_>>();
        buses.sort();
        buses.dedup();
        external.push(Connector { name, buses });
    }
    if let Some(external) = &mut found.external {
        external.sort_by(|left, right| left.name.cmp(&right.name));
    }
    found
}

#[cfg(unix)]
fn open_both_ways(path: &Path) -> std::io::Result<fs::File> {
    OpenOptions::new().read(true).write(true).open(path)
}

/// Why `path` cannot be used, telling read-only access apart from none.
#[cfg(unix)]
fn refusal(path: &Path) -> String {
    match open_both_ways(path) {
        Ok(_) => format!("{} opens", path.display()),
        Err(error) if fs::File::open(path).is_ok() => format!(
            "{} opens for reading but not for writing ({error})",
            path.display()
        ),
        Err(error) => format!("opening {} failed: {error}", path.display()),
    }
}

#[cfg(unix)]
pub(super) struct I2cInputs<'a> {
    pub(super) dev_root: &'a Path,
    pub(super) sysfs_root: &'a Path,
    /// Groups of this session, as `id -nG` lists them.
    pub(super) session_groups: Option<&'a [String]>,
    /// The text of `/etc/group`.
    pub(super) etc_group: &'a str,
    pub(super) user: &'a str,
}

/// The first connected external display none of whose buses opens, and why.
/// Any other adapter opening says nothing about the monitors.
#[cfg(unix)]
fn unreachable_connector(
    dev_root: &Path,
    connectors: &Connectors,
) -> Option<Finding<I2cAccessState>> {
    let opens = |bus: &String| open_both_ways(&dev_root.join(bus)).is_ok();
    let connector = connectors
        .external
        .iter()
        .flatten()
        .find(|connector| !connector.buses.is_empty() && !connector.buses.iter().any(opens))?;
    let node = connector
        .buses
        .iter()
        .map(|bus| dev_root.join(bus))
        .find(|node| node.exists());
    Some(match node {
        Some(node) => (
            I2cAccessState::DeviceExistsButPermissionDenied,
            format!("{}: {}", connector.name, refusal(&node)),
        ),
        None => (
            I2cAccessState::I2cDevModuleMissing,
            format!(
                "{} uses {}, which has no /dev node",
                connector.name,
                connector.buses.join(", ")
            ),
        ),
    })
}

#[cfg(unix)]
pub(super) fn classify_i2c(
    inputs: &I2cInputs<'_>,
    connectors: &Connectors,
    discovery: &DiscoveryReport,
) -> Finding<I2cAccessState> {
    let I2cInputs {
        dev_root,
        sysfs_root,
        session_groups,
        etc_group,
        user,
    } = *inputs;
    let found = |state, how: String| (state, how);
    if connectors.external.as_ref().is_some_and(Vec::is_empty) && discovery.ddc_monitors.is_empty()
    {
        return found(
            I2cAccessState::NotNeeded,
            String::from("no external connector reports a monitor"),
        );
    }
    let in_group = session_groups.is_some_and(|groups| groups.iter().any(|group| group == "i2c"));
    let denied = |how: String| {
        if lists_member(etc_group, "i2c", user) && !in_group {
            (
                I2cAccessState::I2cGroupConfiguredButSessionStale,
                format!("{how}; /etc/group lists you in i2c but this session is not in it"),
            )
        } else {
            (I2cAccessState::DeviceExistsButPermissionDenied, how)
        }
    };

    let entries = match fs::read_dir(dev_root) {
        Ok(entries) => entries,
        Err(error) => {
            return found(
                I2cAccessState::Unknown,
                format!("listing {} failed: {error}", dev_root.display()),
            )
        }
    };
    let mut devices = entries
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("i2c-"))
        .map(|entry| entry.path())
        .collect::<Vec<_>>();
    devices.sort();
    if devices.is_empty() {
        return if sysfs_root.exists() {
            found(
                I2cAccessState::NoRelevantI2cDevice,
                format!(
                    "{} exists but {} has no i2c-* node",
                    sysfs_root.display(),
                    dev_root.display()
                ),
            )
        } else {
            found(
                I2cAccessState::I2cDevModuleMissing,
                format!(
                    "neither i2c-* nodes in {} nor {}",
                    dev_root.display(),
                    sysfs_root.display()
                ),
            )
        };
    }

    if let Some((state, how)) = unreachable_connector(dev_root, connectors) {
        return match state {
            I2cAccessState::DeviceExistsButPermissionDenied => denied(how),
            _ => found(state, how),
        };
    }

    let Some(device) = devices.iter().find(|device| open_both_ways(device).is_ok()) else {
        return denied(refusal(&devices[0]));
    };
    let how = format!("{} opens for reading and writing", device.display());
    if discovery.ddc_monitors.is_empty()
        && discovery.backends.ddcutil.status == BackendStatusKind::Ok
    {
        return found(
            I2cAccessState::DdcCiDisabledOrUnavailable,
            format!("{how}, and `ddcutil detect` reported no display"),
        );
    }
    let by_group = in_group
        && fs::metadata(device)
            .is_ok_and(|metadata| group_name(etc_group, metadata.gid()) == Some("i2c"));
    if by_group {
        found(I2cAccessState::AccessGrantedByI2cGroup, how)
    } else {
        found(I2cAccessState::AccessGrantedByUaccess, how)
    }
}

/// The fields `name:password:gid:members` of each `/etc/group` line.
#[cfg(unix)]
fn groups(etc_group: &str) -> impl Iterator<Item = [&str; 4]> {
    etc_group.lines().filter_map(|line| {
        let mut fields = line.split(':');
        Some([
            fields.next()?,
            fields.next()?,
            fields.next()?,
            fields.next()?,
        ])
    })
}

#[cfg(unix)]
fn group_name(etc_group: &str, gid: u32) -> Option<&str> {
    groups(etc_group)
        .find(|fields| fields[2].parse() == Ok(gid))
        .map(|fields| fields[0])
}

#[cfg(unix)]
fn lists_member(etc_group: &str, group: &str, user: &str) -> bool {
    !user.is_empty()
        && groups(etc_group)
            .any(|fields| fields[0] == group && fields[3].split(',').any(|member| member == user))
}

/// Added to the `video` group after this session started: adding again changes
/// nothing.
#[cfg(unix)]
pub(super) fn or_stale_video_session(
    check: CheckResult,
    session_groups: Option<&[String]>,
    etc_group: &str,
    user: &str,
) -> CheckResult {
    let stale = check.code == "SR-BACKLIGHT-PERMISSION-DENIED"
        && lists_member(etc_group, "video", user)
        && !session_groups.is_some_and(|groups| groups.iter().any(|group| group == "video"));
    if !stale {
        return check;
    }
    CheckResult::error(
        "SR-BACKLIGHT-SESSION-STALE",
        "You were added to the video group, but this session started before that.",
        check.found_by.unwrap_or_default(),
        "Log out and back in (or reboot)",
    )
}

/// `external` says a monitor is known to be connected, which makes a missing
/// module blocking.
#[cfg(unix)]
pub(super) fn i2c_check(
    (state, how): Finding<I2cAccessState>,
    external: bool,
    system: System,
) -> CheckResult {
    let fix = |code: ProblemCode| {
        system
            .fix_command(code)
            .unwrap_or_else(|| String::from("Run `ls -l /dev/i2c-*`"))
    };
    match state {
        I2cAccessState::NotNeeded => CheckResult::pass(
            "SR-I2C-NOT-NEEDED",
            "No external monitor is connected, so I2C access is not needed.",
        ),
        I2cAccessState::AccessGrantedByUaccess => CheckResult::pass(
            "SR-I2C-UACCESS-OK",
            "I2C read/write access is already granted without relying on the i2c group.",
        ),
        I2cAccessState::AccessGrantedByI2cGroup => {
            CheckResult::pass("SR-I2C-GROUP-OK", "I2C access is granted by the i2c group.")
        }
        I2cAccessState::I2cGroupConfiguredButSessionStale => CheckResult::error(
            "SR-I2C-SESSION-STALE",
            "You were added to the i2c group, but this session started before that.",
            how,
            "Log out and back in (or reboot)",
        ),
        I2cAccessState::DeviceExistsButPermissionDenied => CheckResult::error(
            "SR-I2C-PERMISSION-DENIED",
            "The monitor's I2C bus cannot be opened read/write, so its brightness cannot be set.",
            how,
            fix(ProblemCode::I2cPermissionDenied),
        ),
        I2cAccessState::I2cDevModuleMissing => {
            let message = "The i2c-dev module is not loaded, so monitors have no /dev/i2c bus.";
            let fix = fix(ProblemCode::I2cDevMissing);
            if external {
                CheckResult::error("SR-I2C-DEV-MISSING", message, how, fix)
            } else {
                CheckResult::warn("SR-I2C-DEV-MISSING", message, how, fix)
            }
        }
        I2cAccessState::NoRelevantI2cDevice => CheckResult::warn(
            "SR-I2C-NO-DEVICE",
            "i2c-dev is loaded but offers no bus here.",
            how,
            if system.container {
                fix(ProblemCode::I2cDevMissing)
            } else {
                String::from("Run `dmesg | grep -i i2c` to see why the GPU driver offers no bus")
            },
        ),
        I2cAccessState::DdcCiDisabledOrUnavailable => CheckResult::warn(
            "SR-DDC-CI-UNAVAILABLE",
            "I2C access works, but no monitor answers over DDC/CI.",
            how,
            "Enable DDC/CI in the monitor's on-screen menu (docks and adapters may block it), \
             then run `ddcutil detect`",
        ),
        I2cAccessState::Unknown => CheckResult::warn(
            "SR-I2C-UNKNOWN",
            "I2C access could not be classified.",
            how,
            "Run `ls -l /dev/i2c-*`",
        ),
    }
}

/// `logind` is the answer of a read-only logind call for the panel, where
/// this process could make one.
#[cfg(unix)]
pub(super) fn classify_backlight(
    device: Option<&BacklightDeviceDiscovery>,
    internal_panel: bool,
    session_groups: Option<&[String]>,
    logind: Option<Result<(), String>>,
) -> Finding<BacklightAccessState> {
    let Some(device) = device else {
        return if internal_panel {
            (
                BacklightAccessState::NoBacklightDevice,
                String::from("an internal panel is connected but /sys/class/backlight is empty"),
            )
        } else {
            (
                BacklightAccessState::NoInternalPanel,
                String::from("/sys/class/backlight is empty"),
            )
        };
    };
    let brightness = Path::new(&device.sysfs_path).join("brightness");
    let written = OpenOptions::new().write(true).open(&brightness);
    match (written, logind) {
        (_, Some(Ok(()))) => (
            BacklightAccessState::Logind,
            String::from("logind answers for this session"),
        ),
        (Ok(_), _) => {
            let video =
                session_groups.is_some_and(|groups| groups.iter().any(|group| group == "video"));
            (
                if video {
                    BacklightAccessState::VideoGroupAccess
                } else {
                    BacklightAccessState::SysfsWritable
                },
                format!("{} is writable", brightness.display()),
            )
        }
        (Err(error), logind) => {
            let logind = logind
                .and_then(Result::err)
                .unwrap_or_else(|| String::from("logind was not asked"));
            (
                BacklightAccessState::PermissionDenied,
                format!(
                    "opening {} for writing failed: {error}; {logind}",
                    brightness.display()
                ),
            )
        }
    }
}

#[cfg(unix)]
pub(super) fn backlight_check(
    (state, how): Finding<BacklightAccessState>,
    system: System,
) -> CheckResult {
    match state {
        BacklightAccessState::NoInternalPanel => CheckResult::pass(
            "SR-BACKLIGHT-NONE",
            "There is no internal panel backlight to control.",
        ),
        BacklightAccessState::SysfsWritable => CheckResult::pass(
            "SR-BACKLIGHT-SYSFS-OK",
            "The panel's backlight file is writable.",
        ),
        BacklightAccessState::VideoGroupAccess => CheckResult::pass(
            "SR-BACKLIGHT-VIDEO-OK",
            "The panel's backlight file is writable through the video group.",
        ),
        BacklightAccessState::Logind => CheckResult::pass(
            "SR-BACKLIGHT-LOGIND-OK",
            "logind sets the panel's backlight for this session.",
        ),
        BacklightAccessState::PermissionDenied => CheckResult::error(
            "SR-BACKLIGHT-PERMISSION-DENIED",
            "Neither logind nor the backlight file lets this session set the panel.",
            how,
            system
                .fix_command(ProblemCode::BacklightNotWritable)
                .unwrap_or_else(|| String::from("Run `ls -l /sys/class/backlight/*/brightness`")),
        ),
        BacklightAccessState::NoBacklightDevice => CheckResult::warn(
            "SR-BACKLIGHT-UNAVAILABLE",
            "The internal panel has no backlight device, so it cannot be dimmed.",
            how,
            "Boot with the kernel parameter acpi_backlight=native",
        ),
    }
}
