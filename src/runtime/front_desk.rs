//! Answers clients while the daemon loop is held up by a hardware call.
//!
//! The loop owns the state and serves the socket itself. A DDC command that
//! hangs can hold it past a client's deadline, so a second thread watches the
//! loop: when it has not come round for [`BUSY_AFTER`], this thread answers
//! `status` from the last snapshot and tells everything else that the daemon is
//! busy. Nothing is queued or accepted on the loop's behalf.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::ipc::{self, BoundControlSocket, ErrorCode, ResponseEnvelope};

/// Well inside a client's read timeout, and longer than any healthy write.
pub(super) const BUSY_AFTER: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(100);
/// How old the snapshot may be before the loop takes a new one.
const SNAPSHOT_AGE: Duration = Duration::from_secs(1);

pub(super) const BUSY_MESSAGE: &str =
    "the daemon is waiting for a display to answer; try again in a moment";

struct Shared {
    /// When the loop last came round, and what it then had to say.
    seen: Mutex<Seen>,
    stop: AtomicBool,
}

struct Seen {
    at: Instant,
    snapshot_at: Option<Instant>,
    status: Option<ipc::StatusResponse>,
}

pub(super) struct FrontDesk {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl FrontDesk {
    pub(super) fn open(listener: Arc<BoundControlSocket>, busy_after: Duration) -> Self {
        let shared = Arc::new(Shared {
            seen: Mutex::new(Seen {
                at: Instant::now(),
                snapshot_at: None,
                status: None,
            }),
            stop: AtomicBool::new(false),
        });
        let theirs = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name(String::from("ipc-front-desk"))
            .spawn(move || watch(&theirs, &listener, busy_after))
            .map_err(|error| tracing::warn!(error = %error, "ipc_front_desk_unavailable"))
            .ok();
        Self { shared, thread }
    }

    /// The loop is here; `status` is asked for when the snapshot is stale.
    pub(super) fn came_round(&self, status: impl FnOnce() -> ipc::StatusResponse) {
        let now = Instant::now();
        let stale = {
            let mut seen = lock(&self.shared);
            seen.at = now;
            seen.snapshot_at
                .is_none_or(|at| now.saturating_duration_since(at) >= SNAPSHOT_AGE)
        };
        if stale {
            let status = status();
            let mut seen = lock(&self.shared);
            seen.status = Some(status);
            seen.snapshot_at = Some(now);
        }
    }
}

impl Drop for FrontDesk {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn lock(shared: &Shared) -> std::sync::MutexGuard<'_, Seen> {
    shared.seen.lock().unwrap_or_else(PoisonError::into_inner)
}

fn watch(shared: &Shared, listener: &BoundControlSocket, busy_after: Duration) {
    while !shared.stop.load(Ordering::Acquire) {
        std::thread::sleep(POLL);
        if lock(shared).at.elapsed() < busy_after {
            continue;
        }
        // One at a time, so the loop gets the socket back as soon as it is free.
        match listener.accept() {
            Ok(Some(mut stream)) => {
                let status = lock(shared).status.clone();
                answer(&mut stream, &listener.display_target(), status);
            }
            Ok(None) => {}
            Err(error) => tracing::debug!(error = %error, "ipc_front_desk_accept_failed"),
        }
    }
}

fn answer<S: ipc::IpcStream>(stream: &mut S, target: &str, status: Option<ipc::StatusResponse>) {
    let response = match ipc::read_request(stream, target).map(ipc::RequestEnvelope::validate) {
        Ok(Ok(ipc::Request::Status)) => status.map_or_else(busy, ResponseEnvelope::status),
        Ok(Ok(ipc::Request::Ping)) => ResponseEnvelope::pong(),
        Ok(Ok(request)) => {
            tracing::info!(request = %request.name(), "ipc_request_refused; daemon_busy");
            busy()
        }
        Ok(Err(response)) => *response,
        Err(error) => ResponseEnvelope::error(ErrorCode::InvalidRequest, error.to_string()),
    };
    if let Err(error) = ipc::write_response(stream, &response, target) {
        tracing::debug!(error = %error, "ipc_front_desk_write_failed");
    }
}

fn busy() -> ResponseEnvelope {
    ResponseEnvelope::error(ErrorCode::Busy, BUSY_MESSAGE)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::ipc::{ControlSocket, Request, RequestEnvelope, Response};
    use crate::process::{CommandError, CommandOutput, ProcessRunner};
    use std::sync::mpsc;

    /// A `ddcutil` whose `setvcp` does not return until the test lets it.
    struct HangingWrite {
        hanging: mpsc::Sender<()>,
        release: Mutex<mpsc::Receiver<()>>,
    }

    impl ProcessRunner for HangingWrite {
        fn run(
            &self,
            _program: &str,
            args: &[String],
            _timeout: Duration,
        ) -> Result<CommandOutput, CommandError> {
            if args.iter().any(|arg| arg == "setvcp") {
                let _ = self.hanging.send(());
                let _ = self.release.lock().expect("release").recv();
            }
            Ok(CommandOutput {
                stdout: String::from("--noconfig --noverify"),
                stderr: String::new(),
                exit_code: Some(0),
            })
        }
    }

    #[test]
    fn clients_are_answered_while_a_write_hangs() {
        let dir = std::env::temp_dir().join(format!("sunreactor-desk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let socket = ControlSocket {
            path: dir.join("control.sock"),
        };
        let listener = Arc::new(socket.bind_listener().expect("listener"));
        let desk = FrontDesk::open(Arc::clone(&listener), Duration::from_millis(200));

        let (hanging, hangs) = mpsc::channel();
        let (release, released) = mpsc::channel();
        let state_path = dir.join("state.json");
        let runtime_socket = dir.join("unused.sock");
        std::thread::scope(|scope| {
            // The daemon loop: comes round once, then is stuck in the write.
            scope.spawn(|| {
                let mut runtime =
                    crate::runtime::orchestrator::tests::ddc_runtime(state_path, runtime_socket);
                desk.came_round(|| runtime.status_response(1_800_000_000));
                let runner = HangingWrite {
                    hanging,
                    release: Mutex::new(released),
                };
                let _ = runtime.run_once_at_with_runner(chrono::Utc::now(), &runner, true);
            });
            hangs
                .recv_timeout(Duration::from_secs(10))
                .expect("the write started");

            let ask = |request| {
                let started = Instant::now();
                let response = socket
                    .send_request(&RequestEnvelope::new(request))
                    .map(|envelope| envelope.response);
                assert!(started.elapsed() < Duration::from_secs(3), "too slow");
                response
            };
            let status = ask(Request::Status);
            let ping = ask(Request::Ping);
            let run = ask(Request::RunOnce { force: true });
            release.send(()).expect("let the write finish");

            assert!(
                matches!(status, Ok(Response::Status { ref status }) if status.configured_monitors == 1),
                "{status:?}"
            );
            assert!(matches!(ping, Ok(Response::Pong { .. })), "{ping:?}");
            let refused = format!("{run:?}");
            assert!(refused.contains("Busy"), "{refused}");
        });
        drop(desk);
        std::fs::remove_dir_all(&dir).ok();
    }
}
