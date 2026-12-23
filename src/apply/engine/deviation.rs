//! What a readback that differs from the target means. The integrity reassert
//! of the apply pipeline and the wake probe both decide it here.

use super::gate::{
    judge_confirmation, matches_within_quantization, new_hold, readback_settle_delay, Confirmation,
    Ownership,
};
use super::ApplySinks;
use crate::apply::types::{
    ExternalHold, QUANTIZATION_LEARN_MAX_DELTA_PCT, QUANTIZATION_LEARN_WINDOW_SECONDS,
};
use crate::config::MonitorConfig;
use crate::state::MonitorRuntimeState;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Deviation {
    /// Somebody changed it: a hold now protects their value.
    Held(ExternalHold),
    /// It looked like a change and could not be read again: neither hold nor
    /// write; the next check decides.
    Unconfirmed(u8),
    /// It shows the target (up to hardware rounding) after all.
    Matches(u8),
    /// The same correction was made moments ago and the monitor still reads
    /// this: it rounds the target, which is now accepted.
    Rounded(u8),
    /// Another program keeps changing it: hands off.
    Contested,
    /// Plain drift: write the target again.
    Drift(u8),
}

pub(super) struct Readback<'a> {
    pub(super) monitor: &'a MonitorConfig,
    pub(super) monitor_state: &'a MonitorRuntimeState,
    pub(super) ownership: Ownership,
    pub(super) observed: u8,
    pub(super) requested: u8,
    /// A hold ended just now; what the monitor shows is that hold's value.
    pub(super) expired_hold: bool,
    pub(super) hold_duration: Duration,
    /// An explicit request is neither counted against another controller nor
    /// stopped by one.
    pub(super) forced: bool,
    pub(super) dry_run: bool,
    pub(super) now_epoch_s: u64,
}

impl Readback<'_> {
    fn blames_user(&self, sinks: &ApplySinks<'_>, value: u8) -> bool {
        self.ownership.is_external_change(
            sinks.external_holds.is_some(),
            self.hold_duration,
            self.monitor_state.last_applied_percent,
            value,
            self.expired_hold,
        )
    }

    fn matches(&self, sinks: &ApplySinks<'_>, value: u8) -> bool {
        matches_within_quantization(value, self.requested)
            || sinks
                .state
                .quantization_accepted(&self.monitor.logical_id, self.requested, value)
    }

    fn note_contest(&self, sinks: &mut ApplySinks<'_>, value: u8) -> bool {
        sinks.state.health.note_contest_event(
            &self.monitor.logical_id,
            self.now_epoch_s,
            self.monitor_state.last_applied_percent,
            self.monitor_state.last_applied_at_epoch_s,
            value,
        )
    }

    /// The ladder. A hold needs two agreeing reads (`reread` is the second),
    /// because a waking monitor reports factory and half-settled values.
    pub(super) fn judge(
        &self,
        sinks: &mut ApplySinks<'_>,
        reread: impl Fn() -> Option<u8>,
    ) -> Deviation {
        let logical_id = &self.monitor.logical_id;
        let mut observed = self.observed;
        if !self.matches(sinks, observed) && self.blames_user(sinks, observed) {
            std::thread::sleep(readback_settle_delay());
            let second = reread();
            match judge_confirmation(observed, second, |value| self.blames_user(sinks, value)) {
                Confirmation::Confirmed(confirmed) => {
                    self.note_contest(sinks, confirmed);
                    let hold = new_hold(self.now_epoch_s, self.hold_duration, confirmed);
                    if let Some(holds) = sinks.external_holds.as_deref_mut() {
                        holds.insert(logical_id.clone(), hold);
                    }
                    tracing::info!(
                        logical_id = %logical_id,
                        observed_percent = confirmed,
                        until_epoch_s = hold.until_epoch_s,
                        "external_brightness_change_detected"
                    );
                    return Deviation::Held(hold);
                }
                Confirmation::Glitch(fresh) => {
                    tracing::info!(
                        logical_id = %logical_id,
                        first_percent = observed,
                        second_percent = fresh,
                        "external_brightness_change_unconfirmed; treating_as_glitch"
                    );
                    observed = fresh;
                }
                Confirmation::Unknown => {
                    tracing::info!(
                        logical_id = %logical_id,
                        observed_percent = observed,
                        "external_brightness_change_unconfirmed; skipping"
                    );
                    return Deviation::Unconfirmed(observed);
                }
            }
        }
        if self.matches(sinks, observed) {
            // The target, put there by someone else (a desktop's restore): the
            // baseline follows, or a moved target makes it look like a change.
            let stale = self
                .monitor_state
                .last_applied_percent
                .is_some_and(|last| !matches_within_quantization(observed, last));
            if stale && !self.dry_run && matches_within_quantization(observed, self.requested) {
                sinks.state.note_unchosen(logical_id, observed);
            }
            return Deviation::Matches(observed);
        }
        if self.dry_run {
            return Deviation::Drift(observed);
        }
        if self.requested.abs_diff(observed) <= QUANTIZATION_LEARN_MAX_DELTA_PCT
            && sinks.state.note_correction(
                logical_id,
                self.requested,
                observed,
                self.now_epoch_s,
                QUANTIZATION_LEARN_WINDOW_SECONDS,
            )
        {
            tracing::info!(
                logical_id = %logical_id,
                requested_percent = self.requested,
                observed_percent = observed,
                "quantization_learned; accepting_readback"
            );
            return Deviation::Rounded(observed);
        }
        if !self.forced
            && !self.ownership.explains_reset(observed)
            && !self.ownership.in_recovery
            && self.note_contest(sinks, observed)
        {
            return Deviation::Contested;
        }
        sinks.state.note_unchosen(logical_id, observed);
        Deviation::Drift(observed)
    }
}
