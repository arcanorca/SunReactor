//! Wall-clock step detection and normalization of in-memory windows.
//!
//! Holds, write-budget events, backoff and minimum intervals are stored as
//! epoch seconds. A wall clock that steps (NTP, manual change, resume) would
//! freeze or prematurely end those windows. The daemon compares wall-clock
//! progress against a suspend-aware monotonic clock (`CLOCK_BOOTTIME`) and,
//! when they disagree by more than [`CLOCK_JUMP_THRESHOLD_MS`], shifts every
//! in-memory window by the jump so each keeps its real remaining length.
//! Timestamps still in the future beyond the skew tolerance afterwards are
//! clamped to "now" (see `RuntimeState::clamp_future_timestamps`).

use crate::apply;
use crate::runtime::orchestrator::DaemonRuntime;
use crate::state;
use chrono::Utc;
use std::collections::BTreeMap;
use std::time::Instant;

use crate::apply::ExternalHold;
use crate::state::CLOCK_SKEW_TOLERANCE_S;

/// Wall-vs-monotonic disagreement that counts as a clock step.
pub(super) const CLOCK_JUMP_THRESHOLD_MS: i64 = 60_000;

#[cfg(test)]
thread_local! {
    /// Virtual monotonic clock of the scenario simulator.
    pub(crate) static TEST_INSTANT: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
}

/// `Instant::now()`, virtual under the scenario simulator.
pub(super) fn instant_now() -> Instant {
    #[cfg(test)]
    if let Some(now) = TEST_INSTANT.with(std::cell::Cell::get) {
        return now;
    }
    Instant::now()
}

/// Milliseconds on a monotonic clock that keeps counting through suspend.
#[cfg(target_os = "linux")]
pub(super) fn boottime_ms() -> i64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `ts` is a valid, exclusively borrowed timespec.
    let rc = unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &raw mut ts) };
    if rc != 0 {
        return fallback_monotonic_ms();
    }
    ts.tv_sec * 1000 + ts.tv_nsec / 1_000_000
}

#[cfg(not(target_os = "linux"))]
pub(super) fn boottime_ms() -> i64 {
    fallback_monotonic_ms()
}

fn fallback_monotonic_ms() -> i64 {
    use std::sync::OnceLock;
    static BASE: OnceLock<Instant> = OnceLock::new();
    BASE.get_or_init(Instant::now).elapsed().as_millis() as i64
}

#[derive(Debug, Clone, Copy)]
pub(super) struct ClockWatch {
    last_wall_ms: i64,
    last_mono_ms: i64,
}

impl ClockWatch {
    pub(super) fn new(wall_ms: i64, mono_ms: i64) -> Self {
        Self {
            last_wall_ms: wall_ms,
            last_mono_ms: mono_ms,
        }
    }

    /// Returns the wall-clock jump in whole seconds (positive: the clock
    /// stepped forward) when it exceeds [`CLOCK_JUMP_THRESHOLD_MS`].
    pub(super) fn observe(&mut self, wall_ms: i64, mono_ms: i64) -> Option<i64> {
        let wall_delta = wall_ms - self.last_wall_ms;
        let mono_delta = mono_ms - self.last_mono_ms;
        self.last_wall_ms = wall_ms;
        self.last_mono_ms = mono_ms;
        let jump = wall_delta - mono_delta;
        (jump.abs() > CLOCK_JUMP_THRESHOLD_MS).then_some(jump / 1000)
    }
}

/// Shifts holds by a wall-clock jump.
pub(super) fn shift_holds(holds: &mut BTreeMap<String, ExternalHold>, delta_s: i64) {
    let shift = |value: u64| {
        if delta_s >= 0 {
            value.saturating_add(delta_s.unsigned_abs())
        } else {
            value.saturating_sub(delta_s.unsigned_abs())
        }
    };
    for hold in holds.values_mut() {
        hold.since_epoch_s = shift(hold.since_epoch_s);
        hold.until_epoch_s = shift(hold.until_epoch_s);
    }
}

/// Clamps implausible holds: a start in the future counts as now, and an end
/// further away than the configured hold (plus skew) is cut to `now + hold`.
/// Returns how many holds were changed.
pub(super) fn clamp_holds(
    holds: &mut BTreeMap<String, ExternalHold>,
    now_epoch_s: u64,
    max_hold_s: u64,
) -> usize {
    let limit = now_epoch_s.saturating_add(CLOCK_SKEW_TOLERANCE_S);
    let max_until = limit.saturating_add(max_hold_s);
    let mut changed = 0;
    for hold in holds.values_mut() {
        let mut touched = false;
        if hold.since_epoch_s > limit {
            hold.since_epoch_s = now_epoch_s;
            touched = true;
        }
        if hold.until_epoch_s > max_until {
            hold.until_epoch_s = now_epoch_s.saturating_add(max_hold_s);
            touched = true;
        }
        changed += usize::from(touched);
    }
    changed
}

impl DaemonRuntime {
    /// Detects a wall-clock step (wall vs `CLOCK_BOOTTIME` progress) and moves
    /// every in-memory window by it so holds, budget events and backoff keep
    /// their real remaining length.
    pub(super) fn observe_clock(&mut self) {
        self.observe_clock_at(
            Utc::now().timestamp_millis(),
            crate::runtime::clock::boottime_ms(),
        );
    }

    pub(super) fn observe_clock_at(&mut self, wall_ms: i64, monotonic_ms: i64) {
        let Some(jump_s) = self.clock_watch.observe(wall_ms, monotonic_ms) else {
            return;
        };
        tracing::warn!(jump_s, "wall_clock_jump_detected; windows_shifted");
        self.state.shift_window_timestamps(jump_s);
        crate::runtime::clock::shift_holds(&mut self.external_holds, jump_s);
        self.state.health.shift_windows(jump_s);
        if let Some(until) = self.recovery_until_epoch_s.as_mut() {
            *until = if jump_s >= 0 {
                until.saturating_add(jump_s.unsigned_abs())
            } else {
                until.saturating_sub(jump_s.unsigned_abs())
            };
        }
        self.clock_warned = false;
    }

    /// Safety net for any stored timestamp still in the future (beyond the
    /// skew tolerance) at `now_epoch_s`: it is treated as "now" so writes can
    /// never be frozen by a stepped clock. Logs once per episode.
    pub(super) fn clamp_future_windows(&mut self, now_epoch_s: u64) {
        let max_hold_s = self.max_hold_seconds();
        let mut clamped = self.state.clamp_future_timestamps(now_epoch_s);
        clamped +=
            crate::runtime::clock::clamp_holds(&mut self.external_holds, now_epoch_s, max_hold_s);
        clamped += self.state.health.clamp_future_windows(now_epoch_s);
        if let Some(until) = self.recovery_until_epoch_s {
            let max_until = now_epoch_s
                .saturating_add(state::CLOCK_SKEW_TOLERANCE_S)
                .saturating_add(apply::RECOVERY_WINDOW_SECONDS);
            if until > max_until {
                self.recovery_until_epoch_s =
                    Some(now_epoch_s.saturating_add(apply::RECOVERY_WINDOW_SECONDS));
                clamped += 1;
            }
        }
        if clamped > 0 {
            if !self.clock_warned {
                tracing::warn!(
                    clamped,
                    "future_timestamps_clamped; wall clock stepped back"
                );
                self.clock_warned = true;
            }
        } else {
            self.clock_warned = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_os = "linux")]
    use crate::apply;

    fn hold(since: u64, until: u64) -> ExternalHold {
        ExternalHold {
            since_epoch_s: since,
            until_epoch_s: until,
            observed_percent: 40,
        }
    }

    #[test]
    fn steady_clock_reports_no_jump() {
        let mut watch = ClockWatch::new(1_000_000, 5_000);
        assert_eq!(watch.observe(1_016_000, 21_000), None);
        assert_eq!(watch.observe(1_076_000, 81_000), None);
    }

    #[test]
    fn backward_step_of_three_hours_is_detected() {
        let mut watch = ClockWatch::new(100_000_000, 5_000);
        let jump = watch.observe(100_000_000 - 3 * 3_600_000 + 15_000, 20_000);
        assert_eq!(jump, Some(-3 * 3_600));
    }

    #[test]
    fn forward_step_is_detected() {
        let mut watch = ClockWatch::new(0, 0);
        assert_eq!(watch.observe(2 * 3_600_000 + 10_000, 10_000), Some(7_200));
    }

    #[test]
    fn shift_keeps_the_remaining_window_length() {
        let mut holds = BTreeMap::from([(String::from("a"), hold(1_000, 4_600))]);
        shift_holds(&mut holds, -10_800);
        assert_eq!(holds["a"].since_epoch_s, 0);
        assert_eq!(holds["a"].until_epoch_s, 0);
        let mut holds = BTreeMap::from([(String::from("a"), hold(20_000, 23_600))]);
        shift_holds(&mut holds, -10_800);
        assert_eq!(holds["a"].until_epoch_s - holds["a"].since_epoch_s, 3_600);
        shift_holds(&mut holds, 7_200);
        assert_eq!(holds["a"].since_epoch_s, 16_400);
    }

    #[test]
    fn clamp_cuts_future_holds_and_leaves_plausible_ones() {
        let now = 100_000;
        let mut holds = BTreeMap::from([
            (
                String::from("bad"),
                hold(now + 10_800, now + 10_800 + 3_600),
            ),
            (String::from("ok"), hold(now - 60, now + 1_800)),
        ]);
        assert_eq!(clamp_holds(&mut holds, now, 3_600), 1);
        assert_eq!(holds["bad"].since_epoch_s, now);
        assert_eq!(holds["bad"].until_epoch_s, now + 3_600);
        assert_eq!(holds["ok"], hold(now - 60, now + 1_800));
    }

    /// `/proc/uptime` is the same clock, in seconds.
    #[test]
    #[cfg(target_os = "linux")]
    fn the_boot_clock_counts_milliseconds_since_boot() {
        let uptime = std::fs::read_to_string("/proc/uptime").expect("uptime");
        let now = boottime_ms();
        let seconds: f64 = uptime
            .split_whitespace()
            .next()
            .expect("field")
            .parse()
            .expect("number");
        let drift = now - (seconds * 1000.0) as i64;
        assert!((0..5_000).contains(&drift), "{drift}");
    }

    #[test]
    fn only_more_than_the_threshold_is_a_jump_and_a_hold_at_the_limit_stays() {
        let mut watch = ClockWatch::new(0, 0);
        assert_eq!(watch.observe(CLOCK_JUMP_THRESHOLD_MS, 0), None);
        let now = 100_000;
        let limit = now + CLOCK_SKEW_TOLERANCE_S;
        let mut holds = BTreeMap::from([(String::from("a"), hold(limit, limit + 3_600))]);
        assert_eq!(clamp_holds(&mut holds, now, 3_600), 0);
    }

    #[test]
    fn the_fallback_clock_runs() {
        let first = fallback_monotonic_ms();
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert!(fallback_monotonic_ms() >= first + 20);
    }

    #[cfg(target_os = "linux")]
    fn runtime() -> (crate::runtime::orchestrator::tests::TempDir, DaemonRuntime) {
        let temp = crate::runtime::orchestrator::tests::TempDir::new();
        let runtime = crate::runtime::orchestrator::tests::ddc_runtime(
            temp.path().join("state.json"),
            temp.path().join("s.sock"),
        );
        (temp, runtime)
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_jump_moves_the_recovery_window_with_the_clock() {
        let (_temp, mut runtime) = runtime();
        for (wall_ms, expected) in [(7_200_000, 17_200), (-7_200_000, 2_800)] {
            runtime.clock_watch = ClockWatch::new(0, 0);
            runtime.recovery_until_epoch_s = Some(10_000);
            runtime.clock_warned = true;
            runtime.observe_clock_at(wall_ms, 0);
            assert_eq!(runtime.recovery_until_epoch_s, Some(expected));
            assert!(!runtime.clock_warned);
        }
        // The real clocks are years past this watch.
        runtime.clock_watch = ClockWatch::new(0, 0);
        runtime.recovery_until_epoch_s = Some(10_000);
        runtime.observe_clock();
        assert!(runtime.recovery_until_epoch_s > Some(1_700_000_000));
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn whatever_is_left_in_the_future_is_cut_and_warned_about_once() {
        let (_temp, mut runtime) = runtime();
        let now = 100_000;
        let edge = now + CLOCK_SKEW_TOLERANCE_S + apply::RECOVERY_WINDOW_SECONDS;
        runtime.recovery_until_epoch_s = Some(edge);
        runtime.clamp_future_windows(now);
        assert_eq!(runtime.recovery_until_epoch_s, Some(edge));
        assert!(!runtime.clock_warned);

        runtime.recovery_until_epoch_s = Some(edge + 1);
        runtime.clamp_future_windows(now);
        assert_eq!(
            runtime.recovery_until_epoch_s,
            Some(now + apply::RECOVERY_WINDOW_SECONDS)
        );
        assert!(runtime.clock_warned);

        runtime.clock_warned = false;
        runtime
            .external_holds
            .insert(String::from("desk"), hold(now + 10_000, now + 20_000));
        runtime.clamp_future_windows(now);
        assert!(runtime.clock_warned);
        runtime.clamp_future_windows(now);
        assert!(!runtime.clock_warned, "the episode is over");
    }
}
