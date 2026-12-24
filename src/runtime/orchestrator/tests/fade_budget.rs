//! Fade steps count against the rolling write budget and collapse to the
//! final target when it is spent; user (IPC) fades are exempt.

use super::*;
use crate::apply::bench::{self, Display, Handle};
use crate::apply::types::{MAX_WRITES_PER_WINDOW, WRITE_BUDGET_WINDOW_SECONDS};
use crate::runtime::fade::FadeStep;
use crate::runtime::topology::reconcile;
use std::sync::atomic::AtomicU64;

const NOW: u64 = 1_800_000_000;

struct BenchGuard {
    key: String,
    handle: Handle,
}

impl BenchGuard {
    fn attach(key: String) -> Self {
        let handle = bench::attach(key.clone(), Display::new(20));
        Self { key, handle }
    }

    fn writes(&self) -> Vec<u8> {
        self.handle
            .lock()
            .expect("display")
            .writes
            .iter()
            .map(|&(_, percent, _, _)| percent)
            .collect()
    }
}

impl Drop for BenchGuard {
    fn drop(&mut self) {
        bench::detach(&self.key);
    }
}

fn utc(epoch: u64) -> chrono::DateTime<Utc> {
    Utc.timestamp_opt(epoch as i64, 0)
        .single()
        .expect("valid time")
}

fn runtime_with_fade(temp: &TempDir, exempt: bool) -> (DaemonRuntime, BenchGuard) {
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let run = SERIAL.fetch_add(1, Ordering::Relaxed);
    let key = format!("/sys/class/backlight/fade_budget_{run}");
    let mut report = test_config_report();
    report.config.monitors[0].selector.sysfs_path = Some(key.clone());
    let mut runtime = DaemonRuntime::bootstrap_with_paths(
        report,
        temp.path().join("state/runtime-state.json"),
        temp.path().join("run/control.sock"),
    )
    .expect("runtime should bootstrap");
    let mut caps = test_capability_snapshot();
    caps.backlights_present[0].sysfs_path = key.clone();
    runtime.last_capabilities = Some(caps);
    runtime.state.record_apply_success("internal", 20, NOW - 1);
    assert!(runtime
        .fade_engine
        .maybe_enqueue_with("internal", 20, 80, exempt));
    (runtime, BenchGuard::attach(key))
}

fn spend_budget(runtime: &mut DaemonRuntime) {
    for index in 0..MAX_WRITES_PER_WINDOW as u64 {
        runtime.state.record_budget_event(
            "internal",
            NOW - 100 + index,
            WRITE_BUDGET_WINDOW_SECONDS,
        );
    }
}

fn step(percent: u8, is_final: bool, budget_exempt: bool) -> FadeStep {
    FadeStep {
        monitor_id: String::from("internal"),
        percent,
        is_final,
        budget_exempt,
    }
}

fn apply(runtime: &mut DaemonRuntime, runner: &RecordingRunner, step: &FadeStep, now: u64) {
    let caps = runtime.last_capabilities.clone().expect("capabilities");
    let actions = reconcile(&runtime.config.monitors, &caps);
    runtime.apply_fade_step(step, utc(now), runner, &actions);
}

#[test]
fn exhausted_budget_collapses_fade_and_writes_only_the_final_target_later() {
    let temp = TempDir::new();
    let (mut runtime, panel) = runtime_with_fade(&temp, false);
    spend_budget(&mut runtime);
    let runner = RecordingRunner::new();

    apply(&mut runtime, &runner, &step(30, false, false), NOW);

    assert!(panel.writes().is_empty(), "no intermediate write");
    let parked = runtime.fade_engine.active_fades["internal"].clone();
    assert_eq!((parked.target_percent, parked.steps_total), (80, 1));
    let resume_at = parked.resume_at_epoch_s.expect("parked");
    assert_eq!(resume_at, NOW - 100 + WRITE_BUDGET_WINDOW_SECONDS);
    assert!(!runtime.fade_engine.is_stepping(NOW));

    // Still parked: nothing is produced before the budget frees up.
    assert!(runtime
        .fade_engine
        .process_tick_steps(resume_at - 1)
        .is_empty());

    let mut steps = runtime.fade_engine.process_tick_steps(resume_at);
    assert_eq!(steps.len(), 1);
    let final_step = steps.remove(0);
    assert_eq!((final_step.percent, final_step.is_final), (80, true));
    apply(&mut runtime, &runner, &final_step, resume_at);
    assert_eq!(panel.writes(), vec![80]);
    assert!(!runtime.fade_engine.is_fading());
}

#[test]
fn exhausted_budget_never_drops_a_final_step() {
    let temp = TempDir::new();
    let (mut runtime, panel) = runtime_with_fade(&temp, false);
    spend_budget(&mut runtime);
    let runner = RecordingRunner::new();
    runtime.fade_engine.cancel_all();

    apply(&mut runtime, &runner, &step(80, true, false), NOW);

    assert!(panel.writes().is_empty());
    assert_eq!(
        runtime.fade_engine.active_fades["internal"].target_percent,
        80
    );
}

#[test]
fn every_fade_step_is_counted_in_the_budget_and_ledger() {
    let temp = TempDir::new();
    let (mut runtime, panel) = runtime_with_fade(&temp, false);
    let runner = RecordingRunner::new();

    apply(&mut runtime, &runner, &step(35, false, false), NOW);
    apply(&mut runtime, &runner, &step(50, false, false), NOW + 1);

    assert_eq!(panel.writes(), vec![35, 50]);
    assert_eq!(
        runtime
            .state
            .budget_events_in_window("internal", NOW + 1, WRITE_BUDGET_WINDOW_SECONDS),
        2
    );
    assert_eq!(
        runtime
            .state
            .monitor("internal")
            .unwrap()
            .ledger
            .writes_total,
        2
    );
}

#[test]
fn user_fades_are_exempt_from_the_write_budget() {
    let temp = TempDir::new();
    let (mut runtime, panel) = runtime_with_fade(&temp, true);
    spend_budget(&mut runtime);
    let runner = RecordingRunner::new();

    apply(&mut runtime, &runner, &step(35, false, true), NOW);

    assert_eq!(panel.writes(), vec![35]);
}

#[test]
fn fade_step_for_unknown_or_unsafe_monitor_is_never_written() {
    let temp = TempDir::new();
    let (mut runtime, panel) = runtime_with_fade(&temp, false);
    let runner = RecordingRunner::new();

    // Monitor vanished from the config.
    runtime.fade_engine.active_fades.insert(
        String::from("ghost"),
        runtime.fade_engine.active_fades["internal"].clone(),
    );
    apply(
        &mut runtime,
        &runner,
        &FadeStep {
            monitor_id: String::from("ghost"),
            ..step(35, false, false)
        },
        NOW,
    );
    assert!(!runtime.fade_engine.active_fades.contains_key("ghost"));

    // Topology no longer shows the backlight device.
    runtime.last_capabilities = Some(CapabilitySnapshot {
        ddc_problem: None,
        ddc_unanswered: false,
        look_alikes: std::collections::BTreeSet::new(),
        ddc_present: Vec::new(),
        backlights_present: Vec::new(),
    });
    apply(&mut runtime, &runner, &step(35, false, false), NOW);

    assert!(panel.writes().is_empty());
    assert!(!runtime.fade_engine.active_fades.contains_key("internal"));
}

#[test]
fn automatic_fade_step_stops_and_drops_when_monitor_is_contested() {
    let temp = TempDir::new();
    let (mut runtime, panel) = runtime_with_fade(&temp, false);
    let runner = RecordingRunner::new();
    for at in [NOW - 300, NOW - 200, NOW - 100] {
        runtime
            .state
            .health
            .note_contest_event("internal", at + 10, Some(20), Some(at), 80);
    }
    assert!(runtime
        .state
        .health
        .contested_until("internal", NOW)
        .is_some());

    apply(&mut runtime, &runner, &step(35, false, false), NOW);

    assert!(panel.writes().is_empty());
    assert!(!runtime.fade_engine.active_fades.contains_key("internal"));
}

#[test]
fn failed_fade_step_with_zero_attempts_consumes_no_budget() {
    let temp = TempDir::new();
    let (mut runtime, _panel) = runtime_with_fade(&temp, false);
    // Missing sysfs_path causes BackendError::MissingSelector with attempts == 0.
    runtime.config.monitors[0].selector.sysfs_path = None;
    let runner = RecordingRunner::new();

    apply(&mut runtime, &runner, &step(35, false, false), NOW);

    assert_eq!(
        runtime
            .state
            .budget_events_in_window("internal", NOW, WRITE_BUDGET_WINDOW_SECONDS),
        0
    );
    assert_eq!(
        runtime
            .state
            .monitor("internal")
            .map_or(0, |monitor| monitor.ledger.writes_total),
        0
    );
    assert!(!runtime.fade_engine.active_fades.contains_key("internal"));
}

/// The loop sleeps until something happens; a parked fade is something.
#[test]
fn a_parked_fade_wakes_the_loop_when_its_budget_is_back() {
    let temp = TempDir::new();
    let (mut runtime, _panel) = runtime_with_fade(&temp, false);
    let desktop_idle = crate::runtime::idle::DesktopIdleSync::new(false, 60, 5);
    let in_seconds = |seconds| std::time::Instant::now() + Duration::from_secs(seconds);
    // Something else is always due later: the next probe.
    assert!(runtime
        .next_wake_deadline(&desktop_idle)
        .is_some_and(|at| at > in_seconds(10)));

    runtime
        .fade_engine
        .park_final("internal", 20, 80, crate::state::current_epoch_s() + 5);
    let wakes = runtime
        .next_wake_deadline(&desktop_idle)
        .expect("a deadline");
    assert!(wakes > in_seconds(3) && wakes <= in_seconds(5));
}
