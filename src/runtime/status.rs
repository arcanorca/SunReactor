use crate::backends::BackendKind;
use crate::config::{LoadProblem, MonitorConfig};
use crate::ipc::{self, ProblemCode};
use crate::runtime::orchestrator::DaemonRuntime;
use crate::runtime::topology::{self, ReconcileAction};
use crate::weather;

/// How long a connected display that used to answer may stay silent, with the
/// user there and the screens on, before DDC/CI advice appears.
const SILENCE_BEFORE_ADVICE: std::time::Duration = std::time::Duration::from_mins(10);

impl DaemonRuntime {
    fn write_budget_status(&self, logical_id: &str, now_epoch_s: u64) -> ipc::WriteBudgetStatus {
        use crate::apply::types::{MAX_WRITES_PER_WINDOW, WRITE_BUDGET_WINDOW_SECONDS};
        let used = self.state.budget_events_in_window(
            logical_id,
            now_epoch_s,
            WRITE_BUDGET_WINDOW_SECONDS,
        );
        let parked_fade = self
            .fade_engine
            .active_fades
            .get(logical_id)
            .is_some_and(|fade| fade.resume_at_epoch_s.is_some_and(|at| at > now_epoch_s));
        ipc::WriteBudgetStatus {
            writes_total: self
                .state
                .monitor(logical_id)
                .map_or(0, |monitor| monitor.ledger.writes_total),
            window_used: used as u32,
            window_max: MAX_WRITES_PER_WINDOW as u32,
            window_seconds: WRITE_BUDGET_WINDOW_SECONDS,
            deferred: used >= MAX_WRITES_PER_WINDOW || parked_fade,
        }
    }

    /// Why an enabled monitor cannot be driven, from the same topology
    /// classification the apply gate uses and the last write failure.
    fn monitor_problem(
        &self,
        monitor: &MonitorConfig,
        action: Option<ReconcileAction>,
    ) -> Option<ProblemCode> {
        let observed = self.last_capabilities.as_ref()?;
        let state = self.state.monitor(&monitor.logical_id);
        match action? {
            ReconcileAction::TemporarilyUnavailable => Some(match monitor.backend {
                BackendKind::Backlight => ProblemCode::DisplayNotFound,
                BackendKind::Ddc => observed.ddc_problem.unwrap_or_else(|| {
                    let targets = topology::ddc_targets(monitor, live_monitors!(self), observed);
                    let matched = observed
                        .ddc_present
                        .iter()
                        .find(|display| display.stable_id == monitor.logical_id)
                        .or_else(|| targets.first().copied());
                    if let Some(problem) = matched.and_then(|display| display.problem) {
                        problem
                    } else if matched.is_some() || observed.ddc_unanswered {
                        ProblemCode::DdcNotResponding
                    } else {
                        ProblemCode::DisplayNotFound
                    }
                }),
            }),
            // The reason is not persisted; a backoff that outlived a restart
            // still says that writes fail.
            ReconcileAction::Present => state
                .filter(|state| state.backoff.is_some())
                .map(|state| state.last_problem.unwrap_or(ProblemCode::WriteFailed))
                .or_else(|| {
                    self.state
                        .health
                        .is_reading_old(&monitor.logical_id)
                        .then_some(ProblemCode::ReadbackStale)
                }),
            ReconcileAction::AmbiguousOrUnsafe => Some(ProblemCode::DisplayAmbiguous),
            ReconcileAction::TopologyRetargetingDisabled => Some(ProblemCode::BusSelectorOnly),
            ReconcileAction::SuppressedProvenAlias => Some(ProblemCode::DuplicateDisplay),
            ReconcileAction::UnconfiguredObserved => None,
        }
    }

    /// What status says about one monitor, with the last brightness it
    /// reported when that stands in for an unknown one. A display that is off,
    /// unplugged, silent or waking is only waiting, unless access to it is
    /// broken. One that worked before is called silent only after
    /// [`SILENCE_BEFORE_ADVICE`] in front of the user.
    fn status_reason(
        &self,
        monitor: &MonitorConfig,
        action: Option<ReconcileAction>,
    ) -> (Option<ipc::DisplayProblem>, Option<u8>) {
        if !monitor.enabled {
            return (None, None);
        }
        let problem = self.monitor_problem(monitor, action);
        let loud = problem.is_some_and(|code| code.is_access() || code.is_left_alone());
        let report = || (problem.map(crate::diagnosis::problem), None);
        if loud {
            return report();
        }
        let id = &monitor.logical_id;
        let connected = crate::apply::connection(monitor);
        let (wait, last_known) = self.display_wait(id);
        let absent = || (Some(crate::diagnosis::absent()), last_known);
        if connected == Some(false) {
            return absent();
        }
        let waiting = |wait| {
            (
                Some(crate::diagnosis::waiting(wait, last_known)),
                last_known,
            )
        };
        if let Some(wait) = wait {
            return waiting(wait);
        }
        if action != Some(ReconcileAction::TemporarilyUnavailable) || !self.worked_before(id) {
            return report();
        }
        let silent_long = self.silent_since.get(id).is_some_and(|since| {
            super::clock::instant_now().saturating_duration_since(*since) >= SILENCE_BEFORE_ADVICE
        });
        if !silent_long {
            waiting(crate::apply::DisplayWait::NotAnswering)
        } else if problem != Some(ProblemCode::DisplayNotFound) {
            report()
        } else if connected == Some(true) {
            let code = ProblemCode::DdcNotResponding;
            (Some(crate::diagnosis::problem(code)), None)
        } else {
            absent()
        }
    }

    /// A discovery-wide problem, shown even when no monitor is configured.
    fn display_problem(&self) -> Option<ProblemCode> {
        let code = self.last_capabilities.as_ref()?.ddc_problem?;
        let wants_ddc = self.config.monitors.is_empty()
            || self
                .config
                .monitors
                .iter()
                .any(|monitor| monitor.enabled && monitor.backend == BackendKind::Ddc);
        let access = matches!(
            code,
            ProblemCode::I2cPermissionDenied | ProblemCode::I2cDevMissing
        );
        (access || wants_ddc).then_some(code)
    }

    /// The config file's own trouble, for one monitor or, with `None`, for
    /// the daemon. The way out comes first: the reason may be cut off.
    fn config_problem(&self, monitor: Option<&str>) -> Option<ipc::DisplayProblem> {
        let message = match (self.config_problem.as_ref()?, monitor) {
            (LoadProblem::Monitors(left_alone), Some(id)) => format!(
                "Left alone until config.toml is fixed and reloaded: {}",
                left_alone.get(id)?
            ),
            (LoadProblem::Monitors(left_alone), None) if !left_alone.is_empty() => format!(
                "Fix config.toml and reload. Left alone: {}",
                left_alone.keys().cloned().collect::<Vec<_>>().join(", ")
            ),
            (LoadProblem::File(reason), None) => format!(
                "No display is controlled until config.toml is fixed and reloaded: {reason}"
            ),
            _ => return None,
        };
        Some(ipc::DisplayProblem {
            message,
            ..crate::diagnosis::problem(ProblemCode::ConfigInvalid)
        })
    }

    fn monitor_status(
        &self,
        monitor: &MonitorConfig,
        action: Option<ReconcileAction>,
        override_percent: Option<u8>,
        target_percent: Option<u8>,
        now_epoch_s: u64,
    ) -> ipc::MonitorStatus {
        let id = &monitor.logical_id;
        let monitor_state = self.state.monitor(id);
        let (problem, last_known) = self.status_reason(monitor, action);
        let waiting = problem
            .as_ref()
            .is_some_and(|problem| problem.code.is_waiting());
        let contested_until = self.state.health.contested_until(id, now_epoch_s);
        let mut status = ipc::MonitorStatus {
            logical_id: id.clone(),
            backend: Some(monitor.backend),
            enabled: monitor.enabled,
            override_percent,
            override_until_epoch_s: None,
            last_applied_percent: monitor_state
                .and_then(|state| state.last_applied_percent)
                .or(last_known),
            last_applied_at_epoch_s: monitor_state.and_then(|state| state.last_applied_at_epoch_s),
            backoff_until_epoch_s: monitor_state
                .and_then(|state| state.backoff.as_ref())
                // A display that is only waiting is not in failure.
                .filter(|backoff| !waiting && backoff.backend == monitor.backend)
                .and_then(|backoff| backoff.suppress_until_epoch_s),
            topology: action.map(|action| action.name().to_owned()),
            min_pct: Some(monitor.min_pct),
            max_pct: Some(monitor.max_pct),
            external_hold: self
                .external_holds
                .get(id)
                .filter(|hold| hold.until_epoch_s > now_epoch_s)
                .map(|hold| ipc::ExternalHoldStatus {
                    remaining_s: hold.until_epoch_s.saturating_sub(now_epoch_s),
                    observed_percent: hold.observed_percent,
                    since_epoch_s: Some(hold.since_epoch_s),
                    until_epoch_s: Some(hold.until_epoch_s),
                }),
            writes: Some(self.write_budget_status(id, now_epoch_s)),
            connected: crate::apply::connection(monitor),
            contested: contested_until.is_some(),
            contested_until_epoch_s: contested_until,
            control_path: control_path_of(monitor),
            control_path_note: control_path_note(monitor),
            manual_deferred_until_epoch_s: self.state.health.deferred_manual_until(id, now_epoch_s),
            problem: self.config_problem(Some(id)).or(problem).or_else(|| {
                contested_until.map(|_| crate::diagnosis::problem(ProblemCode::Contested))
            }),
            state: None,
            drivable: None,
            target_percent,
        };
        status.state = Some(status.derive_state(now_epoch_s));
        // One that is off or unplugged is waited for, but there is nothing to
        // set on it now.
        status.drivable = Some(
            status.is_drivable(now_epoch_s)
                && action != Some(ReconcileAction::TemporarilyUnavailable),
        );
        status
    }

    /// The curve's value for every monitor at this instant, weather included.
    fn targets_now(
        &self,
        now_utc: chrono::DateTime<chrono::Utc>,
        weather_multiplier: Option<f64>,
    ) -> Vec<crate::policy::PerMonitorTarget> {
        crate::policy::preview::PreviewInputs {
            location: &self.config.location,
            config: &self.config.solar,
            monitors: &self.config.monitors,
        }
        .targets_at(now_utc, weather_multiplier)
        .unwrap_or_default()
    }

    /// Today's sunrise and sunset at the configured place; a polar day has
    /// neither.
    fn sun_times(&self, now_utc: chrono::DateTime<chrono::Utc>) -> (Option<u64>, Option<u64>) {
        let day = crate::solar::local_datetime_at_utc(now_utc, &self.config.location)
            .ok()
            .and_then(|now_local| {
                crate::solar::safe_get_sun_events(now_local.date_naive(), &self.config.location)
                    .ok()
            });
        let epoch = |at: chrono::DateTime<chrono::FixedOffset>| u64::try_from(at.timestamp()).ok();
        day.map_or((None, None), |day| {
            (day.sunrise.and_then(epoch), day.sunset.and_then(epoch))
        })
    }

    pub(super) fn status_response(&self, now_epoch_s: u64) -> ipc::StatusResponse {
        let control = self.state.effective_control(now_epoch_s);
        let weather = self.weather_status(now_epoch_s);
        let topology = self
            .last_capabilities
            .as_ref()
            .map(|capabilities| topology::reconcile(live_monitors!(self), capabilities));
        let now_utc = chrono::DateTime::from_timestamp(now_epoch_s as i64, 0).unwrap_or_default();
        let targets = self.targets_now(
            now_utc,
            weather.as_ref().and_then(|weather| weather.multiplier),
        );
        let monitors: Vec<_> = self
            .config
            .monitors
            .iter()
            .enumerate()
            .map(|(index, monitor)| {
                let action = topology
                    .as_ref()
                    .and_then(|actions| actions.get(index))
                    .copied();
                let override_percent = control.monitor_override_percent(&monitor.logical_id);
                let target = targets
                    .iter()
                    .find(|target| target.logical_id == monitor.logical_id)
                    .map(|target| target.percent);
                let mut status =
                    self.monitor_status(monitor, action, override_percent, target, now_epoch_s);
                status.override_until_epoch_s = control.monitor_override_until(&monitor.logical_id);
                status
            })
            .collect();

        let blocking_problem = ipc::blocking_problem(&monitors).cloned();
        let (sunrise_epoch_s, sunset_epoch_s) = self.sun_times(now_utc);

        ipc::StatusResponse {
            daemon_alive: true,
            config_path: self.config.path.display().to_string(),
            tick_seconds: self.config.daemon.tick_seconds,
            dry_run: self.config.daemon.dry_run,
            suspended: control.suspended,
            desktop_idle_dimmed: control.desktop_idle_dimmed,
            suspend_until_epoch_s: control.suspend_until_epoch_s,
            manual_override_active: control.manual_override_active,
            per_monitor_override_until_epoch_s: control.per_monitor_override_until_epoch_s,
            global_override_percent: control.global_override_percent,
            global_override_until_epoch_s: control.global_override_until_epoch_s,
            configured_monitors: self.config.monitors.len() as u32,
            stateful_monitors: self.state.monitors.len() as u32,
            weather,
            monitors,
            solar_elevation: self.last_solar_elevation,
            now_epoch_s,
            sunrise_epoch_s,
            sunset_epoch_s,
            lunar_phase: Some(crate::solar::calculate_lunar_phase(now_utc)),
            theme: Some(ipc::ThemeStatus::from_theme(&self.config.tui_theme)),
            theme_warning: self.config.tui_theme_warning.clone(),
            temperature_unit: Some(self.config.tui_temperature_unit),
            location_city: self.config.location_city.clone(),
            display_problem: self
                .config_problem(None)
                .or_else(|| self.display_problem().map(crate::diagnosis::problem)),
            location_approximate: self.config.location_approximate,
            blocking_problem,
        }
    }

    /// `list_themes`: summaries of the daemon's theme registry.
    pub(super) fn theme_list_response() -> ipc::ResponseEnvelope {
        ipc::ResponseEnvelope::theme_list(&crate::theme::registry())
    }

    /// `get_theme`: one resolved theme by id or alias.
    pub(super) fn theme_response(id: &str) -> ipc::ResponseEnvelope {
        match crate::theme::registry().resolve(id) {
            Ok(theme) => ipc::ResponseEnvelope::theme(ipc::ThemeStatus::from_theme(theme)),
            Err(unknown) => {
                ipc::ResponseEnvelope::error(ipc::ErrorCode::InvalidRequest, unknown.to_string())
            }
        }
    }

    /// `day_curve`: today's policy curve for one or all monitors.
    ///
    /// Pure computation over the in-memory config (no hardware, no I/O);
    /// bounded to one local day at [`served_step_minutes`] resolution.
    ///
    /// [`served_step_minutes`]: crate::policy::preview::served_step_minutes
    pub(super) fn day_curve_response(
        &mut self,
        monitor_id: Option<&str>,
        now_utc: chrono::DateTime<chrono::Utc>,
    ) -> ipc::ResponseEnvelope {
        use crate::policy::preview::{day_curve, served_step_minutes, PreviewInputs};

        let selected: Vec<crate::config::MonitorConfig> = match monitor_id {
            Some(id) => match self.config.monitors.iter().find(|m| m.logical_id == id) {
                Some(monitor) => vec![monitor.clone()],
                None => {
                    return ipc::ResponseEnvelope::error(
                        ipc::ErrorCode::InvalidRequest,
                        format!("unknown monitor logical_id `{id}`"),
                    )
                }
            },
            // An unplugged display has no part in the curve.
            None => {
                let plugged_in: Vec<_> = self
                    .config
                    .monitors
                    .iter()
                    .filter(|monitor| crate::apply::connection(monitor) != Some(false))
                    .cloned()
                    .collect();
                if plugged_in.is_empty() {
                    self.config.monitors.clone()
                } else {
                    plugged_in
                }
            }
        };
        let now_epoch_s = now_utc.timestamp().max(0) as u64;
        let weather_multiplier = self
            .weather_status(now_epoch_s)
            .and_then(|weather| weather.multiplier);
        let cache_key = crate::solar::local_datetime_at_utc(now_utc, &self.config.location)
            .ok()
            .and_then(|local| {
                let policy = serde_json::to_string(&(&self.config.solar, &selected)).ok()?;
                let location = &self.config.location;
                Some(format!(
                    "{}|{}|{}|{}|{:?}|{policy}",
                    local.date_naive(),
                    location.timezone_name,
                    location.latitude.to_bits(),
                    location.longitude.to_bits(),
                    weather_multiplier.map(f64::to_bits),
                ))
            });
        if let (Some(key), Some((cached_key, cached))) = (&cache_key, &self.day_curve_cache) {
            if key == cached_key {
                return ipc::ResponseEnvelope::day_curve(cached.clone());
            }
        }

        let inputs = PreviewInputs {
            location: &self.config.location,
            config: &self.config.solar,
            monitors: &selected,
        };
        let step = served_step_minutes(selected.len());
        match day_curve(&inputs, now_utc, step, weather_multiplier) {
            Ok(curve) => {
                let response = ipc::DayCurveResponse::from_curve(&curve, now_epoch_s);
                self.day_curve_cache = cache_key.map(|key| (key, response.clone()));
                ipc::ResponseEnvelope::day_curve(response)
            }
            Err(error) => {
                ipc::ResponseEnvelope::error(ipc::ErrorCode::InternalError, error.to_string())
            }
        }
    }

    fn weather_status(&self, now_epoch_s: u64) -> Option<ipc::WeatherStatus> {
        if !self.config.weather.enabled {
            return None;
        }

        let service = self.weather_engine.latest_status();
        // A worker that has published nothing yet has no metadata of its own;
        // a first failure counts, so its reason is not lost.
        let published = service
            .as_ref()
            .filter(|service| service.snapshot.is_some() || service.consecutive_failures > 0);
        let snapshot_owned = service
            .as_ref()
            .and_then(|service| service.snapshot.clone())
            .or_else(|| self.state.weather.clone());
        let snapshot = snapshot_owned.as_ref();
        let snapshot_state = weather::snapshot_state(&self.config.weather, snapshot, now_epoch_s);
        let state = service.as_ref().map_or_else(
            || match snapshot_state {
                weather::WeatherSnapshotState::Ready => weather::WeatherState::Ready,
                weather::WeatherSnapshotState::Stale => weather::WeatherState::Stale,
                weather::WeatherSnapshotState::Missing
                | weather::WeatherSnapshotState::Incomplete => weather::WeatherState::Loading,
            },
            |service| service.state,
        );
        let multiplier = snapshot.and_then(|weather| {
            weather::snapshot_modifier(&self.config.weather, weather, now_epoch_s)
        });

        Some(ipc::WeatherStatus {
            enabled: true,
            cloud_dimming_percent: self.config.weather.cloud_dimming_percent(),
            state,
            // Loading is a transport state, not a statement that a
            // last-known-good snapshot is unusable.
            active: multiplier.is_some(),
            stale: state == weather::WeatherState::Stale
                || snapshot_state == weather::WeatherSnapshotState::Stale,
            provider: snapshot
                .map(|weather| weather.provider.trim().to_owned())
                .filter(|provider| !provider.is_empty()),
            fetched_at_epoch_s: snapshot.map(|weather| weather.fetched_at_epoch_s),
            valid_at_epoch_s: snapshot.and_then(|weather| {
                (weather.valid_at_epoch_s != 0).then_some(weather.valid_at_epoch_s)
            }),
            source_kind: snapshot.map(|weather| weather.source_kind),
            last_refresh_attempt_epoch_s: published
                .and_then(|service| service.last_attempted_at_epoch_s)
                .or(self.weather_refresh.last_attempted_at_epoch_s),
            next_refresh_at_epoch_s: published
                .and_then(|service| service.next_refresh_at_epoch_s)
                .or(self.weather_refresh.next_refresh_at_epoch_s),
            consecutive_failures: published
                .map_or(self.weather_refresh.consecutive_failures, |service| {
                    service.consecutive_failures
                }),
            last_error: published
                .and_then(|service| service.last_error.clone())
                .or_else(|| self.weather_refresh.last_error.clone()),
            cloud_cover_percent: snapshot.and_then(|weather| weather.cloud_cover_percent),
            temperature: snapshot.and_then(|weather| weather.temperature),
            condition: snapshot
                .map(|weather| weather.condition)
                .unwrap_or_default(),
            condition_description: snapshot
                .and_then(|weather| weather.condition_description.clone()),
            day_phase: {
                let snapshot_day_phase = snapshot.and_then(|weather| weather.day_phase);
                if snapshot.is_some_and(|weather| {
                    weather.source_kind == weather::WeatherSourceKind::Forecast
                }) {
                    self.last_solar_elevation
                        .map(|elevation| {
                            if elevation < 0.0 {
                                weather::WeatherDayPhase::Night
                            } else {
                                weather::WeatherDayPhase::Day
                            }
                        })
                        .or(snapshot_day_phase)
                } else {
                    snapshot_day_phase
                }
            },
            forecast: snapshot
                .map(|weather| weather.forecast.clone())
                .unwrap_or_default(),
            multiplier,
            details: snapshot.map(|weather| weather.details).unwrap_or_default(),
        })
    }
}

/// The path the last write took, with what qualifies it: a better path passed
/// over, a pin, or a desktop slider that does something else.
fn control_path_of(monitor: &crate::config::MonitorConfig) -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        use crate::backends::desktop::Mirror;
        let link = crate::backends::desktop::link()?;
        let report = link.path_of(&monitor.logical_id)?;
        let mut why = Vec::new();
        if !report.why.is_empty() {
            why.push(report.why);
        }
        if monitor.control_path.is_some() {
            why.push(String::from("pinned by control_path"));
        } else if matches!(
            link.mirror_of(&monitor.logical_id),
            Some(Mirror::PictureOnly(_))
        ) {
            why.push(String::from("KDE's slider only dims the picture"));
        }
        Some(if why.is_empty() {
            report.path.to_owned()
        } else {
            format!("{} ({})", report.path, why.join("; "))
        })
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = monitor;
        None
    }
}

/// Only what the user would want to be told unasked: KDE's slider drives this
/// display too, but cannot be kept in step with it.
fn control_path_note(monitor: &crate::config::MonitorConfig) -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        use crate::backends::desktop::Mirror;
        match crate::backends::desktop::link()?.mirror_of(&monitor.logical_id)? {
            Mirror::Ambiguous(why) => Some(format!("KDE slider not synced: {why}.")),
            Mirror::InStep | Mirror::PictureOnly(_) | Mirror::Failed(_) => None,
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = monitor;
        None
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::apply::types::MAX_WRITES_PER_WINDOW;
    use crate::backends::FailureKind;
    use crate::runtime::orchestrator::tests::{ddc_runtime, TempDir};

    /// 2026-12-23 12:00 in Istanbul, where the fixture is.
    const NOON: u64 = 1_798_016_400;

    fn runtime() -> (TempDir, DaemonRuntime) {
        let temp = TempDir::new();
        let runtime = ddc_runtime(temp.path().join("state.json"), temp.path().join("s.sock"));
        (temp, runtime)
    }

    #[test]
    fn writes_are_deferred_while_a_fade_is_parked_or_the_budget_is_spent() {
        let (_temp, mut runtime) = runtime();
        let deferred = |runtime: &DaemonRuntime| runtime.write_budget_status("desk", NOON).deferred;
        assert!(!deferred(&runtime));
        assert!(runtime.fade_engine.maybe_enqueue("desk", 60, 20));
        assert!(!deferred(&runtime), "a running fade is not parked");
        for (resume_at, parked) in [(NOON + 1, true), (NOON, false), (NOON - 1, false)] {
            runtime
                .fade_engine
                .active_fades
                .get_mut("desk")
                .expect("fade")
                .resume_at_epoch_s = Some(resume_at);
            assert_eq!(deferred(&runtime), parked, "resume at {resume_at}");
        }
        runtime.state.monitor_mut("desk").ledger.recent_events = vec![NOON; MAX_WRITES_PER_WINDOW];
        assert!(deferred(&runtime));
    }

    #[test]
    fn a_display_left_alone_says_why_and_takes_no_value() {
        use crate::ipc::DisplayState;

        let (_temp, mut runtime) = runtime();
        let monitor = runtime.config.monitors[0].clone();
        // A dark display still says what only the user can fix.
        runtime.session.screens_off = true;
        for (action, code, state) in [
            (
                ReconcileAction::AmbiguousOrUnsafe,
                ProblemCode::DisplayAmbiguous,
                DisplayState::Ambiguous,
            ),
            (
                ReconcileAction::TopologyRetargetingDisabled,
                ProblemCode::BusSelectorOnly,
                DisplayState::Retargeted,
            ),
            (
                ReconcileAction::SuppressedProvenAlias,
                ProblemCode::DuplicateDisplay,
                DisplayState::Duplicate,
            ),
        ] {
            let status = runtime.monitor_status(&monitor, Some(action), None, None, NOON);
            assert_eq!(status.problem.map(|problem| problem.code), Some(code));
            assert_eq!(status.state, Some(state));
            assert_eq!(status.drivable, Some(false));
        }
    }

    #[test]
    fn a_backoff_that_outlived_its_reason_still_says_that_writes_fail() {
        let (_temp, mut runtime) = runtime();
        let monitor = runtime.config.monitors[0].clone();
        runtime.state.monitor_mut("desk").backoff = Some(crate::state::FailureBackoffState {
            backend: BackendKind::Ddc,
            failure_kind: crate::backends::FailureKind::Transient,
            consecutive_failures: 1,
            suppress_until_epoch_s: Some(NOON + 60),
        });
        let status =
            runtime.monitor_status(&monitor, Some(ReconcileAction::Present), None, None, NOON);
        assert_eq!(
            status.problem.map(|problem| problem.code),
            Some(ProblemCode::WriteFailed)
        );
    }

    #[test]
    fn a_discovery_problem_is_shown_where_it_can_matter() {
        let (_temp, mut runtime) = runtime();
        let ddc = runtime.config.monitors[0].clone();
        let mut panel = ddc.clone();
        panel.backend = BackendKind::Backlight;
        let mut off = ddc.clone();
        off.enabled = false;
        let other = ProblemCode::DdcutilMissing;
        let access = ProblemCode::I2cPermissionDenied;
        for (monitors, code, shown) in [
            (vec![ddc.clone()], other, true),
            (vec![], other, true),
            (vec![panel.clone()], other, false),
            (vec![off.clone()], other, false),
            (vec![panel], access, true),
            (vec![off], ProblemCode::I2cDevMissing, true),
        ] {
            runtime.config.monitors = monitors;
            runtime
                .last_capabilities
                .as_mut()
                .expect("topology")
                .ddc_problem = Some(code);
            assert_eq!(
                runtime.display_problem(),
                shown.then_some(code),
                "{code:?}, {:?}",
                runtime.config.monitors
            );
        }
    }

    #[test]
    fn a_dark_display_is_waiting_unless_access_to_it_is_broken() {
        let (_temp, mut runtime) = runtime();
        let monitor = runtime.config.monitors[0].clone();
        runtime.session.screens_off = true;
        let reason = |runtime: &DaemonRuntime| {
            runtime
                .status_reason(&monitor, Some(ReconcileAction::TemporarilyUnavailable))
                .0
                .expect("a reason")
                .code
        };
        assert!(reason(&runtime).is_waiting());
        runtime
            .last_capabilities
            .as_mut()
            .expect("topology")
            .ddc_problem = Some(ProblemCode::I2cPermissionDenied);
        assert_eq!(reason(&runtime), ProblemCode::I2cPermissionDenied);
    }

    #[test]
    fn a_failure_is_backed_off_only_while_it_is_one() {
        let (_temp, mut runtime) = runtime();
        let monitor = runtime.config.monitors[0].clone();
        let present = Some(ReconcileAction::Present);
        runtime
            .state
            .record_apply_failure("desk", BackendKind::Ddc, FailureKind::Transient, NOON);
        let until = |runtime: &DaemonRuntime| {
            runtime
                .monitor_status(&monitor, present, None, None, NOON)
                .backoff_until_epoch_s
        };
        assert!(until(&runtime).is_some());
        runtime.session.screens_off = true;
        assert_eq!(until(&runtime), None, "only waiting");
        runtime.session.screens_off = false;
        runtime.state.record_apply_failure(
            "desk",
            BackendKind::Backlight,
            FailureKind::Transient,
            NOON,
        );
        assert_eq!(until(&runtime), None, "another backend's");
    }

    #[test]
    fn an_expired_hold_is_not_reported() {
        let (_temp, mut runtime) = runtime();
        let monitor = runtime.config.monitors[0].clone();
        for (until_epoch_s, shown) in [(NOON + 1, true), (NOON, false)] {
            runtime.external_holds.insert(
                String::from("desk"),
                crate::apply::ExternalHold {
                    since_epoch_s: NOON - 60,
                    until_epoch_s,
                    observed_percent: 30,
                },
            );
            let status = runtime.monitor_status(&monitor, None, None, None, NOON);
            assert_eq!(status.external_hold.is_some(), shown, "{until_epoch_s}");
        }
    }

    #[test]
    fn each_monitor_is_told_its_own_target() {
        let (_temp, mut runtime) = runtime();
        let mut second = runtime.config.monitors[0].clone();
        second.logical_id = String::from("low");
        second.max_pct = 30;
        runtime.config.monitors.push(second);
        let status = runtime.status_response(NOON);
        let targets: Vec<_> = status.monitors.iter().map(|m| m.target_percent).collect();
        assert_eq!(targets[1], Some(30));
        assert!(targets[0] > Some(30), "{targets:?}");
    }

    #[test]
    fn sunrise_and_sunset_are_today_s() {
        let (_temp, runtime) = runtime();
        let status = runtime.status_response(NOON);
        let (sunrise, sunset) = (status.sunrise_epoch_s, status.sunset_epoch_s);
        assert!(sunrise.is_some_and(|at| at < NOON && NOON - at < 12 * 3600));
        assert!(sunset.is_some_and(|at| at > NOON && at - NOON < 12 * 3600));
    }

    #[test]
    fn a_snapshot_without_a_provider_or_time_reports_neither() {
        let (_temp, mut runtime) = runtime();
        runtime.config.weather.enabled = true;
        for (provider, valid_at, named) in [("  ", 0, false), ("open-meteo", NOON, true)] {
            runtime.state.weather = Some(crate::state::WeatherSnapshotMetadata {
                provider: String::from(provider),
                fetched_at_epoch_s: NOON,
                valid_at_epoch_s: valid_at,
                source_kind: crate::weather::WeatherSourceKind::default(),
                cloud_cover_percent: None,
                smoothed_cloud_cover_percent: None,
                temperature: None,
                condition: crate::weather::WeatherCondition::default(),
                condition_description: None,
                day_phase: None,
                forecast: Vec::new(),
                details: crate::state::WeatherDetails::default(),
            });
            let weather = runtime.weather_status(NOON).expect("enabled");
            assert_eq!(weather.provider.as_deref(), named.then_some(provider));
            assert_eq!(weather.valid_at_epoch_s, named.then_some(valid_at));
        }
    }
}

#[cfg(test)]
mod status_problem_tests {
    use super::*;
    use crate::runtime::topology::CapabilitySnapshot;

    #[test]
    fn mirrored_display_problem_surfaces_in_status_reason() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut config = crate::config::Config::default();
        config.monitors.push(crate::config::MonitorConfig {
            logical_id: String::from("win-del-4198-00000000-0000-0000-0000-000000000001"),
            backend: BackendKind::Ddc,
            enabled: true,
            selector: crate::config::MonitorSelector {
                serial: Some(String::from("SN1")),
                ..Default::default()
            },
            ..Default::default()
        });
        let report = crate::config::ConfigReport {
            path: dir.path().join("config.toml"),
            source: crate::config::ConfigSource::Defaults,
            config,
            warnings: Vec::new(),
        };
        let mut runtime = DaemonRuntime::bootstrap_with_paths(
            report,
            dir.path().join("state.json"),
            dir.path().join("control.sock"),
        )
        .expect("bootstrap");
        runtime.last_capabilities = Some(CapabilitySnapshot {
            ddc_present: vec![crate::discovery::DdcMonitorDiscovery {
                occurrence_id: String::from("win-disp-1"),
                stable_id: String::from("win-del-4198-00000000-0000-0000-0000-000000000001"),
                identity_status: crate::discovery::PhysicalIdentityStatus::Unique,
                manufacturer: Some(String::from("DEL")),
                model: Some(String::from("Dell")),
                serial: Some(String::from("SN1")),
                display_number: 1,
                bus_number: None,
                connector: Some(String::from("HDMI")),
                brightness_vcp_supported: Some(false),
                backend_viable: false,
                problem: Some(ProblemCode::PhysicalMonitorAmbiguous),
                note: None,
            }],
            backlights_present: Vec::new(),
            ddc_problem: None,
            ddc_unanswered: false,
            look_alikes: std::collections::BTreeSet::new(),
        });
        let status = runtime.status_response(1_800_000_000);
        assert_eq!(
            status.monitors[0].problem.as_ref().map(|p| p.code),
            Some(ProblemCode::PhysicalMonitorAmbiguous)
        );
    }
}
