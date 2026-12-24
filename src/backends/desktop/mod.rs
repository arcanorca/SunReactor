//! The daemon's link to whoever else cares about brightness: logind on the
//! system bus, which can write a panel, and the desktop on the session bus,
//! which is told what was written and says what the user changed.
//! `docs/DESKTOPS.md` says why.
//!
//! Nothing here is required: no session bus, no desktop service or no logind
//! is a normal state, and is tried again at the next use.

mod kde;
mod logind;

#[cfg(test)]
pub(crate) mod testkit;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant};

use futures_lite::StreamExt;
use serde::de::DeserializeOwned;
use zbus::zvariant::{DynamicType, Type};

use super::{BackendKind, ProcessRunner};
use crate::config::MonitorConfig;
pub(crate) use kde::Mirror;

/// Deadline for connecting to a bus and for every method call.
const CALL_TIMEOUT: Duration = Duration::from_secs(2);
/// How often the change listener looks for a missing session bus.
const LISTEN_RETRY: Duration = Duration::from_secs(30);
/// Time a desktop gets to write the panel after announcing a user change.
const GNOME_SETTLE: Duration = Duration::from_millis(500);
/// Context sent with our own writes, so their change signal is not a "user".
const OWN_CONTEXT: &str = "sunreactor";

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CallError {
    /// The bus or service hung: stay away from it for a while.
    Timeout,
    /// The service answered with an error, or is not there.
    Refused(String),
    /// No bus, or the connection broke.
    Failed(String),
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Timeout => f.write_str("no answer in time"),
            Self::Refused(message) | Self::Failed(message) => f.write_str(message),
        }
    }
}

fn with_deadline<T>(
    timeout: Duration,
    operation: impl Future<Output = zbus::Result<T>>,
) -> Result<T, CallError> {
    zbus::block_on(futures_lite::future::or(
        async {
            operation.await.map_err(|error| match error {
                zbus::Error::MethodError(..) => CallError::Refused(error.to_string()),
                _ => CallError::Failed(error.to_string()),
            })
        },
        async {
            async_io::Timer::after(timeout).await;
            Err(CallError::Timeout)
        },
    ))
}

enum Address {
    Session,
    System,
    #[cfg(test)]
    At(String),
}

/// A lazily opened, reused bus connection.
struct Bus {
    address: Address,
    timeout: Duration,
    connection: Mutex<Option<zbus::Connection>>,
}

impl Bus {
    fn new(address: Address) -> Self {
        Self {
            address,
            timeout: CALL_TIMEOUT,
            connection: Mutex::new(None),
        }
    }

    fn connection(&self) -> Result<zbus::Connection, CallError> {
        let mut slot = lock(&self.connection);
        if let Some(connection) = slot.as_ref() {
            return Ok(connection.clone());
        }
        let connection = with_deadline(self.timeout, async {
            let builder = match &self.address {
                Address::Session => zbus::connection::Builder::session()?,
                Address::System => zbus::connection::Builder::system()?,
                #[cfg(test)]
                Address::At(address) => zbus::connection::Builder::address(address.as_str())?,
            };
            builder.build().await
        })?;
        *slot = Some(connection.clone());
        Ok(connection)
    }

    fn call<B, R>(
        &self,
        destination: &str,
        path: &str,
        interface: &str,
        member: &str,
        body: &B,
    ) -> Result<R, CallError>
    where
        B: serde::Serialize + DynamicType,
        R: DeserializeOwned + Type,
    {
        let connection = self.connection()?;
        let result = with_deadline(self.timeout, async {
            connection
                .call_method(Some(destination), path, Some(interface), member, body)
                .await?
                .body()
                .deserialize::<R>()
        });
        if matches!(result, Err(CallError::Timeout | CallError::Failed(_))) {
            // A restarted bus must not leave a dead connection behind.
            *lock(&self.connection) = None;
        }
        result
    }
}

/// Why a path cannot serve a monitor now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Unavailable {
    pub(crate) why: String,
    /// Writes that may have reached the hardware.
    pub(crate) attempts: u8,
}

impl Unavailable {
    fn new(why: impl Into<String>) -> Self {
        Self {
            why: why.into(),
            attempts: 0,
        }
    }
}

/// Which path wrote a monitor, and why a better one was passed over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PathReport {
    pub(crate) path: &'static str,
    pub(crate) why: String,
}

/// The hardware write the desktop was last told about, as
/// `(percent, epoch_s)`, and how that went.
struct Told {
    write: (u8, u64),
    mirror: Option<Mirror>,
}

/// A brightness change announced by a desktop.
#[derive(Debug, Default)]
struct Announced {
    /// KDE display object name to its latest raw value.
    kde: BTreeMap<String, i32>,
    gnome: Option<Instant>,
}

pub(crate) struct Link {
    session: Bus,
    system: Bus,
    drm_root: PathBuf,
    backlight_root: PathBuf,
    /// `$XDG_RUNTIME_DIR` and `$WAYLAND_DISPLAY` of this process.
    runtime_dir: Option<PathBuf>,
    wayland_display: Option<String>,
    /// Writes older than this belong to an earlier process and are not told:
    /// the monitor may have moved since.
    since_epoch_s: u64,
    kde_paused_until: Mutex<Option<Instant>>,
    reports: Mutex<BTreeMap<String, PathReport>>,
    told: Mutex<BTreeMap<String, Told>>,
    announced: Mutex<Announced>,
}

static DAEMON_LINK: OnceLock<Arc<Link>> = OnceLock::new();

/// Connects the daemon to the desktop and logind paths and starts listening for
/// the user's own brightness changes. Without this call only the direct paths
/// (sysfs, brightnessctl, ddcutil) exist.
pub fn start() {
    let link = DAEMON_LINK.get_or_init(|| Arc::new(Link::from_environment()));
    listen(Arc::downgrade(link));
}

/// Like [`start`] without the listener, for one-off diagnostics.
pub(crate) fn connect() {
    DAEMON_LINK.get_or_init(|| Arc::new(Link::from_environment()));
}

#[cfg(test)]
thread_local! {
    static TEST_LINK: std::cell::Cell<Option<&'static Link>> = const { std::cell::Cell::new(None) };
}

/// Gives this thread's [`link`] a mock desktop.
#[cfg(test)]
pub(crate) fn use_link_for_test(link: Option<&'static Link>) {
    TEST_LINK.set(link);
}

pub(crate) fn link() -> Option<&'static Link> {
    #[cfg(test)]
    if let Some(link) = TEST_LINK.get() {
        return Some(link);
    }
    DAEMON_LINK.get().map(Arc::as_ref)
}

impl Link {
    fn from_environment() -> Self {
        Self::new(
            Bus::new(Address::Session),
            Bus::new(Address::System),
            PathBuf::from("/sys/class/drm"),
            PathBuf::from("/sys/class/backlight"),
        )
    }

    fn new(session: Bus, system: Bus, drm_root: PathBuf, backlight_root: PathBuf) -> Self {
        let value = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
        Self {
            session,
            system,
            drm_root,
            backlight_root,
            runtime_dir: crate::paths::xdg_path(value("XDG_RUNTIME_DIR")),
            wayland_display: value("WAYLAND_DISPLAY"),
            since_epoch_s: crate::state::current_epoch_s(),
            kde_paused_until: Mutex::default(),
            reports: Mutex::default(),
            told: Mutex::default(),
            announced: Mutex::default(),
        }
    }

    /// Records the path in use and logs it when it changes.
    pub(crate) fn report(&self, monitor: &MonitorConfig, path: &'static str, why: String) {
        let report = PathReport { path, why };
        let mut reports = lock(&self.reports);
        if reports.get(&monitor.logical_id) != Some(&report) {
            tracing::info!(
                logical_id = %monitor.logical_id,
                path = report.path,
                why = %report.why,
                "brightness_path_selected"
            );
            reports.insert(monitor.logical_id.clone(), report);
        }
    }

    pub(crate) fn path_of(&self, logical_id: &str) -> Option<PathReport> {
        lock(&self.reports).get(logical_id).cloned()
    }

    pub(crate) fn mirror_of(&self, logical_id: &str) -> Option<Mirror> {
        lock(&self.told).get(logical_id)?.mirror.clone()
    }

    /// Tells the desktop about hardware writes it has not heard of.
    /// `last_write` gives a monitor's latest `(percent, epoch_s)`, or `None`
    /// to leave it alone. A pinned monitor is never mirrored.
    pub(crate) fn sync(
        &self,
        runner: &dyn ProcessRunner,
        monitors: &[MonitorConfig],
        last_write: impl Fn(&str) -> Option<(u8, u64)>,
    ) {
        let due: Vec<_> = {
            let told = lock(&self.told);
            monitors
                .iter()
                .filter(|monitor| monitor.enabled && monitor.control_path.is_none())
                .filter_map(|monitor| {
                    let write = last_write(&monitor.logical_id)?;
                    let news = write.1 >= self.since_epoch_s
                        && told.get(&monitor.logical_id).map(|told| told.write) != Some(write);
                    news.then_some((monitor, write))
                })
                .collect()
        };
        if due.is_empty() {
            return;
        }
        let pass = kde::Pass::open(self, runner);
        for (monitor, write) in due {
            let mirror = pass.as_ref().map(|pass| pass.tell(monitor, write.0));
            let before = lock(&self.told)
                .insert(
                    monitor.logical_id.clone(),
                    Told {
                        write,
                        mirror: mirror.clone(),
                    },
                )
                .and_then(|told| told.mirror);
            if mirror != before {
                tracing::info!(
                    logical_id = %monitor.logical_id,
                    kde = ?mirror,
                    "desktop_brightness_state"
                );
            }
        }
    }

    /// Where the desktop stands with `monitor`, without writing anything.
    pub(crate) fn inspect(
        &self,
        runner: &dyn ProcessRunner,
        monitor: &MonitorConfig,
    ) -> Option<Mirror> {
        monitor.control_path.is_none().then_some(())?;
        Some(kde::Pass::open(self, runner)?.inspect(monitor))
    }

    /// When a change announced without its value is ready to be read.
    pub(crate) fn settles_at(&self) -> Option<Instant> {
        lock(&self.announced).gnome.map(|at| at + GNOME_SETTLE)
    }

    /// Changes the user made in the desktop since the last call, as
    /// `(logical_id, percent)`.
    pub(crate) fn take_user_changes(
        &self,
        runner: &dyn ProcessRunner,
        monitors: &[MonitorConfig],
    ) -> Vec<(String, u8)> {
        let (kde, gnome) = {
            let mut announced = lock(&self.announced);
            let gnome = announced
                .gnome
                .take_if(|at| at.elapsed() >= GNOME_SETTLE)
                .is_some();
            (std::mem::take(&mut announced.kde), gnome)
        };
        if kde.is_empty() && !gnome {
            return Vec::new();
        }
        let pass = (!kde.is_empty())
            .then(|| kde::Pass::open(self, runner))
            .flatten();
        let mut changes = Vec::new();
        for monitor in monitors.iter().filter(|monitor| monitor.enabled) {
            // KDE's slider is this monitor's brightness only where it is in step.
            if self.mirror_of(&monitor.logical_id) == Some(Mirror::InStep) {
                if let Some(percent) = pass
                    .as_ref()
                    .and_then(|pass| pass.announced_percent(monitor, &kde))
                {
                    changes.push((monitor.logical_id.clone(), percent));
                }
            }
            // GNOME announces no value: read the panel it wrote.
            if gnome
                && monitor.backend == BackendKind::Backlight
                && self.path_of(&monitor.logical_id).is_some()
            {
                if let Ok(observed) =
                    super::backlight::read_with_roots(monitor, &self.drm_root, &self.backlight_root)
                {
                    changes.push((monitor.logical_id.clone(), observed.percent));
                }
            }
        }
        changes
    }

    fn note_signal(&self, message: &zbus::Message) {
        let header = message.header();
        match header.interface().map(zbus::names::InterfaceName::as_str) {
            Some(kde::INTERFACE) => {
                if let Ok((display, value, sender, context)) =
                    message
                        .body()
                        .deserialize::<(String, i32, String, String)>()
                {
                    let own = self
                        .session
                        .connection()
                        .ok()
                        .and_then(|bus| bus.unique_name().map(ToString::to_string));
                    if kde::is_user_change(&sender, &context, own.as_deref()) {
                        lock(&self.announced).kde.insert(display, value);
                    }
                }
            }
            // gnome-shell emits this for its slider and keys only.
            Some("org.gnome.Shell.Brightness") => {
                lock(&self.announced).gnome = Some(Instant::now());
            }
            _ => {}
        }
    }
}

/// Follows both desktops' change signals until the link is dropped.
fn listen(link: Weak<Link>) {
    let spawned = std::thread::Builder::new()
        .name(String::from("desktop-brightness"))
        .spawn(move || loop {
            let Some(strong) = link.upgrade() else { return };
            let connection = strong.session.connection();
            drop(strong);
            if let Ok(connection) = connection {
                follow(&connection, &link);
                if let Some(strong) = link.upgrade() {
                    *lock(&strong.session.connection) = None;
                }
            }
            if link.strong_count() == 0 {
                return;
            }
            std::thread::sleep(LISTEN_RETRY);
        });
    if let Err(error) = spawned {
        tracing::warn!(error = %error, "desktop_brightness_listener_not_started");
    }
}

fn follow(connection: &zbus::Connection, link: &Weak<Link>) {
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .member("BrightnessChanged")
        .map(zbus::match_rule::Builder::build);
    let Ok(rule) = rule else { return };
    let Ok(mut signals) = with_deadline(
        CALL_TIMEOUT,
        zbus::MessageStream::for_match_rule(rule, connection, Some(64)),
    ) else {
        return;
    };
    while let Some(Ok(message)) = zbus::block_on(signals.next()) {
        let Some(link) = link.upgrade() else { return };
        link.note_signal(&message);
        crate::runtime::waker::wake_loop();
    }
}
