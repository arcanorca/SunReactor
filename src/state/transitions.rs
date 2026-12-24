use crate::backends::{BackendKind, FailureKind};
use crate::state::types::{
    EffectiveControlState, FailureBackoffState, ManualOverrideState, MonitorOverride,
    MonitorRuntimeState, PersistedHold, RuntimeState, WriteLedger, STATE_SCHEMA_VERSION,
};
use std::collections::BTreeMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub(crate) const BACKOFF_BASE_SECONDS: u64 = 5;
pub(crate) const BACKOFF_MAX_SECONDS: u64 = 300;
/// Tolerated disagreement between a stored wall-clock timestamp and "now"
/// before the timestamp is considered to come from a different clock epoch.
pub(crate) const CLOCK_SKEW_TOLERANCE_S: u64 = 5;
/// Upper bound on persisted budget events per monitor.
const MAX_PERSISTED_BUDGET_EVENTS: usize = 64;

impl RuntimeState {
    /// [`Health::is_stale_readback`] with this monitor's write count.
    pub(crate) fn stale_readback(
        &mut self,
        logical_id: &str,
        observed: u8,
        wanted: u8,
        now_epoch_s: u64,
    ) -> bool {
        let writes = self
            .monitor(logical_id)
            .map_or(0, |state| state.ledger.writes_total);
        self.health
            .is_stale_readback(logical_id, observed, wanted, writes, now_epoch_s)
    }

    #[must_use]
    pub fn monitor(&self, logical_id: &str) -> Option<&MonitorRuntimeState> {
        self.monitors.get(logical_id)
    }

    pub fn monitor_mut(&mut self, logical_id: &str) -> &mut MonitorRuntimeState {
        self.monitors.entry(logical_id.to_owned()).or_default()
    }

    #[must_use]
    pub fn is_suspended(&self, now_epoch_s: u64) -> bool {
        self.suspend_indefinite
            || self
                .suspend_until_epoch_s
                .is_some_and(|until| until > now_epoch_s)
    }

    #[must_use]
    pub fn effective_control(&self, now_epoch_s: u64) -> EffectiveControlState {
        let manual_override = self.manual_override.as_ref();
        let global_override_percent =
            manual_override.and_then(|manual_override| manual_override.global_percent(now_epoch_s));
        let global_override_until_epoch_s = manual_override
            .filter(|manual_override| manual_override.global_active(now_epoch_s))
            .and_then(|manual_override| manual_override.global_expires_at_epoch_s);
        let mut per_monitor_overrides = BTreeMap::new();
        let mut per_monitor_override_ends = BTreeMap::new();
        let mut indefinite = false;
        for (logical_id, held) in manual_override.into_iter().flat_map(|held| &held.monitors) {
            if !held.active(now_epoch_s) {
                continue;
            }
            per_monitor_overrides.insert(logical_id.clone(), held.percent.min(100));
            match held.expires_at_epoch_s {
                Some(until) => {
                    per_monitor_override_ends.insert(logical_id.clone(), until);
                }
                None => indefinite = true,
            }
        }
        let per_monitor_override_until_epoch_s = per_monitor_override_ends
            .values()
            .copied()
            .max()
            .filter(|_| !indefinite);

        EffectiveControlState {
            suspended: self.is_suspended(now_epoch_s),
            suspend_indefinite: self.suspend_indefinite,
            suspend_until_epoch_s: self
                .suspend_until_epoch_s
                .filter(|until| *until > now_epoch_s),
            desktop_idle_dimmed: self.desktop_idle_dimmed,
            manual_override_active: global_override_percent.is_some()
                || !per_monitor_overrides.is_empty(),
            per_monitor_override_until_epoch_s,
            per_monitor_override_ends,
            global_override_percent,
            global_override_until_epoch_s,
            per_monitor_overrides,
        }
    }

    /// Drops what has ended and says what holds now.
    pub fn refresh_effective_control(&mut self, now_epoch_s: u64) -> EffectiveControlState {
        self.expire_transient_flags(now_epoch_s);
        self.effective_control(now_epoch_s)
    }

    pub fn prune_to_configured_monitors<'a, I>(&mut self, logical_ids: I) -> bool
    where
        I: IntoIterator<Item = &'a str>,
    {
        let valid_ids = logical_ids
            .into_iter()
            .map(str::to_owned)
            .collect::<std::collections::BTreeSet<_>>();
        let mut changed = false;

        self.health
            .retain(|logical_id| valid_ids.contains(logical_id));
        self.monitors.retain(|logical_id, _| {
            let keep = valid_ids.contains(logical_id);
            if !keep {
                changed = true;
            }
            keep
        });

        if let Some(manual_override) = self.manual_override.as_mut() {
            let original_len = manual_override.monitors.len();
            manual_override
                .monitors
                .retain(|logical_id, _| valid_ids.contains(logical_id));
            changed |= manual_override.monitors.len() != original_len;
            if manual_override.is_empty() {
                self.manual_override = None;
                changed = true;
            }
        }

        changed
    }

    pub fn set_monitor_override(
        &mut self,
        logical_id: &str,
        percent: u8,
        expires_at_epoch_s: Option<u64>,
    ) {
        let manual_override = self
            .manual_override
            .get_or_insert_with(ManualOverrideState::default);
        manual_override.monitors.insert(
            logical_id.trim().to_owned(),
            MonitorOverride {
                percent: percent.min(100),
                expires_at_epoch_s,
            },
        );
    }

    /// The newest command wins: a value for all displays ends every display's
    /// own one. One set later still wins for its display.
    pub fn set_global_override(&mut self, percent: u8, expires_at_epoch_s: Option<u64>) {
        self.manual_override = Some(ManualOverrideState {
            global_percent: Some(percent.min(100)),
            global_expires_at_epoch_s: expires_at_epoch_s,
            monitors: BTreeMap::new(),
        });
    }

    pub fn clear_override(&mut self) -> bool {
        if self.manual_override.is_some() {
            self.manual_override = None;
            true
        } else {
            false
        }
    }

    pub fn clear_global_override(&mut self) -> bool {
        let Some(manual_override) = self.manual_override.as_mut() else {
            return false;
        };

        let removed_percent = manual_override.global_percent.take().is_some();
        let removed_expiry = manual_override.global_expires_at_epoch_s.take().is_some();
        let changed = removed_percent || removed_expiry;
        if manual_override.is_empty() {
            self.manual_override = None;
        }
        changed
    }

    pub fn clear_monitor_override(&mut self, logical_id: &str) -> bool {
        let Some(manual_override) = self.manual_override.as_mut() else {
            return false;
        };

        let changed = manual_override.monitors.remove(logical_id).is_some();
        if manual_override.is_empty() {
            self.manual_override = None;
        }
        changed
    }

    pub fn suspend_for_minutes(&mut self, now_epoch_s: u64, minutes: u64) -> u64 {
        let until_epoch_s = now_epoch_s.saturating_add(minutes.saturating_mul(60));
        self.suspend_indefinite = false;
        self.suspend_until_epoch_s = Some(until_epoch_s);
        until_epoch_s
    }

    pub fn suspend_until_resume(&mut self) {
        self.suspend_indefinite = true;
        self.suspend_until_epoch_s = None;
    }

    pub fn expire_transient_flags(&mut self, now_epoch_s: u64) -> bool {
        let mut changed = false;

        if self
            .suspend_until_epoch_s
            .is_some_and(|until| until <= now_epoch_s)
        {
            self.suspend_until_epoch_s = None;
            changed = true;
        }

        if let Some(manual_override) = self.manual_override.as_mut() {
            changed |= manual_override.clear_expired(now_epoch_s);
            if manual_override.is_empty() {
                self.manual_override = None;
                changed = true;
            }
        }

        changed
    }

    pub fn record_apply_success(
        &mut self,
        logical_id: &str,
        applied_percent: u8,
        now_epoch_s: u64,
    ) {
        let monitor = self.monitor_mut(logical_id);
        monitor.last_applied_percent = Some(applied_percent.min(100));
        monitor.last_applied_at_epoch_s = Some(now_epoch_s);
        monitor.last_integrity_check_at_epoch_s = None;
        monitor.last_problem = None;
        monitor.backoff = None;
    }

    /// Counts `attempts` actual setvcp/sysfs write attempts of one backend
    /// call (a retry is a second EEPROM write and must be accounted for).
    pub fn count_hardware_write_attempts(&mut self, logical_id: &str, attempts: u8) -> u64 {
        let ledger = &mut self.monitor_mut(logical_id).ledger;
        ledger.writes_total = ledger.writes_total.saturating_add(u64::from(attempts));
        ledger.writes_total
    }

    /// Records one budgeted write event (a write, or the start of a fade).
    pub fn record_budget_event(&mut self, logical_id: &str, now_epoch_s: u64, window_s: u64) {
        let events = &mut self.monitor_mut(logical_id).ledger.recent_events;
        events.retain(|at| now_epoch_s < at.saturating_add(window_s));
        events.push(now_epoch_s);
    }

    /// Budgeted write events inside the rolling window ending at `now_epoch_s`.
    pub fn budget_events_in_window(
        &self,
        logical_id: &str,
        now_epoch_s: u64,
        window_s: u64,
    ) -> usize {
        self.monitor(logical_id).map_or(0, |monitor| {
            monitor
                .ledger
                .recent_events
                .iter()
                .filter(|at| now_epoch_s < at.saturating_add(window_s))
                .count()
        })
    }

    /// Earliest epoch at which a monitor holding `max` or more budgeted events
    /// in the rolling window drops below `max`; `None` while under budget.
    pub fn budget_resume_at(
        &self,
        logical_id: &str,
        now_epoch_s: u64,
        window_s: u64,
        max: usize,
    ) -> Option<u64> {
        let monitor = self.monitor(logical_id)?;
        let mut live: Vec<u64> = monitor
            .ledger
            .recent_events
            .iter()
            .copied()
            .filter(|at| now_epoch_s < at.saturating_add(window_s))
            .collect();
        if live.len() < max {
            return None;
        }
        live.sort_unstable();
        Some(live[live.len() - max].saturating_add(window_s))
    }

    /// Notes that a correction from `observed` to `requested` is about to be
    /// written and reports whether the identical correction was already made
    /// within `window_s`: then the monitor evidently rounds `requested` to
    /// `observed`, which becomes an accepted readback.
    pub fn note_correction(
        &mut self,
        logical_id: &str,
        requested: u8,
        observed: u8,
        now_epoch_s: u64,
        window_s: u64,
    ) -> bool {
        let ledger = &mut self.monitor_mut(logical_id).ledger;
        let seen_before = matches!(
            ledger.correction_streak,
            Some((r, o, _, at)) if r == requested && o == observed
                && now_epoch_s < at.saturating_add(window_s)
        );
        if seen_before {
            ledger.accepted_quantization = Some((requested, observed));
            ledger.correction_streak = None;
        } else {
            ledger.correction_streak = Some((requested, observed, 1, now_epoch_s));
        }
        seen_before
    }

    /// The correction just noted was never written: seeing the same value
    /// again teaches nothing about the monitor.
    pub fn forget_correction(&mut self, logical_id: &str) {
        self.monitor_mut(logical_id).ledger.correction_streak = None;
    }

    /// True when `observed` is a learned rounding of `requested`.
    pub fn quantization_accepted(&self, logical_id: &str, requested: u8, observed: u8) -> bool {
        self.monitor(logical_id)
            .is_some_and(|m| m.ledger.accepted_quantization == Some((requested, observed)))
    }

    /// Books a write that succeeded. The baseline is what the hardware took;
    /// when that is not what was asked for (a coarse panel), reading it back
    /// counts as the requested value.
    pub(crate) fn record_write_success(
        &mut self,
        logical_id: &str,
        requested: u8,
        applied: u8,
        now_epoch_s: u64,
    ) {
        self.record_apply_success(logical_id, applied, now_epoch_s);
        if requested != applied {
            self.monitor_mut(logical_id).ledger.accepted_quantization = Some((requested, applied));
        }
    }

    /// The monitor shows `percent` and nobody chose it. It becomes the
    /// baseline, so that a correction which has to wait (write budget) is not
    /// later taken for the user's own change.
    pub fn note_unchosen(&mut self, logical_id: &str, percent: u8) {
        self.monitor_mut(logical_id).last_applied_percent = Some(percent.min(100));
    }

    pub fn record_integrity_check(&mut self, logical_id: &str, now_epoch_s: u64) {
        self.monitor_mut(logical_id).last_integrity_check_at_epoch_s = Some(now_epoch_s);
    }

    pub(crate) fn note_write_problem(&mut self, logical_id: &str, code: crate::ipc::ProblemCode) {
        self.monitor_mut(logical_id).last_problem = Some(code);
    }

    pub fn record_apply_failure(
        &mut self,
        logical_id: &str,
        backend: BackendKind,
        failure_kind: FailureKind,
        now_epoch_s: u64,
    ) -> FailureBackoffState {
        let monitor = self.monitor_mut(logical_id);
        let next =
            next_failure_backoff(monitor.backoff.as_ref(), backend, failure_kind, now_epoch_s);
        monitor.backoff = Some(next.clone());
        next
    }

    /// Treats every stored in-memory window timestamp that lies in the future
    /// (beyond [`CLOCK_SKEW_TOLERANCE_S`]) as `now_epoch_s`; a wall clock that
    /// stepped backwards must not freeze writes. Returns how many timestamps
    /// were clamped.
    pub(crate) fn clamp_future_timestamps(&mut self, now_epoch_s: u64) -> usize {
        let limit = now_epoch_s.saturating_add(CLOCK_SKEW_TOLERANCE_S);
        let mut clamped = 0;
        let clamp = |value: &mut u64| -> usize {
            if *value > limit {
                *value = now_epoch_s;
                1
            } else {
                0
            }
        };
        for monitor in self.monitors.values_mut() {
            if let Some(at) = monitor.last_applied_at_epoch_s.as_mut() {
                clamped += clamp(at);
            }
            if let Some(at) = monitor.last_integrity_check_at_epoch_s.as_mut() {
                clamped += clamp(at);
            }
            for at in &mut monitor.ledger.recent_events {
                clamped += clamp(at);
            }
            if let Some((_, _, _, at)) = monitor.ledger.correction_streak.as_mut() {
                clamped += clamp(at);
            }
            if let Some(backoff) = monitor.backoff.as_mut() {
                let delay_s = backoff_delay(backoff.consecutive_failures).as_secs();
                let max_until = now_epoch_s
                    .saturating_add(delay_s)
                    .saturating_add(CLOCK_SKEW_TOLERANCE_S);
                if let Some(until) = backoff.suppress_until_epoch_s.as_mut() {
                    if *until > max_until {
                        *until = now_epoch_s.saturating_add(delay_s);
                        clamped += 1;
                    }
                }
            }
        }
        clamped
    }

    /// Shifts every in-memory window timestamp by a wall-clock jump so each
    /// window keeps its monotonic remaining length (`delta_s` > 0: the clock
    /// stepped forward). User-set absolute deadlines (suspend, manual override)
    /// are deliberately untouched.
    pub(crate) fn shift_window_timestamps(&mut self, delta_s: i64) {
        let shift = |value: &mut u64| {
            *value = if delta_s >= 0 {
                value.saturating_add(delta_s.unsigned_abs())
            } else {
                value.saturating_sub(delta_s.unsigned_abs())
            };
        };
        for monitor in self.monitors.values_mut() {
            monitor.last_applied_at_epoch_s.iter_mut().for_each(shift);
            monitor
                .last_integrity_check_at_epoch_s
                .iter_mut()
                .for_each(shift);
            monitor.ledger.recent_events.iter_mut().for_each(shift);
            if let Some((_, _, _, at)) = monitor.ledger.correction_streak.as_mut() {
                shift(at);
            }
            if let Some(until) = monitor
                .backoff
                .as_mut()
                .and_then(|backoff| backoff.suppress_until_epoch_s.as_mut())
            {
                shift(until);
            }
        }
    }

    /// Drops restored write-ledger events that cannot be real: in the future
    /// beyond the skew, or older than the budget window.
    pub(crate) fn sanitize_restored_ledgers(&mut self, now_epoch_s: u64, window_s: u64) {
        let limit = now_epoch_s.saturating_add(CLOCK_SKEW_TOLERANCE_S);
        for monitor in self.monitors.values_mut() {
            monitor
                .ledger
                .recent_events
                .retain(|at| *at <= limit && now_epoch_s < at.saturating_add(window_s));
        }
    }

    /// Persisted holds that are still plausible: not expired, not from the
    /// future, not longer than the configured hold, for a known monitor.
    pub(crate) fn restorable_holds<'a>(
        &self,
        now_epoch_s: u64,
        max_hold_s: u64,
        known_monitors: impl Iterator<Item = &'a str>,
    ) -> BTreeMap<String, PersistedHold> {
        let limit = now_epoch_s.saturating_add(CLOCK_SKEW_TOLERANCE_S);
        let max_len = max_hold_s.saturating_add(CLOCK_SKEW_TOLERANCE_S);
        known_monitors
            .filter_map(|id| self.external_holds.get(id).map(|hold| (id, *hold)))
            .filter(|(_, hold)| {
                max_hold_s > 0
                    && hold.since_epoch_s <= limit
                    && hold.until_epoch_s > now_epoch_s
                    && hold.until_epoch_s <= limit.saturating_add(max_hold_s)
                    && hold.until_epoch_s >= hold.since_epoch_s
                    && hold.until_epoch_s - hold.since_epoch_s <= max_len
                    && hold.observed_percent <= 100
            })
            .map(|(id, hold)| (id.to_owned(), hold))
            .collect()
    }

    pub(crate) fn normalized(mut self) -> Self {
        self.schema_version = STATE_SCHEMA_VERSION;
        // Never written out, so it must not count as a change either.
        self.health = super::health::Health::default();
        if self.suspend_indefinite {
            self.suspend_until_epoch_s = None;
        }
        self.desktop_idle_dimmed = false;

        self.monitors.retain(|logical_id, monitor| {
            if logical_id.trim().is_empty() {
                return false;
            }

            monitor.last_applied_percent =
                monitor.last_applied_percent.map(|percent| percent.min(100));
            normalize_monitor_backoff(monitor);
            let recent_events = std::mem::take(&mut monitor.ledger.recent_events);
            monitor.ledger = WriteLedger {
                recent_events: recent_events
                    .into_iter()
                    .rev()
                    .take(MAX_PERSISTED_BUDGET_EVENTS)
                    .rev()
                    .collect(),
                ..WriteLedger::default()
            };
            monitor.worked
                || monitor.last_applied_percent.is_some()
                || monitor.last_applied_at_epoch_s.is_some()
                || monitor.last_integrity_check_at_epoch_s.is_some()
                || monitor.backoff.is_some()
        });

        if let Some(manual_override) = self.manual_override.as_mut() {
            manual_override.global_percent = manual_override
                .global_percent
                .map(|percent| percent.min(100));
            if manual_override.global_percent.is_none() {
                manual_override.global_expires_at_epoch_s = None;
            }
            manual_override
                .monitors
                .retain(|logical_id, _| !logical_id.trim().is_empty());
            for held in manual_override.monitors.values_mut() {
                held.percent = held.percent.min(100);
            }
            if manual_override.is_empty() {
                self.manual_override = None;
            }
        }

        if let Some(weather) = self.weather.as_mut() {
            weather.provider = weather.provider.trim().to_owned();
            weather.cloud_cover_percent = weather.cloud_cover_percent.map(|value| value.min(100));
            weather.smoothed_cloud_cover_percent = weather
                .smoothed_cloud_cover_percent
                .map(|value| value.min(100));
            if weather.valid_at_epoch_s == 0 {
                weather.source_kind = crate::weather::WeatherSourceKind::Unknown;
            }
            if weather.provider.is_empty() && weather.fetched_at_epoch_s == 0 {
                self.weather = None;
            }
        }

        self
    }
}

impl ManualOverrideState {
    #[must_use]
    pub fn global_percent(&self, now_epoch_s: u64) -> Option<u8> {
        if self.global_active(now_epoch_s) {
            self.global_percent.map(|percent| percent.min(100))
        } else {
            None
        }
    }

    #[must_use]
    pub fn target_percent(&self, logical_id: &str, now_epoch_s: u64) -> Option<u8> {
        self.monitors
            .get(logical_id)
            .filter(|held| held.active(now_epoch_s))
            .map(|held| held.percent.min(100))
    }

    #[must_use]
    pub fn global_active(&self, now_epoch_s: u64) -> bool {
        self.global_percent.is_some()
            && self
                .global_expires_at_epoch_s
                .is_none_or(|until| until > now_epoch_s)
    }

    pub fn clear_expired(&mut self, now_epoch_s: u64) -> bool {
        let mut changed = false;

        if self
            .global_expires_at_epoch_s
            .is_some_and(|until| until <= now_epoch_s)
        {
            self.global_percent = None;
            self.global_expires_at_epoch_s = None;
            changed = true;
        }

        let held = self.monitors.len();
        self.monitors
            .retain(|_, monitor| monitor.active(now_epoch_s));
        changed |= self.monitors.len() != held;

        if self.global_percent.is_none() && self.global_expires_at_epoch_s.is_some() {
            self.global_expires_at_epoch_s = None;
            changed = true;
        }

        changed
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.global_percent.is_none() && self.monitors.is_empty()
    }
}

impl MonitorOverride {
    #[must_use]
    pub fn active(&self, now_epoch_s: u64) -> bool {
        self.expires_at_epoch_s
            .is_none_or(|until| until > now_epoch_s)
    }
}

impl EffectiveControlState {
    #[must_use]
    pub fn monitor_override_percent(&self, logical_id: &str) -> Option<u8> {
        self.per_monitor_overrides.get(logical_id).copied()
    }

    /// When the override of this monitor ends, if it has one with an end.
    #[must_use]
    pub fn monitor_override_until(&self, logical_id: &str) -> Option<u64> {
        self.per_monitor_override_ends.get(logical_id).copied()
    }

    /// The percent `logical_id` should show. `min_pct` is the monitor's
    /// configured floor, which the idle dim goes down to and never below.
    #[must_use]
    pub fn effective_percent_for(
        &self,
        logical_id: &str,
        automated_percent: u8,
        min_pct: u8,
    ) -> u8 {
        let wanted = self
            .monitor_override_percent(logical_id)
            .or(self.global_override_percent)
            .unwrap_or(automated_percent);
        if self.desktop_idle_dimmed {
            // Dimming never raises a value the user set below the floor.
            wanted.min(min_pct)
        } else {
            wanted
        }
    }
}

#[cfg(test)]
thread_local! {
    /// Virtual wall clock of the scenario simulator.
    pub(crate) static TEST_EPOCH_S: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

pub(crate) fn current_epoch_s() -> u64 {
    #[cfg(test)]
    if let Some(now) = TEST_EPOCH_S.with(std::cell::Cell::get) {
        return now;
    }
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub(crate) fn should_skip_hysteresis(
    last_applied_percent: Option<u8>,
    requested_percent: u8,
    min_write_delta_pct: u8,
) -> bool {
    if min_write_delta_pct == 0 {
        return false;
    }

    match last_applied_percent {
        Some(last_applied_percent) => {
            requested_percent
                .min(100)
                .abs_diff(last_applied_percent.min(100))
                < min_write_delta_pct
        }
        None => false,
    }
}

pub(crate) fn limit_step_size(
    last_applied_percent: Option<u8>,
    requested_percent: u8,
    max_step_pct_per_tick: u8,
) -> u8 {
    let requested_percent = requested_percent.min(100);
    let Some(last_applied_percent) = last_applied_percent.map(|value| value.min(100)) else {
        return requested_percent;
    };

    if max_step_pct_per_tick == 0 {
        return requested_percent;
    }

    if requested_percent > last_applied_percent {
        last_applied_percent
            .saturating_add(max_step_pct_per_tick)
            .min(requested_percent)
            .min(100)
    } else {
        last_applied_percent
            .saturating_sub(max_step_pct_per_tick)
            .max(requested_percent)
    }
}

pub(crate) fn write_interval_active(
    last_applied_at_epoch_s: Option<u64>,
    now_epoch_s: u64,
    min_apply_interval: Duration,
) -> bool {
    let min_apply_interval_s = min_apply_interval.as_secs();
    if min_apply_interval_s == 0 {
        return false;
    }

    match last_applied_at_epoch_s {
        Some(last_applied_at_epoch_s) => {
            now_epoch_s < last_applied_at_epoch_s.saturating_add(min_apply_interval_s)
        }
        None => false,
    }
}

pub(crate) fn next_failure_backoff(
    previous: Option<&FailureBackoffState>,
    backend: BackendKind,
    failure_kind: FailureKind,
    now_epoch_s: u64,
) -> FailureBackoffState {
    let consecutive_failures = match previous {
        Some(previous) if previous.backend == backend && previous.failure_kind == failure_kind => {
            previous.consecutive_failures.saturating_add(1)
        }
        _ => 1,
    };
    let delay = backoff_delay(consecutive_failures);

    FailureBackoffState {
        backend,
        failure_kind,
        consecutive_failures,
        suppress_until_epoch_s: Some(now_epoch_s.saturating_add(delay.as_secs())),
    }
}

pub(crate) fn backoff_delay(consecutive_failures: u32) -> Duration {
    let shift = consecutive_failures.saturating_sub(1).min(16);
    let multiplier = 1u64 << shift;
    Duration::from_secs(
        BACKOFF_BASE_SECONDS
            .saturating_mul(multiplier)
            .min(BACKOFF_MAX_SECONDS),
    )
}

pub(crate) fn normalize_monitor_backoff(monitor: &mut MonitorRuntimeState) {
    let Some(backoff) = monitor.backoff.as_mut() else {
        return;
    };

    if backoff.consecutive_failures == 0 {
        if backoff.suppress_until_epoch_s.is_some() {
            backoff.consecutive_failures = 1;
        } else {
            monitor.backoff = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{ManualOverrideState, MonitorRuntimeState, RuntimeState};
    use std::collections::BTreeMap;

    fn held(percent: u8, expires_at_epoch_s: Option<u64>) -> MonitorOverride {
        MonitorOverride {
            percent,
            expires_at_epoch_s,
        }
    }

    #[test]
    fn step_limiting_moves_toward_requested_target_without_overshoot() {
        assert_eq!(limit_step_size(Some(40), 70, 6), 46);
        assert_eq!(limit_step_size(Some(40), 10, 6), 34);
        assert_eq!(limit_step_size(Some(40), 43, 6), 43);
        assert_eq!(limit_step_size(None, 88, 6), 88);
    }

    #[test]
    fn hysteresis_skips_only_small_changes() {
        assert!(should_skip_hysteresis(Some(50), 51, 2));
        assert!(!should_skip_hysteresis(Some(50), 52, 2));
        assert!(!should_skip_hysteresis(None, 10, 2));
    }

    #[test]
    fn transient_override_expiry_clears_inactive_parts() {
        let mut state = RuntimeState {
            manual_override: Some(ManualOverrideState {
                global_percent: Some(55),
                global_expires_at_epoch_s: Some(90),
                monitors: BTreeMap::from([(String::from("desk"), held(40, Some(110)))]),
            }),
            ..RuntimeState::default()
        };

        assert!(state.expire_transient_flags(100));
        let manual_override = state
            .manual_override
            .as_ref()
            .expect("per-monitor override should still be active");
        assert_eq!(manual_override.global_percent(100), None);
        assert_eq!(manual_override.target_percent("desk", 100), Some(40));

        assert!(state.expire_transient_flags(120));
        assert_eq!(state.manual_override, None);
    }

    #[test]
    fn effective_control_hides_expired_suspend_and_overrides() {
        let state = RuntimeState {
            suspend_until_epoch_s: Some(90),
            manual_override: Some(ManualOverrideState {
                global_percent: Some(55),
                global_expires_at_epoch_s: Some(90),
                monitors: BTreeMap::from([(String::from("desk"), held(40, Some(90)))]),
            }),
            ..RuntimeState::default()
        };

        let control = state.effective_control(100);

        assert!(!control.suspended);
        assert_eq!(control.suspend_until_epoch_s, None);
        assert!(!control.manual_override_active);
        assert_eq!(control.global_override_percent, None);
        assert_eq!(control.global_override_until_epoch_s, None);
        assert_eq!(control.per_monitor_override_until_epoch_s, None);
        assert_eq!(control.monitor_override_percent("desk"), None);
        assert_eq!(control.effective_percent_for("desk", 27, 0), 27);
    }

    #[test]
    fn effective_control_keeps_indefinite_suspend_active() {
        let state = RuntimeState {
            suspend_indefinite: true,
            ..RuntimeState::default()
        };

        let control = state.effective_control(100);

        assert!(control.suspended);
        assert!(control.suspend_indefinite);
        assert_eq!(control.suspend_until_epoch_s, None);
    }

    #[test]
    fn a_value_for_all_displays_ends_each_ones_own_until_one_is_set_again() {
        let mut state = RuntimeState::default();
        state.set_monitor_override("a", 30, Some(9_000));
        state.set_global_override(80, None);
        let shown = |state: &RuntimeState, now| {
            let control = state.effective_control(now);
            ["a", "b"].map(|id| control.effective_percent_for(id, 55, 15))
        };
        assert_eq!(shown(&state, 1), [80, 80]);
        state.set_monitor_override("a", 40, Some(1_600));
        assert_eq!(shown(&state, 1), [40, 80]);
        assert_eq!(shown(&state, 1_600), [80, 80]);
    }

    #[test]
    fn each_monitors_override_ends_at_its_own_time() {
        let mut state = RuntimeState::default();
        state.set_monitor_override("a", 40, Some(1_600)); // `--minutes 10`
        state.set_monitor_override("b", 60, None); // until resumed
        state.set_monitor_override("c", 70, Some(9_000));

        let before = state.refresh_effective_control(1_000);
        assert_eq!(before.monitor_override_until("a"), Some(1_600));
        assert_eq!(before.monitor_override_until("b"), None);
        // One has no end, so neither has the lot.
        assert_eq!(before.per_monitor_override_until_epoch_s, None);

        let after = state.refresh_effective_control(1_600);
        assert_eq!(after.monitor_override_percent("a"), None);
        assert_eq!(after.monitor_override_percent("b"), Some(60));
        assert_eq!(after.monitor_override_percent("c"), Some(70));

        assert!(state.clear_monitor_override("b"));
        let timed = state.effective_control(1_600);
        assert_eq!(timed.per_monitor_override_until_epoch_s, Some(9_000));
    }

    /// A short override given later does not end one given without an end, and
    /// neither does the automatic curve reaching its value.
    #[test]
    fn an_override_lasts_as_long_as_the_user_said() {
        let mut state = RuntimeState::default();
        state.set_monitor_override("a", 40, None);
        state.set_monitor_override("b", 60, Some(1_600));
        for now in [100, 200, 5_000] {
            state.refresh_effective_control(now);
        }
        assert_eq!(
            state.effective_control(5_000).monitor_override_percent("a"),
            Some(40)
        );
    }

    #[test]
    fn prune_to_configured_monitors_removes_stale_monitor_state() {
        let mut state = RuntimeState::default();
        state
            .monitors
            .insert(String::from("desk"), MonitorRuntimeState::default());
        state.monitors.insert(
            String::from("internal"),
            MonitorRuntimeState {
                last_applied_percent: Some(30),
                last_applied_at_epoch_s: Some(100),
                ..MonitorRuntimeState::default()
            },
        );
        state.manual_override = Some(ManualOverrideState {
            global_percent: None,
            global_expires_at_epoch_s: None,
            monitors: BTreeMap::from([
                (String::from("desk"), held(60, Some(200))),
                (String::from("internal"), held(40, Some(200))),
            ]),
        });

        assert!(state.prune_to_configured_monitors(["internal"].iter().copied()));
        assert!(state.monitor("desk").is_none());
        assert!(state.monitor("internal").is_some());
        assert_eq!(
            state
                .manual_override
                .as_ref()
                .and_then(|manual_override| manual_override.target_percent("desk", 150)),
            None
        );
        assert_eq!(
            state
                .manual_override
                .as_ref()
                .and_then(|manual_override| manual_override.target_percent("internal", 150)),
            Some(40)
        );
    }

    #[test]
    fn a_suspend_is_over_at_its_end() {
        let state = RuntimeState {
            suspend_until_epoch_s: Some(100),
            ..RuntimeState::default()
        };
        let running = state.effective_control(99);
        assert!(running.suspended);
        assert_eq!(running.suspend_until_epoch_s, Some(100));
        let over = state.effective_control(100);
        assert!(!over.suspended);
        assert_eq!(over.suspend_until_epoch_s, None);
    }

    #[test]
    fn pruning_reports_whether_it_removed_anything() {
        let mut state = RuntimeState::default();
        state.record_apply_success("desk", 40, 100);
        state.set_monitor_override("desk", 40, None);
        assert!(!state.prune_to_configured_monitors(["desk"]));
        assert!(state.prune_to_configured_monitors([]));

        let mut only_state = RuntimeState::default();
        only_state.record_apply_success("desk", 40, 100);
        assert!(only_state.prune_to_configured_monitors([]));

        // The last target goes, the global override stays.
        let mut only_override = RuntimeState::default();
        only_override.set_global_override(55, None);
        only_override.set_monitor_override("desk", 40, None);
        assert!(only_override.prune_to_configured_monitors([]));
    }

    #[test]
    fn clearing_an_override_says_whether_there_was_one() {
        let mut state = RuntimeState::default();
        assert!(!state.clear_override());
        state.set_global_override(55, None);
        assert!(state.clear_override());
        assert_eq!(state.manual_override, None);
    }

    #[test]
    fn a_budget_event_leaves_the_window_exactly_when_it_ends() {
        let mut state = RuntimeState::default();
        state.record_budget_event("desk", 100, 600);
        state.record_budget_event("desk", 700, 600);
        assert_eq!(state.monitor_mut("desk").ledger.recent_events, [700]);
    }

    #[test]
    fn the_budget_resumes_when_enough_events_have_left_the_window() {
        let mut state = RuntimeState::default();
        state.monitor_mut("desk").ledger.recent_events = vec![100, 200];
        assert_eq!(state.budget_resume_at("desk", 300, 600, 2), Some(700));
        assert_eq!(state.budget_resume_at("desk", 700, 600, 2), None);
        state.monitor_mut("desk").ledger.recent_events = vec![100, 200, 300];
        assert_eq!(state.budget_resume_at("desk", 350, 600, 2), Some(800));
    }

    fn stamped(at: u64, backoff_until: u64) -> RuntimeState {
        let mut state = RuntimeState::default();
        let monitor = state.monitor_mut("desk");
        monitor.last_applied_at_epoch_s = Some(at);
        monitor.last_integrity_check_at_epoch_s = Some(at);
        monitor.ledger.recent_events = vec![at, at];
        monitor.ledger.correction_streak = Some((40, 38, 1, at));
        monitor.backoff = Some(FailureBackoffState {
            backend: BackendKind::Ddc,
            failure_kind: FailureKind::Transient,
            consecutive_failures: 1,
            suppress_until_epoch_s: Some(backoff_until),
        });
        state
    }

    #[test]
    fn only_times_beyond_the_skew_are_pulled_back_to_now() {
        let skew = CLOCK_SKEW_TOLERANCE_S;
        let longest = 1_000 + BACKOFF_BASE_SECONDS + skew;

        let mut plausible = stamped(1_000 + skew, longest);
        assert_eq!(plausible.clamp_future_timestamps(1_000), 0);
        assert_eq!(plausible, stamped(1_000 + skew, longest));

        let mut future = stamped(1_001 + skew, longest + 1);
        assert_eq!(future.clamp_future_timestamps(1_000), 6);
        assert_eq!(future, stamped(1_000, 1_000 + BACKOFF_BASE_SECONDS));
    }

    #[test]
    fn a_clock_jump_moves_every_window_both_ways() {
        let mut state = stamped(1_000, 1_005);
        state.shift_window_timestamps(100);
        assert_eq!(state, stamped(1_100, 1_105));
        state.shift_window_timestamps(-100);
        assert_eq!(state, stamped(1_000, 1_005));
    }

    #[test]
    fn restored_ledgers_keep_only_events_still_in_the_window() {
        let mut state = RuntimeState::default();
        state.monitor_mut("desk").ledger.recent_events = vec![400, 401];
        state.sanitize_restored_ledgers(1_000, 600);
        assert_eq!(state.monitor_mut("desk").ledger.recent_events, [401]);
    }

    #[test]
    fn a_saved_hold_must_be_possible_to_be_restored() {
        let restored = |since, until, max_hold_s| {
            let mut state = RuntimeState::default();
            state.external_holds.insert(
                String::from("desk"),
                PersistedHold {
                    since_epoch_s: since,
                    until_epoch_s: until,
                    observed_percent: 70,
                },
            );
            state
                .restorable_holds(1_900, max_hold_s, ["desk"].into_iter())
                .len()
        };
        assert_eq!(restored(1_800, 2_000, 500), 1);
        assert_eq!(restored(1_800, 1_900, 500), 0, "expired");
        assert_eq!(restored(1_000, 2_000, 500), 0, "longer than a hold");
        assert_eq!(restored(1_900, 1_903, 0), 0, "holds are off");
    }

    #[test]
    fn saving_keeps_every_monitor_that_has_something_to_remember() {
        let mut state = RuntimeState::default();
        state.monitor_mut("written").last_applied_at_epoch_s = Some(1);
        state.monitor_mut("checked").last_integrity_check_at_epoch_s = Some(1);
        state.monitor_mut("empty");
        let kept: Vec<String> = state.normalized().monitors.into_keys().collect();
        assert_eq!(kept, ["checked", "written"]);
    }

    #[test]
    fn saving_drops_weather_only_when_nothing_was_ever_fetched() {
        let weather = |provider: &str, fetched_at_epoch_s| {
            RuntimeState {
                weather: Some(crate::state::WeatherSnapshotMetadata {
                    provider: provider.to_owned(),
                    fetched_at_epoch_s,
                    ..crate::state::WeatherSnapshotMetadata::default()
                }),
                ..RuntimeState::default()
            }
            .normalized()
            .weather
            .is_some()
        };
        assert!(weather("", 5));
        assert!(weather("open-meteo", 0));
        assert!(!weather(" ", 0));
    }

    #[test]
    fn an_override_is_over_at_its_end() {
        let manual = ManualOverrideState {
            global_percent: Some(55),
            global_expires_at_epoch_s: Some(100),
            monitors: BTreeMap::from([(String::from("desk"), held(40, Some(100)))]),
        };
        assert!(manual.global_active(99) && manual.target_percent("desk", 99) == Some(40));
        assert!(!manual.global_active(100) && manual.target_percent("desk", 100).is_none());

        let mut running = manual.clone();
        assert!(!running.clear_expired(99));
        assert_eq!(running, manual);
    }

    #[test]
    fn a_write_is_allowed_again_when_the_interval_ends() {
        let minute = Duration::from_mins(1);
        assert!(write_interval_active(Some(100), 159, minute));
        assert!(!write_interval_active(Some(100), 160, minute));
    }

    #[test]
    fn backoff_counts_on_only_for_the_same_backend_and_kind() {
        let first = next_failure_backoff(None, BackendKind::Ddc, FailureKind::Transient, 0);
        let again = |backend, kind| {
            next_failure_backoff(Some(&first), backend, kind, 0).consecutive_failures
        };
        assert_eq!(again(BackendKind::Ddc, FailureKind::Transient), 2);
        assert_eq!(again(BackendKind::Ddc, FailureKind::Persistent), 1);
        assert_eq!(again(BackendKind::Backlight, FailureKind::Transient), 1);
    }

    #[test]
    fn saving_repairs_a_backoff_that_counts_nothing() {
        let backoff_after_save = |until| {
            let mut state = RuntimeState::default();
            let monitor = state.monitor_mut("desk");
            monitor.last_applied_percent = Some(40);
            monitor.backoff = Some(FailureBackoffState {
                backend: BackendKind::Ddc,
                failure_kind: FailureKind::Transient,
                consecutive_failures: 0,
                suppress_until_epoch_s: until,
            });
            state.normalized().monitors["desk"]
                .backoff
                .as_ref()
                .map(|backoff| backoff.consecutive_failures)
        };
        assert_eq!(backoff_after_save(Some(5)), Some(1));
        assert_eq!(backoff_after_save(None), None);
    }
}
