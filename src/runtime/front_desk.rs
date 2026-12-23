//! Answers clients while the daemon loop is held up by a hardware call.
//!
//! The loop owns the state and serves the socket itself. A DDC command that
//! hangs can hold it past a client's deadline, so a second thread watches the
//! loop: when it has not come round for [`BUSY_AFTER`], this thread answers in
//! its place. `status` comes from the last snapshot. The idle signals are sent
//! once by the watchers, so the last one is kept and handed to the loop as soon
//! as it is back. Everything else is told that the daemon is busy.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::ipc::{self, BoundControlSocket, ErrorCode, ResponseEnvelope};
use crate::runtime::r#loop::wait_for_ipc_or_sleep;

/// Well inside a client's read timeout, and longer than any healthy write.
pub(super) const BUSY_AFTER: Duration = Duration::from_secs(5);
/// How long to wait for a client before looking at the loop again, while it is
/// late.
const LATE_POLL: Duration = Duration::from_millis(250);
/// How old the snapshot may be before the loop takes a new one.
const SNAPSHOT_AGE: Duration = Duration::from_secs(1);

pub(super) const BUSY_MESSAGE: &str =
    "the daemon is waiting for a display to answer; try again in a moment";
const KEPT_MESSAGE: &str = "noted; applied as soon as the display answers";

struct Shared {
    seen: Mutex<Seen>,
    /// Signalled to end the watch.
    stopped: Condvar,
}

struct Seen {
    /// When the loop last came round, and what it then had to say.
    at: Instant,
    /// Asleep on purpose since: not late, however long it is.
    resting: bool,
    snapshot_at: Option<Instant>,
    status: Option<ipc::StatusResponse>,
    /// The last idle signal that arrived while the loop was away.
    signal: Option<ipc::Request>,
    stop: bool,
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
                resting: false,
                snapshot_at: None,
                status: None,
                signal: None,
                stop: false,
            }),
            stopped: Condvar::new(),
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
    /// Returns the signal that was kept for it, which it handles before it
    /// looks at the socket: what waits there is newer.
    pub(super) fn came_round(
        &self,
        status: impl FnOnce() -> ipc::StatusResponse,
    ) -> Option<ipc::Request> {
        let now = Instant::now();
        let (stale, signal) = {
            let mut seen = lock(&self.shared);
            seen.at = now;
            seen.resting = false;
            let stale = seen
                .snapshot_at
                .is_none_or(|at| now.saturating_duration_since(at) >= SNAPSHOT_AGE);
            (stale, seen.signal.take())
        };
        if stale {
            let status = status();
            let mut seen = lock(&self.shared);
            seen.status = Some(status);
            seen.snapshot_at = Some(now);
        }
        signal
    }
}

impl FrontDesk {
    /// The loop goes to sleep until something happens.
    pub(super) fn resting(&self) {
        lock(&self.shared).resting = true;
    }
}

impl Drop for FrontDesk {
    fn drop(&mut self) {
        lock(&self.shared).stop = true;
        self.shared.stopped.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn lock(shared: &Shared) -> MutexGuard<'_, Seen> {
    shared.seen.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Seen {
    /// How long until the loop is late; zero when it is.
    fn until_late(&self, busy_after: Duration) -> Duration {
        if self.resting {
            busy_after
        } else {
            busy_after.saturating_sub(self.at.elapsed())
        }
    }
}

/// Sleeps until the loop could be late, then serves the socket until it is
/// back. While the loop is healthy this thread wakes once per `busy_after`.
fn watch(shared: &Shared, listener: &BoundControlSocket, busy_after: Duration) {
    let target = listener.display_target();
    let mut seen = lock(shared);
    while !seen.stop {
        let wait = seen.until_late(busy_after);
        if !wait.is_zero() {
            seen = shared
                .stopped
                .wait_timeout(seen, wait)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
            continue;
        }
        drop(seen);
        wait_for_ipc_or_sleep(listener, LATE_POLL);
        seen = lock(shared);
        if seen.stop || !seen.until_late(busy_after).is_zero() {
            continue;
        }
        // Served under the lock: when the loop comes round, nothing is kept for
        // it any more. One exchange is bounded by the server's I/O deadline.
        match listener.accept() {
            Ok(Some(mut stream)) => answer(&mut stream, &target, &mut seen),
            Ok(None) => {}
            Err(error) => {
                tracing::debug!(error = %error, "ipc_front_desk_accept_failed");
                std::thread::sleep(LATE_POLL);
            }
        }
    }
}

fn answer<S: ipc::IpcStream>(stream: &mut S, target: &str, seen: &mut Seen) {
    let response = match ipc::read_request(stream, target).map(ipc::RequestEnvelope::validate) {
        Ok(Ok(request)) => answer_for_the_loop(request, seen.status.as_ref(), &mut seen.signal),
        Ok(Err(response)) => *response,
        Err(error) => ResponseEnvelope::error(ErrorCode::InvalidRequest, error.to_string()),
    };
    if let Err(error) = ipc::write_response(stream, &response, target) {
        tracing::debug!(error = %error, "ipc_front_desk_write_failed");
    }
}

/// What a client is told while the loop is away.
pub(super) fn answer_for_the_loop(
    request: ipc::Request,
    status: Option<&ipc::StatusResponse>,
    signal: &mut Option<ipc::Request>,
) -> ResponseEnvelope {
    match request {
        ipc::Request::Status => status.cloned().map_or_else(busy, ResponseEnvelope::status),
        ipc::Request::Ping => ResponseEnvelope::pong(),
        // Idempotent and sent only once: the last one wins.
        ipc::Request::IdleDim | ipc::Request::IdleWake => {
            tracing::info!(request = %request.name(), "ipc_signal_kept; daemon_busy");
            *signal = Some(request);
            ResponseEnvelope::ack(KEPT_MESSAGE)
        }
        request => {
            tracing::info!(request = %request.name(), "ipc_request_refused; daemon_busy");
            busy()
        }
    }
}

fn busy() -> ResponseEnvelope {
    ResponseEnvelope::error(ErrorCode::Busy, BUSY_MESSAGE)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::ipc::{ControlSocket, Request, RequestEnvelope};
    use crate::process::{CommandError, CommandOutput, ProcessRunner};
    use chrono::Utc;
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

    struct Desk {
        dir: std::path::PathBuf,
        socket: ControlSocket,
        front: FrontDesk,
    }

    fn open_desk(name: &str, busy_after: Duration) -> Desk {
        let dir =
            std::env::temp_dir().join(format!("sunreactor-desk-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let socket = ControlSocket {
            path: dir.join("control.sock"),
        };
        let listener = Arc::new(socket.bind_listener().expect("listener"));
        let front = FrontDesk::open(listener, busy_after);
        Desk { dir, socket, front }
    }

    fn ask(socket: &ControlSocket, request: Request) -> String {
        let started = Instant::now();
        let response = socket
            .send_request(&RequestEnvelope::new(request))
            .map(|envelope| envelope.response);
        assert!(started.elapsed() < Duration::from_secs(3), "too slow");
        format!("{response:?}")
    }

    /// Runs the daemon loop's part: an idle dim whose write hangs, `meanwhile`
    /// asked during the hang, then the loop comes round again. Returns whether
    /// the daemon is still dimmed and what `meanwhile` was answered.
    fn hang_in_the_idle_dim(name: &str, meanwhile: &[Request]) -> (bool, Vec<String>) {
        let Desk { dir, socket, front } = open_desk(name, Duration::from_millis(200));
        let (hanging, hangs) = mpsc::channel();
        let (release, released) = mpsc::channel();
        let state_path = dir.join("state.json");
        let runtime_socket = dir.join("unused.sock");
        let (dimmed, answers) = std::thread::scope(|scope| {
            let daemon = scope.spawn(|| {
                let mut runtime =
                    crate::runtime::orchestrator::tests::ddc_runtime(state_path, runtime_socket);
                let runner = HangingWrite {
                    hanging,
                    release: Mutex::new(released),
                };
                runtime.come_round(&front, &runner);
                let _ =
                    runtime.handle_ipc_request_with_runner(Request::IdleDim, &runner, Utc::now());
                let _ = runtime.run_once_at_with_runner(Utc::now(), &runner, true);
                runtime.come_round(&front, &runner);
                runtime.status_response(1_800_000_000).desktop_idle_dimmed
            });
            hangs
                .recv_timeout(Duration::from_secs(10))
                .expect("the write started");
            let answers = meanwhile
                .iter()
                .map(|request| ask(&socket, request.clone()))
                .collect();
            release.send(()).expect("let the write finish");
            (daemon.join().expect("daemon"), answers)
        });
        drop(front);
        std::fs::remove_dir_all(&dir).ok();
        (dimmed, answers)
    }

    #[test]
    fn clients_are_answered_while_a_write_hangs() {
        let (dimmed, answers) = hang_in_the_idle_dim(
            "clients",
            &[
                Request::Status,
                Request::Ping,
                Request::RunOnce { force: true },
            ],
        );
        assert!(answers[0].contains("configured_monitors: 1"), "{answers:?}");
        assert!(answers[1].contains("Pong"), "{answers:?}");
        assert!(answers[2].contains("Busy"), "{answers:?}");
        assert!(dimmed, "nobody woke it");
    }

    #[test]
    fn a_wake_that_arrives_during_a_hanging_dim_is_not_lost() {
        let (dimmed, answers) = hang_in_the_idle_dim("wake", &[Request::IdleWake]);
        assert!(answers[0].contains("Ack"), "{answers:?}");
        assert!(!dimmed);
    }

    #[test]
    fn the_last_idle_signal_wins() {
        let (dimmed, _) = hang_in_the_idle_dim("last", &[Request::IdleWake, Request::IdleDim]);
        assert!(dimmed);
        let (dimmed, _) = hang_in_the_idle_dim(
            "last-wake",
            &[Request::IdleWake, Request::IdleDim, Request::IdleWake],
        );
        assert!(!dimmed);
    }

    #[test]
    fn a_resting_loop_is_not_a_hung_one() {
        let Desk { dir, socket, front } = open_desk("rest", Duration::from_millis(100));
        front.resting();
        std::thread::sleep(Duration::from_millis(300));
        let mut client = std::os::unix::net::UnixStream::connect(&socket.path).expect("connect");
        client
            .set_read_timeout(Some(Duration::from_millis(300)))
            .expect("timeout");
        let answered = std::io::Read::read(&mut client, &mut [0_u8; 1]);
        // Left for the loop, which the client wakes.
        assert_eq!(
            answered.expect_err("no answer").kind(),
            std::io::ErrorKind::WouldBlock
        );
        drop(front);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_snapshot_is_taken_again_only_once_it_is_old() {
        let Desk { dir, front, .. } = open_desk("snapshot", Duration::from_hours(1));
        let status = crate::runtime::orchestrator::tests::ddc_runtime(
            dir.join("state.json"),
            dir.join("unused.sock"),
        )
        .status_response(1_800_000_000);
        let mut asked = 0;
        let mut come_round = || {
            front.came_round(|| {
                asked += 1;
                status.clone()
            });
        };
        come_round();
        come_round();
        lock(&front.shared).snapshot_at = Instant::now().checked_sub(SNAPSHOT_AGE);
        come_round();
        assert_eq!(asked, 2);
        drop(front);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn closing_does_not_wait_for_the_watch_to_run_out() {
        let Desk { dir, front, .. } = open_desk("close", Duration::from_hours(1));
        std::thread::sleep(Duration::from_millis(50));
        let started = Instant::now();
        let shared = Arc::clone(&front.shared);
        drop(front);
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(Arc::strong_count(&shared), 1, "the watch ended with it");
        std::fs::remove_dir_all(&dir).ok();
    }
}
