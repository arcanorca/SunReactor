//! Displays that go, come back, are new, or never return.

use super::*;
use crate::runtime::clock::instant_now;

/// An observation that did not list `id`, whatever the display does now.
fn observe_without(sim: &mut Sim, id: &str) {
    sim.on(id, |d| d.plugged = false);
    sim.publish_topology();
    sim.on(id, |d| d.plugged = true);
}

#[test]
fn a_display_read_too_early_is_observed_again_as_soon_as_it_answers() {
    let mut sim = Sim::new(&[DESK, PANEL]);
    observe_without(&mut sim, DESK);
    sim.runtime.capability_refresh.note_started(instant_now());
    assert!(sim.runtime.missing_monitors().contains(DESK));

    sim.run(20);
    assert!(
        sim.runtime.capability_refresh.due(instant_now(), true),
        "it answered a probe, so it is looked at again"
    );

    // Once per disappearance: a display that reads but is never listed must
    // not be observed on every probe.
    sim.runtime.capability_refresh.note_started(instant_now());
    sim.run(60);
    assert!(!sim.runtime.capability_refresh.due(instant_now(), true));

    let _ = sim.finish("", auto(&[]));
}

fn status_of(sim: &mut Sim, id: &str) -> crate::ipc::MonitorStatus {
    sim.runtime
        .status_response(sim.epoch0 + sim.t_ms / 1000)
        .monitors
        .into_iter()
        .find(|monitor| monitor.logical_id == id)
        .expect("configured")
}

fn reason(sim: &mut Sim, id: &str) -> Option<(crate::ipc::ProblemCode, bool)> {
    status_of(sim, id)
        .problem
        .map(|problem| (problem.code, problem.fix.is_some()))
}

#[test]
fn a_display_switched_off_is_quiet_and_only_long_silence_asks_for_ddc() {
    use crate::ipc::ProblemCode;

    let mut sim = Sim::new(&[DESK, PANEL]);
    sim.on(DESK, |d| d.silent = true);
    observe_without(&mut sim, DESK);
    sim.on(DESK, |d| d.silent = true);
    sim.run(30);
    sim.runtime.track_silence();
    let status = status_of(&mut sim, DESK);
    assert_eq!(status.state, Some(crate::ipc::DisplayState::Waiting));
    assert_eq!(status.drivable, Some(false), "no live slider");
    assert_eq!(
        reason(&mut sim, DESK),
        Some((ProblemCode::DisplayNotAnswering, false))
    );

    // Screens off for longer than the wait: nobody's fault.
    sim.session(Change::Screens(false));
    sim.run(3_600);
    sim.session(Change::Screens(true));
    sim.runtime.track_silence();
    assert_eq!(
        reason(&mut sim, DESK),
        Some((ProblemCode::DisplayNotAnswering, false))
    );

    // Ten minutes in front of the user: now DDC/CI may be the reason.
    sim.run(700);
    let code = reason(&mut sim, DESK).map(|(code, _)| code);
    assert_eq!(code, Some(ProblemCode::DdcNotResponding));
    let _ = sim.finish("", auto(&[]));
}

#[test]
fn an_unplugged_display_is_only_not_connected() {
    let mut sim = Sim::new(&[DESK, PANEL]);
    sim.on(DESK, |d| d.plugged = false);
    sim.hotplug();
    sim.run(3_600);
    let status = status_of(&mut sim, DESK);
    assert_eq!(status.connected, Some(false));
    assert_eq!(status.state, Some(crate::ipc::DisplayState::Waiting));
    let problem = status.problem.expect("says what it is");
    assert!(problem.message.starts_with("Off or not connected"));
    assert_eq!(problem.fix, None);
    assert!(
        sim.runtime.missing_monitors().is_empty(),
        "no looking for it"
    );
    let _ = sim.finish("", auto(&[]));
}
