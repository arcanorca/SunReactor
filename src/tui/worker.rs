use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use super::model::{ActionKind, DaemonConnection, ErrorCategory};
use crate::ipc::{ControlSocket, IpcError, Request, RequestEnvelope, Response, StatusResponse};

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
        let mut connection_state = DaemonConnection::Unknown;

        loop {
            loop {
                match cmd_rx.try_recv() {
                    Ok(IpcCommand::Shutdown) => return,
                    Ok(IpcCommand::Send {
                        command_id,
                        action,
                        request,
                    }) => {
                        send_ipc_request(
                            &target,
                            command_id,
                            action,
                            request,
                            &evt_tx,
                            &mut connection_state,
                        );
                    }
                    Ok(IpcCommand::DiscoverMonitors) => discover_in_background(&target, &evt_tx),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => return,
                }
            }

            poll_daemon_status(&target, &evt_tx, &mut connection_state);

            match cmd_rx.recv_timeout(poll_interval) {
                Ok(IpcCommand::Shutdown) => return,
                Ok(IpcCommand::Send {
                    command_id,
                    action,
                    request,
                }) => {
                    send_ipc_request(
                        &target,
                        command_id,
                        action,
                        request,
                        &evt_tx,
                        &mut connection_state,
                    );
                }
                Ok(IpcCommand::DiscoverMonitors) => discover_in_background(&target, &evt_tx),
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

fn send_ipc_request(
    target: &WorkerTarget,
    command_id: u64,
    action: ActionKind,
    request: Request,
    evt_tx: &mpsc::SyncSender<IpcEvent>,
    connection_state: &mut DaemonConnection,
) {
    let start = Instant::now();
    tracing::info!(
        command_id,
        action = ?action,
        request = request.name(),
        "tui_ipc_request_dispatched"
    );

    let outcome = exchange(target, request, evt_tx, connection_state);
    let duration_ms = start.elapsed().as_millis() as u64;
    match outcome {
        Ok(message) => {
            tracing::info!(command_id, action = ?action, duration_ms, response = %message, "tui_ipc_request_succeeded");
            let _ = evt_tx.try_send(IpcEvent::CommandSucceeded {
                command_id,
                action,
                message,
            });
            poll_daemon_status(target, evt_tx, connection_state);
        }
        Err((error_category, message)) => {
            tracing::warn!(command_id, action = ?action, duration_ms, category = ?error_category, error = %message, "tui_ipc_request_failed");
            let _ = evt_tx.try_send(IpcEvent::CommandFailed {
                command_id,
                action,
                error_category,
                message,
            });
        }
    }
}

/// Sends one request: the daemon's acknowledgement, or what went wrong.
fn exchange(
    target: &WorkerTarget,
    request: Request,
    evt_tx: &mpsc::SyncSender<IpcEvent>,
    connection_state: &mut DaemonConnection,
) -> Result<String, (ErrorCategory, String)> {
    let socket = target.socket().map_err(|error| {
        mark_disconnected(evt_tx, connection_state, error.to_string());
        (
            ErrorCategory::DaemonUnavailable,
            String::from("daemon socket not found"),
        )
    })?;

    match socket.send_request(&RequestEnvelope::new(request)) {
        Ok(response) => {
            mark_connected(evt_tx, connection_state);
            let kind_name = response.kind_name();
            match response.response {
                Response::Ack { message } => Ok(message),
                Response::Error { message, .. } => Err((ErrorCategory::DaemonRejected, message)),
                _ => Err((
                    ErrorCategory::Transport,
                    format!("unexpected daemon response: {kind_name}"),
                )),
            }
        }
        Err(IpcError::Unavailable { message, .. }) => {
            mark_disconnected(evt_tx, connection_state, message.clone());
            Err((
                ErrorCategory::DaemonUnavailable,
                format!("daemon unavailable ({message})"),
            ))
        }
        Err(IpcError::Io { source, .. }) if is_timeout(source.kind()) => Err((
            ErrorCategory::Timeout,
            String::from("daemon did not respond (timeout)"),
        )),
        Err(error) => {
            mark_disconnected(evt_tx, connection_state, error.to_string());
            Err((ErrorCategory::Transport, error.to_string()))
        }
    }
}

/// A second probe replaces the first when it found more, or as much and
/// finished.
fn retry_is_better((found, incomplete): (usize, bool), first_found: usize) -> bool {
    found > first_found || (found == first_found && !incomplete)
}

/// A read or write that ran out of time: Unix reports it either way.
fn is_timeout(kind: std::io::ErrorKind) -> bool {
    matches!(
        kind,
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
    )
}

fn poll_daemon_status(
    target: &WorkerTarget,
    evt_tx: &mpsc::SyncSender<IpcEvent>,
    connection_state: &mut DaemonConnection,
) {
    let reason = match target.socket() {
        Ok(socket) => match socket.send_request(&RequestEnvelope::new(Request::Status)) {
            Ok(response) => {
                let kind_name = response.kind_name();
                match response.response {
                    Response::Status { status } => {
                        mark_connected(evt_tx, connection_state);
                        let _ = evt_tx.try_send(IpcEvent::Status(Box::new(status)));
                        return;
                    }
                    // A daemon of another version refuses the request; say so.
                    Response::Error { message, .. } => message,
                    _ => format!("unexpected daemon response: {kind_name}"),
                }
            }
            Err(error) => error.to_string(),
        },
        Err(error) => error.to_string(),
    };
    mark_disconnected(evt_tx, connection_state, reason);
}

/// Notifies the UI thread if the daemon connection transitions to connected.
fn mark_connected(evt_tx: &mpsc::SyncSender<IpcEvent>, state: &mut DaemonConnection) {
    if *state != DaemonConnection::Connected {
        let _ = evt_tx.try_send(IpcEvent::Connected);
        *state = DaemonConnection::Connected;
    }
}

/// Notifies the UI thread if the daemon connection transitions to disconnected.
fn mark_disconnected(
    evt_tx: &mpsc::SyncSender<IpcEvent>,
    state: &mut DaemonConnection,
    reason: String,
) {
    if *state != DaemonConnection::Disconnected {
        let _ = evt_tx.try_send(IpcEvent::Disconnected(reason));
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
    fn shows_daemon_unavailable_after_the_first_failed_status_poll() {
        let temp = tempfile::tempdir().expect("temporary directory should be created");
        let target = WorkerTarget {
            socket_override: Some(ControlSocket {
                path: temp.path().join("missing.sock"),
            }),
            hardware_discovery: false,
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
