use chrono::{DateTime, Timelike, Utc};
use serde::{Deserialize, Serialize};

/// The 8 standard phases of the lunar synodic cycle.
///
/// Derived from the elapsed days since a known reference New Moon using the
/// synodic month constant (~29.5305877 days). Suitable for IPC serialization.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LunarPhase {
    NewMoon,
    WaxingCrescent,
    FirstQuarter,
    WaxingGibbous,
    FullMoon,
    WaningGibbous,
    LastQuarter,
    WaningCrescent,
}

/// Length of one synodic month in days (new moon to new moon).
const SYNODIC_MONTH_DAYS: f64 = 29.530_588_7;

/// Reference epoch: New Moon at 2000-01-06 18:14:00 UTC (Unix ts 947_182_440).
/// JD = 2_440_587.5 + 947_182_440 / 86_400.0 = 2_451_550.259_722...
/// Using the exact computed value so cycle_pos lands at 0.0 for this instant.
const REFERENCE_NEW_MOON_JD: f64 = 2_451_550.259_722;

/// The lunar phase at a UTC instant, from the mean synodic month. The eight
/// phases are equally long (about 3.7 days) and each is centred on its moment:
/// New Moon on the start of the cycle, First Quarter a quarter in, and so on.
#[must_use]
pub fn calculate_lunar_phase(now_utc: DateTime<Utc>) -> LunarPhase {
    const PHASES: [LunarPhase; 8] = [
        LunarPhase::NewMoon,
        LunarPhase::WaxingCrescent,
        LunarPhase::FirstQuarter,
        LunarPhase::WaxingGibbous,
        LunarPhase::FullMoon,
        LunarPhase::WaningGibbous,
        LunarPhase::LastQuarter,
        LunarPhase::WaningCrescent,
    ];
    // The last half of a crescent rounds up to 8, the next new moon.
    PHASES[(lunar_age_fraction(now_utc) * 8.0).round() as usize % 8]
}

/// Position in the synodic month as a fraction: 0 = new moon, 0.25 = first
/// quarter, 0.5 = full moon, 0.75 = last quarter. Uses the same reference
/// epoch as [`calculate_lunar_phase`].
#[must_use]
pub fn lunar_age_fraction(now_utc: DateTime<Utc>) -> f64 {
    let elapsed = julian_day(now_utc) - REFERENCE_NEW_MOON_JD;
    elapsed.rem_euclid(SYNODIC_MONTH_DAYS) / SYNODIC_MONTH_DAYS
}

pub(crate) fn solar_elevation_utc(
    datetime: DateTime<Utc>,
    latitude_deg: f64,
    longitude_deg: f64,
) -> f64 {
    let (declination_rad, equation_of_time_minutes) = solar_position_terms(datetime);

    let true_solar_time_minutes =
        (utc_minutes_of_day(datetime) + equation_of_time_minutes + 4.0 * longitude_deg)
            .rem_euclid(1_440.0);
    let hour_angle_deg = true_solar_time_minutes / 4.0 - 180.0;

    let latitude_rad = latitude_deg.to_radians();
    let zenith_rad = (latitude_rad.sin() * declination_rad.sin()
        + latitude_rad.cos() * declination_rad.cos() * hour_angle_deg.to_radians().cos())
    .clamp(-1.0, 1.0)
    .acos();

    90.0 - zenith_rad.to_degrees()
}

/// Returns the geographic point where the sun is at the zenith, as
/// `(latitude_deg, longitude_deg)`. It uses exactly the same NOAA terms as
/// [`solar_elevation_utc`], so a day/night boundary derived from it agrees
/// with the elevation the policy engine uses.
// Only the TUI day/night map consumes this; headless builds compile it unused.
#[cfg_attr(not(feature = "tui"), allow(dead_code))]
pub(crate) fn subsolar_point_utc(datetime: DateTime<Utc>) -> (f64, f64) {
    let (declination_rad, equation_of_time_minutes) = solar_position_terms(datetime);
    // Hour angle is zero where true solar time is 12:00.
    let longitude_deg = (720.0 - utc_minutes_of_day(datetime) - equation_of_time_minutes) / 4.0;
    let longitude_deg = (longitude_deg + 180.0).rem_euclid(360.0) - 180.0;
    (declination_rad.to_degrees(), longitude_deg)
}

fn utc_minutes_of_day(datetime: DateTime<Utc>) -> f64 {
    f64::from(datetime.num_seconds_from_midnight()) / 60.0
}

/// Solar declination (radians) and equation of time (minutes).
fn solar_position_terms(datetime: DateTime<Utc>) -> (f64, f64) {
    let julian_day = julian_day(datetime);
    let julian_century = (julian_day - 2_451_545.0) / 36_525.0;

    let geom_mean_longitude_deg = (280.46646
        + julian_century * (36_000.769_83 + julian_century * 0.000_303_2))
        .rem_euclid(360.0);
    let geom_mean_anomaly_deg =
        357.52911 + julian_century * (35_999.050_29 - 0.000_153_7 * julian_century);
    let eccentricity =
        0.016_708_634 - julian_century * (0.000_042_037 + 0.000_000_126_7 * julian_century);

    let sun_eq_of_center_deg = geom_mean_anomaly_deg.to_radians().sin()
        * (1.914_602 - julian_century * (0.004_817 + 0.000_014 * julian_century))
        + (2.0 * geom_mean_anomaly_deg).to_radians().sin()
            * (0.019_993 - 0.000_101 * julian_century)
        + (3.0 * geom_mean_anomaly_deg).to_radians().sin() * 0.000_289;

    let sun_true_longitude_deg = geom_mean_longitude_deg + sun_eq_of_center_deg;
    let sun_apparent_longitude_deg = sun_true_longitude_deg
        - 0.00569
        - 0.00478 * (125.04 - 1934.136 * julian_century).to_radians().sin();

    let mean_obliquity_deg = 23.0
        + (26.0
            + ((21.448
                - julian_century
                    * (46.815 + julian_century * (0.000_59 - julian_century * 0.001_813)))
                / 60.0))
            / 60.0;
    let obliquity_correction_deg =
        mean_obliquity_deg + 0.00256 * (125.04 - 1934.136 * julian_century).to_radians().cos();

    let declination_rad = (obliquity_correction_deg.to_radians().sin()
        * sun_apparent_longitude_deg.to_radians().sin())
    .asin();

    let var_y = (obliquity_correction_deg.to_radians() / 2.0).tan().powi(2);
    let equation_of_time_minutes = 4.0
        * (var_y * (2.0 * geom_mean_longitude_deg).to_radians().sin()
            - 2.0 * eccentricity * geom_mean_anomaly_deg.to_radians().sin()
            + 4.0
                * eccentricity
                * var_y
                * geom_mean_anomaly_deg.to_radians().sin()
                * (2.0 * geom_mean_longitude_deg).to_radians().cos()
            - 0.5 * var_y.powi(2) * (4.0 * geom_mean_longitude_deg).to_radians().sin()
            - 1.25 * eccentricity.powi(2) * (2.0 * geom_mean_anomaly_deg).to_radians().sin())
        .to_degrees();

    (declination_rad, equation_of_time_minutes)
}

fn julian_day(datetime: DateTime<Utc>) -> f64 {
    2_440_587.5 + (datetime.timestamp() as f64) / 86_400.0
}

#[cfg(test)]
mod lunar_tests {
    use super::{calculate_lunar_phase, lunar_age_fraction, LunarPhase};
    use chrono::{TimeZone, Utc};

    /// Principal phases as published by the US Naval Observatory (UTC).
    #[test]
    fn published_principal_phases_are_named() {
        for ((year, month, day, hour, minute), phase) in [
            ((2024, 1, 11, 11, 57), LunarPhase::NewMoon),
            ((2024, 1, 18, 3, 53), LunarPhase::FirstQuarter),
            ((2024, 1, 25, 17, 54), LunarPhase::FullMoon),
            ((2024, 2, 2, 23, 18), LunarPhase::LastQuarter),
        ] {
            let at = Utc
                .with_ymd_and_hms(year, month, day, hour, minute, 0)
                .unwrap();
            assert_eq!(calculate_lunar_phase(at), phase, "{at}");
        }
    }

    #[test]
    fn the_age_of_the_moon_counts_from_a_new_moon() {
        let new = Utc.with_ymd_and_hms(2000, 1, 6, 18, 14, 0).unwrap();
        assert!(lunar_age_fraction(new) < 1e-6);
        let half_month = chrono::Duration::seconds(1_275_721);
        assert!((lunar_age_fraction(new + half_month) - 0.5).abs() < 1e-6);
    }

    /// 2000-01-06 18:14 UTC — the reference New Moon itself.
    /// cycle_pos ≈ 0.0 d → NewMoon.
    /// Unix epoch for this instant: 947_182_440 s.
    #[test]
    fn reference_epoch_is_new_moon() {
        let dt = Utc
            .with_ymd_and_hms(2000, 1, 6, 18, 14, 0)
            .single()
            .expect("valid datetime");
        // Sanity-check our understanding of the timestamp.
        assert_eq!(dt.timestamp(), 947_182_440);
        assert_eq!(calculate_lunar_phase(dt), LunarPhase::NewMoon);
    }

    /// 2000-01-21 04:40 UTC — historically confirmed Full Moon.
    /// cycle_pos ≈ 14.43 d → FullMoon.
    #[test]
    fn historical_full_moon_jan_2000() {
        let dt = Utc
            .with_ymd_and_hms(2000, 1, 21, 4, 40, 0)
            .single()
            .expect("valid datetime");
        assert_eq!(calculate_lunar_phase(dt), LunarPhase::FullMoon);
    }

    /// 2024-01-11 11:57 UTC — confirmed New Moon (NASA/USNO).
    /// cycle_pos ≈ 0.15 d → NewMoon.
    #[test]
    fn new_moon_jan_2024() {
        let dt = Utc
            .with_ymd_and_hms(2024, 1, 11, 11, 57, 0)
            .single()
            .expect("valid datetime");
        assert_eq!(calculate_lunar_phase(dt), LunarPhase::NewMoon);
    }

    /// 2024-01-25 17:54 UTC — confirmed Full Moon (NASA/USNO).
    /// cycle_pos ≈ 14.40 d → FullMoon.
    #[test]
    fn full_moon_jan_2024() {
        let dt = Utc
            .with_ymd_and_hms(2024, 1, 25, 17, 54, 0)
            .single()
            .expect("valid datetime");
        assert_eq!(calculate_lunar_phase(dt), LunarPhase::FullMoon);
    }

    /// Exhaustive bucket coverage: step through one full synodic cycle from
    /// the reference new moon and verify each phase is visited in order.
    ///
    /// Offsets are chosen to land squarely in the centre of each phase window,
    /// measured in days after 2000-01-06 18:14:00 UTC (Unix ts 947_182_440).
    #[test]
    fn all_eight_phases_are_reachable_within_one_cycle() {
        let phase_samples: &[(f64, LunarPhase)] = &[
            (0.5, LunarPhase::NewMoon),
            (4.0, LunarPhase::WaxingCrescent),
            (8.3, LunarPhase::FirstQuarter),
            (11.5, LunarPhase::WaxingGibbous),
            (14.77, LunarPhase::FullMoon),
            (19.0, LunarPhase::WaningGibbous),
            (22.5, LunarPhase::LastQuarter),
            (27.0, LunarPhase::WaningCrescent),
        ];

        // 2000-01-06 18:14:00 UTC
        let reference_epoch_s: i64 = 947_182_440;

        for (day_offset, expected_phase) in phase_samples {
            let offset_s = (day_offset * 86_400.0) as i64;
            let dt = Utc
                .timestamp_opt(reference_epoch_s + offset_s, 0)
                .single()
                .expect("valid timestamp");
            let got = calculate_lunar_phase(dt);
            assert_eq!(
                got, *expected_phase,
                "at +{day_offset:.2} days expected {expected_phase:?}, got {got:?}"
            );
        }
    }
}

#[cfg(test)]
mod subsolar_tests {
    use super::{solar_elevation_utc, subsolar_point_utc};
    use chrono::{TimeZone, Utc};

    /// Geometric elevations from astral 3.2, an independent implementation of
    /// the NOAA solar calculator. Dates far from 2000 give the century terms
    /// weight.
    #[test]
    fn elevation_matches_an_independent_noaa_implementation() {
        for ((year, month, day, hour, minute, second), latitude, longitude, expected) in [
            ((1901, 2, 11, 3, 14, 15), 41.0, 29.0, -21.345_733),
            ((1950, 11, 2, 22, 40, 0), -33.9, 151.2, 45.475_539),
            ((1999, 8, 11, 11, 3, 0), 51.5, -0.1, 51.716_201),
            ((2000, 1, 1, 12, 0, 0), 0.0, 0.0, 66.953_507),
            ((2026, 3, 20, 0, 5, 30), 64.1, -21.9, -24.050_483),
            ((2026, 6, 21, 17, 45, 45), 37.8, -122.4, 55.798_312),
            ((2026, 9, 7, 6, 30, 1), 35.7, 139.7, 29.551_022),
            ((2026, 12, 23, 23, 59, 59), -54.8, -68.3, 7.341_621),
            ((2060, 4, 30, 14, 20, 0), 78.2, 15.6, 22.260_468),
            ((2099, 10, 5, 9, 9, 9), -1.3, 36.8, 85.294_333),
        ] {
            let at = Utc
                .with_ymd_and_hms(year, month, day, hour, minute, second)
                .unwrap();
            let actual = solar_elevation_utc(at, latitude, longitude);
            assert!(
                (actual - expected).abs() < 2e-6,
                "{at}: {actual:.9} != {expected}"
            );
        }
    }

    #[test]
    fn subsolar_point_agrees_with_the_elevation_model() {
        for (month, day, hour) in [(3, 20, 12), (6, 21, 3), (9, 15, 11), (12, 21, 20)] {
            let now = Utc.with_ymd_and_hms(2026, month, day, hour, 17, 0).unwrap();
            let (lat, lon) = subsolar_point_utc(now);
            assert!((-23.5..=23.5).contains(&lat), "declination {lat}");
            assert!((-180.0..180.0).contains(&lon));
            assert!(solar_elevation_utc(now, lat, lon) > 89.9);
            let antipode_lon = if lon > 0.0 { lon - 180.0 } else { lon + 180.0 };
            assert!(solar_elevation_utc(now, -lat, antipode_lon) < -89.9);
        }
    }
}
