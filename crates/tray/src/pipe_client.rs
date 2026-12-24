//! Background pipe client worker: one request at a time, quiet reconnect,
//! 30 s closed-panel cadence, zero polling while locked or display is off.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use sunreactor::ipc::{Request, RequestEnvelope, Response};
use sunreactor_panel::RequestId;

/// Status poll interval when the panel is open.
pub const OPEN_POLL_INTERVAL: Duration = Duration::from_secs(3);
/// Maximum status poll interval when the panel is closed (requirements: at most every 30 s).
pub const CLOSED_POLL_INTERVAL: Duration = Duration::from_secs(30);

/// Abstract transport so tests run with fakes on both Linux and Windows.
pub trait PipeBackend: Send + 'static {
    fn send(&mut self, request: Request) -> Result<Response, String>;
}

/// Event delivered from the pipe thread back to the UI thread.
#[derive(Debug, Clone)]
pub enum PipeEvent {
    Response {
        reply_to: Option<RequestId>,
        #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
        response: Box<Response>,
    },
    Disconnected {
        reply_to: Option<RequestId>,
    },
}

/// Commands queued onto the pipe thread (kept minimal and deduplicated).
#[derive(Debug)]
struct SharedState {
    panel_open: bool,
    session_locked: bool,
    display_off: bool,
    quit: bool,
    pending: VecDeque<(Option<RequestId>, Request)>,
    poll_now: bool,
}

impl SharedState {
    fn polling_allowed(&self) -> bool {
        self.panel_open || (!self.session_locked && !self.display_off)
    }

    fn poll_interval(&self) -> Duration {
        if self.panel_open {
            OPEN_POLL_INTERVAL
        } else {
            CLOSED_POLL_INTERVAL
        }
    }
}

/// Handle to the dedicated pipe worker thread.
pub struct PipeClient {
    shared: Arc<(Mutex<SharedState>, Condvar)>,
    thread: Option<JoinHandle<()>>,
}

impl PipeClient {
    pub fn spawn<B, F>(backend: B, on_event: F) -> Self
    where
        B: PipeBackend,
        F: FnMut(PipeEvent) + Send + 'static,
    {
        let shared = Arc::new((
            Mutex::new(SharedState {
                panel_open: false,
                session_locked: false,
                display_off: false,
                quit: false,
                pending: VecDeque::new(),
                // Fetch initial status immediately so the tray icon shows real state.
                poll_now: true,
            }),
            Condvar::new(),
        ));
        let worker_shared = Arc::clone(&shared);
        let thread = thread::Builder::new()
            .name(String::from("tray-pipe"))
            .spawn(move || run_worker(backend, worker_shared, on_event))
            .expect("spawn tray-pipe thread");
        Self {
            shared,
            thread: Some(thread),
        }
    }

    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub fn set_panel_open(&self, open: bool) {
        let (lock, cv) = &*self.shared;
        if let Ok(mut s) = lock.lock() {
            let became_open = open && !s.panel_open;
            s.panel_open = open;
            if became_open {
                s.poll_now = true;
            }
            cv.notify_one();
        }
    }

    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub fn set_session_locked(&self, locked: bool) {
        let (lock, cv) = &*self.shared;
        if let Ok(mut s) = lock.lock() {
            let woke = s.session_locked && !locked;
            s.session_locked = locked;
            if woke {
                s.poll_now = true;
            }
            cv.notify_one();
        }
    }

    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub fn set_display_off(&self, off: bool) {
        let (lock, cv) = &*self.shared;
        if let Ok(mut s) = lock.lock() {
            let woke = s.display_off && !off;
            s.display_off = off;
            if woke {
                s.poll_now = true;
            }
            cv.notify_one();
        }
    }

    pub fn send(&self, reply_to: Option<RequestId>, request: Request) {
        let (lock, cv) = &*self.shared;
        if let Ok(mut s) = lock.lock() {
            s.pending.push_back((reply_to, request));
            cv.notify_one();
        }
    }

    pub fn request_status_now(&self) {
        let (lock, cv) = &*self.shared;
        if let Ok(mut s) = lock.lock() {
            s.poll_now = true;
            cv.notify_one();
        }
    }

    pub fn shutdown(&mut self) {
        let (lock, cv) = &*self.shared;
        if let Ok(mut s) = lock.lock() {
            s.quit = true;
            cv.notify_all();
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for PipeClient {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn run_worker<B, F>(mut backend: B, shared: Arc<(Mutex<SharedState>, Condvar)>, mut on_event: F)
where
    B: PipeBackend,
    F: FnMut(PipeEvent),
{
    let mut last_poll: Option<Instant> = None;
    let mut was_connected: Option<bool> = None;

    loop {
        let (reply_to, request, is_poll) = {
            let (lock, cv) = &*shared;
            let mut s = lock.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if s.quit {
                    return;
                }
                if let Some((id, req)) = s.pending.pop_front() {
                    break (id, req, false);
                }
                if s.polling_allowed() {
                    let due = if s.poll_now {
                        Duration::ZERO
                    } else if let Some(prev) = last_poll {
                        s.poll_interval().saturating_sub(prev.elapsed())
                    } else {
                        Duration::ZERO
                    };
                    if due.is_zero() {
                        s.poll_now = false;
                        break (None, Request::Status, true);
                    }
                    s = cv.wait_timeout(s, due).unwrap_or_else(|e| e.into_inner()).0;
                } else {
                    s = cv.wait(s).unwrap_or_else(|e| e.into_inner());
                }
            }
        };

        if is_poll {
            last_poll = Some(Instant::now());
        }

        // One request at a time, quiet reconnect on failure.
        match backend.send(request) {
            Ok(response) => {
                was_connected = Some(true);
                on_event(PipeEvent::Response {
                    reply_to,
                    response: Box::new(response),
                });
            }
            Err(_) => {
                // Connection state and the reply to a panel request are separate:
                // emit the icon-visible disconnect transition once AND still
                // answer the pending panel request.
                let connection_changed = was_connected != Some(false);
                was_connected = Some(false);
                if connection_changed {
                    on_event(PipeEvent::Disconnected { reply_to: None });
                }
                if reply_to.is_some() {
                    on_event(PipeEvent::Disconnected { reply_to });
                }
            }
        }
    }
}

/// Real Windows named-pipe backend using the existing `ControlSocket` client.
#[cfg(target_os = "windows")]
#[derive(Debug, Default)]
pub struct WindowsPipeBackend;

#[cfg(target_os = "windows")]
impl PipeBackend for WindowsPipeBackend {
    fn send(&mut self, request: Request) -> Result<Response, String> {
        let socket = sunreactor::platform::windows::pipe::ControlSocket::from_runtime()
            .map_err(|e| e.to_string())?;
        let envelope = socket
            .send_request(&RequestEnvelope::new(request))
            .map_err(|e| e.to_string())?;
        Ok(envelope.response)
    }
}

// Keep `RequestEnvelope` used only on Windows without warning on Linux.
#[cfg(not(target_os = "windows"))]
#[allow(dead_code)]
fn _unused_envelope(_: RequestEnvelope) {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;

    fn spawn_channel<B: PipeBackend>(backend: B) -> (PipeClient, mpsc::Receiver<PipeEvent>) {
        let (tx, rx) = mpsc::channel();
        let client = PipeClient::spawn(backend, move |ev| {
            let _ = tx.send(ev);
        });
        (client, rx)
    }

    struct FakeBackend {
        log: Arc<Mutex<Vec<Request>>>,
        offline: Arc<AtomicBool>,
    }

    impl PipeBackend for FakeBackend {
        fn send(&mut self, request: Request) -> Result<Response, String> {
            self.log.lock().unwrap().push(request.clone());
            if self.offline.load(Ordering::Acquire) {
                return Err(String::from("pipe missing"));
            }
            Ok(match request {
                Request::Ping => Response::Pong {
                    message: String::from("pong"),
                },
                _ => Response::Ack {
                    message: String::from("ok"),
                },
            })
        }
    }

    #[test]
    fn preserves_request_order_and_ids_one_at_a_time() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let offline = Arc::new(AtomicBool::new(false));
        let (mut client, rx) = spawn_channel(FakeBackend {
            log: Arc::clone(&log),
            offline,
        });

        client.send(Some(10), Request::Ping);
        client.send(Some(20), Request::Resume);
        client.send(Some(30), Request::Suspend { minutes: Some(60) });

        let mut got = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(2);
        while got.len() < 3 && Instant::now() < deadline {
            if let Ok(PipeEvent::Response {
                reply_to: Some(id), ..
            }) = rx.recv_timeout(Duration::from_millis(200))
            {
                got.push(id);
            }
        }
        client.shutdown();
        assert_eq!(got, vec![10, 20, 30]);
    }

    #[test]
    fn reconnects_quietly_without_spamming_disconnects() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let offline = Arc::new(AtomicBool::new(true));
        let (mut client, rx) = spawn_channel(FakeBackend {
            log,
            offline: Arc::clone(&offline),
        });

        // Initial poll fails -> emits Disconnected once.
        let first = rx
            .recv_timeout(Duration::from_secs(2))
            .expect("initial disconnect");
        assert!(matches!(first, PipeEvent::Disconnected { reply_to: None }));

        // Second background poll while still offline must stay quiet.
        client.request_status_now();
        thread::sleep(Duration::from_millis(80));
        assert!(
            rx.try_recv().is_err(),
            "repeated offline poll should be quiet"
        );

        // Daemon comes back -> quiet reconnect succeeds on next poll.
        offline.store(false, Ordering::Release);
        client.request_status_now();
        let recovered = rx
            .recv_timeout(Duration::from_secs(2))
            .expect("reconnected");
        assert!(matches!(
            recovered,
            PipeEvent::Response { reply_to: None, .. }
        ));
        client.shutdown();
    }

    #[test]
    fn failing_panel_request_emits_connection_lost_and_request_reply() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let offline = Arc::new(AtomicBool::new(false));
        let (mut client, rx) = spawn_channel(FakeBackend {
            log,
            offline: Arc::clone(&offline),
        });

        // Initial poll connects.
        let initial = rx.recv_timeout(Duration::from_secs(2)).expect("initial ok");
        assert!(matches!(
            initial,
            PipeEvent::Response { reply_to: None, .. }
        ));

        // Daemon dies before a panel request is sent.
        offline.store(true, Ordering::Release);
        client.send(Some(7), Request::Ping);

        let ev1 = rx
            .recv_timeout(Duration::from_secs(2))
            .expect("connection lost event");
        let ev2 = rx
            .recv_timeout(Duration::from_secs(2))
            .expect("request reply disconnect");
        assert!(matches!(ev1, PipeEvent::Disconnected { reply_to: None }));
        assert!(matches!(ev2, PipeEvent::Disconnected { reply_to: Some(7) }));

        // Next failing background poll stays quiet.
        client.request_status_now();
        thread::sleep(Duration::from_millis(80));
        assert!(
            rx.try_recv().is_err(),
            "repeated offline poll should stay quiet"
        );
        client.shutdown();
    }

    #[test]
    fn closed_panel_does_not_poll_while_locked_or_display_off() {
        let s = SharedState {
            panel_open: false,
            session_locked: false,
            display_off: false,
            quit: false,
            pending: VecDeque::new(),
            poll_now: false,
        };
        assert!(s.polling_allowed());
        assert_eq!(s.poll_interval(), Duration::from_secs(30));

        let locked = SharedState {
            session_locked: true,
            ..SharedState {
                panel_open: false,
                session_locked: false,
                display_off: false,
                quit: false,
                pending: VecDeque::new(),
                poll_now: false,
            }
        };
        assert!(!locked.polling_allowed());

        let off = SharedState {
            display_off: true,
            ..SharedState {
                panel_open: false,
                session_locked: false,
                display_off: false,
                quit: false,
                pending: VecDeque::new(),
                poll_now: false,
            }
        };
        assert!(!off.polling_allowed());
    }
}
