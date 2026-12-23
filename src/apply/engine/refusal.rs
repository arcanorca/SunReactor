//! Why a target was not written, in the words status and the log show.

use super::summary::monitor_record;
use super::{gate, ApplySinks};
use crate::apply::decision::SkipReason;
use crate::apply::types::{
    ApplyRecord, ApplyStatus, MANUAL_MAX_WRITES_PER_WINDOW, MANUAL_MIN_GAP_SECONDS,
    MANUAL_WINDOW_SECONDS, WRITE_BUDGET_WINDOW_SECONDS,
};
use crate::config::MonitorConfig;
use crate::runtime::topology::ReconcileAction;

fn cancel_active_fade(sinks: &mut ApplySinks<'_>, logical_id: &str) {
    if let Some(engine) = sinks.fade_engine.as_deref_mut() {
        engine.active_fades.remove(logical_id);
    }
}

/// The record of a target admission refused. A refusal that ends the monitor's
/// fade drops it here.
pub(super) fn skip_record_for_reason(
    reason: SkipReason,
    monitor: &MonitorConfig,
    requested_percent: u8,
    applied_percent: u8,
    now_epoch_s: u64,
    reconcile_action: Option<ReconcileAction>,
    hold_observed_percent: Option<u8>,
    sinks: &mut ApplySinks<'_>,
) -> ApplyRecord {
    match reason {
        SkipReason::DisplayOff => {
            cancel_active_fade(sinks, &monitor.logical_id);
            monitor_record(
                monitor,
                requested_percent,
                requested_percent,
                ApplyStatus::SkippedHysteresis,
                String::from("waiting for the display: asleep, lid closed or another session"),
            )
        }
        SkipReason::Topology => monitor_record(
            monitor,
            requested_percent,
            requested_percent,
            ApplyStatus::SkippedTopology,
            format!(
                "runtime topology reconciliation: {}",
                reconcile_action.map_or("unknown", ReconcileAction::name)
            ),
        ),
        SkipReason::Disabled => monitor_record(
            monitor,
            requested_percent,
            requested_percent,
            ApplyStatus::SkippedDisabled,
            String::from("monitor is disabled"),
        ),
        SkipReason::Contested { until_epoch_s } => {
            cancel_active_fade(sinks, &monitor.logical_id);
            gate::contested_record(monitor, requested_percent, Some(until_epoch_s))
        }
        SkipReason::Hold { until_epoch_s } => {
            cancel_active_fade(sinks, &monitor.logical_id);
            held_record(
                monitor,
                requested_percent,
                hold_observed_percent.unwrap_or(requested_percent),
                until_epoch_s,
                now_epoch_s,
            )
        }
        SkipReason::Backoff {
            remaining_s,
            suppress_until_epoch_s,
            failure_kind,
            consecutive_failures,
        } => ApplyRecord {
            failure_kind: Some(failure_kind),
            consecutive_failures: Some(consecutive_failures),
            backoff_until_epoch_s: Some(suppress_until_epoch_s),
            ..monitor_record(
                monitor,
                requested_percent,
                applied_percent,
                ApplyStatus::SkippedBackoff,
                format!("{failure_kind:?} failure backoff active for {remaining_s}s"),
            )
        },
        SkipReason::MinInterval {
            elapsed_s,
            min_interval_s,
        } => monitor_record(
            monitor,
            requested_percent,
            applied_percent,
            ApplyStatus::SkippedMinimumInterval,
            format!("last apply was {elapsed_s}s ago; minimum apply interval is {min_interval_s}s"),
        ),
        SkipReason::Budget { used, .. } => {
            tracing::warn!(logical_id = %monitor.logical_id, used, "write_budget_exhausted; deferring_to_latest_target");
            monitor_record(
                monitor,
                requested_percent,
                applied_percent,
                ApplyStatus::SkippedBudget,
                format!("write budget exhausted ({used} writes in {WRITE_BUDGET_WINDOW_SECONDS}s); deferred"),
            )
        }
        SkipReason::ManualCap { retry_at_epoch_s } => {
            sinks.state.health.defer_manual_write(&monitor.logical_id);
            tracing::debug!(logical_id = %monitor.logical_id, retry_at = retry_at_epoch_s, "forced_write_deferred; latest_value_applies_later");
            capped_record(
                monitor,
                requested_percent,
                applied_percent,
                retry_at_epoch_s,
            )
        }
        SkipReason::CorrectionInterval | SkipReason::AlreadyMatches => monitor_record(
            monitor,
            requested_percent,
            applied_percent,
            ApplyStatus::SkippedHysteresis,
            String::from("skipped"),
        ),
    }
}

pub(super) fn held_record(
    monitor: &MonitorConfig,
    requested_percent: u8,
    held_percent: u8,
    until_epoch_s: u64,
    now_epoch_s: u64,
) -> ApplyRecord {
    let remaining = until_epoch_s.saturating_sub(now_epoch_s);
    ApplyRecord {
        backoff_until_epoch_s: Some(until_epoch_s),
        ..monitor_record(
            monitor,
            requested_percent,
            held_percent,
            ApplyStatus::SkippedHysteresis,
            format!("external brightness hold active for {remaining}s"),
        )
    }
}

fn capped_record(
    monitor: &MonitorConfig,
    requested_percent: u8,
    applied_percent: u8,
    retry_at_epoch_s: u64,
) -> ApplyRecord {
    ApplyRecord {
        backoff_until_epoch_s: Some(retry_at_epoch_s),
        ..monitor_record(
            monitor,
            requested_percent,
            applied_percent,
            ApplyStatus::SkippedManualCap,
            format!(
                "forced write rate cap ({MANUAL_MAX_WRITES_PER_WINDOW} per {MANUAL_WINDOW_SECONDS}s, \
                 {MANUAL_MIN_GAP_SECONDS}s apart); deferred to {retry_at_epoch_s}"
            ),
        )
    }
}
