use crate::config::MonitorConfig;
use crate::platform::{DisplayEventSources, DisplayRecoveryReason};
use crate::runtime::fade;
use crate::runtime::logging::AcceptLog;
use crate::runtime::presence::Session;
use crate::runtime::returning::{Absence, Settling};
use chrono::{DateTime, Utc};
use std::collections::{BTreeMap, BTreeSet};

use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::apply::{self, ApplySummary};
use crate::backends::{ProcessRunner, RealProcessRunner};
use crate::config::ConfigError;
use crate::ipc::{self, ControlSocket};
use crate::paths::PathError;
use crate::policy::{PolicyError, PolicyOutput};
use crate::runtime::capabilities::{CapabilityRefreshPublication, CapabilityRefreshState};
use crate::runtime::runtime_config::RuntimeConfig;
use crate::runtime::topology::{CapabilitySnapshot, ReconcileAction};
use crate::runtime::wake::{ProbeOutcome, ProbeSchedule, WakeReason};
use crate::runtime::weather_refresh::WeatherRefreshState;
use crate::solar::{SolarError, SolarSample};
use crate::state::{self, RuntimeState, StateError};
use crate::weather;

#[derive(Debug, thiserror::Error)]
pub enum RuntimeError {
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error(transparent)]
    Ipc(#[from] ipc::IpcError),
    #[error(transparent)]
    Paths(#[from] PathError),
    #[error(transparent)]
    Policy(#[from] PolicyError),
    #[error(transparent)]
    Solar(#[from] SolarError),
    #[error(transparent)]
    State(#[from] StateError),
    #[error("failed to access {}: {}", path.display(), source)]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

#[derive(Debug)]
pub struct DaemonRuntime {
    pub(super) config: RuntimeConfig,
    pub socket: ControlSocket,
    pub state_path: PathBuf,
    pub state: RuntimeState,
    pub weather_refresh: WeatherRefreshState,
    /// What was wrong with the config file at start, until a reload succeeds.
    pub(super) config_problem: Option<crate::config::LoadProblem>,
    pub(super) log_level_handle: Option<crate::runtime::logging::LogLevelHandle>,
    pub persisted_state_snapshot: RuntimeState,
    pub last_solar_elevation: Option<f64>,
    pub fade_engine: fade::FadeEngine,
    /// Ownership holds for monitors changed by another controller. Mirrored
    /// into `state.external_holds` on every persist and restored (after
    /// plausibility checks) at bootstrap, so a restart keeps respecting a
    /// manual change.
    pub(super) external_holds: BTreeMap<String, apply::ExternalHold>,
    /// The value the desktop announced for each hold it opened: it has it.
    #[cfg(any(target_os = "linux", test))]
    pub(super) desktop_holds: BTreeMap<String, u8>,
    /// Shared recovery window opened by lifecycle/topology signals.
    pub(super) recovery_until_epoch_s: Option<u64>,
    /// Monitors that failed their last probe read; one that answers again is
    /// treated as reconnected (see the wake probe).
    pub(super) unreachable_monitors: BTreeSet<String>,
    pub weather_engine: weather::WeatherEngine,
    /// Ephemeral capability observation from the last reconciliation.
    /// Not persisted; kept separate from user config.
    pub last_capabilities: Option<CapabilitySnapshot>,
    pub(super) capability_refresh: CapabilityRefreshState,
    /// Since when each missed, connected display has been silent in front of
    /// the user.
    pub(super) silent_since: BTreeMap<String, Instant>,
    /// The configured monitors with the remembered connector filled in, while
    /// a look-alike makes one necessary. Read through `live_monitors!`; the
    /// configuration itself is never changed.
    pub(super) adopted_monitors: Option<Vec<MonitorConfig>>,
    pub(super) probe_schedule: ProbeSchedule,
    pub(super) display_events: Option<DisplayEventSources>,
    /// Last `day_curve` answer. The curve only changes with the local date,
    /// the policy config and the weather multiplier, so repeated widget
    /// requests are served from memory instead of re-running the policy.
    pub(super) day_curve_cache: Option<(String, crate::ipc::DayCurveResponse)>,
    /// Single-instance lock taken before any state is touched; handed to the
    /// listener when the loop starts.
    #[cfg(target_os = "linux")]
    pub(super) instance_lock: Option<ipc::InstanceLock>,
    pub(super) last_deferred_kick: Option<Instant>,
    /// What logind last said about the seat.
    pub(super) accept_log: AcceptLog,
    pub(super) session: Session,
    /// When the seat was first looked at since the daemon started.
    pub(super) seat_known_since: Option<Instant>,
    /// Set while the user is idle or the desktop has the display.
    pub(super) absence: Option<Absence>,
    pub(super) settling: Option<Settling>,
    /// Until then the user is just back from being idle: a brightening
    /// correction fades instead of jumping.
    pub(super) returned_until: Option<Instant>,
    pub(super) clock_watch: crate::runtime::clock::ClockWatch,
    /// True while a clamp has already been logged for the current episode.
    pub(super) clock_warned: bool,
    pub(super) pending_apply: bool,
    pub(super) pending_apply_force: bool,
    pub(super) pending_apply_clear_backoff: bool,
}

#[derive(Debug, Clone)]
pub struct TickReport {
    pub now_utc: DateTime<Utc>,
    pub solar: SolarSample,
    pub policy: PolicyOutput,
    pub apply_summary: ApplySummary,
    pub tick_duration: Duration,
    pub monitors_evaluated: usize,
    pub suspended: bool,
    pub manual_override_active: bool,
    pub weather_modifier_applied: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IpcOutcome {
    pub tick_attempted: bool,
    pub config_reloaded: bool,
}

impl DaemonRuntime {
    pub fn run_once(&mut self) -> Result<TickReport, RuntimeError> {
        self.run_once_at_with_runner(Utc::now(), &RealProcessRunner, false)
    }

    pub(super) fn mark_pending_apply(&mut self, force: bool, clear_backoff: bool) {
        self.pending_apply = true;
        self.pending_apply_force |= force;
        self.pending_apply_clear_backoff |= clear_backoff;
    }

    pub(super) fn take_pending_apply(&mut self) -> Option<(bool, bool)> {
        if !self.pending_apply {
            return None;
        }
        self.pending_apply = false;
        Some((
            std::mem::take(&mut self.pending_apply_force),
            std::mem::take(&mut self.pending_apply_clear_backoff),
        ))
    }

    pub(super) fn has_pending_apply(&self) -> bool {
        self.pending_apply
    }

    pub(super) fn open_recovery_window(&mut self, now_epoch_s: u64) {
        let until = now_epoch_s.saturating_add(apply::RECOVERY_WINDOW_SECONDS);
        self.recovery_until_epoch_s = Some(
            self.recovery_until_epoch_s
                .map_or(until, |current| current.max(until)),
        );
    }

    /// Forgets the "another controller is fighting this monitor" verdict for
    /// every configured monitor (config reload, resume, clear-override).
    pub(super) fn clear_all_contested(&mut self) {
        for monitor in &self.config.monitors {
            self.state.health.clear_contested(&monitor.logical_id);
        }
    }

    /// Perform one complete capability observation before a one-shot apply.
    /// A one-shot invocation has no daemon loop available to perform the
    /// normal asynchronous observation/reconciliation handshake.
    pub fn refresh_capabilities(&mut self) {
        let report = crate::discovery::discover_with_runner(
            &RealProcessRunner,
            std::path::Path::new("/sys/class/backlight"),
        );
        self.fade_engine.cancel_all();
        self.last_capabilities = Some(CapabilitySnapshot::from_discovery(&report));
        self.settle_connectors();
    }

    /// Force-apply variant: bypasses throttles so brightness changes
    /// are applied immediately to the physical monitor.
    pub fn run_once_forced(&mut self) -> Result<TickReport, RuntimeError> {
        self.run_once_at_with_runner(Utc::now(), &RealProcessRunner, true)
    }

    pub(super) fn prepare_apply_resync(&mut self, clear_backoff: bool) {
        for (logical_id, monitor) in &mut self.state.monitors {
            // A held monitor keeps what the hold replaced, so that a restore
            // of exactly that value can end the hold.
            if !self.external_holds.contains_key(logical_id) {
                monitor.drop_baseline();
            }
            if clear_backoff {
                monitor.backoff = None;
            }
        }
    }

    pub(super) fn run_resync_at_with_runner<R: ProcessRunner + Sync>(
        &mut self,
        now_utc: DateTime<Utc>,
        runner: &R,
        clear_backoff: bool,
    ) -> Result<TickReport, RuntimeError> {
        self.prepare_apply_resync(clear_backoff);
        self.run_once_at_with_runner(now_utc, runner, true)
    }

    /// The resync nobody asked for (daemon start, a time jump after resume).
    /// Behind a lock screen or without input it is an ordinary scheduled write,
    /// which leaves a taken or dimmed monitor alone; behind a lock the
    /// baselines still go, so the first write after it is not skipped.
    pub(super) fn run_unasked_resync_at_with_runner<R: ProcessRunner + Sync>(
        &mut self,
        now_utc: DateTime<Utc>,
        runner: &R,
        clear_backoff: bool,
    ) -> Result<TickReport, RuntimeError> {
        let presence = self.presence();
        if !(presence.taken || presence.away) {
            return self.run_resync_at_with_runner(now_utc, runner, clear_backoff);
        }
        if presence.taken {
            self.prepare_apply_resync(clear_backoff);
        }
        self.run_once_at_with_runner(now_utc, runner, false)
    }

    /// Starts at most one bounded capability observation away from the control
    /// loop. Only the completed snapshot is published back to the runtime.
    pub(crate) fn begin_capability_refresh_with_runner<R>(&mut self, runner: R)
    where
        R: ProcessRunner + Send + Sync + 'static,
    {
        self.capability_refresh.begin_with_runner(runner);
    }

    /// Remembers where each display without a configured connector is, and
    /// keeps following it there while a look-alike is around. With nothing
    /// remembered the entry stays ambiguous and nothing is written.
    ///
    /// Two displays are seen by the kernel's EDIDs as well as by ddcutil, so
    /// one that is merely off or silent still counts, and once a pair was seen
    /// the remembered connector is not moved by whichever of them is alone.
    pub(super) fn settle_connectors(&mut self) {
        self.adopted_monitors = None;
        let Some(observed) = self.last_capabilities.as_mut() else {
            return;
        };
        observed.look_alikes.clear();
        for (index, monitor) in self.config.monitors.iter().enumerate() {
            if monitor.backend != crate::backends::BackendKind::Ddc
                || monitor.selector.connector.is_some()
            {
                continue;
            }
            let answering: BTreeSet<String> =
                crate::backends::ddc::addressed_displays(&monitor.selector, &observed.ddc_present)
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|display| display.backend_viable)
                    .filter_map(|display| display.connector.clone())
                    .collect();
            let mut connected = crate::backends::ddc::edid_connectors(&monitor.selector);
            connected.extend(answering.iter().cloned());
            if connected.is_empty() {
                continue;
            }
            let id = &monitor.logical_id;
            let state = self.state.monitor_mut(id);
            if connected.len() == 1 {
                if !state.look_alike_seen && answering.len() == 1 {
                    state.connector = answering.into_iter().next();
                }
                continue;
            }
            state.look_alike_seen = true;
            match &state.connector {
                Some(remembered) if connected.contains(remembered) => {
                    self.adopted_monitors
                        .get_or_insert_with(|| self.config.monitors.clone())[index]
                        .selector
                        .connector = Some(remembered.clone());
                }
                _ => {
                    observed.look_alikes.insert(id.clone());
                }
            }
        }
    }

    /// The enabled monitors the last observation missed, though nothing says
    /// they are unplugged.
    pub(super) fn missing_monitors(&self) -> BTreeSet<String> {
        let Some(observed) = self.last_capabilities.as_ref() else {
            return BTreeSet::new();
        };
        crate::runtime::topology::reconcile(live_monitors!(self), observed)
            .into_iter()
            .zip(live_monitors!(self))
            .filter(|(action, monitor)| {
                monitor.enabled
                    && *action == ReconcileAction::TemporarilyUnavailable
                    && crate::apply::connection(monitor) != Some(false)
            })
            .map(|(_, monitor)| monitor.logical_id.clone())
            .collect()
    }

    /// The configured monitors the last observation found and may drive.
    pub(super) fn present_monitors(&self) -> Vec<String> {
        let Some(observed) = self.last_capabilities.as_ref() else {
            return Vec::new();
        };
        crate::runtime::topology::reconcile(live_monitors!(self), observed)
            .into_iter()
            .zip(&self.config.monitors)
            .filter(|(action, _)| action.allowed_to_apply())
            .map(|(_, monitor)| monitor.logical_id.clone())
            .collect()
    }

    pub(super) fn worked_before(&self, logical_id: &str) -> bool {
        self.state
            .monitor(logical_id)
            .is_some_and(|state| state.worked || state.last_applied_percent.is_some())
            || self.state.health.has_answered(logical_id)
    }

    /// Times how long each missed display has been silent. Only time with the
    /// user there counts: a sleeping screen is no fault.
    pub(super) fn track_silence(&mut self) {
        let missing = self.missing_monitors();
        self.silent_since.retain(|id, _| missing.contains(id));
        if self.absence.is_none() {
            let now = crate::runtime::clock::instant_now();
            for id in missing {
                self.silent_since.entry(id).or_insert(now);
            }
        }
    }

    /// Remembers that these have worked, so that later silence reads as off.
    pub(super) fn note_worked<'a>(&mut self, ids: impl IntoIterator<Item = &'a String>) {
        for id in ids {
            self.state.monitor_mut(id).worked = true;
        }
    }

    /// A display that answers although the last observation missed it (it was
    /// read too early) is observed again at once, so that ticks drive it.
    fn look_again_for(&mut self, answered: &[String]) {
        if answered.is_empty() {
            return;
        }
        let missing = self.missing_monitors();
        for id in answered.iter().filter(|id| missing.contains(*id)) {
            self.capability_refresh.heard_from_missing(id);
        }
    }

    /// Enabled monitors a wake probe must not touch.
    pub(super) fn unprobed_monitors(&self) -> Vec<String> {
        let Some(observed) = self.last_capabilities.as_ref() else {
            return Vec::new();
        };
        crate::runtime::topology::reconcile(live_monitors!(self), observed)
            .into_iter()
            .zip(&self.config.monitors)
            .filter(|(action, monitor)| {
                !action.allows_probe()
                    || (self.session.locked && *action == ReconcileAction::TemporarilyUnavailable)
                    || crate::apply::connection(monitor) == Some(false)
            })
            .map(|(_, monitor)| monitor.logical_id.clone())
            .collect()
    }

    /// Installs a completed observation. Only monitors whose topology evidence
    /// really changed lose their fade; an unchanged snapshot (the common case)
    /// cancels nothing.
    pub(super) fn apply_published_snapshot(&mut self, snapshot: CapabilitySnapshot) {
        let previous = self.last_capabilities.replace(snapshot);
        self.settle_connectors();
        let Some(snapshot) = self.last_capabilities.as_ref() else {
            return;
        };
        let changed_monitors = previous.as_ref().map_or_else(Vec::new, |previous| {
            crate::runtime::topology::changed_monitors(live_monitors!(self), previous, snapshot)
        });
        let topology_changed = previous
            .as_ref()
            .is_some_and(|previous| previous != snapshot);
        for logical_id in &changed_monitors {
            self.fade_engine.active_fades.remove(logical_id);
        }
        if topology_changed {
            self.open_recovery_window(state::current_epoch_s());
        }
    }

    pub(super) fn publish_completed_capability_snapshot(&mut self) -> Option<bool> {
        match self.capability_refresh.publish_completed() {
            Some(CapabilityRefreshPublication::Published(report)) => {
                self.apply_published_snapshot(CapabilitySnapshot::from_discovery(&report));
                self.finish_observation(&report);
                Some(true)
            }
            Some(
                CapabilityRefreshPublication::Discarded | CapabilityRefreshPublication::Failed,
            ) => Some(false),
            None => None,
        }
    }

    /// Speeds probes up after a wake hint; probes then fix any brightness a
    /// waking monitor or the desktop restored on its own. Hints are optional:
    /// the schedule finds the same wake by itself, just a little later.
    pub(super) fn request_wake_reassert(&mut self, reason: WakeReason) -> bool {
        if matches!(
            reason,
            WakeReason::WaylandIdleResume
                | WakeReason::SystemResume
                | WakeReason::ScreensOn
                | WakeReason::LidOpened
                | WakeReason::SessionActivated
                | WakeReason::DrmHotplug
                | WakeReason::DrmConnectorChange
        ) {
            self.open_recovery_window(state::current_epoch_s());
        }
        if reason == WakeReason::SystemResume {
            // The worker's refresh timer does not run while the system sleeps.
            let _ = self.weather_engine.request_refresh();
        }
        let opened = self
            .probe_schedule
            .signal(reason, crate::runtime::clock::instant_now());
        if opened {
            tracing::info!(reason = ?reason, "probe_fast_window_opened");
        } else {
            tracing::debug!(reason = ?reason, "probe_fast_window_extended");
        }
        opened
    }

    pub(super) fn handle_display_event(&mut self, reason: DisplayRecoveryReason) {
        self.fade_engine.cancel_all();
        // Hotplug and resume are the events that justify a fresh `ddcutil
        // detect`; ordinary ticks never do.
        self.capability_refresh.restart_gaps();
        let wake_reason = match reason {
            DisplayRecoveryReason::DrmHotplug => WakeReason::DrmHotplug,
            DisplayRecoveryReason::DrmConnectorChange => WakeReason::DrmConnectorChange,
            DisplayRecoveryReason::Resume => WakeReason::SystemResume,
        };
        if self.request_wake_reassert(wake_reason) {
            // A capability observation that started before the change may
            // describe the old topology; make sure it is not published.
            self.capability_refresh.invalidate();
        }
    }

    /// One probe: read every monitor that can be read cheaply and correct any
    /// whose brightness differs from its target. The outcome drives the next
    /// probe time, so a sleeping monitor is polled until it answers.
    pub(super) fn run_wake_probe<R: ProcessRunner>(
        &mut self,
        now_utc: DateTime<Utc>,
        runner: &R,
    ) -> ProbeOutcome {
        // Not while steps are being written. A fade parked for the write budget
        // writes nothing for minutes, and the monitors are watched meanwhile.
        if self
            .fade_engine
            .is_stepping(now_utc.timestamp().max(0) as u64)
        {
            return ProbeOutcome::default();
        }
        let computed = match self
            .collect_tick_inputs(now_utc)
            .and_then(|inputs| self.compute_tick_policy(inputs))
        {
            Ok(computed) => computed,
            Err(error) => {
                tracing::debug!(error = %error, "wake_probe_policy_unavailable");
                return ProbeOutcome::default();
            }
        };
        if computed.suspended {
            return ProbeOutcome::default();
        }
        let settings = self.force_apply_settings();
        let excluded = self.unprobed_monitors();
        let summary = apply::probe_and_correct_with_external_state(
            &apply::ProbeInputs {
                monitors: live_monitors!(self),
                policy: &computed.policy,
                now_epoch_s: computed.inputs.now_epoch_s,
                dry_run: settings.dry_run,
                external_change_hold: settings.external_change_hold,
                recovery_until_epoch_s: self.recovery_until_epoch_s,
                presence: self.presence(),
                smooth_transition: self.fades_corrections(),
                excluded: &excluded,
            },
            apply::ProbeSinks {
                state: &mut self.state,
                external_holds: Some(&mut self.external_holds),
                fade_engine: Some(&mut self.fade_engine),
                unreachable_monitors: Some(&mut self.unreachable_monitors),
            },
            |monitor| crate::apply::dispatch::probe_monitor_percent(runner, monitor, &settings),
            |monitor, target, percent| {
                crate::apply::dispatch::apply_monitor_target(
                    runner, monitor, target, percent, &settings,
                )
            },
        );
        tracing::debug!(
            probe = self.probe_schedule.probes(),
            answered = summary.answered,
            unreachable = summary.unreachable,
            corrected = summary.corrected,
            failed = summary.failed,
            "probe_completed"
        );
        self.note_silent_while_away(&summary.silent);
        self.look_again_for(&summary.heard);
        self.note_worked(&summary.heard);
        self.track_silence();
        // A probe can open or release a hold without correcting anything.
        let _ = self.persist_state_if_changed();
        ProbeOutcome {
            answered: summary.answered,
            unreachable: summary.unreachable,
            corrected: summary.corrected,
        }
    }
}

pub(super) fn skipped_apply_summary(monitors: usize, _reason: &str) -> ApplySummary {
    ApplySummary {
        attempted: 0,
        skipped: monitors,
        succeeded: 0,
        failed: 0,
        backoff_skips: 0,
        transient_failures: 0,
        persistent_failures: 0,
        records: Vec::new(),
    }
}

#[cfg(test)]
pub(crate) mod tests;
