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
    model
        .motion
        .trigger_output_roll("mon-0", 1, 2, Instant::now());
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
        ("⎿", "`"),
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
