//! Per-monitor evidence the apply pipeline needs and a restart must forget:
//!
//! * read-failure streaks, so one transient DDC error is never mistaken for a
//!   disconnection;
//! * connector power transitions, so a value the monitor came back with after
//!   standby is never blamed on the user;
//! * corrections that another DDC controller (KDE `PowerDevil`, ...) undid
//!   shortly after we wrote them, which put a monitor into a hands-off
//!   "contested" back-off;
//! * the rate cap of user-forced writes.
//!
//! It is part of [`RuntimeState`](super::RuntimeState) and never persisted.
//! Nothing here touches hardware: callers pass what they observed.

use super::transitions::CLOCK_SKEW_TOLERANCE_S;
use crate::apply::{
    DisplayWait, BLIND_REASSERT_INTERVAL_SECONDS, CONTESTED_BACKOFF_SECONDS,
    CONTEST_QUICK_REVERT_SECONDS, CONTEST_THRESHOLD_EVENTS, CONTEST_WINDOW_SECONDS,
    DISCONNECT_MIN_FAILED_READS, DISCONNECT_MIN_SPAN_SECONDS, EXTERNAL_CHANGE_THRESHOLD_PCT,
    MANUAL_MAX_WRITES_PER_WINDOW, MANUAL_MIN_GAP_SECONDS, MANUAL_WINDOW_SECONDS,
    OWN_WRITE_GRACE_SECONDS, RECOVERY_SETTLED_SECONDS, RECOVERY_WINDOW_SECONDS, STALE_TRIES,
    STALE_TRY_SPACING_SECONDS,
};
use std::collections::BTreeMap;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct MonitorHealth {
    /// Has answered a probe read since the daemon started.
    answered: bool,
    last_known_percent: Option<u8>,
    /// Since when readbacks have shown what they should.
    right_since: Option<u64>,
    /// A correction was accepted by the monitor but did not take.
    waking: bool,
    /// A wrong value that writes leave unchanged.
    unmoved: Option<Unmoved>,
    failed_reads: u32,
    first_failure_epoch_s: Option<u64>,
    /// The connector was seen powered off, or came back on, and no successful
    /// readback has judged the monitor since.
    power_transition_pending: bool,
    last_seen_powered_off: bool,
    /// End of the latest recovery window seen for this monitor.
    recovery_until_epoch_s: Option<u64>,
    contest_events: Vec<u64>,
    /// `last_applied_at` of the write the latest contest event was about.
    last_contest_write_at: Option<u64>,
    contested_until_epoch_s: Option<u64>,
    manual_writes: Vec<u64>,
    manual_deferred: bool,
}

/// At [`STALE_TRIES`] spaced writes that left it, `value` is not believed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Unmoved {
    value: u8,
    tries: u8,
    /// When the last try was counted, and the writes issued by then.
    at: u64,
    writes: u64,
}

impl MonitorHealth {
    fn extend_recovery(&mut self, until_epoch_s: u64) {
        self.recovery_until_epoch_s = self.recovery_until_epoch_s.max(Some(until_epoch_s));
    }

    fn silent_for_less_than(&self, limit_s: u64, now_epoch_s: u64) -> bool {
        self.stopped_answering()
            && self
                .first_failure_epoch_s
                .is_some_and(|first| now_epoch_s.saturating_sub(first) < limit_s)
    }

    fn reads_old(&self) -> bool {
        self.unmoved
            .is_some_and(|unmoved| unmoved.tries >= STALE_TRIES)
    }

    fn stopped_answering(&self) -> bool {
        self.answered && self.failed_reads > 0
    }

    /// Earliest time the cap on user-forced writes allows the next one.
    fn manual_free_at(&self) -> Option<u64> {
        let gap = self
            .manual_writes
            .last()
            .map(|last| last.saturating_add(MANUAL_MIN_GAP_SECONDS));
        let window = (self.manual_writes.len() >= MANUAL_MAX_WRITES_PER_WINDOW)
            .then(|| self.manual_writes[0].saturating_add(MANUAL_WINDOW_SECONDS));
        gap.max(window)
    }

    /// Every stored wall-clock time except the two that end in the future by
    /// design.
    fn past_times(&mut self) -> impl Iterator<Item = &mut u64> {
        self.first_failure_epoch_s
            .iter_mut()
            .chain(self.right_since.iter_mut())
            .chain(self.unmoved.iter_mut().map(|unmoved| &mut unmoved.at))
            .chain(self.contest_events.iter_mut())
            .chain(self.last_contest_write_at.iter_mut())
            .chain(self.manual_writes.iter_mut())
    }
}

/// What hardware evidence says about a readback, gathered once per check.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct HardwareEvidence {
    /// A connector power transition happened since the last judged readback.
    pub(crate) power_transition: bool,
    /// Within [`RECOVERY_WINDOW_SECONDS`] after a recovery window: a reset
    /// looking value (0, 50, 100) is still a reset, not a choice.
    pub(crate) reset_grace: bool,
    /// This monitor's recovery window is open.
    pub(crate) recovering: bool,
    /// It has shown the right value for [`RECOVERY_SETTLED_SECONDS`] of the
    /// window: recovery is over for it.
    pub(crate) settled: bool,
}

/// Evidence per configured monitor, keyed by logical id.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Health(BTreeMap<String, MonitorHealth>);

impl Health {
    fn entry(&mut self, logical_id: &str) -> &mut MonitorHealth {
        self.0.entry(logical_id.to_owned()).or_default()
    }

    fn get(&self, logical_id: &str) -> Option<&MonitorHealth> {
        self.0.get(logical_id)
    }

    pub(super) fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        self.0.retain(|logical_id, _| keep(logical_id));
    }

    // ------------------------------------------------------------ reads ----

    /// Records a failed brightness read and reports whether it is now evidence
    /// of a real disconnection: the connector is powered off or disconnected,
    /// or at least [`DISCONNECT_MIN_FAILED_READS`] consecutive reads failed
    /// over [`DISCONNECT_MIN_SPAN_SECONDS`]. A bare transient error never is.
    pub(crate) fn record_read_failure(
        &mut self,
        logical_id: &str,
        connector_off: bool,
        now_epoch_s: u64,
    ) -> bool {
        let health = self.entry(logical_id);
        if connector_off {
            health.last_seen_powered_off = true;
            health.power_transition_pending = true;
        }
        health.failed_reads = health.failed_reads.saturating_add(1);
        let first = *health.first_failure_epoch_s.get_or_insert(now_epoch_s);
        connector_off
            || (health.failed_reads >= DISCONNECT_MIN_FAILED_READS
                && now_epoch_s.saturating_sub(first) >= DISCONNECT_MIN_SPAN_SECONDS)
    }

    pub(crate) fn record_read_success(&mut self, logical_id: &str, percent: u8) {
        let health = self.entry(logical_id);
        health.answered = true;
        health.last_known_percent = Some(percent);
        health.failed_reads = 0;
        health.first_failure_epoch_s = None;
    }

    /// A genuine reconnect is also a power event: whatever the monitor shows
    /// now may be a factory value, and the desktop may still write its own
    /// saved value a few seconds later. It opens this monitor's recovery
    /// window.
    pub(crate) fn mark_power_event(&mut self, logical_id: &str, now_epoch_s: u64) {
        let health = self.entry(logical_id);
        health.power_transition_pending = true;
        health.right_since = None;
        health.unmoved = None;
        health.extend_recovery(now_epoch_s.saturating_add(RECOVERY_WINDOW_SECONDS));
    }

    /// Records whether a judged readback showed the expected value.
    pub(crate) fn note_readback(&mut self, logical_id: &str, right: bool, now_epoch_s: u64) {
        let health = self.entry(logical_id);
        if right {
            health.right_since.get_or_insert(now_epoch_s);
            health.waking = false;
        } else {
            health.right_since = None;
        }
    }

    /// The monitor took a command and did not act on it.
    pub(crate) fn note_ignored_write(&mut self, logical_id: &str) {
        let health = self.entry(logical_id);
        health.waking = !health.reads_old();
    }

    /// The monitor keeps reading back an old value, so it is written like one
    /// that cannot be read.
    pub(crate) fn is_reading_old(&self, logical_id: &str) -> bool {
        self.get(logical_id).is_some_and(MonitorHealth::reads_old)
    }

    /// Takes in one readback and says whether it is such an old value. A try
    /// is a readback that is still where it was and far from `wanted`, with a
    /// write issued since the last one and [`STALE_TRY_SPACING_SECONDS`]
    /// gone by. Any other value shows that reads work. `writes` is how many
    /// writes were issued so far.
    pub(crate) fn is_stale_readback(
        &mut self,
        logical_id: &str,
        observed: u8,
        wanted: u8,
        writes: u64,
        now_epoch_s: u64,
    ) -> bool {
        let contested = self.contested_until(logical_id, now_epoch_s).is_some();
        let health = self.entry(logical_id);
        let wrong = observed.abs_diff(wanted) > EXTERNAL_CHANGE_THRESHOLD_PCT;
        let fresh = Unmoved {
            value: observed,
            tries: 0,
            at: now_epoch_s,
            writes,
        };
        match &mut health.unmoved {
            Some(unmoved) if unmoved.value == observed => {
                if wrong
                    && !contested
                    && writes > unmoved.writes
                    && now_epoch_s >= unmoved.at.saturating_add(STALE_TRY_SPACING_SECONDS)
                {
                    *unmoved = Unmoved {
                        tries: unmoved.tries.saturating_add(1),
                        ..fresh
                    };
                }
            }
            unmoved => *unmoved = wrong.then_some(fresh),
        }
        let stale = health.reads_old();
        if stale {
            health.waking = false;
        }
        stale
    }

    /// Silent for less than [`BLIND_REASSERT_INTERVAL_SECONDS`]: worth waiting
    /// for. Longer than that it may be a monitor that only takes writes.
    pub(crate) fn recently_silent(&self, logical_id: &str, now_epoch_s: u64) -> bool {
        self.get(logical_id).is_some_and(|health| {
            health.silent_for_less_than(BLIND_REASSERT_INTERVAL_SECONDS, now_epoch_s)
        })
    }

    /// A monitor that used to answer and now does not: asleep, waking or
    /// switched away. One that never answered may be write-only.
    pub(crate) fn stopped_answering(&self, logical_id: &str) -> bool {
        self.get(logical_id)
            .is_some_and(MonitorHealth::stopped_answering)
    }

    /// Has answered a probe read since the daemon started.
    pub(crate) fn has_answered(&self, logical_id: &str) -> bool {
        self.get(logical_id).is_some_and(|health| health.answered)
    }

    /// Used to answer and failed more than once in a row: it may have been
    /// power cycled.
    pub(crate) fn interrupted(&self, logical_id: &str) -> bool {
        self.get(logical_id)
            .is_some_and(|health| health.answered && health.failed_reads >= 2)
    }

    /// The wait state the monitor's own reads and writes imply, and the last
    /// value it reported. Silent for longer than a wait is a fault, and status
    /// says so.
    pub(crate) fn monitor_wait(
        &self,
        logical_id: &str,
        now_epoch_s: u64,
    ) -> (Option<DisplayWait>, Option<u8>) {
        let health = self.get(logical_id);
        let wait = if self.recently_silent(logical_id, now_epoch_s) {
            Some(DisplayWait::NotAnswering)
        } else {
            health
                .is_some_and(|health| health.waking)
                .then_some(DisplayWait::Waking)
        };
        (wait, health.and_then(|health| health.last_known_percent))
    }

    // --------------------------------------------------- power evidence ----

    /// Takes in what the connector reports and returns the evidence for this
    /// check.
    pub(crate) fn observe_hardware(
        &mut self,
        logical_id: &str,
        connector_off: bool,
        recovery_until_epoch_s: Option<u64>,
        now_epoch_s: u64,
    ) -> HardwareEvidence {
        let health = self.entry(logical_id);
        // Coming back on needs no mark of its own: going off left one that
        // is not consumed while the connector stays off.
        if connector_off {
            health.power_transition_pending = true;
        }
        health.last_seen_powered_off = connector_off;
        if let Some(until) = recovery_until_epoch_s {
            health.extend_recovery(until);
        }
        let window = health.recovery_until_epoch_s;
        let settled = window
            .zip(health.right_since)
            .is_some_and(|(until, since)| {
                let opened = until.saturating_sub(RECOVERY_WINDOW_SECONDS);
                now_epoch_s >= since.max(opened).saturating_add(RECOVERY_SETTLED_SECONDS)
            });
        HardwareEvidence {
            power_transition: health.power_transition_pending,
            reset_grace: window
                .is_some_and(|until| now_epoch_s < until.saturating_add(RECOVERY_WINDOW_SECONDS)),
            recovering: window.is_some_and(|until| now_epoch_s < until),
            settled,
        }
    }

    /// A successful readback has been judged: the pending power transition is
    /// consumed, unless the connector is still off (the transition is not
    /// over).
    pub(crate) fn acknowledge_readback(&mut self, logical_id: &str) {
        let health = self.entry(logical_id);
        if !health.last_seen_powered_off {
            health.power_transition_pending = false;
        }
    }

    // -------------------------------------------------------- contested ----

    /// End of the back-off while another controller is fighting us over the
    /// monitor and automatic corrections are paused. Expires on its own.
    pub(crate) fn contested_until(&self, logical_id: &str, now_epoch_s: u64) -> Option<u64> {
        self.get(logical_id)
            .and_then(|health| health.contested_until_epoch_s)
            .filter(|until| now_epoch_s < *until)
    }

    /// Ends the back-off early (user resumed automation, config reload).
    pub(crate) fn clear_contested(&mut self, logical_id: &str) {
        if let Some(health) = self.0.get_mut(logical_id) {
            health.contested_until_epoch_s = None;
            health.contest_events.clear();
        }
    }

    /// Notes that the monitor deviates from the value we last wrote it. Only a
    /// deviation that appears shortly after our own write counts: that is the
    /// signature of another controller undoing it. Returns true when this event
    /// makes the monitor contested.
    pub(crate) fn note_contest_event(
        &mut self,
        logical_id: &str,
        now_epoch_s: u64,
        last_applied_percent: Option<u8>,
        last_applied_at_epoch_s: Option<u64>,
        observed: u8,
    ) -> bool {
        let (Some(written), Some(written_at)) = (last_applied_percent, last_applied_at_epoch_s)
        else {
            return false;
        };
        let after_grace = now_epoch_s >= written_at.saturating_add(OWN_WRITE_GRACE_SECONDS);
        let quick = now_epoch_s < written_at.saturating_add(CONTEST_QUICK_REVERT_SECONDS);
        if !after_grace || !quick || observed.abs_diff(written) <= EXTERNAL_CHANGE_THRESHOLD_PCT {
            return false;
        }
        let health = self.entry(logical_id);
        if health.last_contest_write_at == Some(written_at) {
            return false; // the same write, seen again by a later probe
        }
        health.last_contest_write_at = Some(written_at);
        health
            .contest_events
            .retain(|at| now_epoch_s < at.saturating_add(CONTEST_WINDOW_SECONDS));
        health.contest_events.push(now_epoch_s);
        if health.contest_events.len() < CONTEST_THRESHOLD_EVENTS
            || health
                .contested_until_epoch_s
                .is_some_and(|until| now_epoch_s < until)
        {
            return false;
        }
        health.contest_events.clear();
        health.contested_until_epoch_s =
            Some(now_epoch_s.saturating_add(CONTESTED_BACKOFF_SECONDS));
        tracing::warn!(
            logical_id = %logical_id,
            backoff_minutes = CONTESTED_BACKOFF_SECONDS / 60,
            "monitor_contested; another program, likely KDE PowerDevil, is changing this \
             monitor's brightness right after SunReactor sets it. Automatic correction is \
             paused. Disable its external-monitor brightness control (System Settings > \
             Power Management, or stop the other DDC tool) so only one controller remains"
        );
        true
    }

    // ---------------------------------------------------- forced writes ----

    /// `Some(retry_at)` when a user-forced write is over the rate cap now.
    pub(crate) fn manual_capped_until(&self, logical_id: &str, now_epoch_s: u64) -> Option<u64> {
        self.get(logical_id)
            .and_then(MonitorHealth::manual_free_at)
            .filter(|free_at| now_epoch_s < *free_at)
    }

    /// The latest value still has to be written once the cap allows.
    pub(crate) fn defer_manual_write(&mut self, logical_id: &str) {
        self.entry(logical_id).manual_deferred = true;
    }

    /// Counts one user-forced write (or fade start).
    pub(crate) fn record_manual_write(&mut self, logical_id: &str, now_epoch_s: u64) {
        let health = self.entry(logical_id);
        health
            .manual_writes
            .retain(|at| now_epoch_s < at.saturating_add(MANUAL_WINDOW_SECONDS));
        health.manual_writes.push(now_epoch_s);
        health.manual_deferred = false;
    }

    /// Earliest time the deferred write of `logical_id` may be retried; `None`
    /// when nothing is deferred for it.
    pub(crate) fn deferred_manual_until(&self, logical_id: &str, now_epoch_s: u64) -> Option<u64> {
        self.get(logical_id)
            .filter(|health| health.manual_deferred)
            .and_then(MonitorHealth::manual_free_at)
            .map(|at| at.max(now_epoch_s))
    }

    /// Earliest time any deferred user-forced write may be retried.
    pub(crate) fn next_deferred_manual_at(&self, now_epoch_s: u64) -> Option<u64> {
        self.0
            .keys()
            .filter_map(|logical_id| self.deferred_manual_until(logical_id, now_epoch_s))
            .min()
    }

    // ------------------------------------------------------ clock jumps ----

    /// Shifts every window by a wall-clock jump (`delta_s` > 0: forward).
    pub(crate) fn shift_windows(&mut self, delta_s: i64) {
        let shift = |value: &mut u64| {
            *value = if delta_s >= 0 {
                value.saturating_add(delta_s.unsigned_abs())
            } else {
                value.saturating_sub(delta_s.unsigned_abs())
            };
        };
        for health in self.0.values_mut() {
            health.past_times().for_each(shift);
            health.recovery_until_epoch_s.iter_mut().for_each(shift);
            health.contested_until_epoch_s.iter_mut().for_each(shift);
        }
    }

    /// Clamps any time lying implausibly far in the future (beyond
    /// [`CLOCK_SKEW_TOLERANCE_S`]) so a backward clock jump cannot freeze
    /// contest detection, recovery, the manual cap or disconnect detection.
    /// Returns the number of clamped times.
    pub(crate) fn clamp_future_windows(&mut self, now_epoch_s: u64) -> usize {
        let limit = now_epoch_s.saturating_add(CLOCK_SKEW_TOLERANCE_S);
        let mut clamped = 0;
        let mut clamp_deadline = |until: &mut Option<u64>, length_s: u64| {
            if let Some(until) = until.as_mut() {
                if *until > limit.saturating_add(length_s) {
                    *until = now_epoch_s.saturating_add(length_s);
                    clamped += 1;
                }
            }
        };
        for health in self.0.values_mut() {
            clamp_deadline(&mut health.recovery_until_epoch_s, RECOVERY_WINDOW_SECONDS);
            clamp_deadline(
                &mut health.contested_until_epoch_s,
                CONTESTED_BACKOFF_SECONDS,
            );
        }
        for health in self.0.values_mut() {
            for at in health.past_times() {
                if *at > limit {
                    *at = now_epoch_s;
                    clamped += 1;
                }
            }
        }
        clamped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: u64 = 100_000;

    fn contest(health: &mut Health, id: &str, writes: &[u64]) -> Vec<bool> {
        writes
            .iter()
            .map(|at| health.note_contest_event(id, at + 10, Some(50), Some(*at), 80))
            .collect()
    }

    #[test]
    fn shift_windows_preserves_durations_across_three_hour_backward_and_forward_jumps() {
        let mut health = Health::default();
        let _ = health.record_read_failure("panel", false, BASE);
        let _ = health.observe_hardware("panel", false, Some(BASE + RECOVERY_WINDOW_SECONDS), BASE);
        health.note_readback("panel", true, BASE + 5);
        assert_eq!(
            contest(&mut health, "panel", &[BASE, BASE + 100, BASE + 200]),
            [false, false, true]
        );
        assert_eq!(contest(&mut health, "panel", &[BASE + 300]), [false]);
        health.record_manual_write("panel", BASE + 250);
        let before = health.clone();

        let three_hours = 3 * 3_600_i64;
        health.shift_windows(-three_hours);
        let shifted = health.get("panel").expect("entry");
        assert_eq!(shifted.first_failure_epoch_s, Some(BASE - 10_800));
        assert_eq!(shifted.right_since, Some(BASE + 5 - 10_800));
        assert_eq!(
            shifted.recovery_until_epoch_s,
            Some(BASE + RECOVERY_WINDOW_SECONDS - 10_800)
        );
        assert_eq!(shifted.contest_events, vec![BASE + 310 - 10_800]);
        assert_eq!(shifted.last_contest_write_at, Some(BASE + 300 - 10_800));
        assert_eq!(
            shifted.contested_until_epoch_s,
            Some(BASE + 210 + CONTESTED_BACKOFF_SECONDS - 10_800)
        );
        assert_eq!(shifted.manual_writes, vec![BASE + 250 - 10_800]);

        health.shift_windows(three_hours);
        assert_eq!(health, before);
    }

    #[test]
    fn clamp_future_windows_clamps_three_hour_future_times_and_keeps_plausible_ones() {
        let now = BASE;
        let future = now + 3 * 3_600;
        let mut health = Health::default();
        let bad = health.entry("bad");
        bad.first_failure_epoch_s = Some(future);
        bad.right_since = Some(future);
        bad.recovery_until_epoch_s = Some(future + RECOVERY_WINDOW_SECONDS);
        bad.contest_events = vec![future, future + 10];
        bad.last_contest_write_at = Some(future);
        bad.contested_until_epoch_s = Some(future + CONTESTED_BACKOFF_SECONDS);
        bad.manual_writes = vec![future];
        let ok = health.entry("ok");
        ok.first_failure_epoch_s = Some(now - 5);
        ok.right_since = Some(now + CLOCK_SKEW_TOLERANCE_S);
        ok.recovery_until_epoch_s = Some(now + CLOCK_SKEW_TOLERANCE_S + RECOVERY_WINDOW_SECONDS);
        ok.contested_until_epoch_s = Some(now + CLOCK_SKEW_TOLERANCE_S + CONTESTED_BACKOFF_SECONDS);
        let kept = ok.clone();

        assert_eq!(health.clamp_future_windows(now), 8);
        let bad = health.get("bad").expect("entry");
        assert_eq!(bad.first_failure_epoch_s, Some(now));
        assert_eq!(bad.right_since, Some(now));
        assert_eq!(
            bad.recovery_until_epoch_s,
            Some(now + RECOVERY_WINDOW_SECONDS)
        );
        assert_eq!(bad.contest_events, vec![now, now]);
        assert_eq!(bad.last_contest_write_at, Some(now));
        assert_eq!(
            bad.contested_until_epoch_s,
            Some(now + CONTESTED_BACKOFF_SECONDS)
        );
        assert_eq!(bad.manual_writes, vec![now]);
        assert_eq!(health.get("ok"), Some(&kept));
    }

    #[test]
    fn one_failed_read_is_noise_and_a_run_of_them_is_a_disconnection() {
        let mut health = Health::default();
        assert!(!health.record_read_failure("desk", false, BASE));
        assert!(!health.stopped_answering("desk"), "never answered");
        health.record_read_success("desk", 40);
        assert!(!health.record_read_failure("desk", false, BASE));
        assert!(health.stopped_answering("desk"));
        assert!(!health.interrupted("desk"));
        assert!(!health.record_read_failure("desk", false, BASE + 29));
        assert!(health.interrupted("desk"));
        assert!(!health.record_read_failure("desk", false, BASE + DISCONNECT_MIN_SPAN_SECONDS - 1));
        assert!(health.record_read_failure("desk", false, BASE + DISCONNECT_MIN_SPAN_SECONDS));
        assert!(Health::default().record_read_failure("desk", true, BASE));
    }

    #[test]
    fn a_silent_monitor_is_waited_for_and_then_reported() {
        let mut health = Health::default();
        health.record_read_success("desk", 40);
        let _ = health.record_read_failure("desk", false, BASE);
        let limit = BASE + BLIND_REASSERT_INTERVAL_SECONDS;
        assert_eq!(
            health.monitor_wait("desk", limit - 1),
            (Some(DisplayWait::NotAnswering), Some(40))
        );
        assert_eq!(health.monitor_wait("desk", limit), (None, Some(40)));
        health.record_read_success("desk", 40);
        health.note_ignored_write("desk");
        assert_eq!(
            health.monitor_wait("desk", BASE).0,
            Some(DisplayWait::Waking)
        );
        health.note_readback("desk", false, BASE);
        assert_eq!(
            health.monitor_wait("desk", BASE).0,
            Some(DisplayWait::Waking)
        );
        health.note_readback("desk", true, BASE);
        assert_eq!(health.monitor_wait("desk", BASE), (None, Some(40)));
        assert_eq!(health.monitor_wait("other", BASE), (None, None));
    }

    #[test]
    fn a_power_transition_stays_until_a_readback_is_judged_with_the_connector_on() {
        let mut health = Health::default();
        let seen = health.observe_hardware("desk", true, None, BASE);
        assert!(seen.power_transition && !seen.recovering);
        health.acknowledge_readback("desk");
        assert!(
            health
                .observe_hardware("desk", true, None, BASE)
                .power_transition
        );
        let back = health.observe_hardware("desk", false, None, BASE);
        assert!(back.power_transition);
        health.acknowledge_readback("desk");
        assert!(
            !health
                .observe_hardware("desk", false, None, BASE)
                .power_transition
        );
    }

    #[test]
    fn a_recovery_window_settles_and_leaves_a_grace_period() {
        let mut health = Health::default();
        let until = BASE + RECOVERY_WINDOW_SECONDS;
        let open = health.observe_hardware("desk", false, Some(until), BASE);
        assert!(open.recovering && open.reset_grace && !open.settled);
        health.note_readback("desk", true, BASE + 10);
        let early =
            health.observe_hardware("desk", false, None, BASE + 9 + RECOVERY_SETTLED_SECONDS);
        assert!(!early.settled);
        let done =
            health.observe_hardware("desk", false, None, BASE + 10 + RECOVERY_SETTLED_SECONDS);
        assert!(done.settled);
        let closed = health.observe_hardware("desk", false, None, until);
        assert!(!closed.recovering && closed.reset_grace);
        let over = health.observe_hardware("desk", false, None, until + RECOVERY_WINDOW_SECONDS);
        assert!(!over.reset_grace);
    }

    #[test]
    fn only_quick_reverts_of_distinct_writes_make_a_monitor_contested() {
        let mut health = Health::default();
        // Too soon, too late, too small and no baseline: none of them counts.
        for (now, written, observed) in [
            (BASE + OWN_WRITE_GRACE_SECONDS - 1, Some(BASE), 80),
            (BASE + CONTEST_QUICK_REVERT_SECONDS, Some(BASE), 80),
            (BASE + 10, Some(BASE), 50 + EXTERNAL_CHANGE_THRESHOLD_PCT),
            (BASE + 10, None, 80),
        ] {
            assert!(!health.note_contest_event("desk", now, Some(50), written, observed));
        }
        assert_eq!(health, Health::default());

        assert_eq!(
            contest(&mut health, "desk", &[BASE, BASE, BASE + 100]),
            [false, false, false],
            "the same write seen twice counts once"
        );
        // The first two have left the window: two more are needed.
        let later = BASE + CONTEST_WINDOW_SECONDS + 200;
        assert_eq!(
            contest(&mut health, "desk", &[later, later + 100, later + 200]),
            [false, false, true]
        );
        let until = later + 210 + CONTESTED_BACKOFF_SECONDS;
        assert_eq!(health.contested_until("desk", until - 1), Some(until));
        assert_eq!(health.contested_until("desk", until), None);
        health.clear_contested("desk");
        assert_eq!(health.contested_until("desk", later + 300), None);
    }

    #[test]
    fn forced_writes_are_spaced_and_capped_per_window() {
        let mut health = Health::default();
        assert_eq!(health.manual_capped_until("desk", BASE), None);
        health.record_manual_write("desk", BASE);
        assert_eq!(
            health.manual_capped_until("desk", BASE),
            Some(BASE + MANUAL_MIN_GAP_SECONDS)
        );
        assert_eq!(
            health.manual_capped_until("desk", BASE + MANUAL_MIN_GAP_SECONDS),
            None
        );
        for index in 1..MANUAL_MAX_WRITES_PER_WINDOW as u64 {
            health.record_manual_write("desk", BASE + index);
        }
        let now = BASE + MANUAL_MAX_WRITES_PER_WINDOW as u64 + 5;
        let free = BASE + MANUAL_WINDOW_SECONDS;
        assert_eq!(health.manual_capped_until("desk", now), Some(free));
        assert_eq!(health.next_deferred_manual_at(now), None);
        health.defer_manual_write("desk");
        assert_eq!(health.deferred_manual_until("desk", now), Some(free));
        assert_eq!(health.next_deferred_manual_at(now), Some(free));
        assert_eq!(health.next_deferred_manual_at(free + 9), Some(free + 9));
        health.record_manual_write("desk", free);
        assert_eq!(health.next_deferred_manual_at(free), None);
    }

    #[test]
    fn a_monitor_that_answers_has_not_stopped() {
        let mut health = Health::default();
        health.record_read_success("desk", 40);
        assert!(!health.stopped_answering("desk"));
        let _ = health.record_read_failure("desk", false, BASE);
        assert!(health.stopped_answering("desk"));
    }

    #[test]
    fn a_removed_monitor_takes_its_evidence_with_it() {
        let mut health = Health::default();
        health.record_read_success("gone", 40);
        health.record_read_success("kept", 40);
        health.retain(|id| id == "kept");
        assert!(health.get("gone").is_none());
        assert!(health.get("kept").is_some());
    }

    /// One deviation after each write; `at` is when it is seen.
    fn deviate(health: &mut Health, at: u64) -> bool {
        health.note_contest_event("desk", at, Some(50), Some(at - 10), 80)
    }

    #[test]
    fn three_reverts_count_only_inside_the_window() {
        let mut health = Health::default();
        assert!(!deviate(&mut health, BASE));
        assert!(!deviate(&mut health, BASE + 100));
        assert!(!deviate(&mut health, BASE + CONTEST_WINDOW_SECONDS));
        assert!(deviate(&mut health, BASE + CONTEST_WINDOW_SECONDS + 1));
    }

    #[test]
    fn a_contested_monitor_is_paused_for_six_hours_and_can_be_contested_again() {
        let mut health = Health::default();
        let _ = [BASE, BASE + 100, BASE + 200].map(|at| deviate(&mut health, at));
        let until = BASE + 200 + 6 * 3600;
        assert_eq!(health.contested_until("desk", BASE + 200), Some(until));

        // Reverts during the pause do not extend it.
        let during = [BASE + 300, BASE + 400, BASE + 500].map(|at| deviate(&mut health, at));
        assert_eq!(during, [false; 3]);
        assert_eq!(health.contested_until("desk", BASE + 500), Some(until));

        // The third revert lands exactly as the pause ends.
        let after = [until - 200, until - 100, until].map(|at| deviate(&mut health, at));
        assert_eq!(after, [false, false, true]);
    }

    #[test]
    fn a_forced_write_leaves_the_window_exactly_when_it_ends() {
        let mut health = Health::default();
        health.record_manual_write("desk", BASE);
        health.record_manual_write("desk", BASE + MANUAL_WINDOW_SECONDS);
        assert_eq!(
            health.get("desk").expect("entry").manual_writes,
            vec![BASE + MANUAL_WINDOW_SECONDS]
        );
    }
}
