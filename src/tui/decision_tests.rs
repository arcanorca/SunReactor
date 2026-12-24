//! Boundaries of the decisions behind the view: what each key and value does.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyModifiers};

use super::caps::{ColorDepth, TerminalCaps};
use super::model::{
    settings_index as setting, ActionKind, ActionState, ActiveModal, DaemonConnection,
    DaemonLifecycle, InputMode, MonitorDiscoveryState, MonitorWorkspaceState, Tab,
};
use super::test_support::{dummy_status, press, two_monitor_model};
use super::update::{self, Message};
use super::worker::IpcCommand;
use super::Model;

fn key(model: &mut Model, code: KeyCode) {
    press(model, code, KeyModifiers::NONE);
}

/// The commands the model sends from here on.
fn commands(model: &mut Model) -> mpsc::Receiver<IpcCommand> {
    let (tx, rx) = mpsc::sync_channel(16);
    model.ipc_tx = tx;
    rx
}

fn discovers(rx: &mpsc::Receiver<IpcCommand>) -> bool {
    rx.try_iter()
        .any(|command| matches!(command, IpcCommand::DiscoverMonitors))
}

fn on(tab: Tab, row: usize) -> Model {
    let mut model = two_monitor_model();
    model.active_tab = tab;
    model.active_setting = row;
    model
}

#[test]
fn discovery_starts_only_for_a_live_daemon_with_nothing_configured() {
    let mut model = Model::new();
    let rx = commands(&mut model);
    let ask = |model: &mut Model| {
        model.request_monitor_discovery_if_needed();
        discovers(&rx)
    };
    assert!(!ask(&mut model), "no status yet");
    let mut status = dummy_status(0);
    status.daemon_alive = false;
    model.status = Some(status);
    assert!(!ask(&mut model));
    let mut status = dummy_status(0);
    status.configured_monitors = 1;
    model.status = Some(status);
    assert!(!ask(&mut model));
    let mut status = dummy_status(1);
    status.configured_monitors = 0;
    model.status = Some(status);
    assert!(!ask(&mut model));
    model.status = Some(dummy_status(0));
    model.config.monitors = vec![crate::config::MonitorConfig::default()];
    assert!(!ask(&mut model));
    model.config.monitors.clear();
    assert!(ask(&mut model));
    assert!(!ask(&mut model), "one probe at a time");
    model.retry_monitor_discovery();
    assert!(!discovers(&rx), "not while one is running");
    model.monitor_discovery = MonitorDiscoveryState::NotRequested;
    model.retry_monitor_discovery();
    assert!(discovers(&rx));
}

#[test]
fn the_workspace_state_follows_the_evidence() {
    let mut model = two_monitor_model();
    let mut status = dummy_status(2);
    for monitor in &mut status.monitors {
        monitor.topology = Some("temporarily_unavailable".into());
    }
    model.status = Some(status.clone());
    let unavailable = MonitorWorkspaceState::ConfiguredUnavailable;
    assert_eq!(model.monitor_workspace_state(), unavailable);
    status.monitors[1].topology = None;
    model.status = Some(status.clone());
    assert_eq!(
        model.monitor_workspace_state(),
        MonitorWorkspaceState::Ready
    );
    for monitor in &mut status.monitors {
        monitor.enabled = false;
    }
    model.status = Some(status);
    assert_eq!(
        model.monitor_workspace_state(),
        MonitorWorkspaceState::Ready
    );
    // Configured on either side but not reported: unavailable, not "none".
    model.status = Some(dummy_status(0));
    assert_eq!(model.monitor_workspace_state(), unavailable);
    model.config.monitors.clear();
    let mut status = dummy_status(0);
    status.configured_monitors = 1;
    model.status = Some(status);
    assert_eq!(model.monitor_workspace_state(), unavailable);
}

#[test]
fn lifecycle_reports_the_strongest_condition() {
    let mut model = two_monitor_model();
    let mut status = dummy_status(1);
    status.desktop_idle_dimmed = true;
    model.status = Some(status.clone());
    assert_eq!(model.daemon_lifecycle(), DaemonLifecycle::IdleDimmed);
    status.desktop_idle_dimmed = false;
    status.daemon_alive = false;
    model.status = Some(status);
    assert_eq!(model.daemon_lifecycle(), DaemonLifecycle::Unreachable);
    let noon = model.local_time_at_epoch(12 * 3600).expect("a time");
    assert_eq!(noon.timestamp(), 12 * 3600);
}

#[test]
fn settings_rows_change_both_ways() {
    let mut model = on(Tab::Settings, setting::SHOW_LOGO);
    for row in [
        setting::SHOW_LOGO,
        setting::TIME_FORMAT,
        setting::TEMPERATURE_UNIT,
        setting::WEATHER_ENABLED,
        setting::EFFECTS,
    ] {
        model.active_setting = row;
        let snapshot = |model: &Model| {
            (
                model.config.tui.show_logo,
                model.config.tui.use_12h_time,
                model.config.tui.temperature_unit,
                model.config.weather.enabled,
                model.config.tui.effects,
            )
        };
        let before = snapshot(&model);
        model.config_dirty = false;
        model.toggle_active_setting();
        assert_ne!(snapshot(&model), before, "row {row}");
        assert!(model.config_dirty, "row {row}");
        assert_eq!(model.motion.level, model.config.tui.effects);
        model.cycle_active_setting_backward();
        assert_eq!(snapshot(&model), before, "row {row}");
    }
    // ← never opens the theme list; → does.
    model.active_setting = setting::THEME;
    model.cycle_active_setting_backward();
    assert!(matches!(model.active_modal, ActiveModal::None));
    model.toggle_active_setting();
    assert!(matches!(model.active_modal, ActiveModal::ThemeSelect(..)));
    let mut elsewhere = on(Tab::Location, setting::SHOW_LOGO);
    elsewhere.toggle_active_setting();
    assert!(!elsewhere.config_dirty);
}

#[test]
fn effects_off_stops_the_running_animation() {
    let mut model = on(Tab::Settings, setting::EFFECTS);
    model.config.tui.effects = crate::config::MotionLevel::Reduced;
    model.motion.trigger(
        crate::tui::motion::TransientKind::CurveMorph,
        Instant::now(),
        Duration::from_secs(5),
    );
    model.toggle_active_setting();
    if model.config.tui.effects == crate::config::MotionLevel::Off {
        assert!(model.motion.active_transient.is_none());
    }
}

#[test]
fn theme_list_keys_move_wrap_and_stop() {
    let themes = crate::config::ThemeId::all();
    let last = themes.len() - 1;
    let mut model = on(Tab::Settings, setting::THEME);
    model.config.tui.theme = themes[0].clone();
    model.toggle_active_setting();
    let at = |model: &Model| {
        themes
            .iter()
            .position(|theme| *theme == model.config.tui.theme)
            .expect("a theme")
    };
    for (code, expected) in [
        (KeyCode::Down, 1),
        (KeyCode::Char('j'), 2),
        (KeyCode::Up, 1),
        (KeyCode::Char('k'), 0),
        (KeyCode::Up, last),
        (KeyCode::Down, 0),
        (KeyCode::PageDown, 10),
        (KeyCode::PageUp, 0),
        (KeyCode::PageUp, 0),
        (KeyCode::End, last),
        (KeyCode::PageDown, last),
        (KeyCode::Home, 0),
    ] {
        key(&mut model, code);
        assert_eq!(at(&model), expected, "{code:?}");
    }
    key(&mut model, KeyCode::Down);
    key(&mut model, KeyCode::Enter);
    assert!(matches!(model.active_modal, ActiveModal::None));
    assert_eq!(at(&model), 1);
    assert!(
        matches!(model.action_state, ActionState::Pending { .. }),
        "saved"
    );
}

#[test]
fn cloud_dimming_steps_by_five_within_range() {
    let mut model = on(Tab::Settings, setting::CLOUD_DIMMING);
    let start = model.config.weather.cloud_dimming_percent();
    model.step_cloud_dimming(1);
    assert_eq!(model.config.weather.cloud_dimming_percent(), start + 5);
    model.step_cloud_dimming(-1);
    assert_eq!(model.config.weather.cloud_dimming_percent(), start);
    for _ in 0..20 {
        model.step_cloud_dimming(1);
    }
    assert_eq!(model.form.cloud_dimming_input.value(), "50");
    let sent = model.next_command_id;
    model.step_cloud_dimming(1);
    assert_eq!(model.next_command_id, sent, "nothing to send at the limit");
}

#[test]
fn a_superseded_cloud_change_is_still_settled() {
    let mut model = on(Tab::Settings, setting::CLOUD_DIMMING);
    let before = model.config.weather.cloud_dimming_percent();
    model.step_cloud_dimming(1);
    let (id, _) = model.pending_cloud_dimming.expect("sent to the daemon");
    model.suspend_writes();
    let failed = |command_id| {
        Message::Ipc(super::worker::IpcEvent::CommandFailed {
            command_id,
            action: ActionKind::SetCloudDimming,
            error_category: super::model::ErrorCategory::DaemonRejected,
            message: "no".into(),
        })
    };
    update::update(&mut model, failed(id + 100));
    assert!(model.pending_cloud_dimming.is_some());
    update::update(&mut model, failed(id));
    assert!(model.pending_cloud_dimming.is_none());
    assert_eq!(model.config.weather.cloud_dimming_percent(), before);
}

#[test]
fn keys_map_to_their_actions() {
    use super::input::{map_normal_key, UiAction as A};
    let plain = |code| map_normal_key(crossterm::event::KeyEvent::from(code));
    for (code, action) in [
        (KeyCode::Char('q'), A::Quit),
        (KeyCode::F(1), A::ToggleHelp),
        (KeyCode::PageUp, A::PageUp),
        (KeyCode::PageDown, A::PageDown),
        (KeyCode::Home, A::MoveFirst),
        (KeyCode::End, A::MoveLast),
        (KeyCode::Char('R'), A::RetryWeather),
    ] {
        assert_eq!(plain(code), Some(action), "{code:?}");
    }
    assert_eq!(plain(KeyCode::Char('c')), None, "only with Ctrl");
}

#[test]
fn help_scrolls_with_every_listed_key_and_clamps_on_screen() {
    let mut model = two_monitor_model();
    model.show_help = true;
    for (code, expected) in [
        (KeyCode::Down, 1),
        (KeyCode::Char('j'), 2),
        (KeyCode::Up, 1),
        (KeyCode::Char('k'), 0),
        (KeyCode::PageDown, 6),
        (KeyCode::PageUp, 0),
        (KeyCode::End, usize::MAX),
        (KeyCode::Home, 0),
    ] {
        key(&mut model, code);
        assert_eq!(model.help_scroll, expected, "{code:?}");
    }
    key(&mut model, KeyCode::End);
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    terminal.draw(|f| super::ui::ui(f, &mut model)).unwrap();
    assert!(model.help_scroll > 0 && model.help_scroll < 100);
    for close in [KeyCode::Esc, KeyCode::F(1), KeyCode::Char('q')] {
        model.show_help = true;
        key(&mut model, close);
        assert!(!model.show_help, "{close:?}");
    }
}

#[test]
fn a_tiny_terminal_accepts_only_quit() {
    let mut model = two_monitor_model();
    model.too_small = true;
    key(&mut model, KeyCode::Char('3'));
    assert_eq!(model.active_tab, Tab::Monitors);
    key(&mut model, KeyCode::Char('q'));
    assert!(model.should_quit);
}

#[test]
fn an_unsavable_edit_is_reported_once_then_discarded() {
    let mut model = two_monitor_model();
    model.form.fps_input = tui_input::Input::new("0".into());
    model.config_dirty = true;
    key(&mut model, KeyCode::Char('q'));
    assert!(!model.should_quit);
    assert!(
        matches!(&model.action_state, ActionState::Error { message, .. } if message.ends_with("discard"))
    );
    // Any other key means the user went back to fix it.
    key(&mut model, KeyCode::Down);
    key(&mut model, KeyCode::Char('q'));
    assert!(!model.should_quit);
    key(&mut model, KeyCode::Char('q'));
    assert!(model.should_quit);
}

#[test]
fn pasted_text_fills_the_field_and_is_never_a_command() {
    let mut model = on(Tab::Settings, setting::REFRESH_RATE);
    update::update(&mut model, Message::Paste("q".into()));
    assert!(!model.should_quit);
    model.form.fps_input = tui_input::Input::default();
    let typed = model.form.fps_input.value().to_string();
    update::update(&mut model, Message::Paste("77".into()));
    assert_eq!(model.form.fps_input.value(), typed, "not while browsing");
    model.input_mode = InputMode::Editing;
    update::update(&mut model, Message::Paste(" 2q4\n".into()));
    assert_eq!(model.form.fps_input.value(), "24");
}

#[test]
fn typing_outside_a_field_does_nothing_while_ctrl_is_held() {
    let mut model = on(Tab::Location, 3);
    model.start_editing();
    press(&mut model, KeyCode::Char('z'), KeyModifiers::CONTROL);
    assert_eq!(model.form.timezone_input.value(), "UTC");
}

#[test]
fn an_empty_key_field_keeps_the_key_until_it_is_edited() {
    let mut model = on(Tab::Settings, setting::WEATHER_API_KEY);
    model.config.weather.api_key = Some("secret".into());
    model.form = super::form::FormState::new(&model.config);
    key(&mut model, KeyCode::Enter);
    key(&mut model, KeyCode::Enter);
    assert_eq!(model.config.weather.api_key.as_deref(), Some("secret"));
    assert_eq!(model.input_mode, InputMode::Normal);
    key(&mut model, KeyCode::Enter);
    key(&mut model, KeyCode::Backspace);
    key(&mut model, KeyCode::Enter);
    assert_eq!(model.config.weather.api_key, None);
}

#[test]
fn a_city_without_a_match_says_so_and_coordinates_replace_the_city() {
    let mut model = on(Tab::Location, 0);
    model.config.location.city = "Ankara, TR".into();
    model.form = super::form::FormState::new(&model.config);
    key(&mut model, KeyCode::Enter);
    for character in "zzzzqqqq".chars() {
        key(&mut model, KeyCode::Char(character));
    }
    key(&mut model, KeyCode::Enter);
    assert_eq!(model.input_mode, InputMode::Editing);
    assert!(
        matches!(&model.action_state, ActionState::Error { message, .. } if message.starts_with("No city"))
    );
    key(&mut model, KeyCode::Esc);

    for row in [1, 2] {
        model.config.location.city = "Ankara, TR".into();
        model.form = super::form::FormState::new(&model.config);
        model.active_setting = row;
        assert!(!model.coordinates_changed());
        key(&mut model, KeyCode::Enter);
        key(&mut model, KeyCode::Enter);
        assert_eq!(model.config.location.city, "Ankara, TR", "unchanged");
        key(&mut model, KeyCode::Enter);
        press(&mut model, KeyCode::Char('u'), KeyModifiers::CONTROL);
        key(&mut model, KeyCode::Char('9'));
        assert!(model.coordinates_changed(), "row {row}");
        key(&mut model, KeyCode::Enter);
        assert_eq!(model.config.location.city, "", "row {row}");
    }
}

#[test]
fn every_form_row_edits_its_own_field() {
    for (tab, row, typed) in [
        (Tab::Location, 0, "7"),
        (Tab::Location, 1, "7"),
        (Tab::Location, 2, "7"),
        (Tab::Location, 3, "7"),
        (Tab::Settings, setting::REFRESH_RATE, "7"),
        (Tab::Settings, setting::IDLE_DIM, "7"),
        (Tab::Settings, setting::MANUAL_HOLD, "7"),
        (Tab::Settings, setting::SUSPEND_DURATION, "7"),
        (Tab::Settings, setting::CLOUD_DIMMING, "7"),
        (Tab::Settings, setting::WEATHER_API_KEY, "7"),
    ] {
        let mut model = on(tab, row);
        model.start_editing();
        press(&mut model, KeyCode::Char('u'), KeyModifiers::CONTROL);
        key(&mut model, KeyCode::Char('7'));
        let shown = model.active_input_ref().map(tui_input::Input::value);
        assert_eq!(shown, Some(typed), "{tab:?} row {row}");
        // The letter lands only in text fields.
        key(&mut model, KeyCode::Char('x'));
        let text = matches!(
            (tab, row),
            (Tab::Location, 0 | 3) | (Tab::Settings, setting::WEATHER_API_KEY)
        );
        let value = model.active_input_ref().expect("still editing").value();
        assert_eq!(value.ends_with('x'), text, "{tab:?} row {row}");
    }
}

#[test]
fn values_are_accepted_exactly_to_their_limits() {
    let model = two_monitor_model();
    let valid = |change: &dyn Fn(&mut super::form::FormState)| {
        let mut form = super::form::FormState::new(&model.config);
        change(&mut form);
        form.validate_values(&model.config).is_ok()
    };
    let input = |value: &str| tui_input::Input::new(value.into());
    for (value, ok) in [("0", false), ("1", true), ("120", true), ("121", false)] {
        assert_eq!(valid(&|f| f.fps_input = input(value)), ok, "fps {value}");
    }
    for (value, ok) in [("1440", true), ("1441", false)] {
        let idle = valid(&|f| f.desktop_idle_timeout_minutes_input = input(value));
        assert_eq!(idle, ok, "idle {value}");
    }
    for (value, ok) in [("50", true), ("51", false)] {
        let cloud = valid(&|f| f.cloud_dimming_input = input(value));
        assert_eq!(cloud, ok, "cloud {value}");
    }
    let max = crate::config::MAX_TRANSITION_GAMMA;
    for (value, ok) in [
        (max.to_string(), true),
        ((max + 0.01).to_string(), false),
        ("0".into(), false),
        ("-1".into(), false),
        ("inf".into(), false),
    ] {
        let gamma = valid(&|f| f.monitor_curve_inputs[0] = input(&value));
        assert_eq!(gamma, ok, "gamma {value}");
    }
    assert!(valid(&|f| f.monitor_inputs[0] = (input("40"), input("40"))));
    assert!(!valid(&|f| f.monitor_inputs[0] = (input("41"), input("40"))));
}

#[test]
fn idle_minutes_switch_the_sync_only_when_edited() {
    let model = two_monitor_model();
    let mut config = model.config.clone();
    config.daemon.desktop_idle_sync = true;
    config.daemon.desktop_idle_timeout_minutes = 10;
    let apply = |value: &str| {
        let mut form = super::form::FormState::new(&config);
        form.desktop_idle_timeout_minutes_input = tui_input::Input::new(value.into());
        let mut next = config.clone();
        form.apply_to_config(&mut next);
        (
            next.daemon.desktop_idle_sync,
            next.daemon.desktop_idle_timeout_minutes,
        )
    };
    assert_eq!(apply("10"), (true, 10));
    assert_eq!(apply("0"), (false, 10));
    assert_eq!(apply("5"), (true, 5));
}

#[test]
fn milestone_offsets_add_and_vanish_at_zero() {
    let mut model = two_monitor_model();
    model.refresh_monitor_milestones();
    model.active_tab = Tab::Limits;
    model.selected_monitor_milestone = 1;
    let offsets = |model: &Model| {
        model.config.monitors[0]
            .milestone_adjustments
            .iter()
            .map(|adjustment| adjustment.minutes_offset)
            .collect::<Vec<_>>()
    };
    let shift = super::actions::adjust_selected_monitor_milestone;
    super::actions::reset_selected_monitor_milestone(&mut model);
    assert!(offsets(&model).is_empty());
    shift(&mut model, 0);
    assert!(offsets(&model).is_empty());
    shift(&mut model, 1);
    shift(&mut model, 1);
    assert_eq!(offsets(&model), [2]);
    shift(&mut model, -2);
    assert!(offsets(&model).is_empty());
    shift(&mut model, i16::MAX);
    assert_eq!(offsets(&model), [720]);
    super::actions::reset_selected_monitor_milestone(&mut model);
    assert!(offsets(&model).is_empty());
}

#[test]
fn a_monitor_the_config_lacks_is_never_edited() {
    let mut model = two_monitor_model();
    model.config.monitors.truncate(1);
    model.form = super::form::FormState::new(&model.config);
    model.selected_monitor_id = None;
    model.selected_monitor = 1;
    model.clamp_monitor_selection();
    let before = model.config.monitors.clone();
    model.monitor_control_index = 0;
    model.step_monitor_range(1);
    model.step_monitor_curve(0.05);
    assert_eq!(model.config.monitors.len(), before.len());
    assert_eq!(model.config.monitors[0].min_pct, before[0].min_pct);
    assert!(!model.config_dirty);
}

#[test]
fn glyphs_become_readable_ascii() {
    let palette = crate::config::ThemeId::new("breeze").palette();
    let caps = TerminalCaps {
        depth: ColorDepth::TrueColor,
        ascii: true,
    };
    for (glyph, expected) in [
        ("╭", "+"),
        ("▁", "_"),
        ("▂", "."),
        ("▃", "."),
        ("▄", "="),
        ("▅", "="),
        ("█", "#"),
        ("▀", "#"),
        ("⠀", " "),
        ("⣿", "."),
        ("❯", ">"),
        ("▸", ">"),
        ("←", "<"),
        ("↵", "<"),
        ("↑", "^"),
        ("▲", "^"),
        ("↓", "v"),
        ("▼", "v"),
        ("●", "*"),
        ("✻", "*"),
        ("○", "o"),
        ("°", "o"),
        ("✓", "+"),
        ("✕", "x"),
        ("×", "x"),
        ("·", "."),
        ("•", "."),
        ("—", "-"),
        ("−", "-"),
        ("…", "~"),
        ("é", "e"),
        ("a", "a"),
    ] {
        let mut buffer = ratatui::buffer::Buffer::empty(ratatui::layout::Rect::new(0, 0, 1, 1));
        buffer.content[0].set_symbol(glyph);
        caps.adapt(&mut buffer, &palette);
        assert_eq!(buffer.content[0].symbol(), expected, "{glyph}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn the_worker_reports_what_the_daemon_answers() {
    use std::io::{BufRead, BufReader, Write};

    use super::worker::{spawn_ipc_worker, IpcEvent, WorkerTarget};
    use crate::ipc::{ControlSocket, Request, Response, ResponseEnvelope, PROTOCOL_VERSION};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fake.sock");
    let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
    std::thread::spawn(move || {
        let refused = |message: &str| Response::Error {
            code: crate::ipc::ErrorCode::InvalidRequest,
            message: message.into(),
        };
        // The first status and the first command are refused.
        let (mut polls, mut commands) = (0, 0);
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            let response = if line.contains("resume") {
                commands += 1;
                if commands == 1 {
                    refused("refused")
                } else {
                    Response::Ack {
                        message: "done".into(),
                    }
                }
            } else {
                polls += 1;
                if polls == 1 {
                    refused("old daemon")
                } else {
                    Response::Status {
                        status: dummy_status(1),
                    }
                }
            };
            let envelope = ResponseEnvelope {
                version: PROTOCOL_VERSION,
                response,
            };
            writeln!(stream, "{}", serde_json::to_string(&envelope).unwrap()).unwrap();
        }
    });
    let target = WorkerTarget {
        socket_override: Some(ControlSocket { path }),
        hardware_discovery: false,
        busy_retry: super::worker::BusyRetry::default(),
    };
    let (tx, rx) = spawn_ipc_worker(Duration::from_millis(200), target);
    let next = || rx.recv_timeout(Duration::from_secs(5)).expect("an event");
    assert!(matches!(next(), IpcEvent::Disconnected(reason) if reason == "old daemon"));
    assert!(matches!(next(), IpcEvent::Connected));
    assert!(matches!(next(), IpcEvent::Status(_)));
    let send = |command_id| {
        tx.send(IpcCommand::Send {
            command_id,
            action: ActionKind::Resume,
            request: Request::Resume,
        })
        .unwrap();
    };
    let answer = || loop {
        match next() {
            IpcEvent::Status(_) => {}
            event => break event,
        }
    };
    send(1);
    assert!(matches!(answer(), IpcEvent::CommandFailed { message, .. } if message == "refused"));
    send(2);
    assert!(matches!(answer(), IpcEvent::CommandSucceeded { message, .. } if message == "done"));
}

#[test]
fn a_disconnected_view_is_offline() {
    let mut model = two_monitor_model();
    update::update(
        &mut model,
        Message::Ipc(super::worker::IpcEvent::Disconnected("gone".into())),
    );
    assert_eq!(model.daemon_connection, DaemonConnection::Disconnected);
    assert_eq!(model.daemon_error.as_deref(), Some("gone"));
    assert!(model.status.is_none());
}

#[test]
fn a_config_changed_elsewhere_is_picked_up_only_while_idle() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    std::fs::write(&path, "[tui]\nfps = 30\n").unwrap();
    let mut environment = super::app::ModelEnvironment::isolated();
    environment.config_source = Some(path.clone());
    let mut model = Model::with_environment(environment);
    std::fs::write(&path, "[tui]\nfps = 40\neffects = \"off\"\n").unwrap();
    let reload = |model: &mut Model| {
        model.config_checked_at = Instant::now().checked_sub(Duration::from_secs(2)).unwrap();
        model.reload_config_if_changed();
        model.config.tui.fps
    };
    model.input_mode = InputMode::Editing;
    assert_eq!(reload(&mut model), 30);
    model.input_mode = InputMode::Normal;
    model.config_dirty = true;
    assert_eq!(reload(&mut model), 30);
    model.config_dirty = false;
    assert_eq!(reload(&mut model), 40);
    assert_eq!(model.motion.level, crate::config::MotionLevel::Off);
    std::fs::write(&path, "[tui\n").unwrap();
    assert_eq!(reload(&mut model), 40);
    assert!(model.config_error.is_some());
}

fn typing(value: &str, cursor: usize) -> Model {
    let mut model = on(Tab::Location, 3);
    model.start_editing();
    model.form.timezone_input = tui_input::Input::new(value.into());
    model.handle_input_request(tui_input::InputRequest::SetCursor(cursor));
    model
}

#[test]
fn every_editing_key_edits_as_its_name_says() {
    let ctrl = KeyModifiers::CONTROL;
    let none = KeyModifiers::NONE;
    for (code, modifiers, value, cursor) in [
        (KeyCode::Left, none, "ab cd", 2),
        (KeyCode::Right, none, "ab cd", 4),
        (KeyCode::Left, ctrl, "ab cd", 0),
        (KeyCode::Right, ctrl, "ab cd", 5),
        (KeyCode::Home, none, "ab cd", 0),
        (KeyCode::End, none, "ab cd", 5),
        (KeyCode::Char('a'), ctrl, "ab cd", 0),
        (KeyCode::Char('e'), ctrl, "ab cd", 5),
        (KeyCode::Char('w'), ctrl, "cd", 0),
        (KeyCode::Char('u'), ctrl, "", 0),
        (KeyCode::Char('k'), ctrl, "ab ", 3),
        (KeyCode::Backspace, none, "abcd", 2),
        (KeyCode::Delete, none, "ab d", 3),
        (KeyCode::Char('a'), none, "ab acd", 4),
        (KeyCode::Char('e'), none, "ab ecd", 4),
        (KeyCode::Char('w'), none, "ab wcd", 4),
        (KeyCode::Char('u'), none, "ab ucd", 4),
        (KeyCode::Char('k'), none, "ab kcd", 4),
    ] {
        let mut model = typing("ab cd", 3);
        press(&mut model, code, modifiers);
        let input = &model.form.timezone_input;
        assert_eq!(
            (input.value(), input.cursor()),
            (value, cursor),
            "{code:?} {modifiers:?}"
        );
    }
}

#[test]
fn city_matches_follow_typing_and_the_cursor_stays_in_them() {
    let mut model = on(Tab::Location, 0);
    key(&mut model, KeyCode::Enter);
    key(&mut model, KeyCode::Down);
    assert_eq!(model.form.city_search_selected_index, 0, "no matches yet");
    update::update(&mut model, Message::Paste("lond".into()));
    let matches = model.form.city_search_results.len();
    assert!(matches > 1);
    key(&mut model, KeyCode::Down);
    assert_eq!(model.form.city_search_selected_index, 1);
    for _ in 0..20 {
        key(&mut model, KeyCode::Down);
    }
    assert_eq!(model.form.city_search_selected_index, matches - 1);
    key(&mut model, KeyCode::Up);
    assert_eq!(model.form.city_search_selected_index, matches - 2);
    key(&mut model, KeyCode::Enter);
    assert_eq!(model.input_mode, InputMode::Normal);
    assert!(model.config.location.latitude.abs() > 1.0);
    // Other fields have no match list to move in.
    let mut model = typing("x", 1);
    model.form.city_search_results = vec![1, 2];
    key(&mut model, KeyCode::Down);
    key(&mut model, KeyCode::Char('y'));
    assert_eq!(model.form.city_search_selected_index, 0);
    assert_eq!(model.form.city_search_results, [1, 2]);
}

#[test]
fn a_bad_suspend_duration_stays_in_the_field_and_a_good_one_does_not_suspend() {
    let mut model = on(Tab::Settings, setting::SUSPEND_DURATION);
    model.start_editing();
    key(&mut model, KeyCode::Char('0'));
    key(&mut model, KeyCode::Enter);
    assert_eq!(model.input_mode, InputMode::Editing);
    assert!(matches!(model.action_state, ActionState::Error { .. }));
    key(&mut model, KeyCode::Backspace);
    key(&mut model, KeyCode::Char('5'));
    let sent = model.next_command_id;
    key(&mut model, KeyCode::Enter);
    assert_eq!(model.input_mode, InputMode::Normal);
    assert_eq!(model.next_command_id, sent);
}

fn focus(model: &Model) -> (bool, Tab, bool, u8, usize, usize, usize) {
    use super::model::AutomationRegionFocus as R;
    let region = match model.automation_focus {
        R::Selector => 0,
        R::Curve => 1,
        R::Milestones => 2,
    };
    (
        model.tabs_focused,
        model.active_tab,
        model.monitor_pane_focus == super::model::MonitorPaneFocus::Detail,
        region,
        model.monitor_control_index,
        model.selected_monitor,
        model.selected_monitor_milestone,
    )
}

#[test]
fn arrows_walk_the_automation_workspace() {
    let mut model = two_monitor_model();
    model.refresh_monitor_milestones();
    key(&mut model, KeyCode::Char('2'));
    let walk = |model: &mut Model, code, expected: (bool, u8, usize, usize)| {
        key(model, code);
        let now = focus(model);
        assert_eq!((now.0, now.3, now.5, now.6), expected, "{code:?}");
    };
    walk(&mut model, KeyCode::Right, (false, 0, 1, 0));
    walk(&mut model, KeyCode::Left, (false, 0, 0, 0));
    walk(&mut model, KeyCode::Up, (true, 0, 0, 0));
    walk(&mut model, KeyCode::Down, (false, 0, 0, 0));
    walk(&mut model, KeyCode::Enter, (false, 1, 0, 0));
    walk(&mut model, KeyCode::Up, (false, 0, 0, 0));
    walk(&mut model, KeyCode::Down, (false, 1, 0, 0));
    walk(&mut model, KeyCode::Down, (false, 2, 0, 0));
    walk(&mut model, KeyCode::Down, (false, 2, 0, 1));
    walk(&mut model, KeyCode::Down, (false, 2, 0, 2));
    walk(&mut model, KeyCode::Up, (false, 2, 0, 1));
    walk(&mut model, KeyCode::Esc, (false, 1, 0, 1));
    walk(&mut model, KeyCode::Esc, (false, 0, 0, 1));
    walk(&mut model, KeyCode::Esc, (true, 0, 0, 1));
    walk(&mut model, KeyCode::Up, (true, 0, 0, 1));
    walk(&mut model, KeyCode::Char(' '), (true, 0, 0, 1));
    walk(&mut model, KeyCode::Esc, (false, 0, 0, 1));
    walk(&mut model, KeyCode::Down, (false, 1, 0, 1));
    walk(&mut model, KeyCode::Down, (false, 2, 0, 0));
    walk(&mut model, KeyCode::Up, (false, 1, 0, 0));

    // With one monitor there are no chips to go through.
    let mut single = two_monitor_model();
    single.config.monitors.truncate(1);
    single.status = Some(dummy_status(1));
    key(&mut single, KeyCode::Char('2'));
    assert_eq!(focus(&single).3, 1);
    key(&mut single, KeyCode::Up);
    assert!(single.tabs_focused);
    single.tabs_focused = false;
    key(&mut single, KeyCode::Esc);
    assert!(single.tabs_focused);
}

#[test]
fn arrows_walk_the_monitor_workspace() {
    let mut model = two_monitor_model();
    let walk = |model: &mut Model, code, expected: (bool, bool, usize, usize)| {
        key(model, code);
        let now = focus(model);
        assert_eq!((now.0, now.2, now.4, now.5), expected, "{code:?}");
    };
    walk(&mut model, KeyCode::Left, (false, false, 0, 0));
    walk(&mut model, KeyCode::Down, (false, false, 0, 1));
    walk(&mut model, KeyCode::Down, (false, false, 0, 1));
    walk(&mut model, KeyCode::Up, (false, false, 0, 0));
    walk(&mut model, KeyCode::Enter, (false, true, 0, 0));
    walk(&mut model, KeyCode::Down, (false, true, 1, 0));
    walk(&mut model, KeyCode::Down, (false, true, 1, 0));
    walk(&mut model, KeyCode::Up, (false, true, 0, 0));
    walk(&mut model, KeyCode::Up, (true, true, 0, 0));

    // The narrow switcher runs sideways.
    let mut model = two_monitor_model();
    model.monitor_selector_horizontal = true;
    walk(&mut model, KeyCode::Right, (false, false, 0, 1));
    walk(&mut model, KeyCode::Left, (false, false, 0, 0));
    walk(&mut model, KeyCode::Up, (true, false, 0, 0));
    model.tabs_focused = false;
    walk(&mut model, KeyCode::Down, (false, true, 0, 0));
    walk(&mut model, KeyCode::Up, (false, false, 0, 0));

    // With nothing to show there is no detail to step into.
    for horizontal in [false, true] {
        let mut empty = Model::new();
        empty.monitor_selector_horizontal = horizontal;
        for code in [KeyCode::Right, KeyCode::Down] {
            key(&mut empty, code);
            assert!(!focus(&empty).2, "{code:?}");
        }
    }
}

#[test]
fn settings_arrows_change_only_what_they_can() {
    let mut model = on(Tab::Settings, setting::EFFECTS);
    let effects = model.config.tui.effects;
    key(&mut model, KeyCode::Right);
    assert_eq!(model.config.tui.effects, effects.next());
    assert!(!model.config_dirty, "saved at once");
    key(&mut model, KeyCode::Left);
    assert_eq!(model.config.tui.effects, effects);
    let cloud = model.config.weather.cloud_dimming_percent();
    model.active_setting = setting::CLOUD_DIMMING;
    key(&mut model, KeyCode::Right);
    assert_eq!(model.config.weather.cloud_dimming_percent(), cloud + 5);
    model.active_setting = setting::REFRESH_RATE;
    let sent = model.next_command_id;
    key(&mut model, KeyCode::Right);
    assert_eq!(model.next_command_id, sent);
    model.active_setting = 0;
    model.tabs_focused = false;
    key(&mut model, KeyCode::Up);
    assert!(model.tabs_focused);
}

#[test]
fn enter_and_reset_act_on_the_focused_control() {
    use super::model::AutomationRegionFocus as R;
    let mut model = two_monitor_model();
    model.active_tab = Tab::Weather;
    key(&mut model, KeyCode::Enter);
    let pending = |model: &Model| match model.action_state {
        ActionState::Pending { action, .. } => Some(action),
        _ => None,
    };
    assert_eq!(pending(&model), Some(ActionKind::RefreshWeather));
    model.action_state = ActionState::Idle;
    key(&mut model, KeyCode::Char('r'));
    assert_eq!(pending(&model), Some(ActionKind::RefreshWeather));

    model.action_state = ActionState::Idle;
    model.refresh_monitor_milestones();
    model.active_tab = Tab::Limits;
    model.automation_focus = R::Milestones;
    let sent = model.next_command_id;
    key(&mut model, KeyCode::Enter);
    assert_eq!(model.input_mode, InputMode::Normal);
    key(&mut model, KeyCode::Right);
    assert!(model.config_dirty, "a shifted milestone is saved");
    assert!(model.motion.active_transient.is_some());
    model.config_dirty = false;
    key(&mut model, KeyCode::Char('r'));
    assert!(model.config.monitors[0].milestone_adjustments.is_empty());
    assert!(model.config_dirty);
    model.config_dirty = false;
    model.automation_focus = R::Curve;
    key(&mut model, KeyCode::Char('r'));
    assert!(!model.config_dirty, "r resets only milestones here");
    assert_eq!(model.next_command_id, sent);
    key(&mut model, KeyCode::Enter);
    assert_eq!(model.input_mode, InputMode::Editing);
}

#[test]
fn an_adjustment_is_saved_once_it_settles() {
    let mut model = two_monitor_model();
    model.config_dirty = true;
    model.last_config_mutation = Some(Instant::now());
    model.check_debounced_save();
    assert!(model.config_dirty, "still settling");
    model.last_config_mutation = Instant::now().checked_sub(Duration::from_secs(1));
    model.input_mode = InputMode::Editing;
    model.check_debounced_save();
    assert!(model.config_dirty, "a field is being typed");
    model.input_mode = InputMode::Normal;
    model.active_modal = ActiveModal::ThemeSelect(
        ratatui::widgets::ListState::default(),
        crate::config::ThemeId::new("breeze"),
    );
    model.check_debounced_save();
    assert!(model.config_dirty, "a theme is only previewed");
    model.active_modal = ActiveModal::None;
    model.check_debounced_save();
    assert!(!model.config_dirty);
}

#[test]
fn an_adopted_config_moves_the_globe_only_when_the_place_moved() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let mut environment = super::app::ModelEnvironment::isolated();
    environment.config_source = Some(path.clone());
    let mut model = Model::with_environment(environment);
    let reload = |model: &mut Model, raw: &str| {
        std::fs::write(&path, raw).unwrap();
        model.motion.active_transient = None;
        model.config_checked_at = Instant::now().checked_sub(Duration::from_secs(2)).unwrap();
        model.reload_config_if_changed();
        model.motion.globe_rotation_phase(Instant::now()).is_some()
    };
    assert!(!reload(&mut model, "[tui]\nfps = 31\n"));
    assert!(reload(&mut model, "[location]\nlatitude = 10.0\n"));
    assert!(reload(
        &mut model,
        "[location]\nlatitude = 10.0\nlongitude = 5.0\n"
    ));
    assert!(!reload(
        &mut model,
        "[location]\nlatitude = 10.0\nlongitude = 5.0\n[tui]\nfps = 33\n"
    ));
    // Too soon after the last look: not read again.
    std::fs::write(&path, "[tui]\nfps = 55\n").unwrap();
    model.reload_config_if_changed();
    assert_ne!(model.config.tui.fps, 55);
    assert!(model.timezone_cache.is_some());
}

#[test]
fn cloud_values_go_to_a_live_daemon_and_to_the_file_without_one() {
    let mut model = on(Tab::Settings, setting::CLOUD_DIMMING);
    assert!(!model.commit_cloud_dimming_value(51));
    assert!(model.commit_cloud_dimming_value(50));
    assert!(model.pending_cloud_dimming.is_some());
    let mut model = on(Tab::Settings, setting::CLOUD_DIMMING);
    let mut status = dummy_status(2);
    status.daemon_alive = false;
    model.status = Some(status);
    model.form.cloud_dimming_input = tui_input::Input::new("30".into());
    assert!(model.commit_cloud_dimming_value(30));
    assert!(model.pending_cloud_dimming.is_none());
    model.action_state = ActionState::Idle;
    model.retry_weather();
    assert!(matches!(model.action_state, ActionState::Pending { .. }));
}

#[test]
fn milestone_order_is_kept_when_offsets_collide() {
    let mut model = two_monitor_model();
    model.refresh_monitor_milestones();
    let base = model.monitor_milestones[0].milestones.clone();
    let adjust = |model: &mut Model, index: usize, minutes: i16| {
        model.config.monitors[0].milestone_adjustments =
            vec![crate::config::MonitorMilestoneAdjustment {
                milestone: base[index].milestone,
                minutes_offset: minutes,
            }];
        model.reapply_milestone_offsets();
        model.monitor_milestones[0].milestones.clone()
    };
    for (index, minutes) in [(1, 600), (1, -600)] {
        let moved = adjust(&mut model, index, minutes);
        for pair in moved.windows(2) {
            assert!(
                pair[1].adjusted_time_local - pair[0].adjusted_time_local
                    >= chrono::Duration::minutes(1),
                "{minutes}"
            );
        }
        assert_eq!(moved[index].minutes_offset, minutes);
        // Whichever had to give way is marked, and only those.
        let mut marked = 0;
        for entry in &moved {
            let asked =
                entry.base_time_local + chrono::Duration::minutes(i64::from(entry.minutes_offset));
            let gave_way = entry.adjusted_time_local != asked;
            assert_eq!(model.is_milestone_constrained("mon-0", entry), gave_way);
            marked += usize::from(gave_way);
        }
        assert!(marked > 0, "{minutes}");
        // The milestone before the shifted one is never dragged along.
        assert_eq!(moved[0].adjusted_time_local, base[0].base_time_local);
    }
    let moved = adjust(&mut model, 1, 1);
    assert!(!model.is_milestone_constrained("mon-0", &moved[1]));
    assert_eq!(
        moved[1].adjusted_time_local,
        base[1].base_time_local + chrono::Duration::minutes(1)
    );
}

#[test]
fn the_schedule_is_rebuilt_once_a_minute_and_when_missing() {
    let mut model = two_monitor_model();
    model.refresh_monitor_milestones();
    model.refresh_monitor_milestones_if_needed();
    assert!(model.preview_job.is_none(), "same minute");
    model.last_milestone_refresh_minute = None;
    model.monitor_milestones_dirty = true;
    model.refresh_monitor_milestones_if_needed();
    assert!(model.preview_job.is_none(), "an adjustment is pending");
    model.monitor_milestones_dirty = false;
    model.refresh_monitor_milestones_if_needed();
    assert!(model.preview_job.is_some());
    let generation = model.preview_generation;
    model.last_milestone_refresh_minute = None;
    model.refresh_monitor_milestones_if_needed();
    assert_eq!(model.preview_generation, generation, "one job at a time");

    model.preview_job = None;
    model.monitor_milestones.clear();
    model.select_next_monitor();
    assert!(model.preview_job.is_some(), "empty, so computed");
}

#[test]
fn the_curve_morphs_only_when_it_visibly_changed() {
    let mut model = two_monitor_model();
    model.motion.level = crate::config::MotionLevel::Instrument;
    model.refresh_monitor_milestones();
    model.motion.active_transient = None;
    model.curve_morph_from = None;
    model.refresh_monitor_milestones();
    assert!(model.curve_morph_from.is_none(), "unchanged");
    model.config.monitors[1].max_pct = 40;
    model.refresh_monitor_milestones();
    assert!(model.curve_morph_from.is_none(), "another monitor's curve");
    model.config.monitors[0].max_pct = 100;
    model.refresh_monitor_milestones();
    assert_eq!(
        model
            .curve_morph_from
            .as_ref()
            .map(|curve| curve.logical_id.as_str()),
        Some("mon-0")
    );
}

#[test]
fn status_updates_respect_what_is_being_typed() {
    use super::test_support::dummy_weather_status;
    use super::worker::IpcEvent;
    let mut model = on(Tab::Settings, setting::CLOUD_DIMMING);
    model.start_editing();
    model.form.cloud_dimming_input = tui_input::Input::new("1".into());
    let send = |model: &mut Model, percent, fetched, multiplier| {
        let mut status = dummy_status(2);
        let mut weather = dummy_weather_status(true, true, false, Some(1), Some(multiplier), 0);
        weather.cloud_dimming_percent = percent;
        weather.fetched_at_epoch_s = Some(fetched);
        status.weather = Some(weather);
        status.monitors[0].last_applied_percent = Some(percent);
        update::update(model, Message::Ipc(IpcEvent::Status(Box::new(status))));
    };
    send(&mut model, 40, 10, 1.0);
    assert_eq!(model.form.cloud_dimming_input.value(), "1");
    assert_eq!(model.config.weather.cloud_dimming_percent(), 40);
    for (tab, row, mode) in [
        (Tab::Settings, setting::CLOUD_DIMMING, InputMode::Normal),
        (Tab::Settings, setting::REFRESH_RATE, InputMode::Editing),
        (Tab::Location, setting::CLOUD_DIMMING, InputMode::Editing),
    ] {
        model.form.cloud_dimming_input = tui_input::Input::new("1".into());
        (model.active_tab, model.active_setting, model.input_mode) = (tab, row, mode);
        send(&mut model, 40, 10, 1.0);
        assert_eq!(model.form.cloud_dimming_input.value(), "40", "{tab:?}");
    }

    model.input_mode = InputMode::Normal;
    model.motion.level = crate::config::MotionLevel::Instrument;
    let generation = model.preview_generation;
    model.motion.active_transient = None;
    send(&mut model, 40, 10, 1.0);
    assert_eq!(model.preview_generation, generation, "same weather");
    assert!(model.motion.active_transient.is_none());
    send(&mut model, 40, 11, 1.0);
    assert!(model.motion.active_transient.is_some(), "newer snapshot");
    send(&mut model, 41, 11, 0.5);
    assert!(model.preview_generation > generation);
}

#[test]
fn every_failure_says_what_failed() {
    use super::model::ErrorCategory as C;
    use super::worker::IpcEvent;
    let fail = |action, category| {
        let mut model = two_monitor_model();
        model.action_state = ActionState::Pending {
            command_id: 7,
            action,
            description: String::new(),
            started_at: Instant::now(),
        };
        update::update(
            &mut model,
            Message::Ipc(IpcEvent::CommandFailed {
                command_id: 7,
                action,
                error_category: category,
                message: "why".into(),
            }),
        );
        match model.action_state {
            ActionState::Error { message, .. } | ActionState::Warning { message, .. } => message,
            other => panic!("{other:?}"),
        }
    };
    let save = ActionKind::SaveConfig;
    assert_eq!(fail(save, C::Timeout), "Saved — daemon did not respond");
    let resume = ActionKind::Resume;
    assert_eq!(
        fail(resume, C::DaemonUnavailable),
        "Resume: daemon is offline"
    );
    assert_eq!(fail(resume, C::DaemonRejected), "Resume: why");
    assert_eq!(fail(resume, C::Timeout), "Resume: daemon timed out");
    assert_eq!(fail(resume, C::Transport), "Resume: transport error (why)");

    for action in [ActionKind::SaveConfig, ActionKind::ReloadConfig] {
        let mut model = two_monitor_model();
        model.action_state = ActionState::Pending {
            command_id: 7,
            action,
            description: String::new(),
            started_at: Instant::now(),
        };
        update::update(
            &mut model,
            Message::Ipc(IpcEvent::CommandSucceeded {
                command_id: 7,
                action,
                message: String::new(),
            }),
        );
        assert!(
            matches!(&model.action_state, ActionState::Success { message, .. } if message.starts_with("Settings saved"))
        );
    }
}

#[test]
fn a_city_is_found_by_any_of_its_words_first() {
    let first = super::cities::search_cities("ombo")[0];
    assert_eq!(super::cities::get_cities()[first].name, "Kom Ombo");
}

#[test]
fn more_glyphs_have_an_ascii_form() {
    let palette = crate::config::ThemeId::new("breeze").palette();
    let caps = TerminalCaps {
        depth: ColorDepth::TrueColor,
        ascii: true,
    };
    for (glyph, expected) in [
        ("╬", "+"),
        ("▞", "#"),
        ("▶", ">"),
        ("▸", ">"),
        ("✻", "*"),
        ("◆", "*"),
        ("–", "-"),
        ("→", ">"),
        ("☀", "*"),
    ] {
        let mut buffer = ratatui::buffer::Buffer::empty(ratatui::layout::Rect::new(0, 0, 1, 1));
        buffer.content[0].set_symbol(glyph);
        caps.adapt(&mut buffer, &palette);
        assert_eq!(buffer.content[0].symbol(), expected, "{glyph}");
    }
}

#[test]
fn a_colour_with_just_enough_chroma_keeps_its_hue() {
    let palette = crate::config::ThemeId::new("breeze").palette();
    let caps = TerminalCaps {
        depth: ColorDepth::Ansi,
        ascii: false,
    };
    let mut buffer = ratatui::buffer::Buffer::empty(ratatui::layout::Rect::new(0, 0, 1, 1));
    buffer.content[0].fg = ratatui::style::Color::Rgb(160, 100, 100);
    caps.adapt(&mut buffer, &palette);
    assert_ne!(buffer.content[0].fg, ratatui::style::Color::Reset);
}

#[test]
fn an_empty_workspace_offers_the_import() {
    for tab in ['1', '2'] {
        let mut model = Model::new();
        model.config.monitors.clear();
        model.status = Some(dummy_status(0));
        let rx = commands(&mut model);
        key(&mut model, KeyCode::Char(tab));
        key(&mut model, KeyCode::Enter);
        assert!(discovers(&rx), "tab {tab}");
        assert!(!model.tabs_focused);
    }
    let mut model = Model::new();
    model.config.monitors.clear();
    model.status = None;
    assert_eq!(model.monitors_count(), 0);
    for horizontal in [false, true] {
        model.monitor_selector_horizontal = horizontal;
        model.tabs_focused = false;
        for code in [KeyCode::Right, KeyCode::Down] {
            key(&mut model, code);
            assert!(!focus(&model).2, "{code:?}");
        }
    }
}

#[test]
fn switching_tabs_saves_first() {
    let mut model = two_monitor_model();
    model.config_dirty = true;
    key(&mut model, KeyCode::Char('3'));
    assert_eq!(model.active_tab, Tab::Location);
    assert!(!model.config_dirty);
}

#[test]
fn a_resize_keeps_the_row_in_range() {
    let mut model = on(Tab::Location, 99);
    model.handle_resize(80, 24);
    assert_eq!(model.active_setting, 3);
}

#[test]
fn effects_off_is_the_only_level_that_stops_motion() {
    let mut model = on(Tab::Settings, setting::EFFECTS);
    for _ in 0..4 {
        model.motion.level = crate::config::MotionLevel::Instrument;
        model.motion.trigger(
            crate::tui::motion::TransientKind::CurveMorph,
            Instant::now(),
            Duration::from_secs(5),
        );
        model.toggle_active_setting();
        let off = model.config.tui.effects == crate::config::MotionLevel::Off;
        assert_eq!(model.motion.active_transient.is_none(), off);
    }
}

#[test]
fn monitor_chips_step_both_ways_and_one_monitor_keeps_its_row() {
    let mut model = two_monitor_model();
    let mut third = model.config.monitors[1].clone();
    third.logical_id = "mon-2".into();
    model.config.monitors.push(third);
    model.form = super::form::FormState::new(&model.config);
    model.status = None;
    key(&mut model, KeyCode::Char('2'));
    key(&mut model, KeyCode::Right);
    assert_eq!(model.selected_monitor, 1);
    key(&mut model, KeyCode::Left);
    assert_eq!(model.selected_monitor, 0);
    model.selected_monitor_id = Some("mon-2".into());
    model.selected_monitor = 0;
    model.clamp_monitor_selection();
    assert_eq!(model.selected_monitor, 2, "the id wins over the index");

    let mut single = two_monitor_model();
    single.config.monitors.truncate(1);
    single.status = Some(dummy_status(1));
    single.selected_monitor_milestone = 2;
    single.select_next_monitor();
    single.select_previous_monitor();
    assert_eq!(single.selected_monitor_milestone, 2);
}

#[test]
fn a_curve_at_its_limit_is_not_saved_again() {
    let mut model = two_monitor_model();
    model.config.monitors[0].transition_gamma = crate::config::MAX_TRANSITION_GAMMA;
    model.active_tab = Tab::Limits;
    model.step_monitor_curve(0.05);
    assert!(!model.config_dirty);
}

#[test]
fn typed_values_reach_the_config_exactly() {
    let base = two_monitor_model().config;
    let apply = |change: &dyn Fn(&mut super::form::FormState)| {
        let mut form = super::form::FormState::new(&base);
        change(&mut form);
        let mut config = base.clone();
        form.apply_to_config(&mut config);
        config
    };
    let input = |value: &str| tui_input::Input::new(value.into());
    let cloud = apply(&|f| f.cloud_dimming_input = input("20"));
    assert_eq!(cloud.weather.cloud_dimming_percent(), 20);
    assert_eq!(apply(&|f| f.fps_input = input("0")).tui.fps, base.tui.fps);
    let max = crate::config::MAX_TRANSITION_GAMMA;
    let before = base.monitors[0].transition_gamma;
    for (value, expected) in [
        ("1.234".to_string(), 1.23),
        (max.to_string(), max),
        ((max + 1.0).to_string(), before),
        ("0".into(), before),
        ("-1".into(), before),
        ("inf".into(), before),
    ] {
        let config = apply(&|f| f.monitor_curve_inputs[0] = input(&value));
        let gamma = config.monitors[0].transition_gamma;
        assert!((gamma - expected).abs() < 1e-9, "{value}: {gamma}");
    }
}

#[test]
fn a_key_from_the_environment_is_shown() {
    let mut config = crate::config::Config::default();
    config.weather.api_key = None;
    config.weather.api_key_env = Some("PATH".into());
    let form = super::form::FormState::new(&config);
    assert!(!form.api_key_input.value().is_empty());
    config.weather.api_key = Some("mine".into());
    let form = super::form::FormState::new(&config);
    assert_eq!(form.api_key_input.value(), "mine", "the file wins");
}

#[test]
fn number_fields_take_their_punctuation() {
    let mut model = on(Tab::Location, 1);
    model.start_editing();
    press(&mut model, KeyCode::Char('u'), KeyModifiers::CONTROL);
    for character in "-1.5x:".chars() {
        key(&mut model, KeyCode::Char(character));
    }
    assert_eq!(model.form.lat_input.value(), "-1.5");
}

#[test]
fn the_maximum_of_a_range_is_edited_in_its_own_field() {
    let mut model = two_monitor_model();
    key(&mut model, KeyCode::Enter);
    key(&mut model, KeyCode::Down);
    key(&mut model, KeyCode::Enter);
    let expected = model.form.monitor_inputs[0].1.value().to_string();
    assert_eq!(
        model.active_input_ref().map(tui_input::Input::value),
        Some(expected.as_str())
    );
    press(&mut model, KeyCode::Char('u'), KeyModifiers::CONTROL);
    key(&mut model, KeyCode::Char('9'));
    assert_eq!(model.form.monitor_inputs[0].1.value(), "9");
}

#[test]
fn a_schedule_that_exists_is_not_recomputed_on_selection() {
    let mut model = two_monitor_model();
    model.refresh_monitor_milestones();
    model.preview_job = None;
    model.select_next_monitor();
    assert!(model.preview_job.is_none());
}

#[test]
fn an_outdated_preview_is_dropped_and_the_row_stays_in_range() {
    let mut model = two_monitor_model();
    model.monitor_milestones.clear();
    model.last_milestone_refresh_minute = None;
    model.refresh_monitor_milestones_if_needed();
    model.preview_job.as_mut().expect("a job").0 += 1;
    let wait = |model: &mut Model| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while model.preview_job.is_some() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
            model.poll_preview_refresh();
        }
    };
    wait(&mut model);
    assert!(model.monitor_milestones.is_empty(), "stale result applied");
    model.selected_monitor_milestone = 99;
    model.last_milestone_refresh_minute = None;
    model.refresh_monitor_milestones_if_needed();
    wait(&mut model);
    let count = model.monitor_milestones[0].milestones.len();
    assert_eq!(model.selected_monitor_milestone, count - 1);
}

#[test]
fn the_day_of_the_preview_starts_at_local_midnight() {
    let mut model = two_monitor_model();
    model.config.location.latitude = 35.7;
    model.config.location.longitude = 139.7;
    model.config.location.timezone = "Asia/Tokyo".into();
    model.config.location.city = String::new();
    model.timezone_cache = crate::timezone::resolve_timezone("Asia/Tokyo");
    model.refresh_monitor_milestones();
    let samples = &model.monitor_curves[0].samples;
    assert!(
        samples[samples.len() / 2] > samples[0] + 10.0,
        "noon vs night"
    );
}

#[test]
fn an_unchanged_status_rolls_nothing() {
    use super::worker::IpcEvent;
    let mut model = two_monitor_model();
    model.motion.level = crate::config::MotionLevel::Instrument;
    let mut status = dummy_status(2);
    status.monitors[0].last_applied_percent = Some(10);
    status.monitors[1].last_applied_percent = Some(90);
    for _ in 0..2 {
        model.motion.output_roll = None;
        update::update(
            &mut model,
            Message::Ipc(IpcEvent::Status(Box::new(status.clone()))),
        );
    }
    for id in ["mon-0", "mon-1"] {
        assert!(
            model.motion.output_roll(id, Instant::now()).is_none(),
            "{id}"
        );
    }
}

#[test]
fn a_cloud_change_that_times_out_is_rolled_back() {
    let mut model = on(Tab::Settings, setting::CLOUD_DIMMING);
    let before = model.config.weather.cloud_dimming_percent();
    model.step_cloud_dimming(1);
    if let ActionState::Pending { started_at, .. } = &mut model.action_state {
        *started_at = Instant::now().checked_sub(Duration::from_mins(1)).unwrap();
    }
    model.check_action_state_expiration();
    assert_eq!(model.config.weather.cloud_dimming_percent(), before);
}

#[test]
fn the_tab_bar_and_the_top_rows_take_their_own_keys() {
    let mut model = on(Tab::Location, 2);
    model.tabs_focused = false;
    key(&mut model, KeyCode::Up);
    assert_eq!((model.active_setting, model.tabs_focused), (1, false));

    let mut model = on(Tab::Settings, setting::SHOW_LOGO);
    model.tabs_focused = true;
    let logo = model.config.tui.show_logo;
    key(&mut model, KeyCode::Char(' '));
    assert_eq!(model.config.tui.show_logo, logo);

    let mut model = two_monitor_model();
    model.tabs_focused = false;
    key(&mut model, KeyCode::Esc);
    assert!(model.tabs_focused, "Esc from the list");
}

#[test]
fn every_drawing_glyph_has_a_drawing_like_ascii_form() {
    let palette = crate::config::ThemeId::new("breeze").palette();
    let caps = TerminalCaps {
        depth: ColorDepth::TrueColor,
        ascii: true,
    };
    let ascii = |glyph: char| {
        let mut buffer = ratatui::buffer::Buffer::empty(ratatui::layout::Rect::new(0, 0, 1, 1));
        buffer.content[0].set_symbol(&glyph.to_string());
        caps.adapt(&mut buffer, &palette);
        buffer.content[0].symbol().to_string()
    };
    for (glyphs, expected) in [("─━╌═—–−", "-"), ("│┃║", "|"), ("●✻◆☀", "*")]
    {
        for glyph in glyphs.chars() {
            assert_eq!(ascii(glyph), expected, "{glyph}");
        }
    }
    for glyph in '\u{2500}'..='\u{259f}' {
        let shown = ascii(glyph);
        assert!("-|+/\\Xx#_.=".contains(&shown), "{glyph} -> {shown}");
    }
}

#[test]
fn losing_the_daemon_keeps_a_save_as_a_warning_and_fails_the_rest() {
    for (action, warning) in [(ActionKind::SaveConfig, true), (ActionKind::Resume, false)] {
        let mut model = two_monitor_model();
        model.action_state = ActionState::Pending {
            command_id: 1,
            action,
            description: String::new(),
            started_at: Instant::now(),
        };
        update::update(
            &mut model,
            Message::Ipc(super::worker::IpcEvent::Disconnected("gone".into())),
        );
        assert_eq!(
            matches!(model.action_state, ActionState::Warning { .. }),
            warning
        );
        assert_eq!(
            matches!(model.action_state, ActionState::Error { .. }),
            !warning
        );
    }
}

/// A daemon that is busy for the first `busy` commands of each name, then
/// takes them. Returns the worker and the commands the daemon accepted.
#[cfg(target_os = "linux")]
fn busy_daemon(
    busy: usize,
    retry: super::worker::BusyRetry,
) -> (
    tempfile::TempDir,
    mpsc::SyncSender<IpcCommand>,
    mpsc::Receiver<super::worker::IpcEvent>,
    mpsc::Receiver<crate::ipc::Request>,
) {
    use std::io::{BufRead, BufReader, Write};

    use super::worker::{spawn_ipc_worker, WorkerTarget};
    use crate::ipc::{
        ControlSocket, ErrorCode, Request, RequestEnvelope, Response, ResponseEnvelope,
        PROTOCOL_VERSION,
    };

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("busy.sock");
    let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
    let (taken_tx, taken) = mpsc::sync_channel(64);
    std::thread::spawn(move || {
        let mut refused = std::collections::HashMap::new();
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            let request = serde_json::from_str::<RequestEnvelope>(&line)
                .unwrap()
                .request;
            let response = if request == Request::Status {
                Response::Status {
                    status: dummy_status(1),
                }
            } else {
                let count = refused.entry(request.name()).or_insert(0);
                if *count < busy {
                    *count += 1;
                    Response::Error {
                        code: ErrorCode::Busy,
                        message: "busy".into(),
                    }
                } else {
                    taken_tx.send(request).unwrap();
                    Response::Ack {
                        message: "done".into(),
                    }
                }
            };
            let envelope = ResponseEnvelope {
                version: PROTOCOL_VERSION,
                response,
            };
            writeln!(stream, "{}", serde_json::to_string(&envelope).unwrap()).unwrap();
        }
    });
    let (tx, rx) = spawn_ipc_worker(
        Duration::from_millis(20),
        WorkerTarget {
            socket_override: Some(ControlSocket { path }),
            hardware_discovery: false,
            busy_retry: retry,
        },
    );
    (dir, tx, rx, taken)
}

#[cfg(target_os = "linux")]
fn send(
    tx: &mpsc::SyncSender<IpcCommand>,
    command_id: u64,
    action: ActionKind,
    request: crate::ipc::Request,
) {
    tx.send(IpcCommand::Send {
        command_id,
        action,
        request,
    })
    .unwrap();
}

#[cfg(target_os = "linux")]
#[test]
fn a_busy_daemon_gets_the_last_value_again_until_it_takes_it() {
    use super::worker::{BusyRetry, IpcEvent};
    use crate::ipc::Request;

    let retry = BusyRetry {
        every: Duration::from_millis(100),
        give_up: Duration::from_secs(20),
    };
    let (_dir, tx, rx, taken) = busy_daemon(3, retry);
    let asked = Instant::now();
    let cloud = |percent| Request::SetCloudDimming { percent };
    send(&tx, 1, ActionKind::SetCloudDimming, cloud(10));
    send(&tx, 2, ActionKind::SaveConfig, Request::ReloadConfig);
    send(&tx, 3, ActionKind::SetCloudDimming, cloud(20));

    let (mut waiting, mut done, mut statuses) = (Vec::new(), Vec::new(), 0);
    while done.len() < 2 {
        match rx.recv_timeout(Duration::from_secs(5)).expect("an event") {
            IpcEvent::CommandWaiting { command_id, .. } => waiting.push(command_id),
            IpcEvent::CommandSucceeded { command_id, .. } => done.push(command_id),
            IpcEvent::Status(_) if !waiting.is_empty() => statuses += 1,
            IpcEvent::CommandFailed { message, .. } => panic!("{message}"),
            _ => {}
        }
    }
    assert!(asked.elapsed() >= 3 * retry.every, "retries are spaced");
    done.sort_unstable();
    assert_eq!(done, [2, 3], "the replaced value is never reported");
    assert!(statuses > 0, "status keeps updating");
    let accepted: Vec<Request> = taken.try_iter().collect();
    assert!(accepted.contains(&Request::ReloadConfig));
    assert!(accepted.contains(&cloud(20)));
    assert!(!accepted.contains(&cloud(10)));
}

#[cfg(target_os = "linux")]
#[test]
fn a_daemon_busy_for_too_long_is_a_failure() {
    use super::model::ErrorCategory;
    use super::worker::{BusyRetry, IpcEvent};

    let retry = BusyRetry {
        every: Duration::from_millis(30),
        give_up: Duration::from_millis(200),
    };
    let (_dir, tx, rx, taken) = busy_daemon(usize::MAX, retry);
    send(&tx, 1, ActionKind::Resume, crate::ipc::Request::Resume);
    let mut waits = 0;
    let category = loop {
        match rx.recv_timeout(Duration::from_secs(5)).expect("an event") {
            IpcEvent::CommandWaiting { .. } => waits += 1,
            IpcEvent::CommandFailed { error_category, .. } => break error_category,
            _ => {}
        }
    };
    assert_eq!(category, ErrorCategory::Busy);
    assert!(waits > 1);
    assert!(taken.try_recv().is_err());
}

#[cfg(target_os = "linux")]
#[test]
fn quitting_makes_one_last_attempt() {
    use super::worker::{BusyRetry, IpcEvent};
    use crate::ipc::Request;

    let retry = BusyRetry {
        every: Duration::from_mins(1),
        give_up: Duration::from_mins(1),
    };
    let (_dir, tx, rx, taken) = busy_daemon(1, retry);
    send(&tx, 1, ActionKind::SaveConfig, Request::ReloadConfig);
    while !matches!(
        rx.recv_timeout(Duration::from_secs(5)).expect("an event"),
        IpcEvent::CommandWaiting { .. }
    ) {}
    tx.send(IpcCommand::Shutdown).unwrap();
    assert_eq!(
        taken.recv_timeout(Duration::from_secs(5)),
        Ok(Request::ReloadConfig)
    );
}

fn refused_busy(model: &mut Model) -> u64 {
    let ActionState::Pending {
        command_id, action, ..
    } = model.action_state
    else {
        panic!("nothing sent");
    };
    update::update(
        model,
        Message::Ipc(super::worker::IpcEvent::CommandWaiting { command_id, action }),
    );
    command_id
}

#[test]
fn waiting_is_shown_outlasts_the_timeout_and_allows_a_new_value() {
    let mut model = two_monitor_model();
    model.resume_writes();
    let first = refused_busy(&mut model);
    let shown = |model: &Model| match &model.action_state {
        ActionState::Pending { description, .. } => description.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(shown(&model), super::model::WAITING_FOR_DISPLAY);
    let age = |model: &mut Model, seconds| {
        if let ActionState::Pending { started_at, .. } = &mut model.action_state {
            *started_at = Instant::now()
                .checked_sub(Duration::from_secs(seconds))
                .unwrap();
        }
        model.check_action_state_expiration();
    };
    age(&mut model, 30);
    assert_eq!(shown(&model), super::model::WAITING_FOR_DISPLAY);
    model.resume_writes();
    assert_ne!(shown(&model), super::model::WAITING_FOR_DISPLAY);
    assert_ne!(model.next_command_id, first);
    refused_busy(&mut model);
    age(&mut model, 90);
    assert!(matches!(model.action_state, ActionState::Error { .. }));
}

#[test]
fn quitting_with_an_unloaded_save_is_said_once() {
    let mut model = two_monitor_model();
    model.config_dirty = true;
    assert!(model.save_config());
    refused_busy(&mut model);
    key(&mut model, KeyCode::Char('q'));
    assert!(!model.should_quit);
    assert!(matches!(model.action_state, ActionState::Warning { .. }));
    key(&mut model, KeyCode::Char('q'));
    assert!(model.should_quit);
}

#[test]
fn a_second_cloud_change_rolls_back_to_what_the_daemon_had() {
    let mut model = on(Tab::Settings, setting::CLOUD_DIMMING);
    let before = model.config.weather.cloud_dimming_percent();
    model.step_cloud_dimming(1);
    model.step_cloud_dimming(1);
    let (command_id, previous) = model.pending_cloud_dimming.expect("sent");
    assert_eq!(previous, before);
    update::update(
        &mut model,
        Message::Ipc(super::worker::IpcEvent::CommandFailed {
            command_id,
            action: ActionKind::SetCloudDimming,
            error_category: super::model::ErrorCategory::Busy,
            message: "busy".into(),
        }),
    );
    assert_eq!(model.config.weather.cloud_dimming_percent(), before);
}

fn event(model: &mut Model, event: super::worker::IpcEvent) {
    update::update(model, Message::Ipc(event));
}

fn failed_busy(model: &mut Model) -> String {
    let ActionState::Pending {
        command_id, action, ..
    } = model.action_state
    else {
        panic!("nothing sent");
    };
    event(
        model,
        super::worker::IpcEvent::CommandFailed {
            command_id,
            action,
            error_category: super::model::ErrorCategory::Busy,
            message: "busy".into(),
        },
    );
    match &model.action_state {
        ActionState::Warning { message, .. } | ActionState::Error { message, .. } => {
            message.clone()
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_busy_failure_says_a_display_hangs() {
    let mut model = two_monitor_model();
    model.resume_writes();
    assert!(failed_busy(&mut model).ends_with("a display is not answering"));
    model.config_dirty = true;
    assert!(model.save_config());
    assert_eq!(
        failed_busy(&mut model),
        "Saved; a display hangs — save again"
    );
}

#[test]
fn only_the_saves_own_answer_ends_the_wait_for_a_reload() {
    use super::worker::IpcEvent;
    for succeeds in [true, false] {
        let mut model = two_monitor_model();
        model.config_dirty = true;
        assert!(model.save_config());
        let save = refused_busy(&mut model);
        let answer = |model: &mut Model, command_id, action| {
            event(
                model,
                if succeeds {
                    IpcEvent::CommandSucceeded {
                        command_id,
                        action,
                        message: "done".into(),
                    }
                } else {
                    IpcEvent::CommandFailed {
                        command_id,
                        action,
                        error_category: super::model::ErrorCategory::Busy,
                        message: "busy".into(),
                    }
                },
            );
        };
        answer(&mut model, save + 100, ActionKind::Resume);
        assert!(model.reload_waiting, "{succeeds}");
        answer(&mut model, save, ActionKind::SaveConfig);
        assert!(!model.reload_waiting, "{succeeds}");
    }
}

#[test]
fn a_replaced_requests_wait_does_not_relabel_the_new_one() {
    let mut model = two_monitor_model();
    model.resume_writes();
    let ActionState::Pending { command_id, .. } = model.action_state else {
        panic!("nothing sent");
    };
    event(
        &mut model,
        super::worker::IpcEvent::CommandWaiting {
            command_id: command_id + 100,
            action: ActionKind::Resume,
        },
    );
    assert!(matches!(
        &model.action_state,
        ActionState::Pending { description, .. } if description != super::model::WAITING_FOR_DISPLAY
    ));
}

#[test]
fn tomorrows_first_milestone_has_tomorrows_time() {
    let mut model = two_monitor_model();
    model.config.location.city = String::new();
    model.config.location.latitude = 59.9;
    model.config.location.longitude = 10.7;
    model.config.location.timezone = "UTC".into();
    model.refresh_monitor_milestones();
    let today = model.monitor_milestones[0].milestones[0].clone();
    let tomorrow = model.tomorrow_milestones[0].milestones[0].clone();
    assert_eq!(
        Some(tomorrow.base_time_local.date_naive()),
        today.base_time_local.date_naive().succ_opt()
    );
    // Far enough from today's that the two cannot be confused.
    model.tomorrow_milestones[0].milestones[0].adjusted_time_local += chrono::Duration::minutes(17);
    let tomorrow = model.tomorrow_milestones[0].milestones[0].clone();
    let last = model.monitor_milestones[0]
        .milestones
        .last()
        .expect("a schedule")
        .adjusted_time_local;
    let next = model.next_automation_milestone(&last).expect("tomorrow");
    assert!(next.is_tomorrow);
    assert_eq!(
        next.time_str,
        tomorrow.adjusted_time_local.format("%H:%M").to_string()
    );
    // A shifted milestone moves tomorrow too.
    model.active_tab = Tab::Limits;
    super::actions::adjust_selected_monitor_milestone(&mut model, 5);
    let shifted = &model.tomorrow_milestones[0].milestones[0];
    assert_eq!(shifted.minutes_offset, 5);
}

#[test]
fn an_empty_workspace_offers_only_what_works() {
    let labels = |model: &Model| {
        super::command::commands_for_footer(model)
            .current_commands
            .iter()
            .map(|command| command.footer_label)
            .collect::<Vec<_>>()
    };
    let mut model = Model::new();
    model.config.monitors.clear();
    model.status = None;
    assert_eq!(model.monitors_count(), 0);
    model.tabs_focused = false;
    for tab in [Tab::Monitors, Tab::Limits] {
        model.active_tab = tab;
        assert!(labels(&model).is_empty(), "{tab:?}");
    }
    model.status = Some(dummy_status(0));
    model.monitor_discovery = MonitorDiscoveryState::Complete(Box::new(empty_report()));
    assert_eq!(labels(&model), ["Scan"]);
    let mut report = empty_report();
    report
        .backlight_devices
        .push(crate::discovery::BacklightDeviceDiscovery {
            stable_id: "backlight:panel".into(),
            device_name: "panel".into(),
            class: "backlight".into(),
            max_brightness: Some(100),
            backlight_type: Some("raw".into()),
            probe_source: "fixture".into(),
            sysfs_path: "/sys/class/backlight/panel".into(),
            ddcci_connector: None,
            backend_viable: true,
            note: None,
        });
    model.monitor_discovery = MonitorDiscoveryState::Complete(Box::new(report));
    assert_eq!(labels(&model), ["Add"]);
}

fn empty_report() -> crate::discovery::DiscoveryReport {
    use crate::discovery::{
        BackendStatus, BackendStatusKind, DiscoveryBackends, DiscoveryReport, DiscoverySummary,
    };
    let backend = BackendStatus {
        backend: String::from("fixture"),
        status: BackendStatusKind::Ok,
        available: true,
        message: String::new(),
        guidance: None,
    };
    DiscoveryReport {
        ddc_problem: None,
        summary: DiscoverySummary {
            ddc_monitors: 0,
            backlight_devices: 0,
            viable_targets: 0,
        },
        backends: DiscoveryBackends {
            ddcutil: backend.clone(),
            brightnessctl: backend.clone(),
            sysfs: backend,
        },
        ddc_observation_complete: true,
        ddc_monitors: Vec::new(),
        backlight_devices: Vec::new(),
        windows_displays: Vec::new(),
        notes: Vec::new(),
        config_snippet: String::new(),
    }
}

#[test]
fn settings_shows_the_rate_in_force_and_why_the_theme_differs() {
    let mut model = on(Tab::Settings, setting::REFRESH_RATE);
    model.config.tui.fps = 1;
    assert_eq!(model.animation_fps(), 24);
    model.config.tui.fps = 200;
    assert_eq!(model.animation_fps(), 60);
    model.config.tui.fps = 1;
    let mut status = dummy_status(2);
    status.theme_warning = Some("unknown theme zzz".into());
    model.status = Some(status);
    model.tabs_focused = false;
    let screen = |model: &mut Model| {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 40)).unwrap();
        terminal.draw(|f| super::ui::ui(f, model)).unwrap();
        terminal
            .backend()
            .buffer()
            .content
            .iter()
            .map(ratatui::buffer::Cell::symbol)
            .collect::<String>()
    };
    let shown = screen(&mut model);
    assert!(shown.contains("24 fps") && !shown.contains(" 1 fps"));
    model.active_setting = setting::THEME;
    assert!(screen(&mut model).contains("unknown theme zzz"));
}

#[test]
fn weather_that_is_off_shows_neither_age_nor_green() {
    use super::test_support::dummy_weather_status;
    let mut model = two_monitor_model();
    model.config.weather.enabled = false;
    let mut status = dummy_status(2);
    let mut weather = dummy_weather_status(false, true, false, Some(1), Some(1.0), 0);
    weather.fetched_at_epoch_s = Some(status.now_epoch_s);
    status.weather = Some(weather);
    model.status = Some(status);
    let view = super::ui::weather_model::weather_view_model(&model);
    assert!(!view.status_detail.contains("updated"));
    assert!(!view.status_detail.contains('·'));
}

fn weather_screen(model: &mut Model, width: u16, height: u16) -> String {
    let mut terminal =
        ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
    terminal.draw(|f| super::ui::ui(f, model)).unwrap();
    terminal
        .backend()
        .buffer()
        .content
        .iter()
        .map(ratatui::buffer::Cell::symbol)
        .collect()
}

#[test]
fn absurd_weather_and_a_huge_place_name_still_draw() {
    use super::test_support::dummy_weather_status;
    let mut model = on(Tab::Weather, 0);
    model.config.weather.enabled = true;
    model.config.location.city = "Llanfair ".repeat(40);
    let mut status = dummy_status(2);
    let mut weather = dummy_weather_status(true, true, false, Some(1), Some(1.0), 8);
    weather.temperature = Some(1e30);
    for point in &mut weather.forecast {
        point.temperature = -1e30;
    }
    status.weather = Some(weather);
    model.status = Some(status);
    weather_screen(&mut model, 90, 30);
    for (width, height) in [(140, 40), (200, 60)] {
        assert!(weather_screen(&mut model, width, height).contains("Sunrise"));
    }
}

#[test]
fn the_small_automation_view_keeps_the_clock_setting() {
    let mut model = two_monitor_model();
    model.active_tab = Tab::Limits;
    model.config.tui.use_12h_time = true;
    model.refresh_monitor_milestones();
    let shown = (40..100)
        .flat_map(|width| (12..24).map(move |height| (width, height)))
        .map(|(width, height)| weather_screen(&mut model, width, height))
        .find_map(|screen| {
            screen
                .split_once("Solar noon ")
                .map(|(_, rest)| rest.chars().take(8).collect::<String>())
                .filter(|rest| rest.contains(':') && screen.contains("· peak"))
        })
        .expect("a size that shows the small cycle");
    assert!(shown.ends_with('M'), "{shown}");
}
