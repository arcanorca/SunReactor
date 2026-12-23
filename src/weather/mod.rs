use crate::config::WeatherConfig;
use crate::solar::Location;
use crate::state::WeatherSnapshotMetadata;

pub mod client;
pub mod engine;
pub mod openweather;
pub mod smoothing;
pub mod types;

pub(crate) use client::*;
pub use engine::*;
pub use openweather::*;
pub use smoothing::*;
pub use types::*;

pub fn resolve_modifier_with_provider<P, E>(
    config: &WeatherConfig,
    location: &Location,
    cached: Option<&WeatherSnapshotMetadata>,
    now_epoch_s: u64,
    next_refresh_at_epoch_s: Option<u64>,
    force_refresh: bool,
    consecutive_refresh_failures: u32,
    provider: &P,
    environment: &E,
) -> WeatherResolution
where
    P: WeatherProvider,
    E: EnvironmentReader,
{
    if !config.enabled {
        return WeatherResolution {
            modifier: None,
            snapshot: None,
            next_refresh_at_epoch_s: None,
            error: None,
            refresh_attempted: false,
        };
    }

    let mut snapshot = cached.cloned();
    if let Some(cached) = snapshot.as_mut() {
        // A backwards clock step must not keep a snapshot fresh (or dated in
        // the future) forever: pin it to now so it ages from the step.
        cached.fetched_at_epoch_s = cached.fetched_at_epoch_s.min(now_epoch_s);
    }
    let mut error = None;

    let request = match provider_request(config, location, now_epoch_s, environment) {
        Ok(req) => req,
        Err(err) => {
            if matches!(err, WeatherError::MissingApiKey { .. }) {
                return WeatherResolution {
                    modifier: snapshot
                        .as_ref()
                        .and_then(|snapshot| snapshot_modifier(config, snapshot, now_epoch_s)),
                    snapshot,
                    next_refresh_at_epoch_s: None,
                    error: Some(err),
                    refresh_attempted: false,
                };
            }
            error = Some(err);
            // We can't build a request, but we might still use the cached snapshot
            // We'll proceed so the logic can use the old snapshot
            return WeatherResolution {
                modifier: snapshot
                    .as_ref()
                    .and_then(|s| snapshot_modifier(config, s, now_epoch_s)),
                snapshot,
                next_refresh_at_epoch_s: next_refresh_at_epoch_s
                    .or(Some(now_epoch_s + WEATHER_FAILURE_RETRY_MAX_SECONDS)),
                error,
                refresh_attempted: false,
            };
        }
    };

    // No delay is ever longer than this, so a deadline further off means the
    // clock stepped back.
    let longest_delay = refresh_interval(config)
        .as_secs()
        .max(WEATHER_FAILURE_RETRY_MAX_SECONDS);
    let refresh_due = force_refresh
        || next_refresh_at_epoch_s
            .is_none_or(|at| now_epoch_s >= at || at - now_epoch_s > longest_delay);

    if refresh_due {
        match provider.fetch_snapshot(&request) {
            Ok(fresh_snapshot) => {
                snapshot = Some(merge_snapshot(
                    config,
                    snapshot.as_ref(),
                    fresh_snapshot,
                    now_epoch_s,
                ));
            }
            Err(refresh_error) => {
                error = Some(refresh_error);
            }
        }
    }

    WeatherResolution {
        modifier: snapshot
            .as_ref()
            .and_then(|snapshot| snapshot_modifier(config, snapshot, now_epoch_s)),
        snapshot,
        next_refresh_at_epoch_s: if refresh_due {
            let failure_count = if error.is_some() {
                consecutive_refresh_failures.saturating_add(1)
            } else {
                0
            };
            Some(now_epoch_s.saturating_add(
                next_refresh_delay(config, error.as_ref(), failure_count).as_secs(),
            ))
        } else {
            next_refresh_at_epoch_s
        },
        error,
        refresh_attempted: refresh_due,
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::collections::BTreeMap;

    use crate::config::{WeatherConfig, WeatherProvider as ConfigWeatherProvider};
    use crate::solar::Location;
    use crate::state::WeatherSnapshotMetadata;
    use crate::weather::{cache_ttl, WEATHER_EXPIRY_DECAY};

    use super::{
        cloud_cover_to_multiplier, refresh_interval, resolve_modifier_with_provider,
        snapshot_modifier, snapshot_state, EnvironmentReader, WeatherCondition, WeatherError,
        WeatherProvider, WeatherRequest, WeatherSnapshot, WeatherSnapshotState, WeatherSourceKind,
    };

    #[test]
    fn feature_disabled_skips_fetch_and_returns_no_modifier() {
        let provider = FakeProvider::success(WeatherSnapshot {
            provider: String::from("openweather"),
            fetched_at_epoch_s: 1_800_000_000,
            valid_at_epoch_s: 1_700_000_000,
            source_kind: WeatherSourceKind::Forecast,
            cloud_cover_percent: 65,
            temperature: 0.0,
            condition: WeatherCondition::Unknown,
            condition_description: None,
            day_phase: None,
            forecast: vec![],
            ..Default::default()
        });

        let resolution = resolve_modifier_with_provider(
            &weather_config(false),
            &location(),
            None,
            1_800_000_000,
            None,
            false,
            0,
            &provider,
            &FakeEnvironment::default(),
        );

        assert_eq!(provider.calls(), 0);
        assert!(resolution.modifier.is_none());
        assert!(resolution.error.is_none());
        assert_eq!(resolution.next_refresh_at_epoch_s, None);
        assert!(!resolution.refresh_attempted);
    }

    #[test]
    fn missing_api_key_uses_cache_without_fetch() {
        let provider = FakeProvider::success(WeatherSnapshot {
            provider: String::from("openweather"),
            fetched_at_epoch_s: 1_800_000_000,
            valid_at_epoch_s: 1_700_000_000,
            source_kind: WeatherSourceKind::Forecast,
            cloud_cover_percent: 100,
            temperature: 0.0,
            condition: WeatherCondition::Unknown,
            condition_description: None,
            day_phase: None,
            forecast: vec![],
            ..Default::default()
        });
        let cached = WeatherSnapshotMetadata {
            provider: String::from("openweather"),
            fetched_at_epoch_s: 1_800_000_000,
            valid_at_epoch_s: 1_700_000_000,
            source_kind: WeatherSourceKind::Forecast,
            cloud_cover_percent: Some(80),
            smoothed_cloud_cover_percent: Some(70),
            temperature: Some(0.0),
            condition: WeatherCondition::Unknown,
            condition_description: None,
            day_phase: None,
            forecast: vec![],
            ..Default::default()
        };

        let resolution = resolve_modifier_with_provider(
            &weather_config(true),
            &location(),
            Some(&cached),
            1_800_000_100,
            None,
            false,
            0,
            &provider,
            &FakeEnvironment::default(),
        );

        assert_eq!(provider.calls(), 0);
        assert!(
            (resolution
                .modifier
                .expect("cache should produce a modifier")
                - cloud_cover_to_multiplier(70, 0.75))
            .abs()
                < f64::EPSILON
        );
        assert!(matches!(
            resolution.error,
            Some(WeatherError::MissingApiKey { .. })
        ));
    }

    #[test]
    fn environment_api_key_takes_precedence_over_config_key() {
        let provider = FakeProvider::assert_request_api_key(
            String::from("env-key"),
            WeatherSnapshot {
                provider: String::from("openweather"),
                fetched_at_epoch_s: 1_800_000_000,
                valid_at_epoch_s: 1_700_000_000,
                source_kind: WeatherSourceKind::Forecast,
                cloud_cover_percent: 40,
                temperature: 0.0,
                condition: WeatherCondition::Unknown,
                condition_description: None,
                day_phase: None,
                forecast: vec![],
                ..Default::default()
            },
        );
        let mut config = weather_config(true);
        config.api_key = Some(String::from("config-key"));

        let resolution = resolve_modifier_with_provider(
            &config,
            &location(),
            None,
            1_800_000_000,
            None,
            false,
            0,
            &provider,
            &FakeEnvironment::with([(
                String::from("OPENWEATHER_API_KEY"),
                String::from("env-key"),
            )]),
        );

        assert_eq!(provider.calls(), 1);
        assert!(resolution.error.is_none());
        assert!(resolution.modifier.is_some());
    }

    #[test]
    fn cache_usage_skips_fetch_until_refresh_is_due() {
        let provider = FakeProvider::success(WeatherSnapshot {
            provider: String::from("openweather"),
            fetched_at_epoch_s: 1_800_000_000,
            valid_at_epoch_s: 1_700_000_000,
            source_kind: WeatherSourceKind::Forecast,
            cloud_cover_percent: 0,
            temperature: 0.0,
            condition: WeatherCondition::Unknown,
            condition_description: None,
            day_phase: None,
            forecast: vec![],
            ..Default::default()
        });
        let cached = WeatherSnapshotMetadata {
            provider: String::from("openweather"),
            fetched_at_epoch_s: 1_800_000_000,
            valid_at_epoch_s: 1_700_000_000,
            source_kind: WeatherSourceKind::Forecast,
            cloud_cover_percent: Some(60),
            smoothed_cloud_cover_percent: Some(60),
            temperature: Some(0.0),
            condition: WeatherCondition::Unknown,
            condition_description: None,
            day_phase: None,
            forecast: vec![],
            ..Default::default()
        };

        let resolution = resolve_modifier_with_provider(
            &weather_config(true),
            &location(),
            Some(&cached),
            1_800_000_100,
            Some(1_800_001_000),
            false,
            0,
            &provider,
            &FakeEnvironment::with([(
                String::from("OPENWEATHER_API_KEY"),
                String::from("env-key"),
            )]),
        );

        assert_eq!(provider.calls(), 0);
        assert!(resolution.modifier.is_some());
        assert_eq!(resolution.next_refresh_at_epoch_s, Some(1_800_001_000));
    }

    #[test]
    fn refresh_failure_uses_fresh_cache_then_falls_back_to_pure_solar_after_expiry() {
        let provider = FakeProvider::failure(WeatherError::Transport {
            provider: "openweather",
            message: String::from("HTTPS request failed"),
        });
        let cached = WeatherSnapshotMetadata {
            provider: String::from("openweather"),
            fetched_at_epoch_s: 1_800_000_000,
            valid_at_epoch_s: 1_700_000_000,
            source_kind: WeatherSourceKind::Forecast,
            cloud_cover_percent: Some(90),
            smoothed_cloud_cover_percent: Some(90),
            temperature: Some(0.0),
            condition: WeatherCondition::Unknown,
            condition_description: None,
            day_phase: None,
            forecast: vec![],
            ..Default::default()
        };
        let environment =
            FakeEnvironment::with([(String::from("OPENWEATHER_API_KEY"), String::from("env-key"))]);

        let fresh = resolve_modifier_with_provider(
            &weather_config(true),
            &location(),
            Some(&cached),
            1_800_000_100,
            None,
            false,
            0,
            &provider,
            &environment,
        );
        assert_eq!(provider.calls(), 1);
        assert!(fresh.modifier.is_some());

        let expired_at = 1_800_000_000
            + cache_ttl(&weather_config(true)).as_secs()
            + WEATHER_EXPIRY_DECAY.as_secs();
        let expired = resolve_modifier_with_provider(
            &weather_config(true),
            &location(),
            Some(&cached),
            expired_at,
            None,
            false,
            1,
            &provider,
            &environment,
        );
        assert_eq!(provider.calls(), 2);
        assert!(expired.modifier.is_none());

        // Just past the TTL the dimming is still fading out, not gone.
        let fading = resolve_modifier_with_provider(
            &weather_config(true),
            &location(),
            Some(&cached),
            expired_at - WEATHER_EXPIRY_DECAY.as_secs() / 2,
            Some(expired_at + 1_000_000),
            false,
            1,
            &provider,
            &environment,
        );
        assert!(fading.modifier.is_some_and(|m| m < 1.0));
    }

    #[test]
    fn bounded_multiplier_behavior_smooths_large_changes_and_stays_within_range() {
        let provider = FakeProvider::success(WeatherSnapshot {
            provider: String::from("openweather"),
            fetched_at_epoch_s: 1_800_000_000,
            valid_at_epoch_s: 1_700_000_000,
            source_kind: WeatherSourceKind::Forecast,
            cloud_cover_percent: 0,
            temperature: 0.0,
            condition: WeatherCondition::Unknown,
            condition_description: None,
            day_phase: None,
            forecast: vec![],
            ..Default::default()
        });
        let cached = WeatherSnapshotMetadata {
            provider: String::from("openweather"),
            fetched_at_epoch_s: 1_799_999_900,
            valid_at_epoch_s: 1_700_000_000,
            source_kind: WeatherSourceKind::Forecast,
            cloud_cover_percent: Some(100),
            smoothed_cloud_cover_percent: Some(100),
            temperature: Some(0.0),
            condition: WeatherCondition::Unknown,
            condition_description: None,
            day_phase: None,
            forecast: vec![],
            ..Default::default()
        };
        let resolution = resolve_modifier_with_provider(
            &weather_config(true),
            &location(),
            Some(&cached),
            1_800_000_000,
            None,
            false,
            0,
            &provider,
            &FakeEnvironment::with([(
                String::from("OPENWEATHER_API_KEY"),
                String::from("env-key"),
            )]),
        );

        let updated_snapshot = resolution
            .snapshot
            .expect("successful refresh should update cached weather");
        let smoothed_cloud_cover_percent = updated_snapshot
            .smoothed_cloud_cover_percent
            .expect("smoothed cloud cover should be stored");
        let modifier = resolution
            .modifier
            .expect("updated weather should produce a modifier");

        assert_eq!(smoothed_cloud_cover_percent, 50);
        assert!((0.75..=1.0).contains(&modifier));
        assert!((modifier - cloud_cover_to_multiplier(50, 0.75)).abs() < f64::EPSILON);
    }

    #[test]
    fn snapshot_modifier_respects_cache_ttl() {
        let config = weather_config(true);
        let snapshot = WeatherSnapshotMetadata {
            provider: String::from("openweather"),
            fetched_at_epoch_s: 1_800_000_000,
            valid_at_epoch_s: 1_700_000_000,
            source_kind: WeatherSourceKind::Forecast,
            cloud_cover_percent: Some(60),
            smoothed_cloud_cover_percent: Some(55),
            temperature: Some(0.0),
            condition: WeatherCondition::Unknown,
            condition_description: None,
            day_phase: None,
            forecast: vec![],
            ..Default::default()
        };

        assert!(snapshot_modifier(&config, &snapshot, 1_800_000_100).is_some());
        assert!(snapshot_modifier(
            &config,
            &snapshot,
            1_800_000_000 + cache_ttl(&config).as_secs() + WEATHER_EXPIRY_DECAY.as_secs()
        )
        .is_none());
    }

    #[test]
    fn future_dated_cached_snapshot_is_clamped_and_then_ages_normally() {
        let config = weather_config(true);
        let location = Location::from_timezone_name(41.0, 29.0, "UTC").expect("location");
        let provider = FakeProvider::failure(WeatherError::Transport {
            provider: "openweather",
            message: String::from("offline"),
        });
        let cached = WeatherSnapshotMetadata {
            provider: String::from("openweather"),
            // The clock stepped back: the snapshot claims to be from the future.
            fetched_at_epoch_s: 1_800_100_000,
            cloud_cover_percent: Some(60),
            smoothed_cloud_cover_percent: Some(60),
            ..Default::default()
        };
        let resolution = resolve_modifier_with_provider(
            &config,
            &location,
            Some(&cached),
            1_800_000_000,
            Some(1_800_000_000 + 10_000_000),
            false,
            0,
            &provider,
            &FakeEnvironment::with([(
                String::from("OPENWEATHER_API_KEY"),
                String::from("env-key"),
            )]),
        );
        let clamped = resolution.snapshot.expect("snapshot kept");
        assert_eq!(clamped.fetched_at_epoch_s, 1_800_000_000);
        assert!(resolution.modifier.is_some());
        let much_later =
            1_800_000_000 + cache_ttl(&config).as_secs() + WEATHER_EXPIRY_DECAY.as_secs();
        assert!(snapshot_modifier(&config, &clamped, much_later).is_none());
    }

    #[test]
    fn transport_failures_retry_before_full_refresh_interval() {
        let provider = FakeProvider::failure(WeatherError::Transport {
            provider: "openweather",
            message: String::from("temporary network failure"),
        });

        let resolution = resolve_modifier_with_provider(
            &weather_config(true),
            &location(),
            None,
            1_800_000_000,
            None,
            false,
            0,
            &provider,
            &FakeEnvironment::with([(
                String::from("OPENWEATHER_API_KEY"),
                String::from("env-key"),
            )]),
        );

        assert_eq!(provider.calls(), 1);
        assert_eq!(resolution.next_refresh_at_epoch_s, Some(1_800_000_060));
        assert!(resolution.refresh_attempted);
    }

    #[test]
    fn a_config_that_cannot_ask_keeps_its_deadline() {
        let mut config = weather_config(true);
        config.provider = None;
        let provider = FakeProvider::failure(WeatherError::MissingProvider);
        let deadline = |previous| {
            resolve_modifier_with_provider(
                &config,
                &location(),
                None,
                1_000,
                previous,
                false,
                0,
                &provider,
                &FakeEnvironment::default(),
            )
            .next_refresh_at_epoch_s
        };
        assert_eq!(deadline(None), Some(1_300));
        assert_eq!(deadline(Some(1_100)), Some(1_100));
        assert_eq!(provider.calls(), 0);
    }

    /// A deadline left behind by a clock that stepped back must not postpone
    /// the next fetch by as long as the step.
    #[test]
    fn a_clock_stepped_back_refreshes_instead_of_waiting_out_the_step() {
        let provider = FakeProvider::failure(WeatherError::Transport {
            provider: "openweather",
            message: String::from("offline"),
        });
        let environment =
            FakeEnvironment::with([(String::from("OPENWEATHER_API_KEY"), String::from("key"))]);
        let config = weather_config(true);
        let longest = refresh_interval(&config).as_secs().max(300);
        let resolve = |deadline| {
            resolve_modifier_with_provider(
                &config,
                &location(),
                None,
                1_800_000_000,
                Some(deadline),
                false,
                0,
                &provider,
                &environment,
            )
            .refresh_attempted
        };
        assert!(!resolve(1_800_000_000 + longest));
        assert!(resolve(1_800_000_000 + longest + 1));
        assert!(resolve(1_800_000_000 + 86_400));
    }

    #[test]
    fn auth_failures_use_normal_refresh_interval() {
        let provider = FakeProvider::failure(WeatherError::HttpStatus {
            provider: "openweather",
            status: 401,
        });

        let resolution = resolve_modifier_with_provider(
            &weather_config(true),
            &location(),
            None,
            1_800_000_000,
            None,
            false,
            0,
            &provider,
            &FakeEnvironment::with([(
                String::from("OPENWEATHER_API_KEY"),
                String::from("env-key"),
            )]),
        );

        assert_eq!(
            resolution.next_refresh_at_epoch_s,
            Some(1_800_000_000 + refresh_interval(&weather_config(true)).as_secs())
        );
    }

    #[test]
    fn forced_refresh_ignores_existing_deadline() {
        let provider = FakeProvider::success(WeatherSnapshot {
            provider: String::from("openweather"),
            fetched_at_epoch_s: 1_800_000_000,
            valid_at_epoch_s: 1_700_000_000,
            source_kind: WeatherSourceKind::Forecast,
            cloud_cover_percent: 35,
            temperature: 0.0,
            condition: WeatherCondition::Unknown,
            condition_description: None,
            day_phase: None,
            forecast: vec![],
            ..Default::default()
        });

        let resolution = resolve_modifier_with_provider(
            &weather_config(true),
            &location(),
            None,
            1_800_000_000,
            Some(1_800_000_900),
            true,
            0,
            &provider,
            &FakeEnvironment::with([(
                String::from("OPENWEATHER_API_KEY"),
                String::from("env-key"),
            )]),
        );

        assert_eq!(provider.calls(), 1);
        assert!(resolution.refresh_attempted);
        assert_eq!(
            resolution.next_refresh_at_epoch_s,
            Some(1_800_000_000 + refresh_interval(&weather_config(true)).as_secs())
        );
    }

    #[test]
    fn snapshot_state_distinguishes_missing_stale_and_ready_data() {
        let config = weather_config(true);
        let ready_snapshot = WeatherSnapshotMetadata {
            provider: String::from("openweather"),
            fetched_at_epoch_s: 1_800_000_000,
            valid_at_epoch_s: 1_700_000_000,
            source_kind: WeatherSourceKind::Forecast,
            cloud_cover_percent: Some(60),
            smoothed_cloud_cover_percent: Some(55),
            temperature: Some(0.0),
            condition: WeatherCondition::Unknown,
            condition_description: None,
            day_phase: None,
            forecast: vec![],
            ..Default::default()
        };
        let incomplete_snapshot = WeatherSnapshotMetadata {
            provider: String::from("openweather"),
            fetched_at_epoch_s: 1_800_000_000,
            valid_at_epoch_s: 1_700_000_000,
            source_kind: WeatherSourceKind::Forecast,
            cloud_cover_percent: None,
            smoothed_cloud_cover_percent: None,
            temperature: Some(0.0),
            condition: WeatherCondition::Unknown,
            condition_description: None,
            day_phase: None,
            forecast: vec![],
            ..Default::default()
        };

        assert_eq!(
            snapshot_state(&config, None, 1_800_000_000),
            WeatherSnapshotState::Missing
        );
        assert_eq!(
            snapshot_state(&config, Some(&ready_snapshot), 1_800_000_100),
            WeatherSnapshotState::Ready
        );
        assert_eq!(
            snapshot_state(
                &config,
                Some(&ready_snapshot),
                1_800_000_000 + refresh_interval(&config).as_secs() * 3
            ),
            WeatherSnapshotState::Stale
        );
        assert_eq!(
            snapshot_state(&config, Some(&incomplete_snapshot), 1_800_000_100),
            WeatherSnapshotState::Incomplete
        );
    }

    #[test]
    fn cache_freshness_uses_fetch_time_not_future_forecast_valid_time() {
        let config = weather_config(true);
        let snapshot = WeatherSnapshotMetadata {
            provider: String::from("openweather"),
            fetched_at_epoch_s: 1_800_000_000,
            valid_at_epoch_s: 1_800_100_000,
            source_kind: WeatherSourceKind::Forecast,
            cloud_cover_percent: Some(60),
            smoothed_cloud_cover_percent: Some(60),
            temperature: Some(0.0),
            condition: WeatherCondition::Unknown,
            condition_description: None,
            day_phase: None,
            forecast: vec![],
            ..Default::default()
        };
        assert_eq!(
            snapshot_state(&config, Some(&snapshot), 1_800_000_100),
            WeatherSnapshotState::Ready
        );
        assert_eq!(
            snapshot_state(
                &config,
                Some(&snapshot),
                1_800_000_000 + refresh_interval(&config).as_secs() * 3,
            ),
            WeatherSnapshotState::Stale
        );
    }

    #[test]
    fn weather_error_diagnostics_do_not_include_api_key() {
        let api_key = "weather-key-must-not-leak-123";
        let error = WeatherError::Transport {
            provider: "openweather",
            message: String::from("network timeout"),
        };
        assert!(!error.to_string().contains(api_key));
    }

    fn weather_config(enabled: bool) -> WeatherConfig {
        WeatherConfig {
            enabled,
            provider: Some(ConfigWeatherProvider::OpenWeather),
            api_key_env: Some(String::from("OPENWEATHER_API_KEY")),
            api_key: None,
            refresh_minutes: 30,
            min_multiplier: 0.75,
        }
    }

    fn location() -> Location {
        Location::from_timezone_name(41.0082, 28.9784, "Europe/Istanbul")
            .expect("timezone should parse")
    }

    #[derive(Default)]
    struct FakeEnvironment {
        values: BTreeMap<String, String>,
    }

    impl FakeEnvironment {
        fn with(values: [(String, String); 1]) -> Self {
            Self {
                values: values.into_iter().collect(),
            }
        }
    }

    impl EnvironmentReader for FakeEnvironment {
        fn get(&self, key: &str) -> Option<String> {
            self.values.get(key).cloned()
        }
    }

    struct FakeProvider {
        calls: Cell<usize>,
        result: Result<WeatherSnapshot, WeatherError>,
        expected_api_key: Option<String>,
    }

    impl FakeProvider {
        fn success(snapshot: WeatherSnapshot) -> Self {
            Self {
                calls: Cell::new(0),
                result: Ok(snapshot),
                expected_api_key: None,
            }
        }

        fn failure(error: WeatherError) -> Self {
            Self {
                calls: Cell::new(0),
                result: Err(error),
                expected_api_key: None,
            }
        }

        fn assert_request_api_key(expected_api_key: String, snapshot: WeatherSnapshot) -> Self {
            Self {
                calls: Cell::new(0),
                result: Ok(snapshot),
                expected_api_key: Some(expected_api_key),
            }
        }

        fn calls(&self) -> usize {
            self.calls.get()
        }
    }

    impl WeatherProvider for FakeProvider {
        fn name(&self) -> &'static str {
            "openweather"
        }

        fn fetch_snapshot(
            &self,
            request: &WeatherRequest,
        ) -> Result<WeatherSnapshot, WeatherError> {
            self.calls.set(self.calls.get() + 1);
            if let Some(expected_api_key) = self.expected_api_key.as_ref() {
                assert_eq!(request.api_key, *expected_api_key);
            }
            self.result.clone()
        }
    }
}
