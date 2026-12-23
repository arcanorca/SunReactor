//! The running idle watcher, whichever way it watches.
//!
//! Dropping it cleans up: the child process is killed, a thread is told to stop
//! and joined.

use super::{swayidle, xprintidle, Signals};
use rustix::io::Errno;
use rustix::process::{waitid, WaitId, WaitidOptions};
use std::os::unix::net::UnixStream;
use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

pub(super) struct IdleWatcher {
    inner: Inner,
}

enum Inner {
    /// `swayidle`, which runs `sunreactorctl idle-dim` / `idle-wake` itself.
    Process(Mutex<Child>),
    /// A Wayland event loop or an `xprintidle` poll. It is unparked, and its
    /// `stop` dropped, to end its wait.
    Thread {
        shutdown: Arc<AtomicBool>,
        handle: Option<JoinHandle<()>>,
        stop: Option<UnixStream>,
    },
}

impl IdleWatcher {
    pub(super) fn process(child: Child) -> Self {
        ring_when_it_exits(&child, crate::runtime::waker::wake_loop);
        Self {
            inner: Inner::Process(Mutex::new(child)),
        }
    }

    pub(super) fn thread(shutdown: Arc<AtomicBool>, handle: JoinHandle<()>) -> Self {
        Self {
            inner: Inner::Thread {
                shutdown,
                handle: Some(handle),
                stop: None,
            },
        }
    }

    /// For a thread that waits on a descriptor: the other end of what it
    /// watches.
    #[cfg(feature = "wayland")]
    pub(super) fn stopped_by(mut self, other_end: UnixStream) -> Self {
        if let Inner::Thread { stop, .. } = &mut self.inner {
            *stop = Some(other_end);
        }
        self
    }

    pub(super) fn is_alive(&self) -> bool {
        match &self.inner {
            Inner::Process(child) => matches!(
                child
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .try_wait(),
                Ok(None)
            ),
            Inner::Thread {
                shutdown, handle, ..
            } => {
                !shutdown.load(Ordering::Relaxed)
                    && handle.as_ref().is_some_and(|handle| !handle.is_finished())
            }
        }
    }
}

/// Held by a watcher thread while it runs. Dropped as it ends, however it ends:
/// the watcher then counts as dead at once and the loop hears of it.
pub(super) struct ExitBell(pub(super) Arc<AtomicBool>);

impl Drop for ExitBell {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
        crate::runtime::waker::wake_loop();
    }
}

/// Calls `ring` once `child` has exited. It stays for its owner to reap.
fn ring_when_it_exits(child: &Child, ring: impl FnOnce() + Send + 'static) {
    let pid = rustix::process::Pid::from_child(child);
    let spawned = std::thread::Builder::new()
        .name(String::from("idle-watcher-exit"))
        .spawn(move || {
            let options = WaitidOptions::EXITED | WaitidOptions::NOWAIT;
            // An error means its owner has reaped it: it has exited.
            while matches!(waitid(WaitId::Pid(pid), options), Err(Errno::INTR)) {}
            ring();
        });
    if let Err(error) = spawned {
        // Noticed at the loop's next wake-up instead.
        tracing::warn!(error = %error, "idle_watcher_exit_unwatched");
    }
}

impl Drop for IdleWatcher {
    fn drop(&mut self) {
        match &mut self.inner {
            Inner::Process(child) => {
                let child = child.get_mut().unwrap_or_else(PoisonError::into_inner);
                let _ = child.kill();
                let _ = child.wait();
            }
            Inner::Thread {
                shutdown,
                handle,
                stop,
            } => {
                shutdown.store(true, Ordering::Relaxed);
                drop(stop.take());
                if let Some(handle) = handle.take() {
                    handle.thread().unpark();
                    let _ = handle.join();
                }
            }
        }
    }
}

/// Tries idle detection strategies in priority order:
///
/// 1. `ext-idle-notify` on Wayland,
/// 2. `swayidle` (other Wayland compositors with wlr-idle support),
/// 3. `xprintidle` polling (X11 sessions),
///
/// and gives up otherwise: suspend and resume are still noticed by the clock.
pub(super) fn spawn(timeout_minutes: u64, signals: &Arc<Signals>) -> Option<IdleWatcher> {
    if timeout_minutes == 0 {
        return None;
    }

    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
    #[cfg(feature = "wayland")]
    if wayland {
        if let Some(watcher) = super::wayland::spawn(timeout_minutes, Arc::clone(signals)) {
            return Some(watcher);
        }
    }
    #[cfg(not(feature = "wayland"))]
    let _ = signals;

    // Without Wayland `swayidle` starts and exits at once, hiding `xprintidle`.
    let watcher = if wayland {
        swayidle::spawn(timeout_minutes)
    } else {
        xprintidle::spawn(timeout_minutes)
    };
    if watcher.is_none() {
        tracing::info!(
            reason = "no suitable backend (swayidle and xprintidle unavailable)",
            "idle_watcher_disabled"
        );
    }
    watcher
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn a_child_that_exits_rings_and_stays_to_be_reaped() {
        let mut child = Command::new("sleep").arg("30").spawn().expect("sleep");
        let (bell, heard) = mpsc::channel();
        ring_when_it_exits(&child, move || bell.send(()).expect("receiver"));
        assert!(heard.recv_timeout(Duration::from_millis(100)).is_err());

        child.kill().expect("kill");
        heard.recv_timeout(Duration::from_secs(5)).expect("rung");
        assert!(child.try_wait().expect("still ours").is_some());
    }

    #[test]
    fn a_thread_that_ends_is_dead_before_the_loop_can_look() {
        let shutdown = Arc::new(AtomicBool::new(false));
        drop(ExitBell(Arc::clone(&shutdown)));
        assert!(shutdown.load(Ordering::Relaxed));
    }
}
