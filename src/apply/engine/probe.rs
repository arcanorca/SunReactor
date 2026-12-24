//! Wake probe: cheap readback-based drift reconciliation.

use super::deviation::{Deviation, Readback};
use super::gate::{
    is_reset_readback, is_reset_shaped, judge_confirmation, matches_within_quantization,
    readback_settle_delay, Confirmation, Ownership,
};
use super::ApplySinks;
use crate::apply::decision::{
    admit_write, record_attempted_hardware_write, AdmissionFacts, SkipReason, WritePath,
};
use crate::apply::types::{
    ExternalHold, Presence, DIM_DIFFERENCE_PCT, EXTERNAL_CHANGE_THRESHOLD_PCT,
    QUANTIZATION_LEARN_MAX_DELTA_PCT,
};
use crate::backends::{BackendError, BackendObservation, BackendWrite};
use crate::config::MonitorConfig;
use crate::policy::{PerMonitorTarget, PolicyOutput};
use crate::runtime::fade::FadeEngine;
use crate::state::RuntimeState;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::ControlFlow;
use std::time::Duration;

/// Read-only inputs for one wake probe run.
pub(crate) struct ProbeInputs<'a> {
    pub monitors: &'a [MonitorConfig],
    pub policy: &'a PolicyOutput,
    pub now_epoch_s: u64,
    pub dry_run: bool,
    pub external_change_hold: Duration,
    pub recovery_until_epoch_s: Option<u64>,
    pub presence: Presence,
    /// Whether a brightening correction may fade instead of jumping.
    pub smooth_transition: bool,
    /// Entries whose hardware cannot be named safely (see
    /// `ReconcileAction::allows_probe`): neither read nor written.
    pub excluded: &'a [String],
}

/// Mutable runtime collaborators updated by a wake probe run.
pub(crate) struct ProbeSinks<'a> {
    pub state: &'a mut RuntimeState,
    pub external_holds: Option<&'a mut BTreeMap<String, ExternalHold>>,
    pub fade_engine: Option<&'a mut FadeEngine>,
    pub unreachable_monitors: Option<&'a mut BTreeSet<String>>,
}

/// What one wake probe found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ProbeSummary {
    /// Monitors that answered a brightness read.
    pub(crate) answered: usize,
    /// Monitors that answered with the wrong value and were rewritten.
    pub(crate) corrected: usize,
    /// Rewrites that failed; the next probe tries again.
    pub(crate) failed: usize,
    /// Monitors that should answer but did not: asleep, or still waking.
    /// Monitors that cannot be probed cheaply are not counted here.
    pub(crate) unreachable: usize,
    /// Monitors that answered again after having been unreachable.
    pub(crate) reconnected: usize,
    /// Monitors that did not answer.
    pub(crate) silent: Vec<String>,
    /// Monitors that answered.
    pub(crate) heard: Vec<String>,
}

#[cfg(test)]
pub(super) fn probe_and_correct_with(
    monitors: &[MonitorConfig],
    policy: &PolicyOutput,
    state: &mut RuntimeState,
    now_epoch_s: u64,
    dry_run: bool,
    read: impl Fn(&MonitorConfig) -> Result<Option<BackendObservation>, BackendError>,
    write: impl Fn(&MonitorConfig, &PerMonitorTarget, u8) -> Result<BackendWrite, BackendError>,
) -> ProbeSummary {
    probe_and_correct_with_external_state(
        &ProbeInputs {
            monitors,
            policy,
            now_epoch_s,
            dry_run,
            external_change_hold: Duration::ZERO,
            recovery_until_epoch_s: None,
            presence: Presence::default(),
            smooth_transition: false,
            excluded: &[],
        },
        ProbeSinks {
            state,
            external_holds: None,
            fade_engine: None,
            unreachable_monitors: None,
        },
        read,
        write,
    )
}

/// A wake probe: reads each enabled monitor cheaply and reconciles brightness
/// drift, respecting any active external-change hold. I/O goes through the
/// `read`/`write` closures; `external_holds: None` disables external-change
/// tracking.
///
/// A monitor that does not answer yet (still waking, or not cheaply
/// readable) is skipped quietly with no backoff, so the next probe simply
/// tries again. Writes bypass step limits because the target is already the
/// value the policy wants now.
///
/// `unreachable_monitors` remembers, across probes, which monitors failed to
/// answer. A monitor that answers again is *reconnected*: its hardware state
/// is unknown (standby and DP power cycles reset it to 0, 50, 100 or a factory
/// value), so its stale hold and last-applied baseline are dropped and the
/// first readback is corrected rather than treated as a user choice.
///
/// Invariant: targets are probed sequentially in policy order; each enabled,
/// configured target is read once (plus one confirmation read when the value
/// looks like an external change, plus one verification read after a
/// correction) and written at most once. No retry loops.
pub(crate) fn probe_and_correct_with_external_state(
    inputs: &ProbeInputs<'_>,
    mut probe_sinks: ProbeSinks<'_>,
    read: impl Fn(&MonitorConfig) -> Result<Option<BackendObservation>, BackendError>,
    write: impl Fn(&MonitorConfig, &PerMonitorTarget, u8) -> Result<BackendWrite, BackendError>,
) -> ProbeSummary {
    let env = ProbeEnv {
        now_epoch_s: inputs.now_epoch_s,
        dry_run: inputs.dry_run,
        external_change_hold: inputs.external_change_hold,
        recovery_until_epoch_s: inputs.recovery_until_epoch_s,
        presence: inputs.presence,
        smooth_transition: inputs.smooth_transition,
    };
    let mut sinks = ApplySinks {
        state: probe_sinks.state,
        fade_engine: probe_sinks.fade_engine,
        external_holds: probe_sinks.external_holds,
    };
    let mut summary = ProbeSummary::default();
    for target in &inputs.policy.targets {
        let Some(monitor) = inputs
            .monitors
            .iter()
            .find(|monitor| monitor.logical_id == target.logical_id && monitor.enabled)
        else {
            continue;
        };
        if inputs.excluded.contains(&monitor.logical_id) || inputs.presence.display_off(monitor) {
            continue;
        }
        let observed = match read(monitor) {
            Ok(Some(observation)) => observation.percent,
            Ok(None) => continue,
            Err(error) => {
                summary.unreachable += 1;
                summary.silent.push(monitor.logical_id.clone());
                // One failed read is noise. Only a powered-off connector or a
                // run of failures over time arms "reconnected" detection.
                if sinks.state.health.record_read_failure(
                    &monitor.logical_id,
                    crate::apply::connector_off(monitor),
                    inputs.now_epoch_s,
                ) {
                    if let Some(down) = probe_sinks.unreachable_monitors.as_deref_mut() {
                        down.insert(monitor.logical_id.clone());
                    }
                }
                tracing::debug!(
                    logical_id = %monitor.logical_id,
                    error = %error,
                    "wake_probe_no_answer"
                );
                continue;
            }
        };
        summary.answered += 1;
        summary.heard.push(monitor.logical_id.clone());
        // Silence followed by a factory value is a power button, not a choice.
        let health = &mut sinks.state.health;
        if health.interrupted(&monitor.logical_id) && is_reset_shaped(observed) {
            health.mark_power_event(&monitor.logical_id, inputs.now_epoch_s);
        }
        health.record_read_success(&monitor.logical_id, observed);
        if probe_sinks
            .unreachable_monitors
            .as_deref_mut()
            .is_some_and(|down| down.remove(&monitor.logical_id))
        {
            summary.reconnected += 1;
            treat_as_reconnected(
                &monitor.logical_id,
                observed,
                inputs.now_epoch_s,
                &mut sinks,
            );
        }
        // Nothing to judge: ticks write such a monitor without reading it.
        if sinks.state.stale_readback(
            &monitor.logical_id,
            observed,
            target.percent.min(100),
            inputs.now_epoch_s,
        ) {
            continue;
        }
        let pre_facts = AdmissionFacts::of(monitor);
        if let Err(SkipReason::Contested { until_epoch_s }) = admit_write(
            WritePath::Probe,
            &pre_facts,
            sinks.state,
            inputs.now_epoch_s,
        ) {
            // Another controller keeps overriding us: hands off, like a hold.
            if let Some(engine) = sinks.fade_engine.as_deref_mut() {
                engine.active_fades.remove(&monitor.logical_id);
            }
            tracing::debug!(
                logical_id = %monitor.logical_id,
                until = until_epoch_s,
                "wake_probe_skipped; contested"
            );
            continue;
        }
        match reconcile_observation(monitor, target, observed, &env, &mut sinks, &read, &write) {
            Correction::None => {}
            Correction::Corrected => summary.corrected += 1,
            Correction::Failed => summary.failed += 1,
        }
    }
    summary
}

/// A monitor that stopped answering and is back: whatever we knew about its
/// hardware state is void. Dropping the last-applied baseline means no readback
/// can be blamed on a person ([`Ownership::is_external_change`] needs a
/// baseline), and dropping any hold releases a decision made about the
/// pre-power-cycle panel. The baseline is re-established by the next verified
/// write or matching readback.
///
/// Exception: when the first readback still equals the held value, the
/// monitor kept the user's choice through the outage, so hold and baseline stay.
fn treat_as_reconnected(
    logical_id: &str,
    observed: u8,
    now_epoch_s: u64,
    sinks: &mut ApplySinks<'_>,
) {
    sinks.state.health.mark_power_event(logical_id, now_epoch_s);
    let kept_hold = sinks
        .external_holds
        .as_deref()
        .and_then(|holds| holds.get(logical_id))
        .is_some_and(|hold| matches_within_quantization(observed, hold.observed_percent));
    if kept_hold {
        tracing::info!(
            logical_id = %logical_id,
            observed_percent = observed,
            "monitor_reconnected; external_hold_kept (value unchanged)"
        );
        return;
    }
    if let Some(holds) = sinks.external_holds.as_deref_mut() {
        holds.remove(logical_id);
    }
    if sinks.state.monitor(logical_id).is_some() {
        sinks.state.monitor_mut(logical_id).drop_baseline();
    }
    tracing::info!(logical_id = %logical_id, "monitor_reconnected; recovery_correction_armed");
}

/// Probe-wide parameters.
struct ProbeEnv {
    now_epoch_s: u64,
    dry_run: bool,
    external_change_hold: Duration,
    recovery_until_epoch_s: Option<u64>,
    presence: Presence,
    smooth_transition: bool,
}

enum Correction {
    None,
    Corrected,
    Failed,
}

/// Decides what to do with one readback: respect or extend holds, start a
/// new hold, accept a match, or rewrite the policy target.
fn reconcile_observation(
    monitor: &MonitorConfig,
    target: &PerMonitorTarget,
    observed: u8,
    env: &ProbeEnv,
    sinks: &mut ApplySinks<'_>,
    read: &impl Fn(&MonitorConfig) -> Result<Option<BackendObservation>, BackendError>,
    write: &impl Fn(&MonitorConfig, &PerMonitorTarget, u8) -> Result<BackendWrite, BackendError>,
) -> Correction {
    let monitor_state = sinks
        .state
        .monitor(&monitor.logical_id)
        .cloned()
        .unwrap_or_default();
    let ownership = Ownership::observe(
        &monitor_state,
        env.recovery_until_epoch_s,
        env.presence,
        env.now_epoch_s,
    )
    .with_hardware(sinks.state.health.observe_hardware(
        &monitor.logical_id,
        crate::apply::connector_off(monitor),
        env.recovery_until_epoch_s,
        env.now_epoch_s,
    ));
    let requested = target.percent.min(100);
    let right = matches_within_quantization(observed, requested)
        || monitor_state
            .last_applied_percent
            .is_some_and(|last| matches_within_quantization(observed, last))
        || sinks
            .state
            .quantization_accepted(&monitor.logical_id, requested, observed);
    sinks
        .state
        .health
        .note_readback(&monitor.logical_id, right, env.now_epoch_s);
    let correction = judge_observation(
        monitor,
        target,
        observed,
        ownership,
        &monitor_state,
        env,
        sinks,
        read,
        write,
    );
    sinks.state.health.acknowledge_readback(&monitor.logical_id);
    correction
}

/// The decision ladder of [`reconcile_observation`], run with the hardware
/// evidence already folded into `ownership`.
fn judge_observation(
    monitor: &MonitorConfig,
    target: &PerMonitorTarget,
    observed: u8,
    ownership: Ownership,
    monitor_state: &crate::state::MonitorRuntimeState,
    env: &ProbeEnv,
    sinks: &mut ApplySinks<'_>,
    read: &impl Fn(&MonitorConfig) -> Result<Option<BackendObservation>, BackendError>,
    write: &impl Fn(&MonitorConfig, &PerMonitorTarget, u8) -> Result<BackendWrite, BackendError>,
) -> Correction {
    let requested = target.percent.min(100);
    let ControlFlow::Continue(expired_hold) = probe_hold_gate(
        monitor,
        &monitor.logical_id,
        observed,
        requested,
        ownership,
        monitor_state,
        env,
        sinks,
        read,
    ) else {
        return Correction::None;
    };

    let shows = |value| matches_within_quantization(observed, value);
    let left_here = monitor_state.last_applied_percent.is_some_and(shows)
        || sinks
            .state
            .quantization_accepted(&monitor.logical_id, requested, observed);
    if ownership.unattended(left_here || shows(requested)) {
        // Neither held nor written; judged again when the user returns.
        if !left_here && monitor_state.last_applied_percent.is_some() {
            tracing::debug!(
                logical_id = %monitor.logical_id,
                observed_percent = observed,
                "changed_while_user_away; left_as_is"
            );
        }
        return Correction::None;
    }

    let verdict = Readback {
        monitor,
        monitor_state,
        ownership,
        observed,
        requested,
        expired_hold,
        hold_duration: env.external_change_hold,
        forced: false,
        dry_run: env.dry_run,
        now_epoch_s: env.now_epoch_s,
    }
    .judge(sinks, || match read(monitor) {
        Ok(Some(observation)) => Some(observation.percent),
        _ => None,
    });
    let observed = match verdict {
        Deviation::Held(_) | Deviation::Matches(_) | Deviation::Rounded(_) => {
            sinks
                .state
                .record_integrity_check(&monitor.logical_id, env.now_epoch_s);
            if matches!(verdict, Deviation::Matches(_))
                && monitor_state.last_applied_percent.is_none()
                && !env.dry_run
            {
                // Re-establish the baseline a reconnect dropped.
                sinks
                    .state
                    .record_apply_success(&monitor.logical_id, requested, env.now_epoch_s);
            }
            return Correction::None;
        }
        Deviation::Unconfirmed(_) | Deviation::Contested => return Correction::None,
        Deviation::Drift(observed) => observed,
    };

    correct_drift(
        monitor,
        target,
        observed,
        ownership,
        monitor_state,
        env,
        sinks,
        read,
        write,
    )
}

/// Nothing explains the value but drift: write the target back, if the write
/// limits allow, fading a small difference while the user watches.
fn correct_drift(
    monitor: &MonitorConfig,
    target: &PerMonitorTarget,
    observed: u8,
    ownership: Ownership,
    monitor_state: &crate::state::MonitorRuntimeState,
    env: &ProbeEnv,
    sinks: &mut ApplySinks<'_>,
    read: &impl Fn(&MonitorConfig) -> Result<Option<BackendObservation>, BackendError>,
    write: &impl Fn(&MonitorConfig, &PerMonitorTarget, u8) -> Result<BackendWrite, BackendError>,
) -> Correction {
    let requested = target.percent.min(100);
    tracing::info!(
        logical_id = %monitor.logical_id,
        requested_percent = requested,
        observed_percent = observed,
        "wake_probe_drift_detected"
    );
    if env.dry_run {
        return Correction::None;
    }
    let write_facts = AdmissionFacts {
        last_applied_percent: monitor_state.last_applied_percent,
        last_applied_at_epoch_s: monitor_state.last_applied_at_epoch_s,
        in_recovery: ownership.in_recovery,
        check_rate_limits: true,
        ..AdmissionFacts::of(monitor)
    };
    if let Err(reason) = admit_write(WritePath::Probe, &write_facts, sinks.state, env.now_epoch_s) {
        sinks.state.forget_correction(&monitor.logical_id);
        let used = match reason {
            SkipReason::Budget { used, .. } => used,
            _ => 0,
        };
        tracing::info!(
            logical_id = %monitor.logical_id,
            used,
            reason = ?reason,
            "wake_probe_correction_deferred; write_budget"
        );
        return Correction::None;
    }
    let dimmed = requested.saturating_sub(observed) > DIM_DIFFERENCE_PCT;
    if env.smooth_transition && !dimmed && !ownership.explains_reset(observed) {
        if let Some(engine) = sinks.fade_engine.as_deref_mut() {
            if engine.maybe_enqueue(&monitor.logical_id, observed, requested) {
                return Correction::Corrected;
            }
        }
    }
    write_correction(monitor, target, observed, env, sinks, read, write)
}

/// Issues the one correction write of this probe and verifies it with a read.
/// A write the monitor ignored is not recorded as applied; one it rounded is
/// recorded as what it shows.
fn write_correction(
    monitor: &MonitorConfig,
    target: &PerMonitorTarget,
    before: u8,
    env: &ProbeEnv,
    sinks: &mut ApplySinks<'_>,
    read: &impl Fn(&MonitorConfig) -> Result<Option<BackendObservation>, BackendError>,
    write: &impl Fn(&MonitorConfig, &PerMonitorTarget, u8) -> Result<BackendWrite, BackendError>,
) -> Correction {
    let requested = target.percent.min(100);
    let mut outcome = write(monitor, target, requested);
    if let Ok(done) = &mut outcome {
        let shown = shown_after_write(monitor, read)
            .filter(|&shown| !matches_within_quantization(shown, done.applied_percent));
        // It moved, to the step of its own grid next to what was written.
        if let Some(step) = shown.filter(|&shown| {
            !matches_within_quantization(shown, before)
                && shown.abs_diff(done.applied_percent) <= QUANTIZATION_LEARN_MAX_DELTA_PCT
        }) {
            done.applied_percent = step;
        } else if shown.is_some() {
            // The monitor accepted the command but did not change (still
            // waking). The write counts, but the baseline stays as it was and
            // the next probe retries.
            record_attempted_hardware_write(
                sinks.state,
                &monitor.logical_id,
                env.now_epoch_s,
                &outcome,
                "hardware_write",
            );
            sinks.state.health.note_ignored_write(&monitor.logical_id);
            tracing::info!(
                logical_id = %monitor.logical_id,
                requested_percent = requested,
                "wake_probe_write_not_applied; will_retry_next_probe"
            );
            return Correction::Failed;
        }
    }
    match super::write::book(sinks.state, monitor, requested, outcome, env.now_epoch_s) {
        Ok(done) => {
            tracing::info!(
                logical_id = %monitor.logical_id,
                applied_percent = done.applied_percent,
                "wake_probe_corrected"
            );
            Correction::Corrected
        }
        Err(failed) => {
            tracing::debug!(
                logical_id = %monitor.logical_id,
                error = %failed.error,
                "wake_probe_write_failed"
            );
            Correction::Failed
        }
    }
}

/// After a correction write, reads back once, where the backend supports a
/// cheap read. `None` is "cannot tell": the write is taken to have landed.
fn shown_after_write(
    monitor: &MonitorConfig,
    read: &impl Fn(&MonitorConfig) -> Result<Option<BackendObservation>, BackendError>,
) -> Option<u8> {
    std::thread::sleep(readback_settle_delay());
    read(monitor)
        .ok()
        .flatten()
        .map(|observed| observed.percent)
}

/// Back to exactly what it showed before the held change: a dim was undone,
/// not a choice made. Both reads must agree.
fn was_restored(
    monitor: &MonitorConfig,
    hold: ExternalHold,
    before: Option<u8>,
    observed: u8,
    read: &impl Fn(&MonitorConfig) -> Result<Option<BackendObservation>, BackendError>,
) -> bool {
    let restored = |value: u8| {
        before.is_some_and(|before| {
            matches_within_quantization(value, before)
                && hold.observed_percent.abs_diff(before) > EXTERNAL_CHANGE_THRESHOLD_PCT
        })
    };
    restored(observed) && {
        std::thread::sleep(readback_settle_delay());
        matches!(read(monitor), Ok(Some(second)) if restored(second.percent))
    }
}

/// Probe-side external hold gate.
///
/// Invariant: while a hold is active the monitor is never written; a readback
/// that moved again (and is not our own lagging write) restarts the hold at
/// the new value only after a confirmation read agrees (see
/// [`judge_confirmation`]); otherwise the hold is left untouched. An expired hold is removed and, outside dry-run, may start
/// a fade from the readback. Every break records an integrity check.
/// Continues with `true` exactly when a hold expired during this call.
fn probe_hold_gate(
    monitor: &MonitorConfig,
    logical_id: &str,
    observed: u8,
    requested: u8,
    ownership: Ownership,
    monitor_state: &crate::state::MonitorRuntimeState,
    env: &ProbeEnv,
    sinks: &mut ApplySinks<'_>,
    read: &impl Fn(&MonitorConfig) -> Result<Option<BackendObservation>, BackendError>,
) -> ControlFlow<(), bool> {
    let Some(hold) = sinks
        .external_holds
        .as_deref()
        .and_then(|holds| holds.get(logical_id).copied())
    else {
        return ControlFlow::Continue(false);
    };

    if was_restored(
        monitor,
        hold,
        monitor_state.last_applied_percent,
        observed,
        read,
    ) {
        if let Some(holds) = sinks.external_holds.as_deref_mut() {
            holds.remove(logical_id);
        }
        tracing::info!(
            logical_id = %logical_id,
            observed_percent = observed,
            "external_hold_released; previous_value_restored"
        );
        return ControlFlow::Continue(false);
    }

    // While the user is away the desktop dims and blanks: nothing it does
    // moves, ends or releases a person's hold.
    let dimmed = ownership.away && !ownership.power_transition;
    let lost_user_value = observed.abs_diff(hold.observed_percent) > EXTERNAL_CHANGE_THRESHOLD_PCT
        && ownership.explains_reset(observed);
    if hold.until_epoch_s > env.now_epoch_s
        && !dimmed
        && (is_reset_readback(observed) || lost_user_value)
    {
        // The monitor dropped to 0% under an active hold: it was reset
        // (standby / link power cycle), not adjusted. The held value is gone
        // from the hardware, so release the hold and restore the policy.
        if let Some(holds) = sinks.external_holds.as_deref_mut() {
            holds.remove(logical_id);
        }
        tracing::info!(
            logical_id = %logical_id,
            held_percent = hold.observed_percent,
            "external_hold_released_after_reset_readback; power_transition_or_reset"
        );
        return ControlFlow::Continue(true);
    }

    if dimmed && !matches_within_quantization(observed, hold.observed_percent) {
        return ControlFlow::Break(());
    }

    if hold.until_epoch_s > env.now_epoch_s {
        if observed.abs_diff(hold.observed_percent) > EXTERNAL_CHANGE_THRESHOLD_PCT
            && !ownership.own_write_recent
            // Right after a wake or a daemon start the desktop is still
            // writing, and nothing says yet whether anybody is there.
            && !ownership.in_recovery
        {
            // A single deviating readback never moves or extends a hold: it
            // must survive the same confirmation read that starts one. An
            // unconfirmed or flapping value leaves the hold exactly as it was.
            std::thread::sleep(readback_settle_delay());
            let second = match read(monitor) {
                Ok(Some(observation)) => Some(observation.percent),
                _ => None,
            };
            let moved = |value: u8| {
                value.abs_diff(hold.observed_percent) > EXTERNAL_CHANGE_THRESHOLD_PCT
                    && !is_reset_readback(value)
            };
            if let Confirmation::Confirmed(confirmed) = judge_confirmation(observed, second, moved)
            {
                if let Some(current) = sinks
                    .external_holds
                    .as_deref_mut()
                    .and_then(|holds| holds.get_mut(logical_id))
                {
                    current.until_epoch_s = env
                        .now_epoch_s
                        .saturating_add(env.external_change_hold.as_secs());
                    current.observed_percent = confirmed;
                }
            } else {
                tracing::info!(
                    logical_id = %logical_id,
                    observed_percent = observed,
                    held_percent = hold.observed_percent,
                    "external_hold_extension_unconfirmed; hold_unchanged"
                );
            }
        }
        sinks
            .state
            .record_integrity_check(logical_id, env.now_epoch_s);
        return ControlFlow::Break(());
    }

    if let Some(holds) = sinks.external_holds.as_deref_mut() {
        holds.remove(logical_id);
    }
    if !env.dry_run
        && sinks
            .fade_engine
            .as_deref_mut()
            .is_some_and(|engine| engine.maybe_enqueue(logical_id, observed, requested))
    {
        sinks
            .state
            .record_integrity_check(logical_id, env.now_epoch_s);
        return ControlFlow::Break(());
    }
    ControlFlow::Continue(true)
}
