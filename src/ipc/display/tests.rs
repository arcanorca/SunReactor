//! The cases the widget's `tst_datarules.qml` held for these rules, under the
//! same names, and answers recorded from a 0.14 daemon.

use super::super::{ExternalHoldStatus, Response, ResponseEnvelope, WriteBudgetStatus};
use super::*;
use crate::backends::BackendKind;

const NOW: u64 = 1_000;

fn monitor() -> MonitorStatus {
    MonitorStatus {
        logical_id: String::from("DP-1"),
        backend: Some(BackendKind::Ddc),
        enabled: true,
        override_percent: None,
        override_until_epoch_s: None,
        last_applied_percent: Some(40),
        last_applied_at_epoch_s: None,
        backoff_until_epoch_s: None,
        topology: Some(String::from("present")),
        min_pct: Some(1),
        max_pct: Some(50),
        external_hold: None,
        writes: None,
        connected: None,
        contested: false,
        contested_until_epoch_s: None,
        manual_deferred_until_epoch_s: None,
        problem: None,
        control_path: None,
        control_path_note: None,
        state: None,
        drivable: None,
        target_percent: None,
    }
}

fn with(change: impl FnOnce(&mut MonitorStatus)) -> MonitorStatus {
    let mut monitor = monitor();
    change(&mut monitor);
    monitor
}

fn problem(code: ProblemCode) -> DisplayProblem {
    DisplayProblem {
        code,
        message: String::from("Why."),
        fix: None,
    }
}

fn hold(remaining_s: u64) -> ExternalHoldStatus {
    ExternalHoldStatus {
        remaining_s,
        observed_percent: 30,
        since_epoch_s: None,
        until_epoch_s: None,
    }
}

fn spent_budget() -> WriteBudgetStatus {
    WriteBudgetStatus {
        writes_total: 12,
        window_used: 12,
        window_max: 12,
        window_seconds: 600,
        deferred: true,
    }
}

fn state(monitor: &MonitorStatus) -> DisplayState {
    monitor.display_state(NOW)
}

#[test]
fn unavailable_and_controllable() {
    let gone = |m: &mut MonitorStatus| m.topology = Some(String::from("temporarily_unavailable"));
    let failing = |m: &mut MonitorStatus| m.backoff_until_epoch_s = Some(NOW + 5);

    assert_eq!(state(&monitor()), DisplayState::Following);
    assert_eq!(state(&with(|m| m.topology = None)), DisplayState::Following);
    assert_eq!(state(&with(failing)), DisplayState::Unavailable);
    assert_eq!(state(&with(gone)), DisplayState::Unavailable);
    assert_eq!(
        state(&with(|m| m.backoff_until_epoch_s = Some(NOW))),
        DisplayState::Following,
        "a backoff that has passed"
    );
    assert!(monitor().is_drivable(NOW));
    assert!(!with(|m| m.enabled = false).is_drivable(NOW));
    assert!(!with(failing).is_drivable(NOW));
    assert!(!with(gone).is_drivable(NOW));
}

#[test]
fn external_hold() {
    assert_eq!(
        state(&with(|m| m.external_hold = Some(hold(0)))),
        DisplayState::Following
    );
    assert_eq!(
        state(&with(|m| m.external_hold = Some(hold(95)))),
        DisplayState::Held
    );
    assert_eq!(
        state(&with(|m| {
            m.external_hold = Some(hold(95));
            m.override_percent = Some(20);
        })),
        DisplayState::Manual,
        "a value set by hand outranks the hold"
    );
}

#[test]
fn state_precedence() {
    assert_eq!(
        state(&with(|m| {
            m.contested = true;
            m.writes = Some(spent_budget());
        })),
        DisplayState::Contested
    );
    assert_eq!(
        state(&with(|m| m.writes = Some(spent_budget()))),
        DisplayState::Deferred
    );
    assert_eq!(
        state(&with(|m| m.manual_deferred_until_epoch_s = Some(NOW + 1))),
        DisplayState::Deferred
    );
    assert_eq!(
        state(&with(|m| {
            m.contested = true;
            m.problem = Some(problem(ProblemCode::I2cPermissionDenied));
        })),
        DisplayState::Failing,
        "why it cannot be driven comes first"
    );
    assert_eq!(
        state(&with(|m| {
            m.enabled = false;
            m.problem = Some(problem(ProblemCode::I2cPermissionDenied));
        })),
        DisplayState::Off
    );
    for (topology, expected) in [
        ("suppressed_proven_alias", DisplayState::Duplicate),
        ("ambiguous_or_unsafe", DisplayState::Ambiguous),
        ("topology_retargeting_disabled", DisplayState::Retargeted),
    ] {
        assert_eq!(
            state(&with(|m| m.topology = Some(topology.to_owned()))),
            expected
        );
    }
}

#[test]
fn a_display_left_alone_for_a_config_error_shows_the_error_not_off() {
    let left_alone = with(|m| {
        m.enabled = false;
        m.problem = Some(problem(ProblemCode::ConfigInvalid));
        m.topology = Some(String::from("temporarily_unavailable"));
    });
    assert_eq!(state(&left_alone), DisplayState::Failing);
    assert!(!left_alone.is_drivable(NOW));
}

#[test]
fn a_sleeping_display_is_waiting_not_unavailable() {
    for code in [
        ProblemCode::DisplayOff,
        ProblemCode::DisplayNotAnswering,
        ProblemCode::DisplayWaking,
    ] {
        let asleep = with(|m| {
            m.problem = Some(problem(code));
            m.topology = Some(String::from("temporarily_unavailable"));
            m.backoff_until_epoch_s = Some(NOW + 5);
        });
        assert_eq!(state(&asleep), DisplayState::Waiting);
        assert!(asleep.is_drivable(NOW));
        assert_eq!(blocking_problem(&[asleep]), None);
    }
}

#[test]
fn blocking_problem_only_when_every_enabled_display_needs_the_user() {
    let denied = with(|m| {
        m.problem = Some(DisplayProblem {
            code: ProblemCode::I2cPermissionDenied,
            message: String::from("No."),
            fix: Some(String::from("x")),
        });
    });
    let off = with(|m| m.enabled = false);
    assert_eq!(
        blocking_problem(&[denied.clone(), off.clone()]).and_then(|p| p.fix.as_deref()),
        Some("x")
    );
    assert_eq!(blocking_problem(&[denied, monitor()]), None);
    for code in [ProblemCode::DdcTimeout, ProblemCode::DdcNotResponding] {
        assert_eq!(
            blocking_problem(&[with(|m| m.problem = Some(problem(code)))]),
            None
        );
    }
    let backing_off = with(|m| m.backoff_until_epoch_s = Some(NOW + 5));
    assert_eq!(blocking_problem(&[backing_off]), None);
    assert_eq!(blocking_problem(&[off]), None);
    assert_eq!(blocking_problem(&[]), None);
}

#[test]
fn the_daemons_verdict_wins_unless_this_build_does_not_know_it() {
    let sent = with(|m| m.state = Some(DisplayState::Contested));
    assert_eq!(state(&sent), DisplayState::Contested);
    let newer: DisplayState = serde_json::from_str("\"asleep_in_dock\"").expect("lenient");
    assert_eq!(newer, DisplayState::Unknown);
    let unknown = with(|m| {
        m.state = Some(newer);
        m.override_percent = Some(10);
    });
    assert_eq!(state(&unknown), DisplayState::Manual);
}

/// `status` as SunReactor 0.14.3 answered it, recorded from its own daemon.
const STATUS_0_14: &str = include_str!("../../../tests/fixtures/ipc/status_0_14_3.json");

#[test]
fn a_recorded_0_14_answer_still_reads() {
    let envelope: ResponseEnvelope = serde_json::from_str(STATUS_0_14).expect("0.14 answer");
    let Response::Status { status } = envelope.response else {
        panic!("not a status answer");
    };
    assert_eq!(status.blocking_problem, None);
    let verdicts: Vec<_> = status
        .monitors
        .iter()
        .map(|monitor| {
            assert_eq!((monitor.state, monitor.drivable), (None, None));
            assert_eq!(monitor.target_percent, None);
            (
                monitor.logical_id.as_str(),
                monitor.display_state(status.now_epoch_s),
                monitor.is_drivable(status.now_epoch_s),
            )
        })
        .collect();
    assert_eq!(
        verdicts,
        [
            ("desk", DisplayState::Following, true),
            ("spare", DisplayState::Off, false),
        ]
    );
}
