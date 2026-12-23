//! The running idle watcher, whichever way it watches.
//!
//! Dropping it cleans up: the child process is killed, a thread is told to stop
//! and joined.

use super::{swayidle, xprintidle, Signals};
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
    /// A Wayland event loop or an `xprintidle` poll.
    Thread {
        shutdown: Arc<AtomicBool>,
        handle: Option<JoinHandle<()>>,
    },
}

impl IdleWatcher {
    pub(super) fn process(child: Child) -> Self {
        Self {
            inner: Inner::Process(Mutex::new(child)),
        }
    }

    pub(super) fn thread(shutdown: Arc<AtomicBool>, handle: JoinHandle<()>) -> Self {
        Self {
            inner: Inner::Thread {
                shutdown,
                handle: Some(handle),
            },
        }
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
            Inner::Thread { shutdown, handle } => {
                !shutdown.load(Ordering::Relaxed)
                    && handle.as_ref().is_some_and(|handle| !handle.is_finished())
            }
        }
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
            Inner::Thread { shutdown, handle } => {
                shutdown.store(true, Ordering::Relaxed);
                if let Some(handle) = handle.take() {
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

    #[cfg(feature = "wayland")]
    if std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty()) {
        if let Some(watcher) = super::wayland::spawn(timeout_minutes, Arc::clone(signals)) {
            return Some(watcher);
        }
    }
    #[cfg(not(feature = "wayland"))]
    let _ = signals;

    let watcher = swayidle::spawn(timeout_minutes).or_else(|| xprintidle::spawn(timeout_minutes));
    if watcher.is_none() {
        tracing::info!(
            reason = "no suitable backend (swayidle and xprintidle unavailable)",
            "idle_watcher_disabled"
        );
    }
    watcher
}
