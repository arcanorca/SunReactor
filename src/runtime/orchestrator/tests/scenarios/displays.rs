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
