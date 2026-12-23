//! `xprintidle` polling for X11 sessions.

use super::command::fire_sunreactorctl;
use super::watcher::{ExitBell, IdleWatcher};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const XPRINTIDLE_POLL_INTERVAL: Duration = Duration::from_secs(30);

const XPRINTIDLE_COMMAND_TIMEOUT: Duration = Duration::from_secs(5);
/// Spawns a polling thread that periodically calls `xprintidle` to read the
/// X11 idle time. When the user has been idle longer than `timeout_minutes`,
/// the thread runs `sunreactorctl idle-dim`. When activity resumes it runs
/// `sunreactorctl idle-wake`.
///
/// Only attempted when `DISPLAY` is set and `WAYLAND_DISPLAY` is absent,
/// indicating a pure X11 session. Returns `None` if xprintidle is not
/// installed or the session is not X11.
pub(super) fn spawn(timeout_minutes: u64) -> Option<IdleWatcher> {
    if timeout_minutes == 0 {
        return None;
    }

    // Only try on X11 sessions: DISPLAY must be set, WAYLAND_DISPLAY must not.
    let has_display = std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty());
    let has_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());

    if !has_display || has_wayland {
        tracing::info!(
            reason = "not an X11-only session",
            "idle_watcher_xprintidle_skipped"
        );
        return None;
    }

    // Probe xprintidle availability with a single bounded invocation before
    // committing to the polling thread.
    if !is_xprintidle_available() {
        tracing::info!(
            reason = "xprintidle not installed or not functional",
            "idle_watcher_xprintidle_skipped"
        );
        return None;
    }

    let shutdown = Arc::new(AtomicBool::new(false));
    let shutdown_clone = Arc::clone(&shutdown);
    let timeout_ms = timeout_minutes.checked_mul(60)?.checked_mul(1000)?;

    let handle = std::thread::Builder::new()
        .name("xprintidle-poll".into())
        .spawn(move || {
            let _bell = ExitBell(Arc::clone(&shutdown_clone));
            xprintidle_poll_loop(&shutdown_clone, timeout_ms);
        })
        .ok()?;

    tracing::info!(strategy = "xprintidle_poll", "idle_watcher_started");

    Some(IdleWatcher::thread(shutdown, handle))
}

/// Checks whether `xprintidle` is installed and returns a plausible idle-time
/// value. A single bounded invocation; output is treated as untrusted.
fn is_xprintidle_available() -> bool {
    let output = Command::new("xprintidle")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();

    let Ok(mut child) = output else {
        return false;
    };

    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    return false;
                }
                // Verify stdout contains a parseable number (untrusted output).
                if let Some(stdout) = child.stdout.take() {
                    let mut buf = Vec::new();
                    if std::io::Read::read_to_end(&mut std::io::BufReader::new(stdout), &mut buf)
                        .is_ok()
                    {
                        let text = String::from_utf8_lossy(&buf);
                        return text.trim().parse::<u64>().is_ok();
                    }
                }
                return false;
            }
            Ok(None) => {
                if start.elapsed() >= XPRINTIDLE_COMMAND_TIMEOUT {
                    let _ = child.kill();
                    let _ = child.wait();
                    return false;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

/// Core polling loop for the xprintidle strategy. Runs on a dedicated thread.
///
/// Calls `xprintidle` every `XPRINTIDLE_POLL_INTERVAL` seconds, compares the
/// reported idle time against `timeout_ms`, and dispatches the appropriate
/// `sunreactorctl` command when state transitions occur.
fn xprintidle_poll_loop(shutdown: &Arc<AtomicBool>, timeout_ms: u64) {
    let mut is_idle = false;

    while !shutdown.load(Ordering::Relaxed) {
        if let Some(idle_ms) = read_xprintidle() {
            let was_idle = is_idle;

            if idle_ms >= timeout_ms && !was_idle {
                is_idle = true;
                fire_sunreactorctl("idle-dim");
            } else if idle_ms < timeout_ms && was_idle {
                is_idle = false;
                fire_sunreactorctl("idle-wake");
            }
        }
        // else: xprintidle invocation failed this cycle — skip and retry next
        // interval rather than flapping state.

        // Dropping the watcher unparks the thread.
        let started = Instant::now();
        while !shutdown.load(Ordering::Relaxed) {
            let Some(left) = XPRINTIDLE_POLL_INTERVAL.checked_sub(started.elapsed()) else {
                break;
            };
            std::thread::park_timeout(left);
        }
    }
}

/// Invokes `xprintidle` with a bounded timeout and parses the idle-time output
/// (milliseconds). Returns `None` on any failure (missing binary, timeout,
/// non-numeric output). Output is treated as untrusted.
fn read_xprintidle() -> Option<u64> {
    let mut child = Command::new("xprintidle")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;

    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    return None;
                }
                let stdout = child.stdout.take()?;
                let mut buf = Vec::new();
                std::io::Read::read_to_end(&mut std::io::BufReader::new(stdout), &mut buf).ok()?;
                let text = String::from_utf8_lossy(&buf);
                return text.trim().parse::<u64>().ok();
            }
            Ok(None) => {
                if start.elapsed() >= XPRINTIDLE_COMMAND_TIMEOUT {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}
