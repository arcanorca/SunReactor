use super::super::probe::ProbeSummary;
use super::super::*;
#[cfg(target_os = "linux")]
use super::support::apply_policy_with_runner_monitors_external;
#[cfg(target_os = "linux")]
use super::support::{fast_settings, test_monitor};
use super::support::{held, panel_monitor, probe_at, probe_panel, test_policy, FakePanel, HOLD};
#[cfg(target_os = "linux")]
use crate::apply::types::ApplyStatus;
#[cfg(target_os = "linux")]
use crate::backends::testutil::FakeRunner;
use crate::backends::BackendKind;
use crate::config::MonitorConfig;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

#[test]
#[cfg(target_os = "linux")]
fn external_change_outside_recovery_window_sets_hold_without_writing() {
    let monitors = vec![test_monitor("panel", BackendKind::Ddc)];
    let policy = test_policy(vec![("panel", 50)]);
    let runner = FakeRunner::new()
        .with_success(
            "ddcutil",
            &["--noconfig", "--terse", "--sn", "SN_panel", "getvcp", "10"],
            "VCP 10 C 35 100\n",
        )
        .with_success(
            "ddcutil",
            &["--noconfig", "--terse", "--sn", "SN_panel", "getvcp", "10"],
            "VCP 10 C 35 100\n",
        );
    let mut state = RuntimeState::default();
    state.record_apply_success("panel", 50, 1_000);
    let mut holds = BTreeMap::new();

    let mut settings = fast_settings();
    settings.apply_reassert_interval = Duration::from_mins(2);
    settings.external_change_hold = Duration::from_mins(30);
    let summary = apply_policy_with_runner_monitors_external(
        &monitors, settings, &policy, &mut state, None, &runner, 1_120, None, &mut holds, None,
    );

    assert_eq!(summary.succeeded, 0);
    assert_eq!(summary.records[0].status, ApplyStatus::SkippedHysteresis);
    assert!(runner.calls().iter().all(|call| !call.contains("|setvcp|")));
    assert_eq!(holds["panel"].observed_percent, 35);
}

#[test]
#[cfg(target_os = "linux")]
fn external_change_within_recovery_window_is_corrected() {
    let monitors = vec![test_monitor("panel", BackendKind::Ddc)];
    let policy = test_policy(vec![("panel", 50)]);
    let runner = FakeRunner::new()
        .with_success(
            "ddcutil",
            &["--noconfig", "--terse", "--sn", "SN_panel", "getvcp", "10"],
            "VCP 10 C 35 100\n",
        )
        .with_success(
            "ddcutil",
            &[
                "--noconfig",
                "--noverify",
                "--sn",
                "SN_panel",
                "setvcp",
                "10",
                "50",
            ],
            "",
        );
    let mut state = RuntimeState::default();
    state.record_apply_success("panel", 50, 1_000);
    let mut holds = BTreeMap::new();
    let mut settings = fast_settings();
    settings.apply_reassert_interval = Duration::from_mins(2);
    settings.external_change_hold = Duration::from_mins(30);

    let summary = apply_policy_with_runner_monitors_external(
        &monitors,
        settings,
        &policy,
        &mut state,
        None,
        &runner,
        1_120,
        None,
        &mut holds,
        Some(1_200),
    );

    assert_eq!(summary.succeeded, 1);
    assert!(holds.is_empty());
    assert!(runner.calls().iter().any(|call| call.contains("|setvcp|")));
}

#[test]
#[cfg(target_os = "linux")]
fn external_hold_expiry_starts_fade_from_current_readback() {
    let monitors = vec![test_monitor("panel", BackendKind::Ddc)];
    let policy = test_policy(vec![("panel", 80)]);
    let runner = FakeRunner::new().with_success(
        "ddcutil",
        &["--noconfig", "--terse", "--sn", "SN_panel", "getvcp", "10"],
        "VCP 10 C 35 100\n",
    );
    let mut state = RuntimeState::default();
    state.record_apply_success("panel", 50, 1_000);
    let mut holds = BTreeMap::from([(
        String::from("panel"),
        ExternalHold {
            since_epoch_s: 900,
            until_epoch_s: 1_100,
            observed_percent: 35,
        },
    )]);
    let mut fade_engine = crate::runtime::fade::FadeEngine::new();
    let mut settings = fast_settings();
    settings.external_change_hold = Duration::from_mins(30);

    let summary = apply_policy_with_runner_monitors_external(
        &monitors,
        settings,
        &policy,
        &mut state,
        Some(&mut fade_engine),
        &runner,
        1_120,
        None,
        &mut holds,
        None,
    );

    assert_eq!(summary.succeeded, 1);
    assert!(holds.is_empty());
    assert_eq!(fade_engine.active_fades["panel"].start_percent, 35);
    assert_eq!(fade_engine.active_fades["panel"].target_percent, 80);
    assert!(runner.calls().iter().any(|call| call.contains("getvcp")));
    assert!(runner.calls().iter().all(|call| !call.contains("|setvcp|")));
}

#[test]
fn external_hold_readback_change_extends_until_and_updates_observation() {
    use crate::backends::{BackendObservation, BackendWrite};

    let monitor = MonitorConfig {
        logical_id: String::from("panel"),
        ..MonitorConfig::default()
    };
    let policy = test_policy(vec![("panel", 50)]);
    let mut state = RuntimeState::default();
    state.record_apply_success("panel", 50, 900);
    let mut holds = BTreeMap::from([(
        String::from("panel"),
        ExternalHold {
            since_epoch_s: 900,
            until_epoch_s: 1_800,
            observed_percent: 35,
        },
    )]);
    let summary = probe_and_correct_with_external_state(
        &ProbeInputs {
            monitors: std::slice::from_ref(&monitor),
            policy: &policy,
            now_epoch_s: 1_000,
            dry_run: false,
            external_change_hold: Duration::from_mins(30),
            recovery_until_epoch_s: None,
            presence: crate::apply::types::Presence::default(),
            smooth_transition: false,
            excluded: &[],
        },
        ProbeSinks {
            state: &mut state,
            external_holds: Some(&mut holds),
            fade_engine: None,
            unreachable_monitors: None,
        },
        |_| Ok(Some(BackendObservation { percent: 20 })),
        |_, _, _| {
            Ok(BackendWrite {
                backend: BackendKind::Ddc,
                applied_percent: 50,
                attempts: 1,
                detail: String::new(),
            })
        },
    );

    assert_eq!(summary.corrected, 0);
    assert_eq!(holds["panel"].observed_percent, 20);
    assert_eq!(holds["panel"].until_epoch_s, 2_800);
}

#[test]
fn hold_minutes_zero_keeps_legacy_correction() {
    let monitor = MonitorConfig {
        logical_id: String::from("panel"),
        ..MonitorConfig::default()
    };
    let policy = test_policy(vec![("panel", 50)]);
    let mut state = RuntimeState::default();
    state.record_apply_success("panel", 50, 900);
    let panel = FakePanel::new(20);
    let mut holds = BTreeMap::new();
    let summary = probe_and_correct_with_external_state(
        &ProbeInputs {
            monitors: std::slice::from_ref(&monitor),
            policy: &policy,
            now_epoch_s: 1_000,
            dry_run: false,
            external_change_hold: Duration::ZERO,
            recovery_until_epoch_s: None,
            presence: crate::apply::types::Presence::default(),
            smooth_transition: false,
            excluded: &[],
        },
        ProbeSinks {
            state: &mut state,
            external_holds: Some(&mut holds),
            fade_engine: None,
            unreachable_monitors: None,
        },
        |m| panel.read(m),
        |m, t, requested| panel.write(m, t, requested),
    );

    assert_eq!(summary.corrected, 1);
    assert_eq!(panel.writes.get(), 1);
    assert!(holds.is_empty());
}

#[test]
fn windows_adaptive_brightness_and_battery_saver_hold_without_fighting() {
    let mut state = RuntimeState::default();
    state.record_apply_success("panel", 70, 900);
    let mut holds = BTreeMap::new();
    let mut down = BTreeSet::new();

    // Battery saver drops the panel from 70% to 49%.
    let battery_saver = FakePanel::new(49);
    let first = probe_at(
        Some(&battery_saver),
        &mut state,
        &mut holds,
        &mut down,
        70,
        1_000,
        None,
        HOLD,
    );
    assert_eq!(first.corrected, 0);
    assert_eq!(battery_saver.writes.get(), 0);
    assert_eq!(holds["panel"].observed_percent, 49);

    // Adaptive brightness later adjusts the panel again to 42%; the hold follows
    // without fighting Windows back to 70%.
    let adaptive = FakePanel::new(42);
    let second = probe_at(
        Some(&adaptive),
        &mut state,
        &mut holds,
        &mut down,
        70,
        1_120,
        None,
        HOLD,
    );
    assert_eq!(second.corrected, 0);
    assert_eq!(adaptive.writes.get(), 0);
    assert_eq!(holds["panel"].observed_percent, 42);
    assert!(holds["panel"].until_epoch_s > 1_120);
}

#[test]
fn zero_readback_under_active_hold_releases_hold_and_restores() {
    let monitor = MonitorConfig {
        logical_id: String::from("panel"),
        ..MonitorConfig::default()
    };
    let policy = test_policy(vec![("panel", 50)]);
    let mut state = RuntimeState::default();
    state.record_apply_success("panel", 50, 900);
    let panel = FakePanel::new(0);
    let mut holds = BTreeMap::from([(
        String::from("panel"),
        ExternalHold {
            since_epoch_s: 900,
            until_epoch_s: 1_800,
            observed_percent: 70,
        },
    )]);
    let summary = probe_and_correct_with_external_state(
        &ProbeInputs {
            monitors: std::slice::from_ref(&monitor),
            policy: &policy,
            now_epoch_s: 1_000,
            dry_run: false,
            external_change_hold: Duration::from_mins(30),
            recovery_until_epoch_s: None,
            presence: crate::apply::types::Presence::default(),
            smooth_transition: false,
            excluded: &[],
        },
        ProbeSinks {
            state: &mut state,
            external_holds: Some(&mut holds),
            fade_engine: None,
            unreachable_monitors: None,
        },
        |m| panel.read(m),
        |m, t, requested| panel.write(m, t, requested),
    );

    assert_eq!(summary.corrected, 1);
    assert!(holds.is_empty());
}

fn probe_with_active_hold(fake: &FakePanel) -> (BTreeMap<String, ExternalHold>, ProbeSummary) {
    let mut state = RuntimeState::default();
    state.record_apply_success("panel", 50, 900);
    let mut holds = BTreeMap::from([(
        String::from("panel"),
        ExternalHold {
            since_epoch_s: 900,
            until_epoch_s: 1_800,
            observed_percent: 35,
        },
    )]);
    let mut down = BTreeSet::new();
    let summary = probe_panel(fake, &mut state, &mut holds, &mut down, 50);
    (holds, summary)
}

#[test]
fn flapping_readbacks_never_extend_an_active_hold() {
    let fake = FakePanel::scripted(35, &[20, 80]);
    let (holds, summary) = probe_with_active_hold(&fake);
    assert_eq!(holds["panel"].observed_percent, 35);
    assert_eq!(holds["panel"].until_epoch_s, 1_800);
    assert_eq!(summary.corrected, 0);
    assert_eq!(fake.writes.get(), 0);
}

#[test]
fn single_deviating_read_that_settles_back_leaves_the_hold_untouched() {
    let fake = FakePanel::scripted(35, &[20, 35]);
    let (holds, _) = probe_with_active_hold(&fake);
    assert_eq!(holds["panel"].observed_percent, 35);
    assert_eq!(holds["panel"].until_epoch_s, 1_800);
    assert_eq!(fake.writes.get(), 0);
}

#[test]
fn confirmed_deviation_extends_an_active_hold_to_the_confirmed_value() {
    let fake = FakePanel::scripted(21, &[20]);
    let (holds, _) = probe_with_active_hold(&fake);
    assert_eq!(holds["panel"].observed_percent, 21);
    assert_eq!(holds["panel"].until_epoch_s, 2_800);
    assert_eq!(fake.writes.get(), 0);
}

/// A probe of a panel with a hold at 70 over a baseline of 40, until 2700.
fn probe_held_at(shows: u8, now: u64) -> BTreeMap<String, ExternalHold> {
    let mut state = RuntimeState::default();
    state.record_apply_success("panel", 40, 900);
    let mut holds = held(70);
    probe_at(
        Some(&FakePanel::new(shows)),
        &mut state,
        &mut holds,
        &mut BTreeSet::new(),
        40,
        now,
        None,
        HOLD,
    );
    holds
}

#[test]
fn a_hold_stands_untouched_while_the_monitor_stays_near_the_held_value() {
    for shows in [68, 70, 72] {
        assert_eq!(probe_held_at(shows, 1_000), held(70), "{shows}");
    }
}

#[test]
fn a_hold_ends_at_its_deadline() {
    assert!(probe_held_at(70, 2_700).is_empty());
}

/// One probe with smooth transitions on; returns the writes and whether a fade
/// was queued.
fn probe_smoothly(
    shows: u8,
    holds: &mut BTreeMap<String, ExternalHold>,
    dry_run: bool,
) -> (usize, bool) {
    let mut state = RuntimeState::default();
    // What it shows is what was last written: only the target moved, or a hold ends.
    state.record_apply_success("panel", shows, 900);
    let fake = FakePanel::new(shows);
    let mut engine = crate::runtime::fade::FadeEngine::new();
    probe_and_correct_with_external_state(
        &ProbeInputs {
            monitors: std::slice::from_ref(&panel_monitor()),
            policy: &test_policy(vec![("panel", 50)]),
            now_epoch_s: 2_700,
            dry_run,
            external_change_hold: HOLD,
            recovery_until_epoch_s: None,
            presence: crate::apply::types::Presence::default(),
            smooth_transition: true,
            excluded: &[],
        },
        ProbeSinks {
            state: &mut state,
            external_holds: Some(holds),
            fade_engine: Some(&mut engine),
            unreachable_monitors: None,
        },
        |m| fake.read(m),
        |m, t, percent| fake.write(m, t, percent),
    );
    (fake.writes.get(), engine.is_fading())
}

#[test]
fn a_dim_is_undone_at_once_and_an_expired_hold_fades_back() {
    let none = &mut BTreeMap::new();
    assert_eq!(probe_smoothly(30, none, false), (1, false));
    assert_eq!(probe_smoothly(80, &mut held(80), false), (0, true));
    assert_eq!(probe_smoothly(80, &mut held(80), true), (0, false));
}
