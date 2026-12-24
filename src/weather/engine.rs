use std::sync::{mpsc, Arc, RwLock};
use std::thread;
use std::time::Duration;

use crate::config::WeatherConfig;
use crate::solar::Location;
use crate::state::WeatherSnapshotMetadata;
use crate::weather::{
    resolve_modifier_with_provider, snapshot_state, OpenWeatherProvider, ProcessEnvironment,
    WeatherResolution, WeatherServiceStatus, WeatherSnapshotState, WeatherState,
};

const IDLE_RECHECK: Duration = Duration::from_mins(1);

/// Owns weather I/O and its observable state. The TUI and daemon only read a
/// snapshot from this service; no network request occurs on their hot paths.
#[derive(Debug)]
pub struct WeatherEngine {
    config: WeatherConfig,
    location: Location,
    status: Arc<RwLock<WeatherServiceStatus>>,
    /// Asks the worker for a fetch now. Dropping it ends the worker.
    refresh_tx: Option<mpsc::SyncSender<()>>,
}

impl WeatherEngine {
    pub fn new(
        config: WeatherConfig,
        location: Location,
        initial_snapshot: Option<WeatherSnapshotMetadata>,
    ) -> Self {
        let status = if config.enabled {
            WeatherServiceStatus::loading(initial_snapshot)
        } else {
            WeatherServiceStatus::disabled(initial_snapshot)
        };
        let mut engine = Self {
            config,
            location,
            status: Arc::new(RwLock::new(status)),
            refresh_tx: None,
        };
        engine.start_thread();
        engine
    }

    /// Reads service state without blocking rendering or the daemon loop.
    /// `None` while the worker is publishing.
    pub fn latest_status(&self) -> Option<WeatherServiceStatus> {
        self.status.try_read().ok().map(|state| state.clone())
    }

    /// Schedules an immediate provider request. The caller receives an
    /// acknowledgement immediately; completion appears through `latest_status`.
    pub fn request_refresh(&mut self) -> bool {
        let Some(tx) = &self.refresh_tx else {
            return false;
        };
        // Before the send: the worker may answer at once, and its answer must
        // not be overwritten.
        set_loading(&self.status);
        // A full queue already holds the refresh that was asked for.
        !matches!(tx.try_send(()), Err(mpsc::TrySendError::Disconnected(())))
    }

    /// Restarts the worker when a key, provider, or location changes. A new
    /// worker always performs its first request immediately.
    pub fn sync_config(&mut self, new_config: &WeatherConfig, new_location: &Location) {
        if self.config == *new_config && self.location == *new_location {
            return;
        }

        // Not `latest_status`: a worker publishing right now must not cost the
        // reading. The lock is only ever held for an assignment.
        let old_snapshot = self
            .status
            .read()
            .ok()
            .and_then(|status| status.snapshot.clone());
        let location_changed = self.location != *new_location;
        self.config = new_config.clone();
        self.location = new_location.clone();
        let initial_snapshot = if location_changed { None } else { old_snapshot };
        self.status = Arc::new(RwLock::new(if self.config.enabled {
            WeatherServiceStatus::loading(initial_snapshot)
        } else {
            WeatherServiceStatus::disabled(None)
        }));
        self.start_thread();
    }

    /// Replaces the worker. The old one finishes its bounded request without
    /// blocking a reload; it owns the old status and cannot publish into the
    /// new one.
    fn start_thread(&mut self) {
        self.refresh_tx = None;
        if !self.config.enabled {
            return;
        }

        let (tx, rx) = mpsc::sync_channel(1);
        self.refresh_tx = Some(tx);
        let config = self.config.clone();
        let location = self.location.clone();
        let status = Arc::clone(&self.status);

        thread::spawn(move || run_weather_worker(&config, &location, &status, &rx));
    }
}

fn run_weather_worker(
    config: &WeatherConfig,
    location: &Location,
    status: &RwLock<WeatherServiceStatus>,
    rx: &mpsc::Receiver<()>,
) {
    let provider = OpenWeatherProvider;
    let mut consecutive_failures = 0;
    let mut next_refresh_at_epoch_s = None;
    let mut force_refresh = true;
    let mut logged_error: Option<String> = None;

    loop {
        let now_epoch_s = chrono::Utc::now().timestamp().max(0) as u64;
        let cached = status
            .read()
            .ok()
            .and_then(|current| current.snapshot.clone());

        if force_refresh {
            set_loading(status);
        }

        let resolution = resolve_modifier_with_provider(
            config,
            location,
            cached.as_ref(),
            now_epoch_s,
            next_refresh_at_epoch_s,
            force_refresh,
            consecutive_failures,
            &provider,
            &ProcessEnvironment,
        );
        let next_state = status_after_resolution(config, &resolution, now_epoch_s);
        consecutive_failures = count_failures(
            consecutive_failures,
            resolution.error.is_some(),
            resolution.refresh_attempted,
        );
        next_refresh_at_epoch_s = resolution.next_refresh_at_epoch_s;

        let message = resolution.error.as_ref().map(ToString::to_string);
        if let Some(error) = &message {
            if worth_logging(resolution.refresh_attempted, logged_error.as_deref(), error) {
                tracing::warn!(state = ?next_state, error = %error, "weather_fetch_failed");
            }
        }
        logged_error.clone_from(&message);

        if let Ok(mut current) = status.write() {
            current.state = next_state;
            current.snapshot = resolution.snapshot;
            if resolution.refresh_attempted {
                current.last_attempted_at_epoch_s = Some(now_epoch_s);
            }
            current.next_refresh_at_epoch_s = next_refresh_at_epoch_s;
            current.consecutive_failures = consecutive_failures;
            current.last_error = message;
        }

        force_refresh = false;
        let wait = next_refresh_at_epoch_s
            .and_then(|at| at.checked_sub(now_epoch_s))
            .map_or(IDLE_RECHECK, Duration::from_secs);
        match rx.recv_timeout(wait) {
            Ok(()) => force_refresh = true,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

/// Failed fetches in a row. An error that stopped the fetch before it began
/// (no key) is one failure, however often it is seen.
fn count_failures(previous: u32, failed: bool, attempted: bool) -> u32 {
    match (failed, attempted) {
        (true, true) => previous.saturating_add(1),
        (true, false) => previous.max(1),
        (false, true) => 0,
        (false, false) => previous,
    }
}

/// Without a key nothing is attempted and the same error comes back every
/// minute; the journal needs it once.
fn worth_logging(attempted: bool, last_logged: Option<&str>, error: &str) -> bool {
    attempted || last_logged != Some(error)
}

fn set_loading(status: &RwLock<WeatherServiceStatus>) {
    if let Ok(mut current) = status.write() {
        current.state = WeatherState::Loading;
        current.last_error = None;
    }
}

fn status_after_resolution(
    config: &WeatherConfig,
    resolution: &WeatherResolution,
    now_epoch_s: u64,
) -> WeatherState {
    if let Some(error) = &resolution.error {
        return WeatherState::from_error(error);
    }

    match snapshot_state(config, resolution.snapshot.as_ref(), now_epoch_s) {
        WeatherSnapshotState::Ready => WeatherState::Ready,
        WeatherSnapshotState::Missing | WeatherSnapshotState::Incomplete => WeatherState::Loading,
        WeatherSnapshotState::Stale => WeatherState::Stale,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, RwLock};
    use std::time::{Duration, Instant};

    use super::{
        count_failures, set_loading, status_after_resolution, worth_logging, WeatherEngine,
        WeatherResolution, WeatherServiceStatus, WeatherState,
    };
    use crate::config::WeatherConfig;
    use crate::solar::Location;
    use crate::state::WeatherSnapshotMetadata;
    use crate::weather::WeatherError;

    #[test]
    fn an_error_is_logged_per_attempt_and_once_without_one() {
        assert!(worth_logging(false, None, "no key"));
        assert!(!worth_logging(false, Some("no key"), "no key"));
        assert!(worth_logging(false, Some("no key"), "offline"));
        assert!(worth_logging(true, Some("offline"), "offline"));
    }

    /// Enabled, but without a key: the worker runs and never reaches the
    /// network.
    fn keyless() -> WeatherConfig {
        WeatherConfig {
            enabled: true,
            api_key: None,
            api_key_env: Some(String::from("SUNREACTOR_TEST_UNSET_KEY")),
            ..WeatherConfig::default()
        }
    }

    fn location(longitude: f64) -> Location {
        Location::from_timezone_name(41.0, longitude, "Europe/Istanbul").unwrap()
    }

    fn settled(engine: &WeatherEngine) -> WeatherServiceStatus {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(status) = engine.latest_status() {
                if status.state != WeatherState::Loading || Instant::now() > deadline {
                    return status;
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_worker_follows_the_config() {
        let mut engine = WeatherEngine::new(WeatherConfig::default(), location(29.0), None);
        assert_eq!(settled(&engine).state, WeatherState::Disabled);
        assert!(!engine.request_refresh());

        engine.sync_config(&keyless(), &location(29.0));
        assert_eq!(settled(&engine).state, WeatherState::NoApiKey);
        // Asking again while one is queued is not a failure.
        for _ in 0..3 {
            assert!(engine.request_refresh());
        }
        assert_eq!(settled(&engine).state, WeatherState::NoApiKey);

        engine.sync_config(&WeatherConfig::default(), &location(29.0));
        assert_eq!(settled(&engine).state, WeatherState::Disabled);
        assert!(!engine.request_refresh());
    }

    /// A new key restarts the worker and keeps the last reading; a new place
    /// drops it, and an unchanged config leaves the worker alone.
    #[test]
    fn a_restart_keeps_the_reading_of_the_same_place_only() {
        let reading = WeatherSnapshotMetadata {
            provider: String::from("openweather"),
            cloud_cover_percent: Some(40),
            ..WeatherSnapshotMetadata::default()
        };
        let mut engine = WeatherEngine::new(keyless(), location(29.0), Some(reading));

        let status = Arc::clone(&engine.status);
        engine.sync_config(&keyless(), &location(29.0));
        assert!(Arc::ptr_eq(&status, &engine.status));

        let mut rekeyed = keyless();
        rekeyed.api_key_env = Some(String::from("SUNREACTOR_TEST_OTHER_UNSET_KEY"));
        engine.sync_config(&rekeyed, &location(29.0));
        assert!(!Arc::ptr_eq(&status, &engine.status));
        assert!(settled(&engine).snapshot.is_some());

        engine.sync_config(&rekeyed, &location(30.0));
        assert!(settled(&engine).snapshot.is_none());
    }

    #[test]
    fn a_requested_refresh_shows_as_loading() {
        let mut failed = WeatherServiceStatus::loading(None);
        failed.state = WeatherState::NoApiKey;
        failed.last_error = Some(String::from("no key"));
        let status = RwLock::new(failed);

        set_loading(&status);

        let status = status.read().unwrap();
        assert_eq!(status.state, WeatherState::Loading);
        assert_eq!(status.last_error, None);
    }

    #[test]
    fn the_state_names_the_error_or_the_age_of_the_reading() {
        let config = keyless();
        let state = |error: Option<WeatherError>, fetched_at_epoch_s: Option<u64>| {
            let resolution = WeatherResolution {
                modifier: None,
                snapshot: fetched_at_epoch_s.map(|at| WeatherSnapshotMetadata {
                    provider: String::from("openweather"),
                    cloud_cover_percent: Some(40),
                    fetched_at_epoch_s: at,
                    ..WeatherSnapshotMetadata::default()
                }),
                next_refresh_at_epoch_s: None,
                error,
                refresh_attempted: false,
            };
            status_after_resolution(&config, &resolution, 1_000_000)
        };

        let missing = WeatherError::MissingProvider;
        assert_eq!(
            state(Some(missing), Some(1_000_000)),
            WeatherState::ProviderError
        );
        assert_eq!(state(None, Some(1_000_000)), WeatherState::Ready);
        assert_eq!(state(None, Some(1)), WeatherState::Stale);
        assert_eq!(state(None, None), WeatherState::Loading);
    }

    #[test]
    fn only_attempted_fetches_add_up_to_consecutive_failures() {
        assert_eq!(count_failures(0, true, false), 1);
        assert_eq!(count_failures(1, true, false), 1);
        assert_eq!(count_failures(1, true, true), 2);
        assert_eq!(count_failures(3, false, false), 3);
        assert_eq!(count_failures(3, false, true), 0);
    }
}
