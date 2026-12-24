//! Minimal fake daemon over a Windows named pipe for Wine integration runs of
//! `sunreactor-tray.exe`. Reads `status` and `day_curve` JSON dumps produced by
//! `plasma/org.sunreactor.plasma/tools/fake_daemon.py --dump ...`.
//!
//! Usage: fake_pipe <status.json> <day_curve.json> <seconds>

#[cfg(target_os = "windows")]
fn main() {
    use std::io::{BufRead, BufReader, Write};
    use std::time::{Duration, Instant};
    use sunreactor::ipc::{Request, RequestEnvelope, Response, ResponseEnvelope};
    use sunreactor::platform::windows::pipe::ControlSocket;

    let mut args = std::env::args().skip(1);
    let status_path = args.next().expect("status json path");
    let curve_path = args.next().expect("day_curve json path");
    let secs: u64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(20);

    let status_json = std::fs::read_to_string(&status_path).expect("read status json");
    let curve_json = std::fs::read_to_string(&curve_path).expect("read curve json");

    let status_val: serde_json::Value =
        serde_json::from_str(&status_json).expect("parse status json");
    let status_resp: Response = if status_val.get("response").is_some() {
        serde_json::from_value(status_val).expect("decode status response")
    } else {
        serde_json::from_value(serde_json::json!({ "response": "status", "status": status_val }))
            .expect("wrap status response")
    };

    let curve_val: serde_json::Value = serde_json::from_str(&curve_json).expect("parse curve json");
    let curve_resp: Response = if curve_val.get("response").is_some() {
        serde_json::from_value(curve_val).expect("decode curve response")
    } else {
        serde_json::from_value(
            serde_json::json!({ "response": "day_curve", "day_curve": curve_val }),
        )
        .expect("wrap curve response")
    };

    let socket = ControlSocket::from_runtime().expect("pipe name");
    let listener = socket.bind_listener().expect("bind fake pipe");
    let deadline = Instant::now() + Duration::from_secs(secs);

    while Instant::now() < deadline {
        match listener.accept() {
            Ok(Some(stream)) => {
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                if reader.read_line(&mut line).is_ok() && !line.trim().is_empty() {
                    let resp = match serde_json::from_str::<RequestEnvelope>(&line) {
                        Ok(env) => match env.request {
                            Request::Ping => ResponseEnvelope::pong(),
                            Request::Status => ResponseEnvelope {
                                version: 1,
                                response: status_resp.clone(),
                            },
                            Request::DayCurve { .. } => ResponseEnvelope {
                                version: 1,
                                response: curve_resp.clone(),
                            },
                            _ => ResponseEnvelope::ack("ok (fake pipe)"),
                        },
                        Err(e) => ResponseEnvelope::error(
                            sunreactor::ipc::ErrorCode::InvalidRequest,
                            e.to_string(),
                        ),
                    };
                    let mut stream = reader.into_inner();
                    if let Ok(text) = serde_json::to_string(&resp) {
                        let _ = stream.write_all(text.as_bytes());
                        let _ = stream.write_all(b"\n");
                        let _ = stream.flush();
                    }
                }
            }
            Ok(None) => listener.wait_for_ipc_or_sleep(Duration::from_millis(50)),
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn main() {
    eprintln!("fake_pipe is built for Windows/Wine.");
}
