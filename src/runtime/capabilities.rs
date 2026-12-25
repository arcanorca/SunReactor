use std::collections::BTreeSet;
#[cfg(not(all(target_os = "windows", not(test))))]
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use crate::backends::ProcessRunner;
use crate::discovery::DiscoveryReport;

/// Slow safety net: a full `ddcutil detect` + capabilities pass is heavy bus
/// traffic, so without any event (hotplug, resume, reload, explicit request)
/// the topology is only re-observed this often.
pub(super) const CAPABILITY_SAFETY_REFRESH_INTERVAL: Duration = Duration::from_mins(30);
/// Minimum gap between two observation starts, so event bursts coalesce.
pub(super) const CAPABILITY_REFRESH_MIN_GAP: Duration = Duration::from_secs(10);
/// Re-observation while display access is missing, so a fix applies by itself.
pub(super) const ACCESS_RETRY_INTERVAL: Duration = Duration::from_secs(30);
/// Re-observation while no display has been set up at all.
pub(super) const UNCONFIGURED_RETRY_INTERVAL: Duration = Duration::from_mins(5);

/// Gaps between looks at a connected display that does not answer; the last one
/// repeats.
const MISSING_RETRY: [Duration; 5] = [
    Duration::from_secs(10),
    Duration::from_secs(30),
    Duration::from_mins(1),
    Duration::from_mins(2),
    Duration::from_mins(5),
];

/// Only after this long without a miss do the gaps start over: a monitor in
/// standby is found and missed by turns.
const MISSES_FORGOTTEN: Duration = Duration::from_mins(10);

#[derive(Debug)]
enum CapabilityRefreshResult {
    Completed {
        generation: u64,
        report: Box<DiscoveryReport>,
    },
    Failed,
}

#[derive(Debug)]
pub(super) enum CapabilityRefreshPublication {
    Published(Box<DiscoveryReport>),
    Discarded,
    Failed,
}

/// Bounded asynchronous capability observation for the daemon control loop.
#[derive(Debug)]
pub(super) struct CapabilityRefreshState {
    tx: mpsc::SyncSender<CapabilityRefreshResult>,
    rx: mpsc::Receiver<CapabilityRefreshResult>,
    active: Arc<AtomicBool>,
    pending: bool,
    handle: Option<std::thread::JoinHandle<()>>,
    generation: Arc<AtomicU64>,
    /// An event asked for a fresh observation (hotplug, resume, reload, ...).
    requested: bool,
    last_started: Option<Instant>,
    /// Shorter safety net while something is known to be missing.
    retry: Option<Duration>,
    /// Observations in a row that missed a connected display.
    misses: usize,
    last_missed: Option<Instant>,
    /// Missing displays that have answered a read and been asked about.
    heard: BTreeSet<String>,
}

impl Default for CapabilityRefreshState {
    fn default() -> Self {
        let (tx, rx) = mpsc::sync_channel(1);
        Self {
            tx,
            rx,
            active: Arc::new(AtomicBool::new(false)),
            pending: false,
            handle: None,
            generation: Arc::new(AtomicU64::new(0)),
            requested: false,
            last_started: None,
            retry: None,
            misses: 0,
            last_missed: None,
            heard: BTreeSet::new(),
        }
    }
}

impl CapabilityRefreshState {
    pub(super) fn begin_with_runner<R>(&mut self, runner: R)
    where
        R: ProcessRunner + Send + Sync + 'static,
    {
        if self.active.load(Ordering::Acquire) {
            return;
        }
        let generation = self
            .generation
            .fetch_add(1, Ordering::AcqRel)
            .saturating_add(1);

        if let Some(handle) = self.handle.take() {
            if !handle.is_finished() {
                self.handle = Some(handle);
                return;
            }
            let _ = handle.join();
        }

        if self
            .active
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }

        let sender = self.tx.clone();
        let active = Arc::clone(&self.active);
        self.handle = Some(std::thread::spawn(move || {
            let _active_guard = CapabilityRefreshGuard(active);
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                #[cfg(all(target_os = "windows", not(test)))]
                let report = {
                    let _ = &runner;
                    crate::discovery::windows_discover_report()
                };
                #[cfg(not(all(target_os = "windows", not(test))))]
                let report = crate::discovery::discover_with_runner(
                    &runner,
                    Path::new("/sys/class/backlight"),
                );
                CapabilityRefreshResult::Completed {
                    generation,
                    report: Box::new(report),
                }
            }))
            .unwrap_or(CapabilityRefreshResult::Failed);
            let _ = sender.try_send(result);
        }));
    }

    pub(super) fn publish_completed(&mut self) -> Option<CapabilityRefreshPublication> {
        match self.rx.try_recv() {
            Ok(CapabilityRefreshResult::Completed { generation, report }) => {
                if generation == self.generation.load(Ordering::Acquire) {
                    Some(CapabilityRefreshPublication::Published(report))
                } else {
                    tracing::warn!(generation, "capability_refresh_superseded");
                    Some(CapabilityRefreshPublication::Discarded)
                }
            }
            Ok(CapabilityRefreshResult::Failed) => Some(CapabilityRefreshPublication::Failed),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(CapabilityRefreshPublication::Failed),
        }
    }

    /// Asks for a fresh observation; honoured by [`Self::due`].
    pub(super) fn request(&mut self) {
        self.requested = true;
    }

    /// Whether a new observation should start now: the very first one (no
    /// snapshot yet), an explicit request, or the slow safety net. Never while
    /// one is in flight, and never closer than the minimum gap.
    pub(super) fn due(&self, now: Instant, has_snapshot: bool) -> bool {
        if self.pending || self.active.load(Ordering::Acquire) {
            return false;
        }
        let Some(started) = self.last_started else {
            return true;
        };
        let since = now.saturating_duration_since(started);
        if since < CAPABILITY_REFRESH_MIN_GAP {
            return false;
        }
        !has_snapshot
            || self.requested
            || since >= self.retry.unwrap_or(CAPABILITY_SAFETY_REFRESH_INTERVAL)
    }

    /// When [`Self::due`] next turns true by time alone or by a request made
    /// inside the minimum gap. `None` while an observation is in flight.
    pub(super) fn next_due(&self, has_snapshot: bool) -> Option<Instant> {
        if self.pending || self.active.load(Ordering::Acquire) {
            return None;
        }
        let wait = if !has_snapshot || self.requested {
            CAPABILITY_REFRESH_MIN_GAP
        } else {
            self.retry
                .unwrap_or(CAPABILITY_SAFETY_REFRESH_INTERVAL)
                .max(CAPABILITY_REFRESH_MIN_GAP)
        };
        self.last_started.map(|started| started + wait)
    }

    pub(super) fn set_retry(&mut self, retry: Option<Duration>) {
        self.retry = retry;
    }

    /// Takes in which connected displays the latest observation missed and
    /// returns when to look again for them.
    pub(super) fn note_missing(
        &mut self,
        missing: &BTreeSet<String>,
        now: Instant,
    ) -> Option<Duration> {
        if self
            .last_missed
            .is_some_and(|at| now.saturating_duration_since(at) >= MISSES_FORGOTTEN)
        {
            self.forget_misses();
        }
        if missing.is_empty() {
            return None;
        }
        self.last_missed = Some(now);
        let gap = MISSING_RETRY[self.misses.min(MISSING_RETRY.len() - 1)];
        self.misses += 1;
        Some(gap)
    }

    /// A display the latest observation missed answered a read: look at once,
    /// but only once until the misses are forgotten.
    pub(super) fn heard_from_missing(&mut self, logical_id: &str) {
        if self.heard.insert(logical_id.to_owned()) {
            self.requested = true;
        }
    }

    /// Something changed, or the user asked: the gaps start over.
    pub(super) fn restart_gaps(&mut self) {
        self.forget_misses();
        self.requested = true;
    }

    fn forget_misses(&mut self) {
        self.misses = 0;
        self.last_missed = None;
        self.heard.clear();
    }

    pub(super) fn is_requested(&self) -> bool {
        self.requested
    }

    pub(super) fn note_started(&mut self, now: Instant) {
        self.requested = false;
        self.last_started = Some(now);
    }

    pub(super) fn invalidate(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
    }

    pub(super) fn set_pending(&mut self) {
        self.pending = true;
    }

    pub(super) fn take_pending(&mut self) -> bool {
        std::mem::take(&mut self.pending)
    }

    pub(super) fn is_pending(&self) -> bool {
        self.pending
    }
}

impl Drop for CapabilityRefreshState {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

struct CapabilityRefreshGuard(Arc<AtomicBool>);

impl Drop for CapabilityRefreshGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_observation_is_due_then_only_on_request_or_safety_net() {
        let mut state = CapabilityRefreshState::default();
        let t0 = Instant::now();
        assert!(state.due(t0, false), "startup observation is due");
        state.note_started(t0);

        // Ordinary ticks must not trigger detect again.
        for minutes in [1_u64, 2, 5, 14] {
            assert!(!state.due(t0 + Duration::from_mins(minutes), true));
        }
        // An event does, but not inside the coalescing gap.
        state.request();
        assert!(!state.due(t0 + Duration::from_secs(2), true));
        assert!(state.due(t0 + Duration::from_secs(11), true));
        state.note_started(t0 + Duration::from_secs(11));
        assert!(!state.due(t0 + Duration::from_mins(1), true));
        // Safety net.
        assert!(state.due(
            t0 + Duration::from_secs(11) + CAPABILITY_SAFETY_REFRESH_INTERVAL,
            true
        ));
        // The loop sleeps exactly until then.
        for has_snapshot in [true, false] {
            let at = state.next_due(has_snapshot).expect("scheduled");
            assert!(state.due(at, has_snapshot));
            assert!(!state.due(
                at.checked_sub(Duration::from_millis(1))
                    .expect("after start"),
                has_snapshot
            ));
        }
    }

    #[test]
    fn safety_net_is_at_least_fifteen_minutes() {
        assert!(CAPABILITY_SAFETY_REFRESH_INTERVAL >= Duration::from_mins(15));
    }

    #[test]
    fn nothing_is_due_while_pending() {
        let mut state = CapabilityRefreshState::default();
        state.set_pending();
        state.request();
        assert!(!state.due(Instant::now(), false));
    }

    #[test]
    fn the_next_refresh_is_the_retry_or_the_safety_net_never_sooner_than_the_gap() {
        let mut state = CapabilityRefreshState::default();
        let t0 = Instant::now();
        assert_eq!(state.next_due(true), None, "nothing started yet");
        state.note_started(t0);
        let after = |state: &CapabilityRefreshState, has| state.next_due(has).map(|at| at - t0);
        assert_eq!(after(&state, false), Some(CAPABILITY_REFRESH_MIN_GAP));
        assert_eq!(
            after(&state, true),
            Some(CAPABILITY_SAFETY_REFRESH_INTERVAL)
        );
        state.set_retry(Some(ACCESS_RETRY_INTERVAL));
        assert_eq!(after(&state, true), Some(ACCESS_RETRY_INTERVAL));
        assert!(state.due(t0 + ACCESS_RETRY_INTERVAL, true));
        state.set_retry(Some(Duration::from_secs(1)));
        assert_eq!(after(&state, true), Some(CAPABILITY_REFRESH_MIN_GAP));
        state.request();
        state.set_retry(None);
        assert_eq!(after(&state, true), Some(CAPABILITY_REFRESH_MIN_GAP));

        assert!(!state.is_pending());
        state.set_pending();
        assert!(state.is_pending());
        assert_eq!(state.next_due(true), None, "a result is still to be taken");
        assert!(state.take_pending());
        assert!(!state.take_pending() && !state.is_pending());
    }

    #[test]
    fn a_missing_display_is_looked_at_again_with_growing_gaps() {
        let mut state = CapabilityRefreshState::default();
        let missing = BTreeSet::from([String::from("desk")]);
        let t0 = Instant::now();
        let gaps: Vec<u64> = (0..7)
            .filter_map(|_| state.note_missing(&missing, t0))
            .map(|gap| gap.as_secs())
            .collect();
        assert_eq!(gaps, [10, 30, 60, 120, 300, 300, 300]);

        // Found and missed by turns, as in standby: no new round of gaps, and
        // an answer does not ask for a look each time.
        state.heard_from_missing("desk");
        state.note_started(t0);
        assert_eq!(state.note_missing(&BTreeSet::new(), t0), None);
        state.heard_from_missing("desk");
        assert!(!state.is_requested());
        let again = state.note_missing(&missing, t0 + Duration::from_mins(1));
        assert_eq!(again, Some(Duration::from_mins(5)));

        let first = Some(Duration::from_secs(10));
        let later = t0 + Duration::from_mins(1) + MISSES_FORGOTTEN;
        assert_eq!(state.note_missing(&missing, later), first);
        state.heard_from_missing("desk");
        assert!(state.is_requested());
        state.note_started(later);
        state.note_missing(&missing, later);
        state.restart_gaps();
        assert_eq!(state.note_missing(&missing, later), first, "a hotplug");
    }

    #[test]
    fn a_report_from_before_an_invalidation_is_not_published() {
        let mut state = CapabilityRefreshState::default();
        for (invalidate, published) in [(false, true), (true, false)] {
            let result = CapabilityRefreshResult::Completed {
                generation: state.generation.load(Ordering::Acquire),
                report: Box::new(crate::discovery::discover_with_runner(
                    &crate::backends::testutil::FakeRunner::default(),
                    Path::new("/nonexistent/backlight"),
                )),
            };
            state.tx.send(result).expect("room");
            if invalidate {
                state.invalidate();
            }
            assert_eq!(
                matches!(
                    state.publish_completed(),
                    Some(CapabilityRefreshPublication::Published(_))
                ),
                published
            );
        }
    }

    #[test]
    fn dropping_waits_for_the_running_refresh() {
        let done = Arc::new(AtomicBool::new(false));
        let theirs = Arc::clone(&done);
        let mut state = CapabilityRefreshState::default();
        state.handle = Some(std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            theirs.store(true, Ordering::Release);
        }));
        drop(state);
        assert!(done.load(Ordering::Acquire));
    }
}
