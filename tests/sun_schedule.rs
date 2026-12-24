//! The sun schedule over a whole year where it is hardest: DST that skips
//! midnight, white nights, polar day and night, and clocks far from the sun.

use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use sunreactor::config::{MonitorConfig, MonitorMilestoneAdjustment, SolarPolicyConfig};
use sunreactor::policy::milestones::AutomationMilestone as Milestone;
use sunreactor::policy::preview::{day_curve, PreviewInputs, DAY_CURVE_STEP_MINUTES};
use sunreactor::policy::{compute_policy, PolicyContext, PolicyError};
use sunreactor::solar::{safe_get_sun_events, sample_at_utc, Location};

fn monitor(id: &str, adjustments: &[(Milestone, i16)]) -> MonitorConfig {
    MonitorConfig {
        logical_id: id.to_owned(),
        min_pct: 5,
        max_pct: 100,
        milestone_adjustments: adjustments
            .iter()
            .map(|&(milestone, minutes_offset)| MonitorMilestoneAdjustment {
                milestone,
                minutes_offset,
            })
            .collect(),
        ..MonitorConfig::default()
    }
}

/// No adjustment, an adjustment of zero, and moved milestones.
fn monitors() -> Vec<MonitorConfig> {
    vec![
        monitor("plain", &[]),
        monitor(
            "zero",
            &[(Milestone::Rise50, 0), (Milestone::NightFloor, 0)],
        ),
        monitor(
            "moved",
            &[(Milestone::RiseStart, -30), (Milestone::NightFloor, 60)],
        ),
    ]
}

fn percents(location: &Location, monitors: &[MonitorConfig], at: DateTime<Utc>) -> Vec<u8> {
    let output = compute_policy(&PolicyContext {
        now_utc: at,
        location,
        config: &SolarPolicyConfig::default(),
        monitors,
        weather_multiplier: None,
    })
    .unwrap_or_else(|error| panic!("{} {at}: {error}", location.timezone_name));
    output.targets.iter().map(|target| target.percent).collect()
}

fn check_year(latitude: f64, longitude: f64, zone: &str) {
    let location = Location::from_timezone_name(latitude, longitude, zone).unwrap();
    let config = SolarPolicyConfig::default();
    let monitors = monitors();
    let inputs = PreviewInputs {
        location: &location,
        config: &config,
        monitors: &monitors,
    };
    let first = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();

    for date in first.iter_days().take(365) {
        let sun = safe_get_sun_events(date, &location)
            .unwrap_or_else(|error| panic!("{zone} {date}: {error}"));
        if let (Some(rise), Some(set)) = (sun.sunrise, sun.sunset) {
            assert!(rise < sun.noon && sun.noon < set, "{zone} {date}: {sun:?}");
        }
        if let (Some(dawn), Some(dusk)) = (sun.dawn, sun.dusk) {
            assert!(dawn < sun.noon && sun.noon < dusk, "{zone} {date}: {sun:?}");
        }
        let noon = sun.noon.with_timezone(&Utc);

        let curves = inputs
            .sample_curves(noon - Duration::hours(12), 30, 49, None)
            .unwrap_or_else(|error| panic!("{zone} {date}: {error}"));
        assert_eq!(curves[0], curves[1], "{zone} {date}: zero offset differs");
        // Adaptive: a noon sun above the horizon is full daylight; one below it
        // (polar winter) stays short of that.
        let at_noon = curves[0][24];
        let elevation = sample_at_utc(noon, &location)
            .expect("sample")
            .elevation_deg;
        if elevation > -0.833 {
            assert_eq!(at_noon, 100, "{zone} {date}");
        } else {
            assert!(latitude > 66.0, "{zone} {date}: noon at {elevation}");
            assert!(
                elevation > -2.0 || at_noon < 100,
                "{zone} {date}: {at_noon}% at {elevation}"
            );
        }

        match inputs.milestones(noon) {
            Ok(schedules) => {
                for schedule in schedules {
                    assert_eq!(schedule.milestones.len(), 9, "{zone} {date}");
                    assert!(
                        schedule.milestones.windows(2).all(|pair| {
                            pair[0].adjusted_time_local <= pair[1].adjusted_time_local
                        }),
                        "{zone} {date}: {schedule:?}"
                    );
                }
            }
            Err(PolicyError::NoSunCycle { .. }) => {
                assert!(
                    sun.sunrise.is_none() || sun.sunset.is_none(),
                    "{zone} {date}: no milestones although the sun rises and sets"
                );
            }
            Err(error) => panic!("{zone} {date}: {error}"),
        }
    }
}

#[test]
fn cairo_dst_midnight() {
    check_year(30.0444, 31.2357, "Africa/Cairo");
}

#[test]
fn santiago_dst_midnight() {
    check_year(-33.45, -70.67, "America/Santiago");
}

#[test]
fn anchorage() {
    check_year(61.22, -149.90, "America/Anchorage");
}

#[test]
fn reykjavik() {
    check_year(64.15, -21.94, "Atlantic/Reykjavik");
}

#[test]
fn trondheim() {
    check_year(63.43, 10.39, "Europe/Oslo");
}

#[test]
fn tromso_polar_day_and_night() {
    check_year(69.65, 18.96, "Europe/Oslo");
}

#[test]
fn nome_sunset_after_midnight() {
    check_year(64.50, -165.41, "America/Nome");
}

#[test]
fn ushuaia() {
    check_year(-54.80, -68.30, "America/Argentina/Ushuaia");
}

#[test]
fn day_curve_keeps_its_milestones_without_a_civil_twilight() {
    let location = Location::from_timezone_name(61.22, -149.90, "America/Anchorage").unwrap();
    let monitors = monitors();
    let config = SolarPolicyConfig::default();
    let inputs = PreviewInputs {
        location: &location,
        config: &config,
        monitors: &monitors,
    };
    let now = Utc.with_ymd_and_hms(2026, 6, 21, 22, 0, 0).unwrap();
    let curve = day_curve(&inputs, now, DAY_CURVE_STEP_MINUTES, None).unwrap();

    assert!(curve.sun.dawn.is_none() && curve.sun.dusk.is_none());
    assert!(curve.sun.sunrise < curve.sun.sunset);
    assert_eq!(curve.milestones_error, None);
    assert_eq!(curve.monitors[0].milestones.len(), 9);
}

#[test]
fn a_moved_milestone_re_times_only_its_neighbourhood() {
    let location = Location::from_timezone_name(41.0082, 28.9784, "Europe/Istanbul").unwrap();
    let monitors = vec![
        monitor("plain", &[]),
        monitor("later", &[(Milestone::NightFloor, 60)]),
    ];
    let date = NaiveDate::from_ymd_opt(2026, 10, 13).unwrap();
    let sun = safe_get_sun_events(date, &location).unwrap();
    let at = |time: chrono::DateTime<chrono::FixedOffset>| {
        percents(&location, &monitors, time.with_timezone(&Utc))
    };

    let morning = at(sun.sunrise.unwrap() + Duration::hours(1));
    assert_eq!(morning[0], morning[1]);
    let floor = sun.sunset.unwrap() + Duration::minutes(95);
    let evening = at(floor);
    assert_eq!(evening[0], 5);
    assert!(evening[1] > 5, "the later floor keeps light: {evening:?}");
    assert_eq!(at(floor + Duration::hours(1)), vec![5, 5]);
}

#[test]
fn one_monitors_bad_offsets_leave_the_others_alone() {
    let location = Location::from_timezone_name(63.43, 10.39, "Europe/Oslo").unwrap();
    let alone = vec![monitor("good", &[])];
    let together = vec![
        monitor(
            "absurd",
            &[
                (Milestone::NightFloor, i16::MIN),
                (Milestone::RiseStart, i16::MAX),
                (Milestone::Peak, i16::MIN),
                (Milestone::Peak, i16::MAX),
            ],
        ),
        monitor("good", &[]),
    ];
    for hour in 0..48 {
        let at = Utc.with_ymd_and_hms(2026, 6, 20, 0, 0, 0).unwrap() + Duration::hours(hour);
        assert_eq!(
            percents(&location, &alone, at)[0],
            percents(&location, &together, at)[1],
            "{at}"
        );
    }
}

#[test]
fn use_adaptive_zenith_false_uses_day_elevation_full() {
    let location = Location::from_timezone_name(41.0082, 28.9784, "Europe/Istanbul").unwrap();
    let monitors = vec![monitor("m", &[])];
    let noon = Utc.with_ymd_and_hms(2026, 12, 21, 10, 0, 0).unwrap();
    let target = |use_adaptive_zenith, day_elevation_full| {
        compute_policy(&PolicyContext {
            now_utc: noon,
            location: &location,
            config: &SolarPolicyConfig {
                use_adaptive_zenith,
                day_elevation_full,
                ..SolarPolicyConfig::default()
            },
            monitors: &monitors,
            weather_multiplier: None,
        })
        .unwrap()
        .targets[0]
            .percent
    };

    // Winter noon in Istanbul is about 25 degrees.
    for configured in [10.0, 45.0, 80.0] {
        assert_eq!(
            target(true, configured),
            100,
            "adaptive ignores {configured}"
        );
    }
    assert_eq!(target(false, 10.0), 100);
    let (at_45, at_80) = (target(false, 45.0), target(false, 80.0));
    assert!(at_80 < at_45 && at_45 < 100, "{at_45} {at_80}");
}
