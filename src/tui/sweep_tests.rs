//! No terminal size, daemon answer or key sequence may panic the view.

use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::{backend::TestBackend, Terminal};

use super::caps::{ColorDepth, TerminalCaps};
use super::model::{DaemonConnection, Tab};
use super::test_support::{dummy_status, dummy_weather_status, press, two_monitor_model};
use super::update::{self, Message};
use super::{ui, Model};
use crate::ipc::{DisplayProblem, ProblemCode, StatusResponse};

/// Values at the edges of what the protocol allows.
fn hostile_status() -> StatusResponse {
    let long = "Ünïcode 日本語 name ".repeat(20);
    let problem = DisplayProblem {
        code: ProblemCode::Unknown,
        message: long.clone(),
        fix: Some("x".repeat(400)),
    };
    let mut status = dummy_status(12);
    status.display_problem = Some(problem.clone());
    status.location_approximate = true;
    status.sunrise_epoch_s = Some(u64::MAX);
    status.sunset_epoch_s = Some(0);
    status.suspend_until_epoch_s = Some(u64::MAX);
    status.suspended = true;
    status.solar_elevation = Some(f64::NAN);
    for monitor in &mut status.monitors {
        monitor.logical_id.push_str(&long);
        monitor.last_applied_percent = Some(255);
        monitor.backoff_until_epoch_s = Some(u64::MAX);
        monitor.problem = Some(problem.clone());
        monitor.control_path = Some(long.clone());
    }
    let mut weather = dummy_weather_status(true, true, false, Some(255), Some(f64::NAN), 40);
    weather.temperature = Some(f32::INFINITY);
    weather.fetched_at_epoch_s = Some(u64::MAX);
    weather.last_error = Some(long);
    for point in &mut weather.forecast {
        point.temperature = f32::NAN;
        point.dt_epoch_s = u64::MAX;
    }
    status.weather = Some(weather);
    status
}

fn scenarios() -> Vec<Model> {
    let empty = Model::new();
    let mut ready = two_monitor_model();
    let mut status = dummy_status(2);
    status.weather = Some(dummy_weather_status(
        true,
        true,
        false,
        Some(60),
        Some(0.8),
        12,
    ));
    ready.status = Some(status);
    ready.refresh_monitor_milestones();
    let mut hostile = two_monitor_model();
    update::update(
        &mut hostile,
        Message::Ipc(super::worker::IpcEvent::Status(Box::new(hostile_status()))),
    );
    let mut offline = Model::new();
    offline.daemon_connection = DaemonConnection::Disconnected;
    offline.daemon_error = Some("é".repeat(300));
    offline.config_error = Some("broken ".repeat(100));
    vec![empty, ready, hostile, offline]
}

#[test]
fn every_page_renders_at_every_size() {
    let widths = [1, 2, 20, 39, 40, 41, 59, 60, 72, 79, 80, 96, 120, 200, 300];
    let heights = [1, 2, 11, 12, 13, 17, 18, 23, 24, 31, 32, 60, 100];
    let mut models = scenarios();
    for width in widths {
        for height in heights {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            for model in &mut models {
                for tab in Tab::ALL {
                    model.active_tab = tab;
                    model.show_help = false;
                    terminal.draw(|f| ui::ui(f, model)).unwrap();
                    model.show_help = true;
                    terminal.draw(|f| ui::ui(f, model)).unwrap();
                }
            }
        }
    }
}

#[test]
fn every_capability_renders_and_ascii_stays_ascii() {
    let mut models = scenarios();
    let mut terminal = Terminal::new(TestBackend::new(120, 40)).unwrap();
    for depth in [
        ColorDepth::TrueColor,
        ColorDepth::Indexed,
        ColorDepth::Ansi,
        ColorDepth::Mono,
    ] {
        for model in &mut models {
            model.terminal_caps = TerminalCaps { depth, ascii: true };
            for tab in Tab::ALL {
                model.active_tab = tab;
                terminal.draw(|f| ui::ui(f, model)).unwrap();
                let buffer = terminal.backend().buffer();
                let odd = buffer.content.iter().find(|c| !c.symbol().is_ascii());
                assert!(odd.is_none(), "{:?} on {}", odd, tab.title());
            }
        }
    }
}

#[test]
fn random_key_sequences_never_panic() {
    let keys = [
        KeyCode::Up,
        KeyCode::Down,
        KeyCode::Left,
        KeyCode::Right,
        KeyCode::Enter,
        KeyCode::Esc,
        KeyCode::Tab,
        KeyCode::BackTab,
        KeyCode::PageUp,
        KeyCode::PageDown,
        KeyCode::Home,
        KeyCode::End,
        KeyCode::Backspace,
        KeyCode::Delete,
        KeyCode::Char(' '),
        KeyCode::Char('1'),
        KeyCode::Char('2'),
        KeyCode::Char('3'),
        KeyCode::Char('5'),
        KeyCode::Char('9'),
        KeyCode::Char('.'),
        KeyCode::Char('-'),
        KeyCode::Char('i'),
        KeyCode::Char('s'),
        KeyCode::Char('t'),
        KeyCode::Char('a'),
        KeyCode::Char('r'),
        KeyCode::Char('?'),
        KeyCode::Char('['),
        KeyCode::Char(']'),
    ];
    // A fixed seed keeps a failure reproducible.
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = |bound: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % bound as u64) as usize
    };
    let sizes = [(80, 24), (60, 18), (40, 12), (30, 10), (200, 60)];
    for mut model in scenarios() {
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        for step in 0..1500 {
            if step % 97 == 0 {
                let (width, height) = sizes[next(sizes.len())];
                terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            }
            let modifiers = if next(20) == 0 {
                KeyModifiers::CONTROL
            } else {
                KeyModifiers::NONE
            };
            press(&mut model, keys[next(keys.len())], modifiers);
            update::update(&mut model, Message::Tick);
            if step % 7 == 0 {
                terminal.draw(|f| ui::ui(f, &mut model)).unwrap();
            }
            model.should_quit = false;
        }
    }
}
