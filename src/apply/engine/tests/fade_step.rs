//! One fade step: when it may write and when it ends the fade.

#![cfg(target_os = "linux")]

use super::super::*;
use super::super::{apply_fade_step, FadeInputs};
use super::support::{fast_settings, test_monitor};
use crate::apply::bench::{self, Display};
use crate::apply::types::{ExternalHold, Presence};
use crate::backends::{testutil::FakeRunner, BackendKind};
use crate::runtime::fade::{FadeEngine, FadeStep};
use crate::runtime::topology::ReconcileAction;
use crate::state::RuntimeState;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};

const NOW: u64 = 1_000;

#[derive(Clone, Copy)]
struct Step {
    presence: Presence,
    budget_exempt: bool,
    hold_until: Option<u64>,
    /// What the monitor shows; the fade wrote it 40.
    shows: u8,
    /// What the daemon last wrote.
    wrote: u8,
}

impl Default for Step {
    fn default() -> Self {
        Self {
            presence: Presence::default(),
            budget_exempt: false,
            hold_until: None,
            shows: 40,
            wrote: 40,
        }
    }
}

struct Outcome {
    writes: usize,
    fading: bool,
    held: bool,
}

fn run(step: Step) -> Outcome {
    // The bench is shared by all tests: every run gets its own display.
    static RUNS: AtomicU32 = AtomicU32::new(0);
    let id = format!("faded{}", RUNS.fetch_add(1, Ordering::Relaxed));
    let serial = format!("SN_{id}");
    let display = bench::attach(serial.clone(), Display::new(step.shows));
    let runner = FakeRunner::new();
    let mut state = RuntimeState::default();
    state.record_apply_success(&id, step.wrote, 100);
    let mut engine = FadeEngine::new();
    assert!(engine.maybe_enqueue(&id, 40, 80));
    let mut holds: BTreeMap<String, ExternalHold> = step
        .hold_until
        .map(|until_epoch_s| {
            let hold = ExternalHold {
                since_epoch_s: 100,
                until_epoch_s,
                observed_percent: 40,
            };
            (id.clone(), hold)
        })
        .into_iter()
        .collect();
    apply_fade_step(
        &FadeStep {
            monitor_id: id.clone(),
            percent: 44,
            is_final: false,
            budget_exempt: step.budget_exempt,
        },
        &FadeInputs {
            monitors: &[test_monitor(&id, BackendKind::Ddc)],
            reconcile_actions: &[ReconcileAction::Present],
            settings: fast_settings(),
            presence: step.presence,
            now_epoch_s: NOW,
        },
        &runner,
        ApplySinks {
            state: &mut state,
            fade_engine: Some(&mut engine),
            external_holds: Some(&mut holds),
        },
    );
    bench::detach(&serial);
    let writes = display.lock().expect("display").writes.len();
    Outcome {
        writes,
        fading: engine.is_fading(),
        held: !holds.is_empty(),
    }
}

#[test]
fn a_step_writes_and_the_fade_goes_on() {
    let outcome = run(Step::default());
    assert_eq!((outcome.writes, outcome.fading), (1, true));
}

#[test]
fn a_hold_ends_the_fade_and_an_expired_one_goes_with_it() {
    let held = run(Step {
        hold_until: Some(NOW + 1),
        ..Step::default()
    });
    assert_eq!((held.writes, held.fading, held.held), (0, false, true));

    let expired = run(Step {
        hold_until: Some(NOW),
        ..Step::default()
    });
    assert_eq!(
        (expired.writes, expired.fading, expired.held),
        (0, false, false)
    );
}

#[test]
fn a_display_that_is_off_is_not_stepped() {
    let outcome = run(Step {
        presence: Presence {
            away: true,
            taken: true,
            screens_off: true,
            ..Presence::default()
        },
        ..Step::default()
    });
    assert_eq!((outcome.writes, outcome.fading), (0, false));
}

#[test]
fn without_input_a_step_needs_the_monitor_to_show_the_last_one() {
    let away = Presence {
        away: true,
        ..Presence::default()
    };
    let writes = |shows, budget_exempt, presence| {
        run(Step {
            presence,
            budget_exempt,
            shows,
            ..Step::default()
        })
        .writes
    };
    assert_eq!(writes(10, false, away), 0, "dimmed by the desktop");
    assert_eq!(writes(40, false, away), 1, "as left");
    assert_eq!(writes(10, true, away), 1, "asked for by the user");
    assert_eq!(writes(10, false, Presence::default()), 1, "user present");
}

#[test]
fn a_step_that_repeats_the_last_write_is_skipped_and_the_fade_goes_on() {
    let outcome = run(Step {
        wrote: 44,
        shows: 44,
        ..Step::default()
    });
    assert_eq!((outcome.writes, outcome.fading), (0, true));
}
