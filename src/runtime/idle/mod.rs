//! What the desktop says about input and screens, the SunReactor idle dim,
//! and the resyncs after start and after a suspend.

#[cfg(target_os = "linux")]
mod command;
#[cfg(target_os = "linux")]
mod swayidle;
#[cfg(target_os = "linux")]
mod watcher;
#[cfg(all(target_os = "linux", feature = "wayland"))]
mod wayland;
#[cfg(target_os = "linux")]
mod xprintidle;

use crate::backends::ProcessRunner;
use crate::runtime::orchestrator::DaemonRuntime;
use crate::runtime::r#loop::LoopCadence;
use chrono::{DateTime, Utc};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
#[cfg(target_os = "linux")]
use watcher::{spawn, IdleWatcher};

const STARTUP_WAKE_SYNC_DELAY: Duration = Duration::from_secs(8);
const FOLLOWUP_WAKE_SYNC_DELAY: Duration = Duration::from_secs(15);
const SUSPEND_DRIFT_THRESHOLD_SECONDS: u64 = 5;
/// The shortest time between two starts of a watcher.
#[cfg(target_os = "linux")]
const RESPAWN_GAP: Duration = Duration::from_mins(1);

/// What the running watcher has learned from the compositor. Both stay false
/// where nothing can tell.
#[derive(Debug, Default)]
pub(super) struct Signals {
    user_idle: AtomicBool,
    /// Every output is powered off (KDE's DPMS report).
    screens_off: AtomicBool,
}

/// A watcher reports here; a change wakes the daemon loop.
#[cfg(all(target_os = "linux", feature = "wayland"))]
impl Signals {
    fn set_user_idle(&self, idle: bool) {
        if self.user_idle.swap(idle, Ordering::AcqRel) != idle {
            crate::runtime::waker::wake_loop();
        }
    }

    fn set_screens_off(&self, off: bool) {
        if self.screens_off.swap(off, Ordering::AcqRel) != off {
            crate::runtime::waker::wake_loop();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IdleSyncAction {
    DelayedSync,
    DriftRecovery { drift_seconds: u64 },
}

pub(super) struct DesktopIdleSync {
    enabled: bool,
    #[cfg(target_os = "linux")]
    watcher: Option<IdleWatcher>,
    signals: Arc<Signals>,
    /// A watcher was dropped or replaced since this was last asked: whatever it
    /// dimmed will never be undone by it.
    watcher_lost: bool,
    delayed_sync_at: Option<Instant>,
    last_tick_utc: DateTime<Utc>,
    #[cfg(target_os = "linux")]
    last_spawn_attempt: Option<Instant>,
    /// When a watcher that is wanted and missing is tried again.
    #[cfg(target_os = "linux")]
    retry_spawn_at: Option<Instant>,
    timeout_minutes: u64,
}

impl DesktopIdleSync {
    pub(super) fn new(enabled: bool, tick_seconds: u64, timeout_minutes: u64) -> Self {
        let signals = Arc::<Signals>::default();
        #[cfg(target_os = "linux")]
        let watcher = first_watcher(
            effective_watcher_timeout(enabled, timeout_minutes),
            &signals,
        );
        Self {
            signals,
            ..Self::new_with_watcher(
                enabled,
                #[cfg(target_os = "linux")]
                watcher,
                tick_seconds,
                timeout_minutes,
            )
        }
    }

    fn new_with_watcher(
        enabled: bool,
        #[cfg(target_os = "linux")] watcher: Option<IdleWatcher>,
        tick_seconds: u64,
        timeout_minutes: u64,
    ) -> Self {
        Self {
            enabled,
            #[cfg(target_os = "linux")]
            watcher,
            signals: Arc::default(),
            watcher_lost: false,
            delayed_sync_at: enabled.then_some(
                Instant::now()
                    .checked_add(STARTUP_WAKE_SYNC_DELAY)
                    .unwrap_or_else(Instant::now),
            ),
            last_tick_utc: Utc::now()
                .checked_sub_signed(chrono::Duration::seconds(tick_seconds as i64))
                .unwrap_or_else(Utc::now),
            #[cfg(target_os = "linux")]
            last_spawn_attempt: enabled.then_some(Instant::now()),
            #[cfg(target_os = "linux")]
            retry_spawn_at: None,
            timeout_minutes,
        }
    }

    /// No watcher and no deadlines: the scenario simulator plays the desktop.
    #[cfg(test)]
    pub(super) fn inert() -> Self {
        Self::new_with_watcher(
            false,
            #[cfg(target_os = "linux")]
            None,
            60,
            0,
        )
    }

    pub(super) fn update_config(&mut self, enabled: bool, timeout_minutes: u64) {
        if self.enabled != enabled || self.timeout_minutes != timeout_minutes {
            self.enabled = enabled;
            self.timeout_minutes = timeout_minutes;
            #[cfg(target_os = "linux")]
            {
                // Respawned by the next `maintain_watcher`.
                self.watcher_lost |= self.watcher.take().is_some();
                self.last_spawn_attempt = None;
            }
        }
    }

    pub(super) fn note_tick_attempt(&mut self, now_utc: DateTime<Utc>) {
        self.last_tick_utc = now_utc;
    }

    #[cfg_attr(not(target_os = "linux"), allow(clippy::unused_self))]
    pub(super) fn maintain_watcher(&mut self) {
        #[cfg(target_os = "linux")]
        {
            let watch_timeout = effective_watcher_timeout(self.enabled, self.timeout_minutes);
            // Wayland always watches for the user going away; other sessions
            // only need a watcher for the configured dim.
            let wayland = cfg!(feature = "wayland")
                && std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
            self.retry_spawn_at = None;
            if watch_timeout == 0 && !wayland {
                self.watcher_lost |= self.watcher.take().is_some();
                return;
            }

            if self.watcher.as_ref().is_some_and(|w| !w.is_alive()) {
                tracing::info!("idle_watcher_died");
                self.watcher = None;
                self.watcher_lost = true;
            }
            if self.watcher.is_some() {
                return;
            }
            // A dead one rings the loop, so one that dies as it starts (a
            // compositor without the protocol) must not be started straight
            // away again.
            if let Some(last) = self.last_spawn_attempt {
                if last.elapsed() < RESPAWN_GAP {
                    self.retry_spawn_at = Some(last + RESPAWN_GAP);
                    return;
                }
            }
            self.last_spawn_attempt = Some(Instant::now());
            #[cfg(feature = "wayland")]
            let watcher = if wayland && watch_timeout == 0 {
                wayland::spawn(0, Arc::clone(&self.signals))
            } else {
                spawn(watch_timeout, &self.signals)
            };
            #[cfg(not(feature = "wayland"))]
            let watcher = spawn(watch_timeout, &self.signals);
            self.watcher = watcher;
            if self.watcher.is_none() {
                self.retry_spawn_at = Some(Instant::now() + RESPAWN_GAP);
            }
        }
    }

    pub(super) fn next_deadline(&self) -> Option<Instant> {
        #[cfg(target_os = "linux")]
        let retry = self.retry_spawn_at;
        #[cfg(not(target_os = "linux"))]
        let retry = None;
        [self.delayed_sync_at, retry].into_iter().flatten().min()
    }

    /// Whether the compositor has powered off every output.
    pub(super) fn screens_off(&self) -> bool {
        self.signals.screens_off.load(Ordering::Acquire)
    }

    /// Whether the compositor currently reports the user idle.
    pub(super) fn user_idle(&self) -> bool {
        self.signals.user_idle.load(Ordering::Acquire)
    }

    /// Whether a watcher was lost since the last call.
    pub(super) fn take_watcher_lost(&mut self) -> bool {
        std::mem::take(&mut self.watcher_lost)
    }

    pub(super) fn perform_due_action<R: ProcessRunner + Sync>(
        &mut self,
        runtime: &mut DaemonRuntime,
        now_utc: DateTime<Utc>,
        runner: &R,
        cadence: &mut LoopCadence,
    ) -> bool {
        let Some(action) = self.due_action(now_utc, cadence.elapsed_since_tick()) else {
            return false;
        };

        match action {
            IdleSyncAction::DelayedSync => {
                tracing::info!("delayed_wake_sync_triggered");
                runtime.execute_resync_tick(now_utc, runner, cadence, self, false);
            }
            IdleSyncAction::DriftRecovery { drift_seconds } => {
                tracing::info!(drift_secs = %drift_seconds, "time_jump_detected");
                runtime.execute_resync_tick(now_utc, runner, cadence, self, true);
                // Monitors may still be waking after a suspend.
                let _ =
                    runtime.request_wake_reassert(crate::runtime::wake::WakeReason::SystemResume);
            }
        }
        true
    }

    fn due_action(
        &mut self,
        now_utc: DateTime<Utc>,
        elapsed_since_tick: Duration,
    ) -> Option<IdleSyncAction> {
        if self.delayed_sync_due() {
            self.delayed_sync_at = None;
            return Some(IdleSyncAction::DelayedSync);
        }

        let elapsed_real = now_utc
            .signed_duration_since(self.last_tick_utc)
            .num_seconds()
            .max(0) as u64;
        let drift_seconds = elapsed_real.saturating_sub(elapsed_since_tick.as_secs());

        if drift_seconds > SUSPEND_DRIFT_THRESHOLD_SECONDS {
            self.delayed_sync_at = Some(
                Instant::now()
                    .checked_add(FOLLOWUP_WAKE_SYNC_DELAY)
                    .unwrap_or_else(Instant::now),
            );
            return Some(IdleSyncAction::DriftRecovery { drift_seconds });
        }

        None
    }

    fn delayed_sync_due(&self) -> bool {
        self.delayed_sync_at
            .is_some_and(|deadline| Instant::now() >= deadline)
    }
}

/// Wayland always watches for the user going away, dim or not.
#[cfg(target_os = "linux")]
fn first_watcher(timeout_minutes: u64, signals: &Arc<Signals>) -> Option<IdleWatcher> {
    #[cfg(feature = "wayland")]
    if std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty()) {
        return wayland::spawn(timeout_minutes, Arc::clone(signals));
    }
    spawn(timeout_minutes, signals)
}

/// Idle-dim threshold the watcher should use; zero means no dim. Disabled idle
/// sync still keeps the Wayland watcher alive.
#[cfg(target_os = "linux")]
fn effective_watcher_timeout(enabled: bool, timeout_minutes: u64) -> u64 {
    if enabled {
        timeout_minutes
    } else {
        0
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::backends::{BackendKind, FailureKind};
    use crate::config::{
        Config, ConfigReport, ConfigSource, DaemonConfig, LocationConfig, LogLevel, MonitorConfig,
        MonitorSelector, SolarPolicyConfig, WeatherConfig,
    };
    use crate::process::{CommandError, CommandOutput};
    use crate::state::FailureBackoffState;
    use chrono::TimeZone;

    fn test_idle_sync(enabled: bool, tick_seconds: u64) -> DesktopIdleSync {
        DesktopIdleSync::new_with_watcher(enabled, None, tick_seconds, 15)
    }

    struct RecordingRunner {
        calls: std::sync::Mutex<Vec<String>>,
    }

    impl RecordingRunner {
        fn new() -> Self {
            Self {
                calls: std::sync::Mutex::new(Vec::new()),
            }
        }

        fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl ProcessRunner for RecordingRunner {
        fn run(
            &self,
            program: &str,
            args: &[String],
            _timeout: Duration,
        ) -> Result<CommandOutput, CommandError> {
            let mut call = String::from(program);
            for arg in args {
                call.push('|');
                call.push_str(arg);
            }
            self.calls.lock().unwrap().push(call);
            Ok(CommandOutput {
                stdout: String::new(),
                stderr: String::new(),
                exit_code: Some(0),
            })
        }
    }

    #[test]
    fn disabled_idle_sync_performs_drift_recovery_but_no_idle_deadlines() {
        let mut idle_sync = test_idle_sync(false, 60);
        let base_time = Utc.timestamp_opt(1_800_000_000, 0).single().expect("valid");
        idle_sync.last_tick_utc = base_time;

        assert!(idle_sync.next_deadline().is_none());

        // A small normal tick shouldn't trigger drift
        let small_advance = base_time + Duration::from_mins(1);
        assert_eq!(
            idle_sync.due_action(small_advance, std::time::Duration::from_mins(1)),
            None
        );

        // A massive jump (e.g., waking from sleep) MUST trigger drift recovery,
        // even if idle sync is disabled.
        let massive_jump = base_time + Duration::from_hours(1);
        let action = idle_sync.due_action(massive_jump, std::time::Duration::from_mins(1));
        assert!(matches!(action, Some(IdleSyncAction::DriftRecovery { .. })));
    }

    #[test]
    fn enabled_idle_sync_starts_with_delayed_sync_deadline() {
        let mut enabled = test_idle_sync(true, 60);
        enabled.delayed_sync_at = Some(Instant::now());

        let now = Utc.timestamp_opt(1_800_000_000, 0).single().expect("valid");
        assert_eq!(
            enabled.due_action(now, std::time::Duration::from_mins(1)),
            Some(IdleSyncAction::DelayedSync)
        );
    }

    #[test]
    fn zero_timeout_never_starts_an_idle_watcher() {
        let signals = Arc::default();
        assert!(spawn(0, &signals).is_none());
        let idle_sync = DesktopIdleSync::new_with_watcher(true, None, 60, 0);
        assert!(idle_sync.watcher.is_none());
    }

    #[test]
    fn dropping_the_watcher_is_reported_once() {
        let mut idle_sync = test_idle_sync(true, 60);
        idle_sync.update_config(false, 15);
        assert!(!idle_sync.take_watcher_lost(), "there was none");

        let shutdown = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&shutdown);
        let thread = std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(1));
            }
        });
        idle_sync.watcher = Some(IdleWatcher::thread(shutdown, thread));
        idle_sync.update_config(false, 15);
        assert!(!idle_sync.take_watcher_lost(), "nothing changed");
        idle_sync.update_config(true, 15);
        assert!(idle_sync.take_watcher_lost());
        assert!(!idle_sync.take_watcher_lost());
    }

    #[test]
    fn a_disabled_idle_sync_asks_the_watcher_for_no_dim() {
        assert_eq!(effective_watcher_timeout(false, 15), 0);
        assert_eq!(effective_watcher_timeout(true, 15), 15);
        assert_eq!(effective_watcher_timeout(true, 0), 0);
    }

    #[test]
    fn drift_recovery_schedules_followup_sync() {
        let mut idle_sync = test_idle_sync(true, 60);
        idle_sync.delayed_sync_at = None;
        idle_sync.last_tick_utc = Utc.timestamp_opt(1_800_000_000, 0).single().expect("valid");

        let action = idle_sync.due_action(
            Utc.timestamp_opt(1_800_000_030, 0).single().expect("valid"),
            std::time::Duration::from_secs(10),
        );

        assert_eq!(
            action,
            Some(IdleSyncAction::DriftRecovery { drift_seconds: 20 })
        );
        assert!(idle_sync.next_deadline().is_some());
    }

    #[test]
    fn delayed_sync_forces_reapply_even_with_active_backoff() {
        let temp = std::env::temp_dir().join(format!(
            "sunreactor-desktop-idle-{}",
            Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        std::fs::create_dir_all(&temp).expect("temp dir should be created");
        let state_path = temp.join("state/runtime-state.json");
        let socket_path = temp.join("run/control.sock");
        let mut runtime =
            DaemonRuntime::bootstrap_with_paths(test_config_report(), state_path, socket_path)
                .expect("runtime should bootstrap");
        runtime.last_capabilities = Some(crate::runtime::topology::CapabilitySnapshot {
            ddc_problem: None,
            ddc_unanswered: false,
            look_alikes: std::collections::BTreeSet::new(),
            ddc_present: Vec::new(),
            backlights_present: vec![crate::discovery::BacklightDeviceDiscovery {
                stable_id: String::from("test:backlight"),
                device_name: String::from("intel_backlight"),
                class: String::from("backlight"),
                max_brightness: Some(100),
                backlight_type: Some(String::from("raw")),
                probe_source: String::from("test-fixture"),
                sysfs_path: String::from("/sys/class/backlight/intel_backlight"),
                ddcci_connector: None,
                backend_viable: true,
                note: None,
            }],
        });
        runtime.state.monitor_mut("internal").backoff = Some(FailureBackoffState {
            backend: BackendKind::Backlight,
            failure_kind: FailureKind::Transient,
            consecutive_failures: 3,
            suppress_until_epoch_s: Some(1_800_000_500),
        });

        let mut idle_sync = test_idle_sync(true, 60);
        idle_sync.delayed_sync_at = Some(Instant::now());
        let mut cadence = LoopCadence::new(60);
        let runner = RecordingRunner::new();
        let now = Utc.timestamp_opt(1_800_000_000, 0).single().expect("valid");

        assert!(idle_sync.perform_due_action(&mut runtime, now, &runner, &mut cadence));
        assert_eq!(runner.calls().len(), 1);
        assert!(runner.calls()[0]
            .starts_with("brightnessctl|--quiet|--class|backlight|--device|intel_backlight|set|"));
        assert_eq!(
            runtime
                .state
                .monitor("internal")
                .and_then(|monitor| monitor.backoff.as_ref()),
            None
        );

        std::fs::remove_dir_all(&temp).ok();
    }

    fn test_config_report() -> ConfigReport {
        ConfigReport {
            path: std::path::PathBuf::from("/tmp/sunreactor-config.toml"),
            source: ConfigSource::Defaults,
            config: Config {
                daemon: DaemonConfig {
                    tick_seconds: 60,
                    dry_run: false,
                    smooth_transition: false,
                    desktop_idle_sync: true,
                    desktop_idle_timeout_minutes: 0,
                    log_level: LogLevel::Info,
                    apply_reassert_minutes: 2,
                    external_change_hold_minutes: 30,
                    probe_seconds: 15,
                    ddc_timeout_seconds: 4,
                    backlight_timeout_seconds: 2,
                },
                location: LocationConfig {
                    city: String::new(),
                    latitude: 41.0082,
                    longitude: 28.9784,
                    timezone: String::from("Europe/Istanbul"),
                },
                solar_policy: SolarPolicyConfig {
                    use_adaptive_zenith: true,
                    twilight_elevation_start: -6.0,
                    day_elevation_full: 3.0,
                    min_write_delta_pct: 2,
                    max_step_pct_per_tick: 6,
                },
                monitors: vec![MonitorConfig {
                    logical_id: String::from("internal"),
                    backend: BackendKind::Backlight,
                    enabled: true,
                    allow_topology_retargeting: false,
                    min_pct: 10,
                    max_pct: 100,
                    gain: 1.0,
                    transition_gamma: 1.4,
                    milestone_adjustments: Vec::new(),
                    control_path: None,
                    selector: MonitorSelector {
                        connector: None,
                        serial: None,
                        model: None,
                        edid: None,
                        sysfs_path: Some(String::from("/sys/class/backlight/intel_backlight")),
                        ddc_bus: None,
                        ddc_address: None,
                    },
                }],
                weather: WeatherConfig::default(),
                tui: crate::config::TuiConfig::default(),
            },
            warnings: Vec::new(),
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_watcher_that_dies_at_once_is_not_restarted_at_once() {
        let child = std::process::Command::new("true").spawn().expect("true");
        let watcher = IdleWatcher::process(child);
        while watcher.is_alive() {
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut sync = DesktopIdleSync::new_with_watcher(true, Some(watcher), 60, 5);
        sync.delayed_sync_at = None;

        sync.maintain_watcher();
        assert!(sync.take_watcher_lost(), "the dim ends");
        assert!(sync.watcher.is_none(), "not started again yet");
        // The loop is told when to try.
        let at = sync.next_deadline().expect("a retry");
        assert!(at > Instant::now() + Duration::from_secs(50));
        sync.maintain_watcher();
        assert!(sync.watcher.is_none() && !sync.take_watcher_lost());
    }

    /// A watcher thread that lives until it is told to stop.
    fn running_watcher() -> (IdleWatcher, Arc<AtomicBool>) {
        let shutdown = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&shutdown);
        let thread = std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                std::thread::park_timeout(Duration::from_millis(5));
            }
        });
        (IdleWatcher::thread(Arc::clone(&shutdown), thread), shutdown)
    }

    #[test]
    fn a_dead_watcher_is_dropped_and_not_started_again_within_the_gap() {
        let mut idle_sync = test_idle_sync(false, 60);
        idle_sync.enabled = true;
        let started = Instant::now();
        idle_sync.last_spawn_attempt = Some(started);

        let (watcher, shutdown) = running_watcher();
        idle_sync.watcher = Some(watcher);
        idle_sync.maintain_watcher();
        assert!(idle_sync.watcher.is_some(), "a live one stays");
        assert!(!idle_sync.take_watcher_lost());
        assert_eq!(idle_sync.retry_spawn_at, None);

        shutdown.store(true, Ordering::Relaxed);
        idle_sync.delayed_sync_at = None;
        idle_sync.maintain_watcher();
        assert!(idle_sync.watcher.is_none());
        assert!(idle_sync.take_watcher_lost());
        assert_eq!(idle_sync.next_deadline(), Some(started + RESPAWN_GAP));
    }

    #[test]
    fn what_the_watcher_learned_is_what_the_loop_asks() {
        let idle_sync = test_idle_sync(true, 60);
        assert!(!idle_sync.user_idle() && !idle_sync.screens_off());
        idle_sync.signals.user_idle.store(true, Ordering::Release);
        assert!(idle_sync.user_idle() && !idle_sync.screens_off());
        idle_sync.signals.user_idle.store(false, Ordering::Release);
        idle_sync.signals.screens_off.store(true, Ordering::Release);
        assert!(!idle_sync.user_idle() && idle_sync.screens_off());
    }

    #[test]
    fn a_tick_resets_the_time_jump_reference() {
        let mut idle_sync = test_idle_sync(false, 60);
        let later = Utc::now() + chrono::Duration::hours(1);
        idle_sync.note_tick_attempt(later);
        assert_eq!(idle_sync.due_action(later, Duration::ZERO), None);
    }
}
