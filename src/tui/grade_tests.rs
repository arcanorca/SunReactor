//! G2 grading: reproductions. `cargo test g2_ -- --ignored`.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use ratatui::{backend::TestBackend, Terminal};

use super::caps::{ColorDepth, TerminalCaps};
use super::model::Tab;
use super::test_support::{buffer_text, dummy_status, dummy_weather_status, two_monitor_model};
use super::ui;
use super::worker::{spawn_ipc_worker, BusyRetry, IpcEvent, WorkerTarget};
use crate::ipc::{ControlSocket, ResponseEnvelope};

#[test]
#[ignore = "g2: a daemon that dies while the UI is not draining stays `connected`"]
fn g2_a_lost_daemon_is_reported_after_a_full_event_queue() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("control.sock");
    let listener = UnixListener::bind(&path).expect("bind");
    listener.set_nonblocking(true).expect("nonblocking");
    let stop = Arc::new(AtomicBool::new(false));
    let server = std::thread::spawn({
        let stop = Arc::clone(&stop);
        let path = path.clone();
        move || {
            let reply =
                serde_json::to_string(&ResponseEnvelope::status(dummy_status(1))).expect("json");
            while !stop.load(Ordering::SeqCst) {
                let Ok((stream, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(1));
                    continue;
                };
                stream.set_nonblocking(false).expect("blocking");
                let mut line = String::new();
                let _ = BufReader::new(&stream).read_line(&mut line);
                let _ = writeln!(&stream, "{reply}");
            }
            let _ = std::fs::remove_file(path);
        }
    });
    let (_commands, events) = spawn_ipc_worker(
        Duration::from_millis(2),
        WorkerTarget {
            socket_override: Some(ControlSocket { path }),
            hardware_discovery: false,
            busy_retry: BusyRetry::default(),
        },
    );
    // Ctrl+Z: nothing is read while more polls than the queue holds go by.
    std::thread::sleep(Duration::from_millis(800));
    stop.store(true, Ordering::SeqCst);
    server.join().expect("server");
    std::thread::sleep(Duration::from_millis(200));
    let mut lost = false;
    let (mut statuses, mut total) = (0, 0);
    while let Ok(event) = events.recv_timeout(Duration::from_millis(500)) {
        total += 1;
        match event {
            IpcEvent::Disconnected(_) => lost = true,
            IpcEvent::Status(_) => statuses += 1,
            _ => {}
        }
    }
    assert!(lost, "{total} events, {statuses} statuses, no Disconnected");
}

#[test]
#[ignore = "g2: committing cloud dimming forgets another unsaved edit"]
fn g2_cloud_dimming_keeps_other_unsaved_edits() {
    let mut model = two_monitor_model();
    model.active_tab = Tab::Settings;
    model.config_dirty = true;
    model.config.tui.show_logo = !model.config.tui.show_logo;
    assert!(model.commit_cloud_dimming_value(20));
    assert!(model.config_dirty, "the logo change will never be saved");
}

/// Prints every tab for a human look: `cargo test g2_dump -- --ignored --nocapture`.
#[test]
#[ignore = "g2: screen dump, not a check"]
fn g2_dump_screens() {
    let mut model = two_monitor_model();
    let mut status = dummy_status(2);
    status.weather = Some(dummy_weather_status(
        true,
        true,
        false,
        Some(60),
        Some(0.8),
        12,
    ));
    status.location_city = Some(String::from("東京"));
    model.status = Some(status);
    model.refresh_monitor_milestones();
    let size = |name: &str, default: u16| {
        std::env::var(name)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(default)
    };
    let (w, h) = (size("G2_W", 80), size("G2_H", 24));
    for (label, caps) in [
        ("truecolor", TerminalCaps::default()),
        (
            "mono-ascii",
            TerminalCaps {
                depth: ColorDepth::Mono,
                ascii: true,
            },
        ),
    ] {
        model.terminal_caps = caps;
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        for tab in Tab::ALL {
            model.active_tab = tab;
            terminal.draw(|f| ui::ui(f, &mut model)).unwrap();
            println!(
                "--- {label} {} {w}x{h}\n{}",
                tab.title(),
                buffer_text(terminal.backend().buffer())
            );
        }
    }
}

#[test]
#[ignore = "g2: the Monitors page is blank at the smallest supported size"]
fn g2_the_smallest_screen_still_shows_the_brightness() {
    let mut blank = Vec::new();
    for height in [12, 13] {
        let mut model = two_monitor_model();
        model.active_tab = Tab::Monitors;
        let mut terminal = Terminal::new(TestBackend::new(40, height)).unwrap();
        terminal.draw(|f| ui::ui(f, &mut model)).unwrap();
        if !buffer_text(terminal.backend().buffer()).contains("25%") {
            blank.push(height);
        }
    }
    assert!(blank.is_empty(), "no brightness value at 40x{blank:?}");
}
