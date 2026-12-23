//! The property the curve is built around: it never steps. Every minute of a
//! year, from the tropics to the polar circle, with DST changes, white nights,
//! polar days and polar nights.

use chrono::{DateTime, Duration, TimeZone, Utc};

use crate::config::{MonitorConfig, MonitorMilestoneAdjustment, SolarPolicyConfig};
use crate::policy::schedule::Calendar;
use crate::policy::{evaluate, AutomationMilestone as Milestone, PolicyContext};
use crate::solar::Location;

/// A change this small per minute is no step, whatever its neighbours do.
const NOISE: f64 = 0.004;
/// A step is a change far beyond the slope on both sides of it.
const BEYOND_SLOPE: f64 = 3.0;

fn monitors() -> Vec<MonitorConfig> {
    let monitor = |id: &str, gamma, offsets: &[(Milestone, i16)]| MonitorConfig {
        logical_id: id.to_owned(),
        transition_gamma: gamma,
        milestone_adjustments: offsets
            .iter()
            .map(|&(milestone, minutes_offset)| MonitorMilestoneAdjustment {
                milestone,
                minutes_offset,
            })
            .collect(),
        ..MonitorConfig::default()
    };
    vec![
        monitor("steep", 0.5, &[]),
        monitor(
            "moved",
            1.0,
            &[(Milestone::RiseStart, -30), (Milestone::NightFloor, 45)],
        ),
    ]
}

fn assert_no_step(latitude: f64, longitude: f64, zone: &str, config: &SolarPolicyConfig) {
    let location = Location::from_timezone_name(latitude, longitude, zone).unwrap();
    let monitors = monitors();
    let calendar = Calendar::new(&location, config);
    let first: DateTime<Utc> = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
    let context = PolicyContext {
        now_utc: first,
        location: &location,
        config,
        monitors: &monitors,
        weather_multiplier: Some(0.6),
    };

    // The last four values of each monitor's curve: a step shows between the
    // middle two.
    let mut window = vec![[0.0_f64; 4]; monitors.len()];
    for minute in 0..=366 * 24 * 60 {
        let at = first + Duration::minutes(minute);
        let output = evaluate(&calendar, &context, at).unwrap();
        for (values, target) in window.iter_mut().zip(&output.targets) {
            values.rotate_left(1);
            values[3] = target.effective_daylight_factor;
            if minute < 3 {
                continue;
            }
            let change = |from: usize| (values[from + 1] - values[from]).abs();
            let around = change(0).max(change(2));
            assert!(
                change(1) <= NOISE.max(BEYOND_SLOPE * around),
                "{zone} {}: {} steps {values:?}",
                at - Duration::minutes(2),
                target.logical_id,
            );
        }
    }
}

macro_rules! no_step {
    ($($name:ident: $latitude:expr, $longitude:expr, $zone:expr;)*) => {$(
        #[test]
        fn $name() {
            assert_no_step($latitude, $longitude, $zone, &SolarPolicyConfig::default());
        }
    )*};
}

no_step! {
    equator: 0.35, 32.58, "Africa/Kampala";
    new_york_dst: 40.71, -74.01, "America/New_York";
    berlin_dst: 52.52, 13.41, "Europe/Berlin";
    cairo_dst_midnight: 30.04, 31.24, "Africa/Cairo";
    anchorage_white_nights: 61.22, -149.90, "America/Anchorage";
    nome_sunset_after_midnight: 64.50, -165.41, "America/Nome";
    tromso_polar_day_and_night: 69.65, 18.96, "Europe/Oslo";
    santiago_dst_midnight: -33.45, -70.67, "America/Santiago";
    ushuaia: -54.80, -68.30, "America/Argentina/Ushuaia";
}

// One test per year of minutes, so that they run side by side.
fn assert_no_step_with_twilight(twilight_elevation_start: f64) {
    let config = SolarPolicyConfig {
        twilight_elevation_start,
        day_elevation_full: 25.0,
        use_adaptive_zenith: false,
        ..SolarPolicyConfig::default()
    };
    assert_no_step(64.50, -165.41, "America/Nome", &config);
}

#[test]
fn a_configured_plateau_from_nautical_twilight() {
    assert_no_step_with_twilight(-12.0);
}

#[test]
fn a_configured_plateau_from_minus_three_degrees() {
    assert_no_step_with_twilight(-3.0);
}

#[test]
fn a_configured_plateau_from_the_horizon() {
    assert_no_step_with_twilight(0.0);
}

#[test]
fn a_timezone_far_from_the_longitude() {
    assert_no_step(
        52.52,
        13.41,
        "Pacific/Auckland",
        &SolarPolicyConfig::default(),
    );
}
