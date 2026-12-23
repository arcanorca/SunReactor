//! One step of a running fade.

use super::gate::shows_as_left;
use super::write;
use super::ApplySinks;
use crate::apply::decision::{admit_write, AdmissionFacts, SkipReason, WritePath};
use crate::apply::dispatch::{apply_monitor_target, probe_monitor_percent};
use crate::apply::types::{ApplySettings, Presence};
use crate::backends::ProcessRunner;
use crate::config::MonitorConfig;
use crate::policy::PerMonitorTarget;
use crate::runtime::fade::{FadeEngine, FadeStep};
use crate::runtime::topology::ReconcileAction;
use crate::state::RuntimeState;

/// What a fade step is judged against.
pub(crate) struct FadeInputs<'a> {
    pub monitors: &'a [MonitorConfig],
    /// Indexed like `monitors`; a monitor without a verdict is not written.
    pub reconcile_actions: &'a [ReconcileAction],
    pub settings: ApplySettings,
    pub presence: Presence,
    pub now_epoch_s: u64,
}

/// Writes one step, or drops the fade when the monitor is held, contested,
/// gone, topology-unsafe, failing, or (without input) no longer shows the step
/// before.
pub(crate) fn apply_fade_step<R: ProcessRunner>(
    step: &FadeStep,
    inputs: &FadeInputs<'_>,
    runner: &R,
    sinks: ApplySinks<'_>,
) {
    let ApplySinks {
        state,
        fade_engine,
        external_holds,
    } = sinks;
    let (Some(engine), Some(holds)) = (fade_engine, external_holds) else {
        return;
    };
    let id = step.monitor_id.as_str();
    let now_epoch_s = inputs.now_epoch_s;
    let hold_until = holds.get(id).map(|hold| hold.until_epoch_s);
    if hold_until.is_some_and(|until| until <= now_epoch_s) {
        holds.remove(id);
        engine.active_fades.remove(id);
        return;
    }
    let Some(position) = inputs
        .monitors
        .iter()
        .position(|monitor| monitor.logical_id == id)
    else {
        engine.active_fades.remove(id);
        return;
    };
    let monitor = &inputs.monitors[position];
    let action = inputs
        .reconcile_actions
        .get(position)
        .copied()
        .unwrap_or(ReconcileAction::AmbiguousOrUnsafe);
    let monitor_state = state.monitor(id);
    let last_applied = monitor_state.and_then(|state| state.last_applied_percent);

    // Without input, a step needs the monitor to still show the last one.
    if inputs.presence.away
        && !step.budget_exempt
        && !shows_the_step_before(step, monitor, inputs, runner, state, last_applied)
    {
        engine.active_fades.remove(id);
        return;
    }

    let facts = AdmissionFacts {
        topology_allowed: action.allowed_to_apply(),
        display_off: inputs.presence.display_off(monitor),
        active_hold_until_epoch_s: hold_until,
        last_applied_percent: last_applied,
        last_applied_at_epoch_s: monitor_state.and_then(|state| state.last_applied_at_epoch_s),
        backoff: monitor_state.and_then(|state| state.backoff.as_ref()),
        budget_exempt: step.budget_exempt,
        fade_target_percent: Some(step.percent),
        check_rate_limits: true,
        ..AdmissionFacts::of(monitor)
    };
    if let Err(reason) = admit_write(WritePath::FadeStep, &facts, state, now_epoch_s) {
        stop_or_park(engine, step, reason, last_applied);
        return;
    }

    let target = PerMonitorTarget {
        logical_id: step.monitor_id.clone(),
        percent: step.percent,
        solar_daylight_factor: 0.0,
        effective_daylight_factor: 0.0,
    };
    let result = apply_monitor_target(runner, monitor, &target, step.percent, &inputs.settings);
    if let Err(failed) = write::book(state, monitor, step.percent, result, now_epoch_s) {
        tracing::warn!(
            logical_id = %id,
            percent = step.percent,
            error = %failed.error,
            "fade_step_failed"
        );
        engine.active_fades.remove(id);
    }
}

fn shows_the_step_before<R: ProcessRunner>(
    step: &FadeStep,
    monitor: &MonitorConfig,
    inputs: &FadeInputs<'_>,
    runner: &R,
    state: &RuntimeState,
    last_applied: Option<u8>,
) -> bool {
    let id = monitor.logical_id.as_str();
    match probe_monitor_percent(runner, monitor, &inputs.settings) {
        Ok(Some(seen)) => shows_as_left(state, id, last_applied, step.percent, seen.percent),
        Ok(None) => true,
        // A monitor that just stopped answering is not written blind.
        Err(_) => !state.health.stopped_answering(id),
    }
}

/// What a refused step does to its fade: end it, or park the final value until
/// the write budget allows it.
fn stop_or_park(
    engine: &mut FadeEngine,
    step: &FadeStep,
    reason: SkipReason,
    last_applied: Option<u8>,
) {
    let id = step.monitor_id.as_str();
    match reason {
        SkipReason::Topology
        | SkipReason::Disabled
        | SkipReason::Hold { .. }
        | SkipReason::DisplayOff
        | SkipReason::Contested { .. } => {
            tracing::debug!(logical_id = %id, reason = ?reason, "fade_stopped");
            engine.active_fades.remove(id);
        }
        SkipReason::Budget {
            resume_at_epoch_s: Some(resume_at),
            ..
        } => {
            let target = engine
                .active_fades
                .get(id)
                .filter(|_| !step.is_final)
                .map_or(step.percent, |fade| fade.target_percent);
            tracing::info!(
                logical_id = %id,
                final_target = target,
                resume_at_epoch_s = resume_at,
                "fade_collapsed; write_budget"
            );
            engine.park_final(id, last_applied.unwrap_or(step.percent), target, resume_at);
        }
        SkipReason::AlreadyMatches
        | SkipReason::Budget { .. }
        | SkipReason::Backoff { .. }
        | SkipReason::MinInterval { .. }
        | SkipReason::CorrectionInterval
        | SkipReason::ManualCap { .. } => {}
    }
}
