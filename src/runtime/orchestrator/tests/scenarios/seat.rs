//! Single decisions of the seat and return handling, on the simulator.

use super::*;
use crate::apply::ExternalHold;

fn detach(sim: &Sim) {
    for (_, key, _) in &sim.displays {
        bench::detach(key);
    }
    TEST_EPOCH_S.with(|c| c.set(None));
    TEST_INSTANT.with(|c| c.set(None));
}

fn held(sim: &Sim, id: &str) -> bool {
    sim.runtime.external_holds.contains_key(id)
}

/// A hint that arrives after the desktop's dim must not have the dim judged on
/// the way out. A lock screen's hint comes before its dim, so it is not one.
#[test]
fn a_dim_that_came_with_the_hint_is_never_held() {
    for off in [
        Change::Sleeping(true),
        Change::IdleHint(true),
        Change::Active(false),
        Change::Screens(false),
    ] {
        let mut sim = Sim::new(&[DESK]);
        sim.on(DESK, |d| d.set(18));
        sim.session(off);
        assert!(!held(&sim, DESK), "{off:?}");
        detach(&sim);
    }
}

#[test]
fn a_change_behind_the_lock_screen_is_not_held() {
    let mut sim = Sim::new(&[DESK]);
    sim.session(Change::Locked(true));
    sim.on(DESK, |d| d.set(85));
    sim.session(Change::Locked(false));
    assert!(!held(&sim, DESK));
    detach(&sim);
}

/// The panel cannot have been set by hand while its lid was closed, also when
/// the lid is open again by the time input returns.
#[test]
fn a_panel_changed_under_its_closed_lid_is_not_held() {
    let mut sim = Sim::new(&[DESK, PANEL]);
    sim.idle();
    sim.session(Change::Lid(true));
    sim.on(PANEL, |d| d.set(90));
    sim.session(Change::Lid(false));
    sim.active();
    assert!(!held(&sim, PANEL));
    detach(&sim);
}

#[test]
fn a_monitor_that_was_silent_while_away_is_not_held() {
    let mut sim = Sim::new(&[DESK]);
    sim.idle();
    sim.runtime.note_silent_while_away(&[String::from(DESK)]);
    sim.on(DESK, |d| d.set(85));
    sim.active();
    assert!(!held(&sim, DESK));
    detach(&sim);
}

#[test]
fn nothing_is_held_on_return_when_holds_are_off() {
    let mut sim = Sim::new(&[DESK]);
    sim.runtime.config.daemon.external_change_hold_minutes = 0;
    sim.idle();
    sim.on(DESK, |d| d.set(85));
    sim.active();
    assert!(!held(&sim, DESK));
    detach(&sim);
}

/// The loop sleeps until the deadline, and the hold is judged at it.
#[test]
fn a_hold_taken_on_return_is_judged_after_the_settling_time() {
    let mut sim = Sim::new(&[DESK]);
    sim.idle();
    sim.on(DESK, |d| d.set(85));
    sim.active();
    assert!(held(&sim, DESK));
    assert!(sim.runtime.settling_deadline().is_some());
    sim.run(9);
    assert!(sim.runtime.settling_deadline().is_some());
    sim.run(1);
    assert!(sim.runtime.settling_deadline().is_none());
    assert!(held(&sim, DESK));
    detach(&sim);
}

#[test]
fn corrections_fade_for_two_minutes_after_input_returns() {
    let mut sim = Sim::new(&[DESK]);
    assert!(!sim.runtime.fades_corrections());
    sim.idle();
    sim.active();
    assert!(sim.runtime.fades_corrections());
    sim.run(119);
    assert!(sim.runtime.fades_corrections());
    sim.run(1);
    assert!(!sim.runtime.fades_corrections());

    // Not after the desktop had the displays: nothing was in front of anybody.
    sim.session(Change::Locked(true));
    sim.session(Change::Locked(false));
    assert!(!sim.runtime.fades_corrections());
    detach(&sim);
}

#[test]
fn an_expired_hold_is_no_longer_what_was_left() {
    let mut sim = Sim::new(&[DESK]);
    let now = state::current_epoch_s();
    for (until, left) in [(now + 1, 30), (now, DAY), (now - 1, DAY)] {
        sim.runtime.external_holds.insert(
            String::from(DESK),
            ExternalHold {
                since_epoch_s: now - 60,
                until_epoch_s: until,
                observed_percent: 30,
            },
        );
        assert_eq!(
            sim.runtime.all_left_showing(now).get(DESK),
            Some(&left),
            "until {until}, now {now}"
        );
    }
    detach(&sim);
}

#[test]
fn coming_back_opens_a_recovery_window_and_leaving_does_not() {
    for (off, on) in [
        (Change::Sleeping(true), Change::Sleeping(false)),
        (Change::Active(false), Change::Active(true)),
        (Change::Screens(false), Change::Screens(true)),
        (Change::Lid(true), Change::Lid(false)),
    ] {
        let mut sim = Sim::new(&[DESK, PANEL]);
        sim.runtime.recovery_until_epoch_s = None;
        sim.session(off);
        assert_eq!(sim.runtime.recovery_until_epoch_s, None, "{off:?}");
        sim.session(on);
        assert!(sim.runtime.recovery_until_epoch_s.is_some(), "{on:?}");
        detach(&sim);
    }
}

/// A hold taken as a display goes off is the machine going to sleep.
#[test]
fn only_a_hold_taken_as_the_display_went_off_is_dropped() {
    for off in [
        Change::Sleeping(true),
        Change::Active(false),
        Change::Screens(false),
        Change::Lid(true),
    ] {
        for (age, kept) in [(9, false), (10, true)] {
            let mut sim = Sim::new(&[DESK, PANEL]);
            let now = state::current_epoch_s();
            for id in [DESK, PANEL] {
                sim.runtime.external_holds.insert(
                    String::from(id),
                    ExternalHold {
                        since_epoch_s: now - age,
                        until_epoch_s: now + 600,
                        observed_percent: 30,
                    },
                );
            }
            sim.session(off);
            assert_eq!(held(&sim, PANEL), kept, "panel, {off:?}, {age}s");
            // A closed lid takes only the panel.
            let lid = matches!(off, Change::Lid(_));
            assert_eq!(held(&sim, DESK), kept || lid, "desk, {off:?}, {age}s");
            detach(&sim);
        }
    }
}

#[test]
fn a_fade_stops_when_the_desktop_takes_the_displays() {
    let mut sim = Sim::new(&[DESK]);
    assert!(sim.runtime.fade_engine.maybe_enqueue(DESK, DAY, NIGHT));
    // Not this monitor's business.
    sim.session(Change::Lid(true));
    assert!(sim.runtime.fade_engine.is_fading());
    sim.session(Change::Locked(true));
    assert!(!sim.runtime.fade_engine.is_fading());
    detach(&sim);
}

/// Missing input alone proves nothing: a monitor that shows what was written
/// keeps following the sun.
#[test]
fn the_sun_is_followed_while_nobody_types() {
    // Also where only the ticks can read the monitor.
    for unread in [false, true] {
        let mut sim = Sim::new(&[DESK]);
        sim.on(DESK, |d| d.unverified = unread);
        sim.idle();
        sim.run(7 * 3600);
        assert_eq!(sim.value(DESK), sim.target(), "unread: {unread}");
        detach(&sim);
    }
}

/// One that never answered may only take writes, and is written blind.
#[test]
fn a_monitor_that_never_answered_is_written_without_input_too() {
    let mut sim = Sim::new(&[DESK]);
    sim.on(DESK, |d| d.mute = true);
    sim.restart();
    sim.idle();
    let writes = sim.write_count();
    sim.run(7 * 3600);
    assert!(sim.write_count() > writes);
    assert_eq!(sim.value(DESK), sim.target());
    detach(&sim);
}

#[test]
fn a_hold_is_neither_written_over_nor_ended_over_a_dim() {
    let mut sim = Sim::new(&[DESK]);
    sim.on(DESK, |d| {
        d.unverified = true;
        d.set(85);
    });
    let now = state::current_epoch_s();
    sim.runtime.external_holds.insert(
        String::from(DESK),
        ExternalHold {
            since_epoch_s: now,
            until_epoch_s: now + 600,
            observed_percent: 85,
        },
    );
    sim.run(300);
    assert_eq!(sim.value(DESK), 85, "written over an active hold");

    sim.idle();
    sim.on(DESK, |d| d.set(18));
    sim.run(600);
    assert_eq!(sim.value(DESK), 18, "written over a dim");
    assert!(held(&sim, DESK), "ended over a dim");

    sim.on(DESK, |d| d.set(85));
    sim.run(120);
    assert!(!held(&sim, DESK));
    assert_eq!(sim.value(DESK), DAY);
    detach(&sim);
}

#[test]
fn a_fade_without_input_does_not_write_a_monitor_that_stopped_answering() {
    let mut sim = Sim::new(&[DESK]);
    sim.idle();
    sim.on(DESK, |d| d.mute = true);
    let now = state::current_epoch_s();
    for _ in 0..2 {
        sim.runtime
            .state
            .health
            .record_read_failure(DESK, false, now);
    }
    assert!(sim.runtime.fade_engine.maybe_enqueue(DESK, DAY, NIGHT));
    let writes = sim.write_count();
    sim.run(2);
    assert_eq!(sim.write_count(), writes);
    detach(&sim);
}
