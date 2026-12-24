//! The popup as its host sees it: answers and input in, frames and actions out.

use std::time::{Duration, Instant};

use sunreactor_panel::{Action, Input, Key, Panel, Request, Response, Settings};

fn answer(kind: &str, body: &str) -> Response {
    let body: serde_json::Value = serde_json::from_str(body).unwrap();
    serde_json::from_value(serde_json::json!({ "response": kind, kind: body })).unwrap()
}

fn open(theme: &str, now: Instant) -> Panel {
    let mut panel = Panel::new(Settings {
        theme: theme.to_owned(),
        scale: 1.0,
        max_height: 2000,
        ..Settings::default()
    });
    panel.receive(
        None,
        answer("status", include_str!("data/status.json")),
        now,
    );
    for action in panel.take_actions() {
        if let Action::Send { id, .. } = action {
            let curve = answer("day_curve", include_str!("data/day_curve.json"));
            panel.receive(Some(id), curve, now);
        }
    }
    panel.render(now);
    panel
}

fn press(panel: &mut Panel, key: Key, now: Instant) {
    panel.input(Input::Key { key, shift: false }, now);
    panel.render(now);
}

fn sent(panel: &mut Panel) -> Vec<Request> {
    panel
        .take_actions()
        .into_iter()
        .filter_map(|a| match a {
            Action::Send { request, .. } => Some(request),
            _ => None,
        })
        .collect()
}

/// Presses Tab until Enter on the focused thing does what `wanted` accepts.
fn walk(theme: &str, wanted: impl Fn(&Request) -> bool, now: Instant) -> bool {
    (1..40).any(|steps| {
        let mut panel = open(theme, now);
        for _ in 0..steps {
            press(&mut panel, Key::Tab, now);
        }
        press(&mut panel, Key::Enter, now);
        sent(&mut panel).iter().any(&wanted)
    })
}

#[test]
fn a_frame_fills_the_window_and_changes_only_when_something_does() {
    let now = Instant::now();
    for theme in ["fluent", "handheld"] {
        let mut panel = open(theme, now);
        let frame = panel.render(now);
        assert!(frame.changed.is_none(), "{theme}");
        assert_eq!(
            frame.pixels.len(),
            (frame.width * frame.height * 4) as usize
        );
        assert!(frame.next_frame.is_none(), "{theme} polls while idle");

        press(&mut panel, Key::Tab, now);
        panel.input(Input::Focus(false), now);
        panel.input(Input::Focus(true), now);
    }
}

#[test]
fn a_hover_repaints_a_part_only() {
    let now = Instant::now();
    let mut panel = open("fluent", now);
    let (width, height) = {
        let frame = panel.render(now);
        (frame.width, frame.height)
    };
    // The second tab.
    panel.input(Input::PointerMoved { x: 250.0, y: 20.0 }, now);
    let changed = panel.render(now).changed.expect("a hover shows");
    assert!(changed.width < width && changed.height < height / 4);
}

#[test]
fn escape_closes() {
    let now = Instant::now();
    let mut panel = open("fluent", now);
    press(&mut panel, Key::Escape, now);
    assert!(panel.take_actions().contains(&Action::Close));
}

#[test]
fn a_slider_moved_by_key_asks_the_daemon_once_it_rests() {
    let now = Instant::now();
    for theme in ["fluent", "handheld"] {
        let found = (1..40).any(|steps| {
            let mut panel = open(theme, now);
            for _ in 0..steps {
                press(&mut panel, Key::Tab, now);
            }
            press(&mut panel, Key::Left, now);
            let at_once = sent(&mut panel);
            panel.render(now + Duration::from_millis(400));
            let rested = sent(&mut panel);
            matches!(rested.first(), Some(Request::SetOverride { .. })) && at_once.is_empty()
        });
        assert!(found, "{theme}: no slider reached by Tab");
    }
}

#[test]
fn pause_is_reached_by_the_keyboard() {
    let now = Instant::now();
    for theme in ["fluent", "handheld"] {
        let paused = |r: &Request| matches!(r, Request::Suspend { minutes: Some(60) });
        assert!(walk(theme, paused, now), "{theme}");
    }
}

#[test]
fn a_daemon_that_goes_away_shows_the_offline_card() {
    let now = Instant::now();
    let mut panel = open("fluent", now);
    let tall = panel.render(now).height;
    panel.disconnected(now);
    assert!(panel.render(now).height < tall);
}

#[test]
fn every_language_and_scale_paints() {
    let now = Instant::now();
    for language in ["ar", "fa", "he", "hi", "ja", "zh_CN", "ko", "tr", "de"] {
        for (theme, scale) in [("fluent", 1.25), ("handheld", 2.0)] {
            let mut panel = open(theme, now);
            panel.set_settings(Settings {
                theme: theme.to_owned(),
                language: language.to_owned(),
                scale,
                dark: false,
                max_height: 2000,
                ..Settings::default()
            });
            assert!(panel.render(now).width > 0, "{language} {theme}");
        }
    }
}

#[test]
fn the_theme_button_says_what_it_is() {
    let now = Instant::now();
    for (theme, name, x, y) in [
        ("fluent", "Fluent", 376.0, 20.0),
        ("handheld", "Handheld", 322.0, 40.0),
    ] {
        let mut panel = open(theme, now);
        panel.input(Input::PointerMoved { x, y }, now);
        let tip = panel.render(now).tooltip.expect(theme);
        assert_eq!(tip.text, format!("Theme: {name} · pinned"));
        let a = tip.anchor;
        assert!(a.width > 0 && (a.x..a.x + a.width).contains(&(x as u32)));
        panel.input(Input::PointerLeft, now);
        assert!(panel.render(now).tooltip.is_none());
    }
}

#[test]
fn follow_takes_the_daemons_theme_when_the_panel_has_it() {
    let now = Instant::now();
    let status = include_str!("data/status.json");
    for (daemon, width) in [("handheld", 342), ("dracula", 396)] {
        let mut panel = open("follow", now);
        let other = status.replace(r#""id":"fluent""#, &format!(r#""id":"{daemon}""#));
        panel.receive(None, answer("status", &other), now);
        assert_eq!(panel.render(now).width, width, "{daemon}");
    }
}

#[test]
fn an_external_hold_can_be_ended() {
    let now = Instant::now();
    let status = include_str!("data/status.json").replacen(
        r#""drivable":true"#,
        r#""drivable":true,"external_hold":{"remaining_s":600,"observed_percent":70}"#,
        1,
    );
    let found = (1..40).any(|steps| {
        let mut panel = open("fluent", now);
        panel.receive(None, answer("status", &status), now);
        panel.render(now);
        for _ in 0..steps {
            press(&mut panel, Key::Tab, now);
        }
        press(&mut panel, Key::Enter, now);
        sent(&mut panel)
            .iter()
            .any(|r| matches!(r, Request::ClearExternalHold { .. }))
    });
    assert!(found);
}

#[test]
fn away_displays_can_be_forgotten_by_keyboard_and_waiting_rows_disable_sliders() {
    let now = Instant::now();
    let mut status: serde_json::Value =
        serde_json::from_str(include_str!("data/status.json")).unwrap();
    let monitors = status["monitors"].as_array_mut().unwrap();
    assert!(monitors.len() >= 2);
    let away_id = monitors[0]["logical_id"].as_str().unwrap().to_owned();
    monitors[0]["connected"] = serde_json::json!(false);
    monitors[1]["connected"] = serde_json::json!(true);
    monitors[1]["state"] = serde_json::json!("waiting");
    monitors[1]["drivable"] = serde_json::json!(false);
    monitors[1]["problem"] = serde_json::json!({
        "code": "display_off",
        "message": "The display is off.",
        "fix": null
    });
    let body = serde_json::to_string(&status).unwrap();

    let mut sliders = 0;
    let mut forgot = false;
    for steps in 1..40 {
        let mut panel = open("fluent", now);
        panel.receive(None, answer("status", &body), now);
        panel.render(now);
        for _ in 0..steps {
            press(&mut panel, Key::Tab, now);
        }
        press(&mut panel, Key::Enter, now);
        if sent(&mut panel)
            .iter()
            .any(|r| matches!(r, Request::Forget { monitor_id } if *monitor_id == away_id))
        {
            forgot = true;
        }
        let mut slider_panel = open("fluent", now);
        slider_panel.receive(None, answer("status", &body), now);
        slider_panel.render(now);
        for _ in 0..steps {
            press(&mut slider_panel, Key::Tab, now);
        }
        press(&mut slider_panel, Key::Left, now);
        slider_panel.render(now + Duration::from_millis(400));
        if sent(&mut slider_panel)
            .iter()
            .any(|r| matches!(r, Request::SetOverride { .. }))
        {
            sliders += 1;
        }
    }
    assert_eq!(sliders, 0, "waiting display must not have a live slider");
    assert!(forgot, "Forget must be reachable by keyboard");

    // All away: calm line, still forgettable.
    for m in status["monitors"].as_array_mut().unwrap() {
        m["connected"] = serde_json::json!(false);
    }
    let all_away_body = serde_json::to_string(&status).unwrap();
    let mut panel = open("fluent", now);
    panel.receive(None, answer("status", &all_away_body), now);
    let frame = panel.render(now);
    assert!(frame.width > 0 && frame.height > 0);
}
