//! The Wayland watcher: `ext-idle-notify` for "the user is away" and the
//! configured idle dim, KDE's DPMS protocol for "the screens are off".

use super::command::fire_sunreactorctl;
use super::watcher::{ExitBell, IdleWatcher};
use super::Signals;
use crate::runtime::waker::wait_readable;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use wayland_client::globals::registry_queue_init;
use wayland_client::protocol::{wl_output::WlOutput, wl_registry, wl_seat::WlSeat};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::ext::idle_notify::v1::client::{
    ext_idle_notification_v1::{Event as IdleNotificationEvent, ExtIdleNotificationV1},
    ext_idle_notifier_v1::ExtIdleNotifierV1,
};
use wayland_protocols_plasma::dpms::client::{
    org_kde_kwin_dpms::{Event as DpmsEvent, OrgKdeKwinDpms},
    org_kde_kwin_dpms_manager::OrgKdeKwinDpmsManager,
};

/// Without input for this long, the user counts as idle: a monitor that no
/// longer shows what was written to it is then the desktop's doing. Desktops
/// dim after a minute at the earliest.
const WAYLAND_AWAY_TIMEOUT_MS: u32 = 30_000;
struct WaylandIdleState {
    shutdown: Arc<AtomicBool>,
    signals: Arc<Signals>,
    dpms: Option<OrgKdeKwinDpmsManager>,
    /// Outputs by registry name, with whether each is powered off.
    outputs: std::collections::BTreeMap<u32, bool>,
}

impl WaylandIdleState {
    /// Follows the power state of one output, where the compositor reports it.
    fn watch_output(
        &mut self,
        registry: &wl_registry::WlRegistry,
        name: u32,
        version: u32,
        qh: &QueueHandle<Self>,
    ) {
        if let Some(manager) = &self.dpms {
            let output = registry.bind::<WlOutput, _, _>(name, version.min(4), qh, ());
            manager.get(&output, qh, name);
            self.outputs.insert(name, false);
        }
    }

    /// One dark output of several is not "the screens are off".
    fn publish_screens(&self) {
        self.signals.set_screens_off(all_off(self.outputs.values()));
    }
}

fn all_off<'a>(mut outputs: impl ExactSizeIterator<Item = &'a bool>) -> bool {
    outputs.len() > 0 && outputs.all(|off| *off)
}

/// Which of the watcher's two idle timers an event belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IdleTimer {
    Away,
    /// The configured SunReactor idle dim.
    Dim,
}

impl Dispatch<wl_registry::WlRegistry, wayland_client::globals::GlobalListContents>
    for WaylandIdleState
{
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &wayland_client::globals::GlobalListContents,
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } if interface == WlOutput::interface().name => {
                state.watch_output(registry, name, version, qh);
            }
            wl_registry::Event::GlobalRemove { name } => {
                state.outputs.remove(&name);
            }
            _ => return,
        }
        state.publish_screens();
    }
}

#[allow(clippy::ignored_unit_patterns)] // `_: &()` is dictated by the wayland-client Dispatch signature
impl Dispatch<WlOutput, ()> for WaylandIdleState {
    fn event(
        _: &mut Self,
        _: &WlOutput,
        _: <WlOutput as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

#[allow(clippy::ignored_unit_patterns)] // `_: &()` is dictated by the wayland-client Dispatch signature
impl Dispatch<OrgKdeKwinDpmsManager, ()> for WaylandIdleState {
    fn event(
        _: &mut Self,
        _: &OrgKdeKwinDpmsManager,
        _: <OrgKdeKwinDpmsManager as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<OrgKdeKwinDpms, u32> for WaylandIdleState {
    fn event(
        state: &mut Self,
        _: &OrgKdeKwinDpms,
        event: DpmsEvent,
        output: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let DpmsEvent::Mode { mode } = event {
            // 0 is "on"; standby, suspend and off are all dark.
            if let Some(off) = state.outputs.get_mut(output) {
                *off = mode != 0;
                state.publish_screens();
            }
        }
    }
}

#[allow(clippy::ignored_unit_patterns)] // `_: &()` is dictated by the wayland-client Dispatch signature
impl Dispatch<WlSeat, ()> for WaylandIdleState {
    fn event(
        _: &mut Self,
        _: &WlSeat,
        _: <WlSeat as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

#[allow(clippy::ignored_unit_patterns)] // `_: &()` is dictated by the wayland-client Dispatch signature
impl Dispatch<ExtIdleNotifierV1, ()> for WaylandIdleState {
    fn event(
        _: &mut Self,
        _: &ExtIdleNotifierV1,
        _: <ExtIdleNotifierV1 as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ExtIdleNotificationV1, IdleTimer> for WaylandIdleState {
    fn event(
        state: &mut Self,
        _: &ExtIdleNotificationV1,
        event: IdleNotificationEvent,
        timer: &IdleTimer,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let idle = match event {
            IdleNotificationEvent::Idled => true,
            IdleNotificationEvent::Resumed => false,
            _ => return,
        };
        if let Some(command) = report_idle(&state.signals, *timer, idle) {
            fire_sunreactorctl(command);
        }
    }
}

/// Takes in one idle timer's state; returns the daemon command it calls for.
fn report_idle(signals: &Signals, timer: IdleTimer, idle: bool) -> Option<&'static str> {
    match timer {
        IdleTimer::Away => {
            signals.set_user_idle(idle);
            None
        }
        IdleTimer::Dim => Some(if idle { "idle-dim" } else { "idle-wake" }),
    }
}

/// Watches for the user going away and, when `timeout_minutes` is set, runs the
/// configured idle dim. Both timers honour idle inhibitors, so a playing video
/// neither counts as absence nor gets dimmed.
pub(super) fn spawn(timeout_minutes: u64, signals: Arc<Signals>) -> Option<IdleWatcher> {
    let shutdown = Arc::new(AtomicBool::new(false));
    let thread_shutdown = Arc::clone(&shutdown);
    let (stop, stopped) = UnixStream::pair().ok()?;
    let dim_timeout_ms = dim_timeout_ms(timeout_minutes);
    let handle = std::thread::Builder::new()
        .name(String::from("wayland-idle-notify"))
        .spawn(move || {
            // Last out, after the signals are cleared.
            let _bell = ExitBell(Arc::clone(&thread_shutdown));
            watch_wayland_idle(
                dim_timeout_ms,
                Arc::clone(&thread_shutdown),
                &stopped,
                Arc::clone(&signals),
            );
            // A dead watcher must not leave the user idle or the screens off.
            signals.set_user_idle(false);
            signals.set_screens_off(false);
        })
        .ok()?;
    tracing::info!(strategy = "wayland_ext_idle_notify", "idle_watcher_started");
    Some(IdleWatcher::thread(shutdown, handle).stopped_by(stop))
}

fn watch_wayland_idle(
    dim_timeout_ms: Option<u32>,
    shutdown: Arc<AtomicBool>,
    stopped: &UnixStream,
    signals: Arc<Signals>,
) {
    let Ok(connection) = Connection::connect_to_env() else {
        tracing::info!(reason = "connection failed", "wayland_idle_unavailable");
        return;
    };
    let Ok((globals, mut queue)) = registry_queue_init::<WaylandIdleState>(&connection) else {
        tracing::info!(reason = "registry failed", "wayland_idle_unavailable");
        return;
    };
    let qh = queue.handle();
    let idle = globals
        .bind::<WlSeat, _, _>(&qh, 1..=9, ())
        .ok()
        .zip(globals.bind::<ExtIdleNotifierV1, _, _>(&qh, 1..=2, ()).ok());
    if idle.is_none() {
        tracing::info!(
            reason = "ext-idle-notify or seat unavailable",
            "wayland_idle_unavailable"
        );
    }
    let timers = idle.map(|(seat, notifier)| {
        let away =
            notifier.get_idle_notification(WAYLAND_AWAY_TIMEOUT_MS, &seat, &qh, IdleTimer::Away);
        let dim = dim_timeout_ms.map(|timeout_ms| {
            notifier.get_idle_notification(timeout_ms, &seat, &qh, IdleTimer::Dim)
        });
        (away, dim)
    });
    let mut state = WaylandIdleState {
        shutdown,
        signals,
        dpms: globals
            .bind::<OrgKdeKwinDpmsManager, _, _>(&qh, 1..=1, ())
            .ok(),
        outputs: std::collections::BTreeMap::new(),
    };
    if timers.is_none() && state.dpms.is_none() {
        // Mutter offers neither. Ending here would only get the watcher
        // restarted every minute, so it stays until it is stopped.
        while !state.shutdown.load(Ordering::Relaxed) {
            std::thread::park();
        }
        return;
    }
    let outputs = globals.contents().clone_list();
    for global in outputs {
        if global.interface == WlOutput::interface().name {
            state.watch_output(globals.registry(), global.name, global.version, &qh);
        }
    }
    while !state.shutdown.load(Ordering::Relaxed) {
        if !dispatch_wayland_once(&mut queue, &mut state, stopped) {
            break;
        }
    }
}

/// The configured idle dim in milliseconds; `None` when it is off.
fn dim_timeout_ms(timeout_minutes: u64) -> Option<u32> {
    timeout_minutes
        .checked_mul(60_000)
        .filter(|ms| *ms > 0)?
        .try_into()
        .ok()
}

fn dispatch_wayland_once(
    queue: &mut wayland_client::EventQueue<WaylandIdleState>,
    state: &mut WaylandIdleState,
    stopped: &UnixStream,
) -> bool {
    let _ = queue.dispatch_pending(state);
    // Requests are buffered: without this the compositor never hears of the
    // idle timers or the screen watches, and no event ever arrives.
    if queue.flush().is_err() {
        return false;
    }
    let Some(read_guard) = queue.prepare_read() else {
        return true;
    };
    let [events, stop] = wait_readable(
        [read_guard.connection_fd().as_raw_fd(), stopped.as_raw_fd()],
        None,
    );
    if stop || state.shutdown.load(Ordering::Relaxed) {
        drop(read_guard);
        return false;
    }
    if !events {
        drop(read_guard);
        return true;
    }
    if read_guard.read().is_err() {
        return false;
    }
    queue.dispatch_pending(state).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wayland_watcher_dims_only_with_a_configured_timeout() {
        // With dimming off the watcher still runs, for the away timer alone.
        assert_eq!(dim_timeout_ms(0), None);
        assert_eq!(dim_timeout_ms(1), Some(60_000));
        assert_eq!(dim_timeout_ms(u64::MAX), None);
    }

    #[test]
    fn the_away_timer_marks_the_user_and_the_dim_timer_commands() {
        let signals = Signals::default();
        assert_eq!(report_idle(&signals, IdleTimer::Away, true), None);
        assert!(signals.user_idle.load(Ordering::Acquire));
        assert_eq!(report_idle(&signals, IdleTimer::Away, false), None);
        assert!(!signals.user_idle.load(Ordering::Acquire));
        assert_eq!(
            report_idle(&signals, IdleTimer::Dim, true),
            Some("idle-dim")
        );
        assert_eq!(
            report_idle(&signals, IdleTimer::Dim, false),
            Some("idle-wake")
        );
    }

    #[test]
    fn screens_count_as_off_only_when_every_output_is() {
        assert!(!all_off([].iter()));
        assert!(!all_off([true, false].iter()));
        assert!(all_off([true, true].iter()));
    }
}
