use crate::tui::i18n::tr;
use std::collections::VecDeque;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use super::model::{ActionKind, DaemonConnection, ErrorCategory};
use crate::ipc::{
    ControlSocket, ErrorCode, IpcError, Request, RequestEnvelope, Response, StatusResponse,
};

pub(crate) enum IpcCommand {
    Send {
        command_id: u64,
        action: ActionKind,
        request: Request,
    },
    DiscoverMonitors,
    Shutdown,
}

pub(crate) enum IpcEvent {
    Status(Box<StatusResponse>),
    MonitorDiscovery(Box<crate::discovery::DiscoveryReport>),
    /// Why the daemon could not be asked for status.
    Disconnected(String),
    Connected,
    CommandSucceeded {
        command_id: u64,
        action: ActionKind,
        message: String,
    },
    /// The daemon was busy with a display; the request will be sent again.
    CommandWaiting {
        command_id: u64,
        action: ActionKind,
    },
    CommandFailed {
        command_id: u64,
        action: ActionKind,
        error_category: ErrorCategory,
        message: String,
    },
}

/// Where the worker reaches the daemon and whether it may probe hardware.
#[derive(Debug, Clone, Default)]
pub(crate) struct WorkerTarget {
    /// `None` resolves the user's runtime control endpoint.
    pub socket_override: Option<ControlSocket>,
    /// Disabled in unit tests so no `ddcutil` process is ever started.
    pub hardware_discovery: bool,
    pub busy_retry: BusyRetry,
}

/// How a request refused as busy is sent again. A hung display is usually
/// given up by the daemon within a minute.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BusyRetry {
    pub every: Duration,
    pub give_up: Duration,
}

impl Default for BusyRetry {
    fn default() -> Self {
        Self {
            every: Duration::from_secs(4),
            give_up: Duration::from_mins(1),
        }
    }
}

/// A command the daemon has not taken yet.
struct Held {
    command_id: u64,
    action: ActionKind,
    request: Request,
    since: Instant,
    retry_at: Instant,
}

/// Commands that replace one another: only the last value is worth sending.
fn slot(action: ActionKind) -> u8 {
    match action {
        ActionKind::Suspend | ActionKind::Resume => 0,
        ActionKind::SaveConfig | ActionKind::ReloadConfig => 1,
        ActionKind::SetCloudDimming => 2,
        ActionKind::RefreshWeather => 3,
        ActionKind::Forget => 4,
    }
}

impl WorkerTarget {
    fn socket(&self) -> Result<ControlSocket, crate::paths::PathError> {
        match &self.socket_override {
            Some(socket) => Ok(socket.clone()),
            None => ControlSocket::from_runtime(),
        }
    }
}

pub(crate) fn spawn_ipc_worker(
    poll_interval: Duration,
    target: WorkerTarget,
) -> (mpsc::SyncSender<IpcCommand>, mpsc::Receiver<IpcEvent>) {
    let (cmd_tx, cmd_rx) = mpsc::sync_channel::<IpcCommand>(64);
    let (evt_tx, evt_rx) = mpsc::sync_channel::<IpcEvent>(64);

    thread::spawn(move || {
        let mut worker = Worker {
            target,
            events: Outbox {
                offline: String::new(),
                tx: evt_tx,
                waiting: VecDeque::new(),
            },
            connection_state: DaemonConnection::Unknown,
            held: Vec::new(),
        };
        loop {
            loop {
                match cmd_rx.try_recv() {
                    Ok(command) => {
                        if !worker.handle(command) {
                            return;
                        }
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => return,
                }
            }

            worker.retry_due();
            worker.poll_status();

            match cmd_rx.recv_timeout(poll_interval) {
                Ok(command) => {
                    if !worker.handle(command) {
                        return;
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }
    });

    (cmd_tx, evt_rx)
}

/// Probing can take many seconds; status polls and commands must not wait.
fn discover_in_background(target: &WorkerTarget, evt_tx: &mpsc::SyncSender<IpcEvent>) {
    if target.hardware_discovery {
        let evt_tx = evt_tx.clone();
        thread::spawn(move || run_monitor_discovery(&evt_tx));
    }
}

fn run_monitor_discovery(evt_tx: &mpsc::SyncSender<IpcEvent>) {
    let started = Instant::now();
    let mut report = crate::discovery::discover();
    if report.has_incomplete_ddc_probe() {
        // ddcutil serializes access to I2C buses. A daemon capability refresh
        // can briefly hold that lock, so retry one incomplete observation
        // before exposing a partial set as importable configuration.
        std::thread::sleep(Duration::from_millis(250));
        let retry = crate::discovery::discover();
        if retry_is_better(
            (
                retry.summary.viable_targets,
                retry.has_incomplete_ddc_probe(),
            ),
            report.summary.viable_targets,
        ) {
            report = retry;
        }
    }
    tracing::info!(
        duration_ms = started.elapsed().as_millis() as u64,
        viable_targets = report.summary.viable_targets,
        incomplete_ddc_probe = report.has_incomplete_ddc_probe(),
        "tui_monitor_discovery_completed"
    );
    // Blocking: this result must not be dropped behind queued status events.
    let _ = evt_tx.send(IpcEvent::MonitorDiscovery(Box::new(report)));
}

/// Events on their way to the UI. One that does not fit the queue waits here,
/// so a connection change or a command's result is never lost, and the worker
/// never blocks. A newer event of the same kind replaces a waiting one.
struct Outbox {
    /// Why the daemon was last said to be offline.
    offline: String,
    tx: mpsc::SyncSender<IpcEvent>,
    waiting: VecDeque<IpcEvent>,
}

impl Outbox {
    fn post(&mut self, event: IpcEvent) {
        self.waiting.retain(|old| !supersedes(&event, old));
        self.waiting.push_back(event);
        self.flush();
    }

    fn flush(&mut self) {
        while let Some(event) = self.waiting.pop_front() {
            match self.tx.try_send(event) {
                Ok(()) => {}
                Err(mpsc::TrySendError::Full(event)) => {
                    self.waiting.push_front(event);
                    return;
                }
                Err(mpsc::TrySendError::Disconnected(_)) => self.waiting.clear(),
            }
        }
    }
}

fn supersedes(new: &IpcEvent, old: &IpcEvent) -> bool {
    use IpcEvent::{CommandFailed, CommandSucceeded, CommandWaiting};
    let command = |event: &IpcEvent| match event {
        CommandSucceeded { command_id, .. }
        | CommandFailed { command_id, .. }
        | CommandWaiting { command_id, .. } => Some(*command_id),
        _ => None,
    };
    match (new, old) {
        (IpcEvent::Status(_), IpcEvent::Status(_))
        | (IpcEvent::Connected, IpcEvent::Connected | IpcEvent::Disconnected(_))
        // A status from before the daemon was lost is no longer true.
        | (
            IpcEvent::Disconnected(_),
            IpcEvent::Connected | IpcEvent::Disconnected(_) | IpcEvent::Status(_),
        ) => true,
        _ => command(new).is_some() && command(new) == command(old),
    }
}

struct Worker {
    target: WorkerTarget,
    events: Outbox,
    connection_state: DaemonConnection,
    held: Vec<Held>,
}

impl Worker {
    /// `false` ends the worker.
    fn handle(&mut self, command: IpcCommand) -> bool {
        match command {
            IpcCommand::Shutdown => {
                // One last try, so a saved file is not left unread.
                for held in std::mem::take(&mut self.held) {
                    self.send(held);
                }
                // The UI is leaving and reads until the worker has gone.
                for event in self.events.waiting.drain(..) {
                    let _ = self.events.tx.send(event);
                }
                return false;
            }
            IpcCommand::Send {
                command_id,
                action,
                request,
            } => {
                self.held.retain(|held| slot(held.action) != slot(action));
                let now = Instant::now();
                self.send(Held {
                    command_id,
                    action,
                    request,
                    since: now,
                    retry_at: now,
                });
            }
            IpcCommand::DiscoverMonitors => discover_in_background(&self.target, &self.events.tx),
        }
        true
    }

    fn retry_due(&mut self) {
        let now = Instant::now();
        let (due, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.held)
            .into_iter()
            .partition(|held| held.retry_at <= now);
        self.held = waiting;
        for held in due {
            self.send(held);
        }
    }

    fn send(&mut self, mut held: Held) {
        let Held {
            command_id, action, ..
        } = held;
        let start = Instant::now();
        tracing::info!(
            command_id,
            action = ?action,
            request = held.request.name(),
            "tui_ipc_request_dispatched"
        );

        let outcome = exchange(
            &self.target,
            held.request.clone(),
            &mut self.events,
            &mut self.connection_state,
        );
        let duration_ms = start.elapsed().as_millis() as u64;
        match outcome {
            Ok(message) => {
                tracing::info!(command_id, action = ?action, duration_ms, response = %message, "tui_ipc_request_succeeded");
                self.events.post(IpcEvent::CommandSucceeded {
                    command_id,
                    action,
                    message,
                });
                self.poll_status();
            }
            Err((ErrorCategory::Busy, _))
                if held.since.elapsed() < self.target.busy_retry.give_up =>
            {
                held.retry_at = Instant::now() + self.target.busy_retry.every;
                self.held.push(held);
                self.events
                    .post(IpcEvent::CommandWaiting { command_id, action });
            }
            Err((error_category, message)) => {
                tracing::warn!(command_id, action = ?action, duration_ms, category = ?error_category, error = %message, "tui_ipc_request_failed");
                self.events.post(IpcEvent::CommandFailed {
                    command_id,
                    action,
                    error_category,
                    message,
                });
            }
        }
    }

    fn poll_status(&mut self) {
        self.events.flush();
        poll_daemon_status(&self.target, &mut self.events, &mut self.connection_state);
    }
}

/// Sends one request: the daemon's acknowledgement, or what went wrong.
fn exchange(
    target: &WorkerTarget,
    request: Request,
    events: &mut Outbox,
    connection_state: &mut DaemonConnection,
) -> Result<String, (ErrorCategory, String)> {
    let socket = target.socket().map_err(|error| {
        mark_disconnected(events, connection_state, error.to_string());
        (
            ErrorCategory::DaemonUnavailable,
            String::from(tr("daemon socket not found")),
        )
    })?;

    match socket.send_request(&RequestEnvelope::new(request)) {
        Ok(response) => {
            mark_connected(events, connection_state);
            let kind_name = response.kind_name();
            match response.response {
                Response::Ack { message } => Ok(message),
                Response::Error {
                    code: ErrorCode::Busy,
                    message,
                } => Err((ErrorCategory::Busy, message)),
                Response::Error { message, .. } => Err((ErrorCategory::DaemonRejected, message)),
                _ => Err((
                    ErrorCategory::Transport,
                    crate::tr_format!("unexpected daemon response: {kind_name}"),
                )),
            }
        }
        Err(IpcError::Unavailable { message, .. }) => {
            mark_disconnected(events, connection_state, message.clone());
            Err((
                ErrorCategory::DaemonUnavailable,
                crate::tr_format!("daemon unavailable ({message})"),
            ))
        }
        Err(IpcError::Io { source, .. }) if is_timeout(source.kind()) => Err((
            ErrorCategory::Timeout,
            String::from(tr("daemon did not respond (timeout)")),
        )),
        Err(error) => {
            mark_disconnected(events, connection_state, error.to_string());
            Err((ErrorCategory::Transport, error.to_string()))
        }
    }
}

/// A second probe replaces the first when it found more, or as much and
/// finished.
fn retry_is_better((found, incomplete): (usize, bool), first_found: usize) -> bool {
    found > first_found || (found == first_found && !incomplete)
}

/// The daemon is there and its answer makes no sense to this program.
pub(crate) const UNREADABLE_DAEMON: &str = "The daemon's answer cannot be read, probably because \
     it is another version. Restart sunreactord, then this screen.";

/// A read or write that ran out of time: Unix reports it either way.
fn is_timeout(kind: std::io::ErrorKind) -> bool {
    matches!(
        kind,
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
    )
}

fn poll_daemon_status(
    target: &WorkerTarget,
    events: &mut Outbox,
    connection_state: &mut DaemonConnection,
) {
    let reason = match target.socket() {
        Ok(socket) => match socket.send_request(&RequestEnvelope::new(Request::Status)) {
            Ok(response) => {
                let kind_name = response.kind_name();
                match response.response {
                    Response::Status { status } => {
                        mark_connected(events, connection_state);
                        events.post(IpcEvent::Status(Box::new(status)));
                        return;
                    }
                    // A daemon of another version refuses the request; say so.
                    Response::Error { message, .. } => message,
                    _ => {
                        tracing::warn!(kind_name, "unexpected_daemon_response");
                        String::from(UNREADABLE_DAEMON)
                    }
                }
            }
            Err(IpcError::Json { .. } | IpcError::Protocol { .. }) => {
                String::from(UNREADABLE_DAEMON)
            }
            Err(error) => error.to_string(),
        },
        Err(error) => error.to_string(),
    };
    mark_disconnected(events, connection_state, reason);
}

/// Notifies the UI thread if the daemon connection transitions to connected.
fn mark_connected(events: &mut Outbox, state: &mut DaemonConnection) {
    if *state != DaemonConnection::Connected {
        events.post(IpcEvent::Connected);
        *state = DaemonConnection::Connected;
    }
}

/// Notifies the UI thread if the daemon connection transitions to disconnected.
fn mark_disconnected(events: &mut Outbox, state: &mut DaemonConnection, reason: String) {
    if *state != DaemonConnection::Disconnected || events.offline != reason {
        events.offline.clone_from(&reason);
        events.post(IpcEvent::Disconnected(reason));
        *state = DaemonConnection::Disconnected;
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::time::Duration;

    use super::{spawn_ipc_worker, IpcCommand, IpcEvent, WorkerTarget};
    use crate::ipc::ControlSocket;
    use crate::tui::model::MonitorWorkspaceState;
    use crate::tui::update::{self, Message};
    use crate::tui::Model;

    #[test]
    fn a_new_reason_for_being_offline_replaces_the_old_one() {
        let temp = tempfile::tempdir().expect("temporary directory should be created");
        let socket = temp.path().join("control.sock");
        let target = WorkerTarget {
            socket_override: Some(ControlSocket {
                path: socket.clone(),
            }),
            hardware_discovery: false,
            busy_retry: super::BusyRetry::default(),
        };
        let (_commands, events) = spawn_ipc_worker(Duration::from_millis(50), target);
        let offline = || match events.recv_timeout(Duration::from_secs(5)).expect("event") {
            IpcEvent::Disconnected(reason) => reason,
            _ => panic!("expected to stay offline"),
        };
        assert!(offline().contains("not reachable"));
        // Back, and answering nonsense.
        let listener = std::os::unix::net::UnixListener::bind(&socket).expect("bind");
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let _ = std::io::Read::read(&mut stream, &mut [0; 512]);
                let _ = std::io::Write::write_all(&mut stream, b"nonsense\n");
            }
        });
        assert_eq!(offline(), super::UNREADABLE_DAEMON);
    }

    #[test]
    fn shows_daemon_unavailable_after_the_first_failed_status_poll() {
        let temp = tempfile::tempdir().expect("temporary directory should be created");
        let target = WorkerTarget {
            socket_override: Some(ControlSocket {
                path: temp.path().join("missing.sock"),
            }),
            hardware_discovery: false,
            busy_retry: super::BusyRetry::default(),
        };
        let (command_tx, event_rx) = spawn_ipc_worker(Duration::from_secs(30), target);

        let event = event_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("the initial failed poll should report a disconnected daemon");
        assert!(matches!(event, IpcEvent::Disconnected(_)));

        let mut model = Model::new();
        update::update(&mut model, Message::Ipc(event));
        assert_eq!(
            model.monitor_workspace_state(),
            MonitorWorkspaceState::DaemonUnavailable
        );

        command_tx
            .send(IpcCommand::Shutdown)
            .expect("worker should accept shutdown");
    }
}

#[cfg(test)]
mod decision_tests {
    #[test]
    fn a_retry_wins_only_with_more_or_a_finished_equal() {
        use super::retry_is_better;
        assert!(retry_is_better((2, true), 1));
        assert!(retry_is_better((1, false), 1));
        assert!(!retry_is_better((1, true), 1));
        assert!(!retry_is_better((0, false), 1));
    }

    #[test]
    fn only_a_timeout_counts_as_one() {
        use std::io::ErrorKind;
        assert!(super::is_timeout(ErrorKind::TimedOut));
        assert!(super::is_timeout(ErrorKind::WouldBlock));
        assert!(!super::is_timeout(ErrorKind::BrokenPipe));
    }
}
