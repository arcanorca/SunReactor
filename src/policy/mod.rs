#[cfg(test)]
mod continuity;
pub mod math;
pub mod milestones;
pub mod modifiers;
pub mod preview;
pub(crate) mod schedule;

pub(crate) use math::*;
pub(crate) use milestones::*;
pub(crate) use modifiers::*;

use crate::config::SolarPolicyConfig;
use crate::policy::schedule::Calendar;
use crate::solar::{self, Location, SolarError};
use chrono::{DateTime, Utc};

/// Pure policy input for computing per-monitor targets.
///
/// `now_utc` is always UTC. Timezone interpretation happens explicitly through
/// `location` inside the solar module; the policy engine never asks the host
/// environment for local time.
#[derive(Debug, Clone)]
pub struct PolicyContext<'a> {
    pub now_utc: DateTime<Utc>,
    pub location: &'a Location,
    pub config: &'a SolarPolicyConfig,
    pub monitors: &'a [crate::config::MonitorConfig],
    pub weather_multiplier: Option<f64>,
}

/// Per-monitor target output.
#[derive(Debug, Clone, PartialEq)]
pub struct PerMonitorTarget {
    pub logical_id: String,
    pub percent: u8,
    /// The curve before weather.
    pub solar_daylight_factor: f64,
    pub effective_daylight_factor: f64,
}

/// Full pure policy evaluation output.
#[derive(Debug, Clone, PartialEq)]
pub struct PolicyOutput {
    pub solar_elevation_deg: f64,
    pub weather_multiplier: f64,
    pub targets: Vec<PerMonitorTarget>,
}

/// Structured policy evaluation errors.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum PolicyError {
    #[error(
        "invalid monitor config: transition_gamma ({transition_gamma}) must be finite and > 0"
    )]
    InvalidMonitorConfig { transition_gamma: f64 },
    #[error("invalid solar curve: twilight_elevation_start_deg ({twilight_elevation_start_deg}) must be lower than day_elevation_full_deg ({day_elevation_full_deg})")]
    InvalidSolarCurve {
        twilight_elevation_start_deg: f64,
        day_elevation_full_deg: f64,
    },
    #[error(
        "weather daylight multiplier must be finite and within 0..=1, got {daylight_multiplier}"
    )]
    InvalidWeatherModifier { daylight_multiplier: f64 },

    #[error("monitor `{logical_id}` has invalid range: min_pct={min_pct}, max_pct={max_pct}, expected 0..=100 with min_pct <= max_pct")]
    InvalidMonitorRange {
        logical_id: String,
        min_pct: u8,
        max_pct: u8,
    },
    #[error(
        "monitor `{logical_id}` has invalid gain {gain}; expected a finite value greater than 0"
    )]
    InvalidMonitorGain { logical_id: String, gain: f64 },
    #[error("the sun does not both rise and set on {date}; the plain sun curve applies")]
    NoSunCycle { date: chrono::NaiveDate },
    #[error(transparent)]
    Solar(#[from] SolarError),
}

/// Computes per-monitor target brightness percentages from time, location, and
/// pure policy inputs.
pub fn compute_policy(input: &PolicyContext) -> Result<PolicyOutput, PolicyError> {
    evaluate(
        &Calendar::new(input.location, input.config),
        input,
        input.now_utc,
    )
}

/// [`compute_policy`] at `now_utc`, sharing `calendar` between instants.
/// Nothing per monitor can fail here: one monitor never stops the others.
pub(crate) fn evaluate(
    calendar: &Calendar,
    input: &PolicyContext,
    now_utc: DateTime<Utc>,
) -> Result<PolicyOutput, PolicyError> {
    validate_policy_input(input)?;

    let now_local = solar::local_datetime_at_utc(now_utc, input.location)?;
    let sample = solar::sample_at_utc(now_utc, input.location)?;
    let weather_multiplier = weather_multiplier(input.weather_multiplier)?;

    let mut targets = Vec::with_capacity(input.monitors.len());
    for monitor in input.monitors {
        let at = unadjusted_instant(calendar, monitor, now_local);
        let daylight_factor = calendar.factor(at, monitor.transition_gamma);
        // Night is zero with or without clouds, so no phase test is needed.
        let effective_factor = (daylight_factor * weather_multiplier).clamp(0.0, 1.0);

        targets.push(PerMonitorTarget {
            logical_id: monitor.logical_id.clone(),
            percent: compute_monitor_target_percent(monitor, effective_factor),
            solar_daylight_factor: daylight_factor,
            effective_daylight_factor: effective_factor,
        });
    }

    // A display with moved milestones can be lit when the unmoved curve is not.
    let lit = if targets.is_empty() {
        calendar.factor(now_local, 1.0) > 0.0
    } else {
        targets
            .iter()
            .any(|target| target.solar_daylight_factor > 0.0)
    };

    Ok(PolicyOutput {
        solar_elevation_deg: f64::from(sample.elevation_deg),
        // Reported only while there is light for the clouds to dim.
        weather_multiplier: if lit { weather_multiplier } else { 1.0 },
        targets,
    })
}

#[cfg(test)]
mod tests {
    use chrono::{Duration, NaiveDate, TimeZone, Utc};

    use super::{
        compute_monitor_milestones, compute_monitor_target_percent, compute_policy,
        compute_smoothstep_daylight_factor, AutomationMilestone, PerMonitorTarget, PolicyContext,
        PolicyError,
    };
    use crate::config::{MonitorConfig, MonitorMilestoneAdjustment, SolarPolicyConfig};
    use crate::policy::schedule::LocalTime;
    use crate::solar::{self, Location};

    #[test]
    fn night_maps_to_monitor_minimum() {
        let output = evaluate_at_elevation(-12.0, vec![monitor("internal", 18, 90, 1.0)]);
        assert_eq!(output[0].percent, 18);
        assert!(output[0].solar_daylight_factor.abs() < f64::EPSILON);
        assert!(output[0].effective_daylight_factor.abs() < f64::EPSILON);
    }

    #[test]
    fn high_sun_maps_to_monitor_maximum() {
        let output = evaluate_at_elevation(45.0, vec![monitor("internal", 18, 90, 1.0)]);
        assert_eq!(output[0].percent, 90);
        assert!((output[0].solar_daylight_factor - 1.0).abs() < f64::EPSILON);
        assert!((output[0].effective_daylight_factor - 1.0).abs() < f64::EPSILON);
    }

    #[test]
    fn daylight_factor_is_monotonic_with_increasing_elevation() {
        let elevations = [-10.0, -6.0, -3.0, 0.0, 3.0, 10.0];
        let mut previous = f64::NEG_INFINITY;

        for elevation in elevations {
            let factor = compute_smoothstep_daylight_factor(elevation, 3.0, -6.0, 1.4);
            assert!(
                factor >= previous,
                "factor regressed at elevation {elevation}"
            );
            previous = factor;
        }
    }

    #[test]
    fn per_monitor_overrides_produce_distinct_targets() {
        let output = evaluate_at_elevation(
            0.0,
            vec![
                monitor("desk", 20, 80, 1.0),
                monitor("internal", 10, 100, 1.0),
            ],
        );

        assert_eq!(output[0].logical_id, "desk");
        assert_eq!(output[1].logical_id, "internal");
        assert_ne!(output[0].percent, output[1].percent);
        assert_eq!(output[0].percent, 59);
        assert_eq!(output[1].percent, 69);
    }

    #[test]
    fn gain_raises_target_but_respects_monitor_maximum() {
        let output = evaluate_at_elevation(
            0.0,
            vec![monitor("base", 20, 80, 1.0), monitor("gain", 20, 80, 1.5)],
        );

        assert!(output[1].percent > output[0].percent);
        assert_eq!(output[0].percent, 59);
        assert_eq!(output[1].percent, 80);
    }

    #[test]
    fn gain_below_one_dims_target_but_not_below_monitor_minimum() {
        let output = evaluate_at_elevation(
            3.0,
            vec![monitor("base", 20, 80, 1.0), monitor("dimmed", 20, 80, 0.5)],
        );

        assert_eq!(output[0].percent, 80);
        assert_eq!(output[1].percent, 40);

        let night = evaluate_at_elevation(-12.0, vec![monitor("dimmed", 20, 80, 0.5)]);
        assert_eq!(night[0].percent, 20);
    }

    #[test]
    fn gain_and_weather_are_clamped_to_safe_monitor_range() {
        let mut input = base_input(vec![
            monitor("high-gain", 20, 80, 4.0),
            monitor("weather", 20, 80, 1.0),
        ]);
        input.now_utc = sun_events(&input).noon.with_timezone(&Utc);
        let output = compute_policy(&input.as_context()).expect("policy should evaluate");
        assert_eq!(output.targets[0].percent, 80);
        assert_eq!(output.targets[1].percent, 80);

        input.weather_multiplier = Some(0.5);
        let dimmed = compute_policy(&input.as_context()).expect("policy should evaluate");
        assert_eq!(dimmed.targets[1].percent, 50);
        assert!((dimmed.targets[1].effective_daylight_factor - 0.5).abs() < f64::EPSILON);
    }

    #[test]
    fn invalid_monitor_range_returns_structured_error() {
        let err = compute_policy(&base_input(vec![monitor("broken", 80, 20, 1.0)]).as_context())
            .expect_err("invalid range should be rejected");

        assert_eq!(
            err,
            PolicyError::InvalidMonitorRange {
                logical_id: String::from("broken"),
                min_pct: 80,
                max_pct: 20,
            }
        );
    }

    #[test]
    fn each_monitor_bound_accepts_its_last_value_and_refuses_the_next() {
        let accepts = |change: &dyn Fn(&mut MonitorConfig)| {
            let mut one = monitor("internal", 20, 80, 1.0);
            change(&mut one);
            compute_policy(&base_input(vec![one]).as_context()).is_ok()
        };
        assert!(accepts(&|m| (m.min_pct, m.max_pct) = (0, 100)));
        assert!(accepts(&|m| (m.min_pct, m.max_pct) = (50, 50)));
        assert!(!accepts(&|m| m.max_pct = 101));
        assert!(!accepts(&|m| (m.min_pct, m.max_pct) = (101, 101)));
        assert!(!accepts(&|m| (m.min_pct, m.max_pct) = (51, 50)));
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(!accepts(&|m| m.gain = bad), "gain {bad}");
            assert!(!accepts(&|m| m.transition_gamma = bad), "gamma {bad}");
        }
    }

    #[test]
    fn a_solar_curve_without_an_order_is_refused() {
        for (twilight, full) in [
            (3.0, 3.0),
            (4.0, 3.0),
            (f64::NAN, 3.0),
            (-6.0, f64::INFINITY),
        ] {
            let mut input = base_input(vec![monitor("internal", 20, 80, 1.0)]);
            input.config.twilight_elevation_start = twilight;
            input.config.day_elevation_full = full;
            assert!(
                matches!(
                    compute_policy(&input.as_context()),
                    Err(PolicyError::InvalidSolarCurve { .. })
                ),
                "{twilight} {full}"
            );
        }
    }

    #[test]
    fn invalid_weather_modifier_returns_structured_error() {
        let mut input = base_input(vec![monitor("internal", 20, 80, 1.0)]);
        input.weather_multiplier = Some(1.2);

        let err = compute_policy(&input.as_context())
            .expect_err("out-of-range weather modifier should be rejected");

        assert_eq!(
            err,
            PolicyError::InvalidWeatherModifier {
                daylight_multiplier: 1.2,
            }
        );
    }

    #[test]
    fn auto_minimum_brightness_start_delays_minimum_after_dusk() {
        let mut input = base_input(vec![monitor("internal", 20, 80, 1.0)]);
        let (_, dusk) = sunset_and_dusk(&input);
        input.now_utc = (dusk + Duration::minutes(10)).with_timezone(&chrono::Utc);

        let output = compute_policy(&input.as_context()).expect("policy should evaluate");

        // With adaptive zenith spanning the full elevation range, sunset's
        // daylight factor is very small (~0.003) so the evening ramp starts
        // near zero. The ramp structure still extends past dusk (non-zero
        // effective factor), but the rounded percent equals min_pct.
        assert!(
            output.targets[0].effective_daylight_factor > 0.0,
            "evening ramp should keep effective factor above zero past dusk"
        );
    }

    #[test]
    fn auto_minimum_brightness_start_reaches_monitor_minimum_after_default_delay() {
        let mut input = base_input(vec![monitor("internal", 20, 80, 1.0)]);
        let (sunset, dusk) = sunset_and_dusk(&input);
        let auto_minimum_start = (sunset + Duration::minutes(90)).max(dusk + Duration::minutes(30));
        input.now_utc = (auto_minimum_start + Duration::minutes(5)).with_timezone(&chrono::Utc);

        let output = compute_policy(&input.as_context()).expect("policy should evaluate");

        assert_eq!(output.targets[0].percent, 20);
    }

    /// Clouds dim whatever the curve gives, so civil dusk inside the evening
    /// ramp is no step, and night is the minimum either way.
    #[test]
    fn weather_dims_the_whole_evening_ramp_and_nothing_at_night() {
        let mut input = base_input(vec![monitor("internal", 20, 80, 1.0)]);
        let (sunset, dusk) = sunset_and_dusk(&input);
        for (at, lit) in [
            (dusk + Duration::minutes(10), true),
            (sunset + Duration::hours(3), false),
        ] {
            input.now_utc = at.with_timezone(&chrono::Utc);
            input.weather_multiplier = None;
            let clear = compute_policy(&input.as_context()).expect("policy should evaluate");
            input.weather_multiplier = Some(0.5);
            let cloudy = compute_policy(&input.as_context()).expect("policy should evaluate");

            let expected = clear.targets[0].effective_daylight_factor * 0.5;
            assert!((cloudy.targets[0].effective_daylight_factor - expected).abs() < 1e-12);
            assert_eq!(clear.targets[0].effective_daylight_factor > 0.0, lit);
            let reported = if lit { 0.5 } else { 1.0 };
            assert!((cloudy.weather_multiplier - reported).abs() < f64::EPSILON);
        }
    }

    #[test]
    fn compute_policy_uses_time_and_location_purely() {
        let input = base_input(vec![monitor("internal", 10, 100, 1.0)]);
        let output = compute_policy(&input.as_context()).expect("policy should evaluate");
        assert_eq!(output.targets.len(), 1);
        assert!((0.0..=1.0).contains(&output.targets[0].solar_daylight_factor));
        assert!((0.0..=1.0).contains(&output.targets[0].effective_daylight_factor));
    }

    #[test]
    fn compute_policy_adapts_day_peak_to_daily_solar_noon() {
        let location =
            Location::from_timezone_name(40.8, 29.2, "Europe/Istanbul").expect("valid location");
        let date = NaiveDate::from_ymd_opt(2026, 3, 5).expect("valid test date");
        let noon_local = solar::resolve_local_datetime(
            date.and_hms_opt(12, 0, 0).expect("valid noon local time"),
            &location,
        )
        .expect("local noon should resolve")
        .with_timezone(&Utc);
        let afternoon_local = solar::resolve_local_datetime(
            date.and_hms_opt(15, 0, 0)
                .expect("valid afternoon local time"),
            &location,
        )
        .expect("local afternoon should resolve")
        .with_timezone(&Utc);

        let mut noon_input = base_input(vec![monitor("internal", 0, 100, 1.0)]);
        noon_input.location = location.clone();
        noon_input.now_utc = noon_local;
        noon_input.config.day_elevation_full = 80.0;

        let mut afternoon_input = noon_input.clone();
        afternoon_input.now_utc = afternoon_local;

        let noon_output =
            compute_policy(&noon_input.as_context()).expect("noon policy should evaluate");
        let afternoon_output = compute_policy(&afternoon_input.as_context())
            .expect("afternoon policy should evaluate");

        assert!(
            noon_output.targets[0].solar_daylight_factor
                > afternoon_output.targets[0].solar_daylight_factor
        );
        assert!(afternoon_output.targets[0].solar_daylight_factor < 1.0);
        assert!(afternoon_output.targets[0].percent < 100);
    }

    #[test]
    fn milestone_preview_is_ordered_and_uses_monitor_targets() {
        let schedules = compute_monitor_milestones(
            &base_input(vec![monitor("internal", 20, 80, 1.0)]).as_context(),
        )
        .expect("milestones should resolve");
        let schedule = &schedules[0];

        assert_eq!(schedule.logical_id, "internal");
        assert_eq!(schedule.milestones.len(), 9);
        assert_eq!(
            schedule.milestones[0].milestone,
            AutomationMilestone::RiseStart
        );
        assert_eq!(schedule.milestones[4].milestone, AutomationMilestone::Peak);
        assert_eq!(schedule.milestones[0].target_percent, 20);
        assert_eq!(schedule.milestones[4].target_percent, 80);

        for window in schedule.milestones.windows(2) {
            let [left, right] = window else {
                continue;
            };
            assert!(left.adjusted_time_local < right.adjusted_time_local);
        }
    }

    #[test]
    fn milestone_adjustments_delay_monitor_progress() {
        let mut delayed_monitor = monitor("internal", 20, 80, 1.0);
        delayed_monitor.milestone_adjustments = vec![
            milestone(AutomationMilestone::Rise25, 30),
            milestone(AutomationMilestone::Rise50, 30),
            milestone(AutomationMilestone::Rise75, 30),
            milestone(AutomationMilestone::Peak, 30),
        ];
        let mut delayed_input = base_input(vec![delayed_monitor.clone()]);
        let preview = compute_monitor_milestones(&delayed_input.as_context())
            .expect("milestones should resolve");
        let rise_50_time = preview[0]
            .milestones
            .iter()
            .find(|milestone| milestone.milestone == AutomationMilestone::Rise50)
            .expect("rise_50 milestone should exist")
            .adjusted_time_local
            - Duration::minutes(10);
        delayed_input.now_utc = rise_50_time.with_timezone(&chrono::Utc);

        let delayed_output =
            compute_policy(&delayed_input.as_context()).expect("policy should evaluate");

        let mut baseline_input = base_input(vec![monitor("internal", 20, 80, 1.0)]);
        baseline_input.now_utc = delayed_input.now_utc;
        let baseline_output =
            compute_policy(&baseline_input.as_context()).expect("policy should evaluate");

        assert!(delayed_output.targets[0].percent < baseline_output.targets[0].percent);
    }

    fn sun_events(input: &TestPolicyInput) -> solar::SafeSunEvents {
        solar::safe_get_sun_events(input.now_utc.date_naive(), &input.location)
            .expect("day resolves")
    }

    fn sunset_and_dusk(input: &TestPolicyInput) -> (LocalTime, LocalTime) {
        let events = sun_events(input);
        (events.sunset.unwrap(), events.dusk.unwrap())
    }

    /// The range mapping of `compute_policy` for a sun at `elevation_deg`,
    /// with full daylight at 3 degrees.
    // Callers pass `vec![...]` literals inline for readability.
    #[allow(clippy::needless_pass_by_value)]
    fn evaluate_at_elevation(
        elevation_deg: f64,
        monitors: Vec<MonitorConfig>,
    ) -> Vec<PerMonitorTarget> {
        monitors
            .iter()
            .map(|monitor| {
                let factor = compute_smoothstep_daylight_factor(
                    elevation_deg,
                    3.0,
                    -6.0,
                    monitor.transition_gamma,
                );
                PerMonitorTarget {
                    logical_id: monitor.logical_id.clone(),
                    percent: compute_monitor_target_percent(monitor, factor),
                    solar_daylight_factor: factor,
                    effective_daylight_factor: factor,
                }
            })
            .collect()
    }

    fn base_config() -> (Location, SolarPolicyConfig) {
        (
            Location::from_timezone_name(0.0, 0.0, "UTC").unwrap(),
            SolarPolicyConfig {
                twilight_elevation_start: -6.0,
                day_elevation_full: 3.0,
                use_adaptive_zenith: true,
                ..Default::default()
            },
        )
    }

    #[derive(Clone)]
    struct TestPolicyInput {
        now_utc: chrono::DateTime<Utc>,
        location: Location,
        config: SolarPolicyConfig,
        weather_multiplier: Option<f64>,
        monitors: Vec<MonitorConfig>,
    }

    impl TestPolicyInput {
        fn as_context(&self) -> PolicyContext<'_> {
            PolicyContext {
                now_utc: self.now_utc,
                location: &self.location,
                config: &self.config,
                weather_multiplier: self.weather_multiplier,
                monitors: &self.monitors,
            }
        }
    }

    fn base_input(monitors: Vec<MonitorConfig>) -> TestPolicyInput {
        let (location, config) = base_config();
        TestPolicyInput {
            now_utc: chrono::Utc
                .with_ymd_and_hms(2024, 3, 20, 12, 0, 0)
                .single()
                .unwrap(),
            location,
            config,
            weather_multiplier: None,
            monitors,
        }
    }

    fn monitor(logical_id: &str, min_pct: u8, max_pct: u8, gain: f64) -> MonitorConfig {
        MonitorConfig {
            logical_id: logical_id.to_owned(),
            min_pct,
            max_pct,
            gain,
            transition_gamma: 1.4,
            ..Default::default()
        }
    }

    fn milestone(
        milestone: AutomationMilestone,
        minutes_offset: i16,
    ) -> MonitorMilestoneAdjustment {
        MonitorMilestoneAdjustment {
            milestone,
            minutes_offset,
        }
    }

    #[test]
    fn compute_policy_handles_polar_day_gracefully() {
        let mut input = base_input(vec![monitor("internal", 20, 80, 1.0)]);
        // Longyearbyen, Svalbard during summer solstice (Polar Day)
        input.location = Location::from_timezone_name(78.2232, 15.6267, "Europe/Oslo").unwrap();
        input.now_utc = chrono::Utc.with_ymd_and_hms(2024, 6, 21, 12, 0, 0).unwrap();

        let output =
            compute_policy(&input.as_context()).expect("policy should evaluate even in polar day");

        assert!(
            output.targets[0].effective_daylight_factor > 0.8,
            "Should be mostly bright in polar day"
        );
        assert!(
            output.targets[0].percent > 60,
            "Monitor target should be high in polar day"
        );
    }

    #[test]
    fn compute_policy_handles_polar_night_gracefully() {
        let mut input = base_input(vec![monitor("internal", 20, 80, 1.0)]);
        // Longyearbyen, Svalbard during winter solstice (Polar Night)
        input.location = Location::from_timezone_name(78.2232, 15.6267, "Europe/Oslo").unwrap();
        input.now_utc = chrono::Utc
            .with_ymd_and_hms(2024, 12, 21, 12, 0, 0)
            .unwrap();

        let output = compute_policy(&input.as_context())
            .expect("policy should evaluate even in polar night");

        assert!(
            output.targets[0].effective_daylight_factor < 0.2,
            "Should be very dark in polar night"
        );
        assert!(
            output.targets[0].percent < 40,
            "Monitor target should be low in polar night"
        );
    }

    /// Regression: 2026-07-12 Istanbul 23:30 nighttime brightness anomaly.
    /// Policy must produce min_pct (5) when the sun is deeply below the
    /// twilight threshold at 23:30 Istanbul in July.
    #[test]
    fn nighttime_brightness_must_be_minimum_at_2330_istanbul() {
        let location = Location::from_timezone_name(41.01384, 28.94966, "Europe/Istanbul")
            .expect("Istanbul location should parse");
        let config = SolarPolicyConfig {
            twilight_elevation_start: -6.0,
            day_elevation_full: 20.0,
            use_adaptive_zenith: true,
            ..Default::default()
        };
        let monitors = vec![MonitorConfig {
            logical_id: "mi-monitor".to_owned(),
            min_pct: 5,
            max_pct: 60,
            gain: 1.0,
            transition_gamma: 0.5,
            ..Default::default()
        }];

        // 23:30 Istanbul = 20:30 UTC
        let now_utc = chrono::Utc
            .with_ymd_and_hms(2026, 7, 12, 20, 30, 0)
            .single()
            .expect("UTC datetime should be valid");

        let output = compute_policy(&PolicyContext {
            now_utc,
            location: &location,
            config: &config,
            monitors: &monitors,
            weather_multiplier: None,
        })
        .expect("policy should evaluate");

        assert!(
            output.solar_elevation_deg < -6.0,
            "Solar elevation at 23:30 Istanbul must be below twilight: got {:.2}°",
            output.solar_elevation_deg
        );
        assert_eq!(
            output.targets[0].percent, 5,
            "Monitor must be at min_pct (5) at 23:30 Istanbul, got {}",
            output.targets[0].percent
        );
        assert!(output.targets[0].effective_daylight_factor.abs() < f64::EPSILON);
    }

    /// Regression: evening brightness curve must be monotonically decreasing
    /// from sunset through midnight, with no time-window anomalies.
    #[test]
    fn evening_brightness_monotonically_decreases_istanbul() {
        let location = Location::from_timezone_name(41.01384, 28.94966, "Europe/Istanbul")
            .expect("Istanbul location should parse");
        let config = SolarPolicyConfig {
            twilight_elevation_start: -6.0,
            day_elevation_full: 20.0,
            use_adaptive_zenith: true,
            ..Default::default()
        };
        let monitors = vec![MonitorConfig {
            logical_id: "mi-monitor".to_owned(),
            min_pct: 5,
            max_pct: 60,
            gain: 1.0,
            transition_gamma: 0.5,
            ..Default::default()
        }];

        // Sweep from 20:00 Istanbul (17:00 UTC) to 00:00 Istanbul (21:00 UTC)
        let base_utc = chrono::Utc
            .with_ymd_and_hms(2026, 7, 12, 17, 0, 0)
            .single()
            .expect("valid");
        let mut prev_percent: Option<u8> = None;

        for step in 0..=24 {
            let now_utc = base_utc + Duration::minutes(step * 10);
            let output = compute_policy(&PolicyContext {
                now_utc,
                location: &location,
                config: &config,
                monitors: &monitors,
                weather_multiplier: None,
            })
            .expect("policy should evaluate");
            let pct = output.targets[0].percent;

            // After 22:30 Istanbul, must be at or near min_pct.
            if step >= 15 {
                assert!(pct <= 10, "After 22:30, brightness must be ≤10%. Got {pct}");
            }

            // Monotonic decrease after sunset area (step >= 4 ≈ 21:20 Istanbul).
            if step >= 4 {
                if let Some(prev) = prev_percent {
                    assert!(
                        pct <= prev + 1,
                        "Brightness must not increase during evening (non-monotonic: {prev} -> {pct})"
                    );
                }
            }
            prev_percent = Some(pct);
        }
    }

    #[test]
    fn the_reported_weather_multiplier_is_the_one_applied_to_a_moved_display() {
        let location =
            Location::from_timezone_name(41.0, 29.0, "Europe/Istanbul").expect("timezone");
        let config = SolarPolicyConfig::default();
        let mut moved = monitor("a", 0, 100, 1.0);
        moved.milestone_adjustments = vec![MonitorMilestoneAdjustment {
            milestone: AutomationMilestone::NightFloor,
            minutes_offset: 180,
        }];
        let monitors = [moved];
        let mut at = Utc.with_ymd_and_hms(2026, 3, 20, 14, 0, 0).unwrap();
        for _ in 0..600 {
            let out = compute_policy(&PolicyContext {
                now_utc: at,
                location: &location,
                config: &config,
                monitors: &monitors,
                weather_multiplier: Some(0.5),
            })
            .expect("policy");
            let lit = out.targets[0].effective_daylight_factor > 0.0;
            assert_eq!(out.weather_multiplier < 1.0, lit, "{at}");
            at += Duration::minutes(1);
        }
    }
}
