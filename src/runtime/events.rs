//! Linux lifecycle/display event sources.
//!
//! Event listeners only enqueue recovery hints. They never inspect hardware or
//! call an apply backend. The runtime owns debounce, observation, and writes.

use crate::runtime::presence::Session;
#[cfg(target_os = "linux")]
use crate::runtime::waker::wait_readable;
use crate::runtime::waker::wake_loop;
#[cfg(target_os = "linux")]
use std::os::fd::AsRawFd;
#[cfg(target_os = "linux")]
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;
#[cfg(target_os = "linux")]
use std::time::Instant;

#[cfg(target_os = "linux")]
const LOGIND_SETUP_TIMEOUT: Duration = Duration::from_millis(250);
#[cfg(target_os = "linux")]
const LISTENER_RETRY_DELAY: Duration = Duration::from_secs(5);
#[cfg(target_os = "linux")]
const LOGIND_RETRY_MAX_DELAY: Duration = Duration::from_mins(5);
/// The seat is read when logind announces a change, and this often in case it
/// did not.
#[cfg(target_os = "linux")]
const SESSION_REFRESH_INTERVAL: Duration = Duration::from_mins(1);
/// Older logind versions do not announce `LidClosed`: a machine with a lid asks.
#[cfg(target_os = "linux")]
const LID_POLL_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayRecoveryReason {
    DrmHotplug,
    DrmConnectorChange,
    Resume,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayRecoveryRequest {
    pub reason: DisplayRecoveryReason,
}

#[derive(Debug, Default)]
struct PendingRequest {
    request: Mutex<Option<DisplayRecoveryRequest>>,
    /// The latest logind state; default while logind cannot be reached.
    session: Mutex<Session>,
}

impl PendingRequest {
    #[cfg(target_os = "linux")]
    fn update_session(&self, update: impl FnOnce(&mut Session)) {
        if let Ok(mut session) = self.session.lock() {
            let before = *session;
            update(&mut session);
            if *session != before {
                wake_loop();
            }
        }
    }

    fn take(&self) -> Option<DisplayRecoveryRequest> {
        self.request
            .lock()
            .ok()
            .and_then(|mut pending| pending.take())
    }
}

#[derive(Debug)]
pub struct DisplayEventSources {
    pending: Arc<PendingRequest>,
    /// Dropped to end the listeners, which wait on its other end.
    #[cfg(target_os = "linux")]
    stop: Option<UnixStream>,
    handles: Vec<JoinHandle<()>>,
}

impl DisplayEventSources {
    pub fn spawn() -> Self {
        let pending = Arc::new(PendingRequest::default());
        #[allow(unused_mut)]
        let mut handles = Vec::new();

        #[cfg(target_os = "linux")]
        let stop = UnixStream::pair()
            .map(|(stop, stopped)| {
                handles.extend(spawn_listener("drm", &pending, &stopped, drm_listener));
                handles.extend(spawn_listener(
                    "logind",
                    &pending,
                    &stopped,
                    logind_listener,
                ));
                stop
            })
            .map_err(|error| tracing::warn!(error = %error, "display_event_listeners_unavailable"))
            .ok();

        Self {
            pending,
            #[cfg(target_os = "linux")]
            stop,
            handles,
        }
    }

    pub fn drain(&self) -> Option<DisplayRecoveryRequest> {
        self.pending.take()
    }

    pub(crate) fn session(&self) -> Session {
        self.pending
            .session
            .lock()
            .map(|session| *session)
            .unwrap_or_default()
    }
}

impl Drop for DisplayEventSources {
    fn drop(&mut self) {
        #[cfg(target_os = "linux")]
        drop(self.stop.take());
        for handle in self.handles.drain(..) {
            let _ = handle.join();
        }
    }
}

#[cfg(target_os = "linux")]
fn spawn_listener(
    name: &'static str,
    pending: &Arc<PendingRequest>,
    stopped: &UnixStream,
    listen: fn(&PendingRequest, &UnixStream),
) -> Option<JoinHandle<()>> {
    let pending = Arc::clone(pending);
    let spawned = stopped.try_clone().and_then(|stopped| {
        thread::Builder::new()
            .name(format!("sunreactor-{name}-events"))
            .spawn(move || listen(&pending, &stopped))
    });
    match &spawned {
        Ok(_) => tracing::info!(source = name, "event_listener_started"),
        Err(error) => tracing::warn!(source = name, error = %error, "event_listener_unavailable"),
    }
    spawned.ok()
}

/// Whether the listeners are told to stop within `timeout`.
#[cfg(target_os = "linux")]
fn stops_within(stopped: &UnixStream, timeout: Duration) -> bool {
    let [stop] = wait_readable([stopped.as_raw_fd()], Some(timeout));
    stop
}

fn send_request(pending: &PendingRequest, reason: DisplayRecoveryReason) {
    let replaced = pending
        .request
        .lock()
        .ok()
        .and_then(|mut slot| slot.replace(DisplayRecoveryRequest { reason }));
    if replaced.is_some() {
        tracing::debug!(?reason, "display_recovery_request_coalesced");
    } else {
        tracing::debug!(?reason, "display_recovery_requested");
    }
    wake_loop();
}

#[cfg(target_os = "linux")]
fn drm_listener(pending: &PendingRequest, stopped: &UnixStream) {
    loop {
        match drm_listener_once(pending, stopped) {
            Ok(()) => return,
            Err(error) => tracing::warn!(error = %error, "drm_event_listener_unavailable"),
        }
        if stops_within(stopped, LISTENER_RETRY_DELAY) {
            return;
        }
    }
}

#[cfg(target_os = "linux")]
fn drm_listener_once(pending: &PendingRequest, stopped: &UnixStream) -> std::io::Result<()> {
    use std::mem::size_of;

    // SAFETY: socket() takes only integer constants; the returned fd is checked and then owned by `CloseFd`.
    let fd = unsafe {
        libc::socket(
            libc::AF_NETLINK,
            libc::SOCK_DGRAM | libc::SOCK_CLOEXEC,
            libc::NETLINK_KOBJECT_UEVENT,
        )
    };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let close_fd = CloseFd(fd);

    // SAFETY: sockaddr_nl is plain-old-data for which the all-zero bit pattern is valid.
    let mut address: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
    address.nl_family = libc::AF_NETLINK as u16;
    address.nl_pid = 0;
    address.nl_groups = 1;
    // SAFETY: `address` is a valid sockaddr_nl and the length passed equals its size; the fd is open.
    let bind_result = unsafe {
        libc::bind(
            close_fd.0,
            (&raw const address).cast(),
            size_of::<libc::sockaddr_nl>() as libc::socklen_t,
        )
    };
    if bind_result < 0 {
        return Err(std::io::Error::last_os_error());
    }

    let mut buffer = [0_u8; 4096];
    loop {
        let [uevent, stop] = wait_readable([close_fd.0, stopped.as_raw_fd()], None);
        if stop {
            return Ok(());
        }
        if !uevent {
            continue;
        }
        // SAFETY: the pointer and length describe the writable local `buffer`; the fd is open.
        let length = unsafe {
            libc::recv(
                close_fd.0,
                buffer.as_mut_ptr().cast(),
                buffer.len(),
                libc::MSG_DONTWAIT,
            )
        };
        if length < 0 {
            let error = std::io::Error::last_os_error();
            if matches!(
                error.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
            ) {
                continue;
            }
            return Err(error);
        }
        if let Some(reason) = classify_uevent(&buffer[..length as usize]) {
            tracing::info!(
                reason = ?reason,
                connector = connector_id(&buffer[..length as usize]).unwrap_or_else(|| String::from("unknown")),
                "drm_event_classified"
            );
            send_request(pending, reason);
        }
    }
}

#[cfg(target_os = "linux")]
struct CloseFd(std::os::fd::RawFd);

#[cfg(target_os = "linux")]
impl Drop for CloseFd {
    fn drop(&mut self) {
        // SAFETY: `self.0` is a descriptor owned exclusively by this guard and closed exactly once here.
        unsafe {
            libc::close(self.0);
        }
    }
}

#[cfg(target_os = "linux")]
fn classify_uevent(payload: &[u8]) -> Option<DisplayRecoveryReason> {
    let fields = payload
        .split(|byte| *byte == 0)
        .filter_map(|field| std::str::from_utf8(field).ok());
    let mut drm_connector = false;
    let mut drm_minor_hotplug = false;
    let mut hotplug = false;
    let mut connector_id = false;
    let mut change = false;
    for field in fields {
        if field == "DEVTYPE=drm_connector" {
            drm_connector = true;
        } else if field == "DEVTYPE=drm_minor" {
            drm_minor_hotplug = true;
        } else if field == "HOTPLUG=1" {
            hotplug = true;
        } else if field
            .strip_prefix("CONNECTOR=")
            .is_some_and(|value| !value.is_empty())
        {
            connector_id = true;
        } else if field.starts_with("change@/devices/")
            && field.contains("/drm/")
            && field
                .rsplit('/')
                .next()
                .is_some_and(|name| name.contains('-'))
        {
            change = true;
        }
    }
    if (drm_connector || (drm_minor_hotplug && connector_id)) && hotplug {
        Some(DisplayRecoveryReason::DrmHotplug)
    } else if drm_connector && change {
        Some(DisplayRecoveryReason::DrmConnectorChange)
    } else {
        None
    }
}

#[cfg(target_os = "linux")]
fn connector_id(payload: &[u8]) -> Option<String> {
    payload
        .split(|byte| *byte == 0)
        .filter_map(|field| std::str::from_utf8(field).ok())
        .find_map(|field| {
            field
                .strip_prefix("CONNECTOR=")
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
        })
}

#[cfg(target_os = "linux")]
fn logind_listener(pending: &PendingRequest, stopped: &UnixStream) {
    let mut retry_delay = LISTENER_RETRY_DELAY;
    let mut unavailable_logged = false;
    loop {
        match zbus::block_on(logind_listener_async(pending, stopped)) {
            Ok(()) => return,
            Err(error) => {
                // A stale "asleep" must not stop brightness control.
                pending.update_session(|session| *session = Session::default());
                if unavailable_logged {
                    tracing::debug!(error = %error, "logind_event_listener_unavailable");
                } else {
                    tracing::warn!(error = %error, "logind_event_listener_unavailable");
                    unavailable_logged = true;
                }
            }
        }
        if stops_within(stopped, retry_delay) {
            return;
        }
        retry_delay = next_logind_retry_delay(retry_delay);
    }
}

#[cfg(target_os = "linux")]
fn next_logind_retry_delay(current: Duration) -> Duration {
    current
        .checked_mul(2)
        .unwrap_or(LOGIND_RETRY_MAX_DELAY)
        .min(LOGIND_RETRY_MAX_DELAY)
}

/// What ended the listener's wait.
#[cfg(target_os = "linux")]
enum Heard {
    Stop,
    /// `PrepareForSleep`, or `None` when the connection is gone.
    Sleep(Option<zbus::Message>),
    /// A logind property changed, or `None` when the connection is gone.
    Change(Option<()>),
    Time,
}

#[cfg(target_os = "linux")]
async fn logind_listener_async(
    pending: &PendingRequest,
    stopped: &UnixStream,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let connection = bounded_setup(zbus::Connection::system())
        .await
        .ok_or("logind system-bus connection timed out")??;
    // The kernel's lid button says whether there is a lid, without privileges.
    let has_lid = std::path::Path::new("/proc/acpi/button/lid").exists();
    follow_logind(&connection, pending, stopped, has_lid).await
}

#[cfg(target_os = "linux")]
async fn follow_logind(
    connection: &zbus::Connection,
    pending: &PendingRequest,
    stopped: &UnixStream,
    has_lid: bool,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use futures_lite::{future, StreamExt};
    use zbus::{MatchRule, MessageStream, Proxy};

    let stopped = async_io::Async::new(stopped.try_clone()?)?;
    let manager = bounded_setup(Proxy::new(
        connection,
        "org.freedesktop.login1",
        "/org/freedesktop/login1",
        "org.freedesktop.login1.Manager",
    ))
    .await
    .ok_or("logind proxy setup timed out")??;
    let mut sleeps = bounded_setup(manager.receive_signal("PrepareForSleep"))
        .await
        .ok_or("logind signal subscription timed out")??;
    let rule = MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface("org.freedesktop.DBus.Properties")?
        .member("PropertiesChanged")?
        .path_namespace("/org/freedesktop/login1")?
        .build();
    let mut changes = bounded_setup(MessageStream::for_match_rule(rule, connection, Some(64)))
        .await
        .ok_or("logind change subscription timed out")??;

    let wait = if has_lid {
        LID_POLL_INTERVAL
    } else {
        SESSION_REFRESH_INTERVAL
    };
    let mut sleeping = false;
    let mut read_all_at: Option<Instant> = None;
    loop {
        if read_all_at.is_none_or(|at| at.elapsed() >= SESSION_REFRESH_INTERVAL) {
            read_all_at = Some(Instant::now());
            if let Some(Ok(session)) = bounded_setup(read_session(connection)).await {
                pending.update_session(|current| *current = session);
            }
        } else if has_lid {
            if let Some(Ok(closed)) = bounded_setup(read_lid(connection)).await {
                pending.update_session(|current| current.lid_closed = closed);
            }
        }
        let stop = async {
            let _ = stopped.readable().await;
            Heard::Stop
        };
        let sleep = async { Heard::Sleep(sleeps.next().await) };
        let change = async { Heard::Change(changes.next().await.map(drop)) };
        let time = async {
            async_io::Timer::after(wait).await;
            Heard::Time
        };
        match future::or(stop, future::or(sleep, future::or(change, time))).await {
            Heard::Stop => return Ok(()),
            Heard::Time => {}
            Heard::Change(change) => {
                change.ok_or("logind connection closed")?;
                // One read answers a burst of announcements.
                while let Some(Some(_)) = future::poll_once(changes.next()).await {}
                read_all_at = None;
            }
            Heard::Sleep(message) => {
                let message = message.ok_or("logind connection closed")?;
                let (start,) = message.body().deserialize::<(bool,)>()?;
                pending.update_session(|session| session.sleeping = start);
                if start {
                    sleeping = true;
                } else if sleeping {
                    sleeping = false;
                    send_request(pending, DisplayRecoveryReason::Resume);
                }
                read_all_at = None;
            }
        }
    }
}

#[cfg(target_os = "linux")]
async fn read_lid(connection: &zbus::Connection) -> zbus::Result<bool> {
    logind_proxy(connection, "/org/freedesktop/login1", "Manager")
        .await?
        .get_property("LidClosed")
        .await
}

/// Reads the seat state: the manager's sleep and lid flags, and the lock, idle
/// and foreground flags of the user's display session. Nothing here needs
/// privileges. Uncached: not every logind announces a change of `LidClosed`.
#[cfg(target_os = "linux")]
async fn read_session(connection: &zbus::Connection) -> zbus::Result<Session> {
    let manager = logind_proxy(connection, "/org/freedesktop/login1", "Manager").await?;
    let mut session = Session {
        sleeping: manager.get_property("PreparingForSleep").await?,
        // Absent on logind versions and machines without a lid switch.
        lid_closed: manager.get_property("LidClosed").await.unwrap_or(false),
        ..Session::default()
    };
    let user = logind_proxy(connection, "/org/freedesktop/login1/user/self", "User").await?;
    let (_, path): (String, zbus::zvariant::OwnedObjectPath) = user.get_property("Display").await?;
    // "/" means the user has no graphical or console session.
    if path.as_str() == "/" {
        return Ok(session);
    }
    let display = logind_proxy(connection, path.as_str(), "Session").await?;
    let kind: String = display.get_property("Type").await?;
    session.locked = display.get_property("LockedHint").await?;
    session.inactive = !display.get_property::<bool>("Active").await?;
    // A console's idle hint follows its tty's access time, which says nothing
    // about a compositor started from it.
    session.idle = matches!(kind.as_str(), "wayland" | "x11" | "mir")
        && display.get_property("IdleHint").await?;
    Ok(session)
}

#[cfg(target_os = "linux")]
async fn logind_proxy<'a>(
    connection: &zbus::Connection,
    path: &'a str,
    interface: &str,
) -> zbus::Result<zbus::Proxy<'a>> {
    zbus::proxy::Builder::new(connection)
        .destination("org.freedesktop.login1")?
        .path(path)?
        .interface(format!("org.freedesktop.login1.{interface}"))?
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
}

#[cfg(target_os = "linux")]
async fn bounded_setup<F, T, E>(operation: F) -> Option<Result<T, E>>
where
    F: std::future::Future<Output = Result<T, E>>,
{
    futures_lite::future::or(async { Some(operation.await) }, async {
        async_io::Timer::after(LOGIND_SETUP_TIMEOUT).await;
        None
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn logind_retry_delay_doubles_and_caps() {
        let mut delay = LISTENER_RETRY_DELAY;
        let expected = [10, 20, 40, 80, 160, 300, 300];
        for seconds in expected {
            delay = next_logind_retry_delay(delay);
            assert_eq!(delay, Duration::from_secs(seconds));
        }
    }

    #[test]
    fn queue_drain_coalesces_burst_to_newest_request() {
        let pending = PendingRequest::default();
        send_request(&pending, DisplayRecoveryReason::DrmHotplug);
        send_request(&pending, DisplayRecoveryReason::DrmConnectorChange);
        send_request(&pending, DisplayRecoveryReason::Resume);
        assert_eq!(
            pending.take().map(|request| request.reason),
            Some(DisplayRecoveryReason::Resume)
        );
    }

    #[test]
    fn queue_replaces_stale_request_without_blocking() {
        let pending = PendingRequest::default();
        send_request(&pending, DisplayRecoveryReason::DrmHotplug);
        send_request(&pending, DisplayRecoveryReason::Resume);
        assert_eq!(
            pending.take().map(|request| request.reason),
            Some(DisplayRecoveryReason::Resume)
        );
        assert_eq!(pending.take(), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn drm_filter_ignores_unrelated_uevents() {
        assert_eq!(
            classify_uevent(b"add@/devices/foo\0DEVTYPE=usb_device\0"),
            None
        );
        assert_eq!(
            classify_uevent(b"change@/devices/pci/drm/card0\0DEVTYPE=drm_connector\0"),
            None
        );
        // Neither a hotplug nor a change of a connector.
        assert_eq!(
            classify_uevent(b"add@/devices/pci/drm/card0-DP-1\0DEVTYPE=drm_connector\0"),
            None
        );
        assert_eq!(
            classify_uevent(b"change@/devices/pci/drm/card0-DP-1\0"),
            None
        );
        assert_eq!(
            classify_uevent(b"change@/devices/pci/drm/card0-DP-1\0DEVTYPE=drm_connector\0"),
            Some(DisplayRecoveryReason::DrmConnectorChange)
        );
        assert_eq!(
            connector_id(b"change\0CONNECTOR=\0CONNECTOR=511\0").as_deref(),
            Some("511")
        );
        assert_eq!(connector_id(b"change\0CONNECTOR=\0HOTPLUG=1\0"), None);
        assert_eq!(
            classify_uevent(
                b"change@/devices/pci/drm/card0-DP-1\0DEVTYPE=drm_connector\0HOTPLUG=1\0"
            ),
            Some(DisplayRecoveryReason::DrmHotplug)
        );
        assert_eq!(
            classify_uevent(
                b"change@/devices/pci/drm/card1\0DEVTYPE=drm_minor\0HOTPLUG=1\0CONNECTOR=511\0"
            ),
            Some(DisplayRecoveryReason::DrmHotplug)
        );
    }

    // D-Bus methods take `&self` whether or not the mock has state to read.
    #[cfg(target_os = "linux")]
    #[allow(clippy::unused_self)]
    mod logind_bus {
        use super::*;
        use crate::backends::desktop::testkit::PrivateBus;
        use std::sync::atomic::{AtomicBool, Ordering};

        /// The lid, and whether a sleep is being prepared.
        struct Manager(Arc<AtomicBool>, Arc<AtomicBool>);

        #[zbus::interface(name = "org.freedesktop.login1.Manager")]
        impl Manager {
            #[zbus(property)]
            fn preparing_for_sleep(&self) -> bool {
                self.1.load(Ordering::Acquire)
            }
            #[zbus(property)]
            fn lid_closed(&self) -> bool {
                self.0.load(Ordering::Acquire)
            }
            #[zbus(signal)]
            async fn prepare_for_sleep(
                emitter: &zbus::object_server::SignalEmitter<'_>,
                start: bool,
            ) -> zbus::Result<()>;
        }

        struct User;

        #[zbus::interface(name = "org.freedesktop.login1.User")]
        impl User {
            /// No session: the manager's flags are all there is.
            #[zbus(property)]
            fn display(&self) -> (String, zbus::zvariant::OwnedObjectPath) {
                let none = zbus::zvariant::ObjectPath::from_static_str_unchecked("/");
                (String::new(), none.into())
            }
        }

        fn seat(pending: &PendingRequest) -> Session {
            *pending.session.lock().unwrap()
        }

        fn soon(what: impl Fn() -> bool) -> bool {
            let started = Instant::now();
            while !what() {
                if started.elapsed() > Duration::from_secs(5) {
                    return false;
                }
                thread::sleep(Duration::from_millis(5));
            }
            true
        }

        #[test]
        fn the_lid_and_a_sleep_under_way_are_read_from_logind() {
            let Some(bus) = PrivateBus::start() else {
                return;
            };
            let lid = Arc::new(AtomicBool::new(true));
            let _logind = PrivateBus::build(
                bus.builder()
                    .serve_at("/org/freedesktop/login1", Manager(Arc::clone(&lid), lid))
                    .unwrap()
                    .serve_at("/org/freedesktop/login1/user/self", User)
                    .unwrap(),
                "org.freedesktop.login1",
            );
            let client = zbus::block_on(bus.builder().build()).unwrap();

            assert!(zbus::block_on(read_lid(&client)).unwrap());
            let session = zbus::block_on(read_session(&client)).unwrap();
            assert!(session.sleeping && session.lid_closed);
        }

        #[test]
        fn the_seat_is_read_when_logind_says_it_changed() {
            let Some(bus) = PrivateBus::start() else {
                return;
            };
            let lid = Arc::new(AtomicBool::new(false));
            let preparing = Arc::new(AtomicBool::new(false));
            let logind = PrivateBus::build(
                bus.builder()
                    .serve_at(
                        "/org/freedesktop/login1",
                        Manager(Arc::clone(&lid), Arc::clone(&preparing)),
                    )
                    .unwrap()
                    .serve_at("/org/freedesktop/login1/user/self", User)
                    .unwrap(),
                "org.freedesktop.login1",
            );
            let client = zbus::block_on(bus.builder().build()).unwrap();
            let pending = Arc::new(PendingRequest::default());
            let (stop, stopped) = UnixStream::pair().unwrap();
            let listener = {
                let pending = Arc::clone(&pending);
                thread::spawn(move || {
                    zbus::block_on(follow_logind(&client, &pending, &stopped, false))
                        .map_err(|error| error.to_string())
                })
            };
            let manager = zbus::block_on(
                logind
                    .object_server()
                    .interface::<_, Manager>("/org/freedesktop/login1"),
            )
            .unwrap();
            let sleeping = |value| {
                // The flag and the signal agree, as logind's do.
                preparing.store(value, Ordering::Release);
                zbus::block_on(Manager::prepare_for_sleep(manager.signal_emitter(), value))
                    .unwrap();
            };

            // Subscribed once the sleep signal is heard.
            assert!(soon(|| {
                sleeping(true);
                seat(&pending).sleeping
            }));
            sleeping(false);
            assert!(soon(|| pending
                .take()
                .is_some_and(|r| r.reason == DisplayRecoveryReason::Resume)));

            // The reads the sleep signals caused are over.
            thread::sleep(Duration::from_millis(200));
            assert!(!seat(&pending).lid_closed);

            lid.store(true, Ordering::Release);
            zbus::block_on(async {
                manager
                    .get()
                    .await
                    .lid_closed_changed(manager.signal_emitter())
                    .await
            })
            .unwrap();
            assert!(soon(|| seat(&pending).lid_closed));

            drop(stop);
            assert_eq!(listener.join().unwrap(), Ok(()));
        }
    }
}
