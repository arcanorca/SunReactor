pub(crate) mod ephemeris;
pub(crate) mod search;
pub mod types;

pub use ephemeris::LunarPhase;
pub use ephemeris::{calculate_lunar_phase, lunar_age_fraction};
pub use types::*;

use crate::solar::ephemeris::solar_elevation_utc;
use crate::solar::search::{find_event_crossing, find_solar_noon};
use chrono::{
    DateTime, Datelike, Duration, FixedOffset, NaiveDate, NaiveDateTime, TimeZone, Timelike, Utc,
};
use tz::datetime::{DateTime as TzDateTime, FoundDateTimeKind};

const CIVIL_TWILIGHT_ELEVATION_DEG: f64 = -6.0;
// Conventional sunrise/sunset center used by NOAA-style civil calculations:
// solar-disc center at approximately -0.833 degrees, combining the apparent
// solar radius and a standard near-horizon refraction allowance. This is an
// estimate, not an observation-time guarantee under arbitrary atmosphere.
pub(crate) const SUNRISE_SUNSET_ELEVATION_DEG: f64 = -0.833;
const COARSE_SEARCH_STEP_MINUTES: i64 = 10;
const FINE_SEARCH_STEP_MINUTES: i64 = 1;
const NOON_FINE_WINDOW_MINUTES: i64 = 10;
const NOON_FINAL_WINDOW_SECONDS: i64 = 60;

/// Returns the solar elevation in degrees for a local datetime.
///
/// `datetime` is interpreted as a local civil datetime in
/// `location.timezone`. The function returns a structured error if the local
/// time is ambiguous or nonexistent during a timezone transition.
pub fn get_solar_elevation(
    datetime: NaiveDateTime,
    location: &Location,
) -> Result<f64, SolarError> {
    let local = resolve_local_datetime(datetime, location)?;
    Ok(solar_elevation_utc(
        local.with_timezone(&Utc),
        location.latitude,
        location.longitude,
    ))
}

/// The sun's elevation at a UTC instant, without guessing the host timezone.
pub fn sample_at_utc(
    datetime: DateTime<Utc>,
    location: &Location,
) -> Result<SolarSample, SolarError> {
    validate_location(location)?;

    let elevation_deg = solar_elevation_utc(datetime, location.latitude, location.longitude);
    Ok(SolarSample {
        elevation_deg: elevation_deg as f32,
    })
}

/// Returns the local civil datetime for a UTC instant using the explicit
/// timezone configured on `location`.
pub fn local_datetime_at_utc(
    datetime: DateTime<Utc>,
    location: &Location,
) -> Result<DateTime<FixedOffset>, SolarError> {
    validate_location(location)?;
    let local_type = location
        .timezone
        .find_local_time_type(datetime.timestamp())
        .map_err(|_| SolarError::DateOutOfRange)?;
    Ok(datetime.with_timezone(&utc_offset(local_type)))
}

fn utc_offset(local_type: &tz::LocalTimeType) -> FixedOffset {
    FixedOffset::east_opt(local_type.ut_offset())
        .expect("invariant: tz database UTC offsets are within ±24h")
}

pub(crate) fn validate_location(location: &Location) -> Result<(), SolarError> {
    if !(-90.0..=90.0).contains(&location.latitude) {
        return Err(SolarError::InvalidLatitude {
            latitude: location.latitude,
        });
    }

    if !(-180.0..=180.0).contains(&location.longitude) {
        return Err(SolarError::InvalidLongitude {
            longitude: location.longitude,
        });
    }

    Ok(())
}

pub(crate) fn resolve_local_datetime(
    datetime: NaiveDateTime,
    location: &Location,
) -> Result<DateTime<FixedOffset>, SolarError> {
    validate_location(location)?;

    resolve_local_datetime_in_timezone(datetime, &location.timezone, &location.timezone_name)
}

/// Start of a local calendar day. Where DST skips 00:00 (Cairo, Santiago,
/// Havana, Beirut) the day starts at the earliest valid instant after the
/// missing midnight; where 00:00 happens twice the earlier occurrence wins.
/// Arbitrary wall times keep the strict [`resolve_local_datetime`] contract.
pub(crate) fn resolve_date_boundary(
    date: NaiveDate,
    tz: &tz::TimeZone,
    timezone_label: &str,
) -> Result<DateTime<FixedOffset>, SolarError> {
    let midnight = date
        .and_hms_opt(0, 0, 0)
        .ok_or(SolarError::DateOutOfRange)?;

    match resolve_local_datetime_in_timezone(midnight, tz, timezone_label) {
        Err(SolarError::NonexistentLocalTime { .. }) => {
            first_valid_instant_after(midnight, tz, timezone_label)
        }
        Err(SolarError::AmbiguousLocalTime { .. }) => earliest_occurrence(midnight, tz),
        other => other,
    }
}

/// Walks forward minute by minute from a skipped wall time to the first wall
/// time that exists (the instant the clock jumped to).
fn first_valid_instant_after(
    skipped: NaiveDateTime,
    tz: &tz::TimeZone,
    timezone_label: &str,
) -> Result<DateTime<FixedOffset>, SolarError> {
    // The longest gap ever recorded is a skipped day (Samoa, 2011).
    const MAX_GAP_MINUTES: i64 = 36 * 60;
    for minutes in 1..=MAX_GAP_MINUTES {
        let candidate = skipped + chrono::Duration::minutes(minutes);
        match resolve_local_datetime_in_timezone(candidate, tz, timezone_label) {
            Err(SolarError::NonexistentLocalTime { .. }) => {}
            Err(SolarError::AmbiguousLocalTime { .. }) => {
                return earliest_occurrence(candidate, tz)
            }
            other => return other,
        }
    }
    Err(SolarError::DateOutOfRange)
}

/// The earliest instant a repeated wall time occurs at.
fn earliest_occurrence(
    datetime: NaiveDateTime,
    tz: &tz::TimeZone,
) -> Result<DateTime<FixedOffset>, SolarError> {
    let found = TzDateTime::find(
        datetime.year(),
        datetime.month() as u8,
        datetime.day() as u8,
        datetime.hour() as u8,
        datetime.minute() as u8,
        datetime.second() as u8,
        datetime.nanosecond(),
        tz.as_ref(),
    )
    .map_err(|_| SolarError::DateOutOfRange)?;
    found
        .into_inner()
        .iter()
        .filter_map(|kind| match kind {
            FoundDateTimeKind::Normal(candidate) => Some(candidate),
            FoundDateTimeKind::Skipped { .. } => None,
        })
        .min_by_key(|candidate| candidate.unix_time())
        .ok_or(SolarError::DateOutOfRange)
        .and_then(|candidate| {
            let offset = FixedOffset::east_opt(candidate.local_time_type().ut_offset())
                .ok_or(SolarError::DateOutOfRange)?;
            Utc.timestamp_opt(candidate.unix_time(), candidate.nanoseconds())
                .single()
                .map(|utc| utc.with_timezone(&offset))
                .ok_or(SolarError::DateOutOfRange)
        })
}

/// Resolve a wall time through tz-rs' canonical local-time inverse.
fn resolve_local_datetime_in_timezone(
    datetime: NaiveDateTime,
    tz: &tz::TimeZone,
    timezone_label: &str,
) -> Result<DateTime<FixedOffset>, SolarError> {
    let found = TzDateTime::find(
        datetime.year(),
        datetime.month() as u8,
        datetime.day() as u8,
        datetime.hour() as u8,
        datetime.minute() as u8,
        datetime.second() as u8,
        datetime.nanosecond(),
        tz.as_ref(),
    )
    .map_err(|_| SolarError::DateOutOfRange)?;

    match found.into_inner().as_slice() {
        [FoundDateTimeKind::Normal(candidate)] => {
            let offset = FixedOffset::east_opt(candidate.local_time_type().ut_offset())
                .ok_or(SolarError::DateOutOfRange)?;
            Utc.timestamp_opt(candidate.unix_time(), candidate.nanoseconds())
                .single()
                .map(|utc| utc.with_timezone(&offset))
                .ok_or(SolarError::DateOutOfRange)
        }
        [FoundDateTimeKind::Skipped { .. }] => Err(SolarError::NonexistentLocalTime {
            datetime,
            timezone: timezone_label.to_owned(),
        }),
        [] => Err(SolarError::DateOutOfRange),
        _ => Err(SolarError::AmbiguousLocalTime {
            datetime,
            timezone: timezone_label.to_owned(),
        }),
    }
}

/// The solar noon that belongs to `date`: the transit nearest its civil noon
/// by the zone's standard offset. Consecutive dates are always one solar day
/// apart, even where the timezone is far from the longitude.
fn solar_noon_of(date: NaiveDate, location: &Location) -> Result<DateTime<Utc>, SolarError> {
    let utc_noon = date
        .and_hms_opt(12, 0, 0)
        .ok_or(SolarError::DateOutOfRange)?
        .and_utc();
    let mean = utc_noon - Duration::seconds((location.longitude * 240.0) as i64);
    let civil = utc_noon - Duration::seconds(i64::from(standard_offset(date.year(), location)?));
    let days = ((civil - mean).num_seconds() as f64 / 86_400.0).round() as i64;
    let mean = mean + Duration::days(days);
    // The equation of time stays within 17 minutes of the mean.
    let window = Duration::hours(2);
    find_solar_noon(mean - window, mean + window, location)
}

/// The zone's offset without daylight saving: the lower of January's and
/// July's.
fn standard_offset(year: i32, location: &Location) -> Result<i32, SolarError> {
    let at = |month| {
        let instant = NaiveDate::from_ymd_opt(year, month, 1)
            .and_then(|date| date.and_hms_opt(0, 0, 0))
            .ok_or(SolarError::DateOutOfRange)?
            .and_utc();
        location
            .timezone
            .find_local_time_type(instant.timestamp())
            .map(tz::LocalTimeType::ut_offset)
            .map_err(|_| SolarError::DateOutOfRange)
    };
    Ok(at(1)?.min(at(7)?))
}

/// The sun events of a local calendar day, anchored on its solar noon: dawn
/// and sunrise are the crossings in the half day before noon, sunset and dusk
/// those in the half day after it, so sunset always follows sunrise even where
/// it falls after local midnight. An event the sun does not produce (polar day
/// or night, no civil twilight) is `None`.
pub fn safe_get_sun_events(
    date: NaiveDate,
    location: &Location,
) -> Result<SafeSunEvents, SolarError> {
    validate_location(location)?;

    let noon = solar_noon_of(date, location)?;

    let half_day = Duration::hours(12);
    let rising = |threshold| {
        rising_crossing(noon - half_day, noon, location, threshold)
            .map(|at| local_datetime_at_utc(at, location))
            .transpose()
    };
    let falling = |threshold| {
        find_event_crossing(
            noon,
            noon + half_day,
            location,
            threshold,
            CrossingDirection::Falling,
        )
        .map(|at| local_datetime_at_utc(at, location))
        .transpose()
    };

    Ok(SafeSunEvents {
        dawn: rising(CIVIL_TWILIGHT_ELEVATION_DEG)?,
        sunrise: rising(SUNRISE_SUNSET_ELEVATION_DEG)?,
        noon: local_datetime_at_utc(noon, location)?,
        sunset: falling(SUNRISE_SUNSET_ELEVATION_DEG)?,
        dusk: falling(CIVIL_TWILIGHT_ELEVATION_DEG)?,
    })
}

/// The first instant in `from..=to` at which the sun climbs past
/// `threshold_deg`, if it does.
pub(crate) fn rising_crossing(
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    location: &Location,
    threshold_deg: f64,
) -> Option<DateTime<Utc>> {
    find_event_crossing(from, to, location, threshold_deg, CrossingDirection::Rising)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};

    fn boundary_utc(zone: &str, y: i32, m: u32, d: u32) -> DateTime<Utc> {
        let location = Location::from_timezone_name(0.0, 0.0, zone).expect("timezone");
        let date = NaiveDate::from_ymd_opt(y, m, d).expect("date");
        resolve_date_boundary(date, &location.timezone, zone)
            .unwrap_or_else(|error| panic!("{zone} {date}: {error}"))
            .with_timezone(&Utc)
    }

    fn wall_time(
        datetime: NaiveDateTime,
        location: &Location,
    ) -> Result<DateTime<FixedOffset>, SolarError> {
        Ok(resolve_local_datetime(datetime, location)?.fixed_offset())
    }

    /// Kiribati keeps UTC+14 at 157° west, more than half a day off the sun.
    #[test]
    fn a_zone_far_from_its_longitude_gets_the_events_of_its_own_date() {
        let location = Location::from_timezone_name(1.87, -157.4, "Pacific/Kiritimati").unwrap();
        for month in [1, 4, 7, 10] {
            let date = NaiveDate::from_ymd_opt(2026, month, 15).unwrap();
            let events = safe_get_sun_events(date, &location).unwrap();
            assert_eq!(events.noon.date_naive(), date);
            assert_eq!(events.sunrise.unwrap().date_naive(), date);
            assert_eq!(events.sunset.unwrap().date_naive(), date);
        }
    }

    #[test]
    fn a_zone_without_data_for_a_date_says_out_of_range() {
        // One transition and no rule for what comes after it.
        let zone = tz::TimeZone::new(
            vec![tz::timezone::Transition::new(0, 0)],
            vec![tz::LocalTimeType::new(0, false, None).unwrap()],
            Vec::new(),
            None,
        )
        .unwrap();
        let noon = NaiveDate::from_ymd_opt(2026, 6, 15)
            .and_then(|date| date.and_hms_opt(12, 0, 0))
            .unwrap();
        assert!(matches!(
            resolve_local_datetime_in_timezone(noon, &zone, "test"),
            Err(SolarError::DateOutOfRange)
        ));
    }

    /// Sun events are exact to the second: past the threshold at the instant,
    /// short of it one second earlier; noon is the highest of its day.
    #[test]
    fn sun_events_are_the_first_second_past_their_threshold() {
        use crate::solar::ephemeris::solar_elevation_utc;

        for (zone, latitude, longitude) in [
            ("Europe/Istanbul", 41.0, 29.0),
            ("Pacific/Auckland", -36.85, 174.76),
            ("America/Anchorage", 61.2, -149.9),
        ] {
            let location = Location::from_timezone_name(latitude, longitude, zone).unwrap();
            for month in [1, 4, 7, 10] {
                let date = NaiveDate::from_ymd_opt(2026, month, 15).unwrap();
                let events = safe_get_sun_events(date, &location).unwrap();
                let elevation = |at: DateTime<FixedOffset>, offset_s| {
                    let at = at.with_timezone(&Utc) + Duration::seconds(offset_s);
                    solar_elevation_utc(at, latitude, longitude)
                };
                for (event, threshold, rising) in [
                    (events.dawn, -6.0, true),
                    (events.sunrise, -0.833, true),
                    (events.sunset, -0.833, false),
                    (events.dusk, -6.0, false),
                ] {
                    let Some(at) = event else { continue };
                    let above = |offset_s| (elevation(at, offset_s) >= threshold) == rising;
                    let past = if rising {
                        above(0) && !above(-1)
                    } else {
                        elevation(at, 0) <= threshold && elevation(at, -1) > threshold
                    };
                    assert!(past, "{zone} {date}: {at} at {threshold}");
                }
                let peak = elevation(events.noon, 0);
                for offset_s in [-3600, -600, -60, -10, -2, 2, 10, 60, 600, 3600] {
                    assert!(elevation(events.noon, offset_s) <= peak, "{zone} {date}");
                }
                assert!(events.dawn < events.sunrise && events.sunset < events.dusk);
            }
        }
    }

    #[test]
    fn coordinates_off_the_globe_are_refused() {
        let at = |latitude, longitude| {
            let location = Location::from_timezone_name(latitude, longitude, "UTC").unwrap();
            validate_location(&location).is_ok()
        };
        assert!(at(90.0, 180.0) && at(-90.0, -180.0));
        for (latitude, longitude) in [(90.1, 0.0), (-90.1, 0.0), (0.0, 180.1), (0.0, -180.1)] {
            assert!(!at(latitude, longitude), "{latitude} {longitude}");
        }
    }

    /// Samoa skipped all of 30 December 2011.
    #[test]
    fn a_skipped_day_starts_at_the_next_instant_that_exists() {
        assert_eq!(
            boundary_utc("Pacific/Apia", 2011, 12, 30),
            boundary_utc("Pacific/Apia", 2011, 12, 31)
        );
    }

    #[test]
    fn day_boundary_survives_dst_that_skips_local_midnight() {
        // Cairo, Santiago and Havana jump 00:00 -> 01:00: the day starts at 01:00.
        let utc = |y, m, d, h| Utc.with_ymd_and_hms(y, m, d, h, 0, 0).unwrap();
        assert_eq!(
            boundary_utc("Africa/Cairo", 2025, 4, 25),
            utc(2025, 4, 24, 22)
        );
        assert_eq!(
            boundary_utc("America/Santiago", 2025, 9, 7),
            utc(2025, 9, 7, 4)
        );
        assert_eq!(
            boundary_utc("America/Havana", 2025, 3, 9),
            utc(2025, 3, 9, 5)
        );
        // Beirut also skips midnight at its spring transition.
        let beirut = boundary_utc("Asia/Beirut", 2025, 3, 30);
        assert_eq!(beirut, utc(2025, 3, 29, 22));
    }

    #[test]
    fn day_boundary_takes_the_earliest_of_a_repeated_midnight() {
        // Havana falls back 01:00 -> 00:00 on 2025-11-02: 00:00 happens twice.
        let first = Utc.with_ymd_and_hms(2025, 11, 2, 4, 0, 0).unwrap();
        assert_eq!(boundary_utc("America/Havana", 2025, 11, 2), first);
    }

    #[test]
    fn strict_wall_time_resolution_still_rejects_nonexistent_times() {
        let cairo = Location::from_timezone_name(30.0, 31.0, "Africa/Cairo").unwrap();
        let skipped = NaiveDate::from_ymd_opt(2025, 4, 25)
            .unwrap()
            .and_hms_opt(0, 30, 0)
            .unwrap();
        assert!(matches!(
            wall_time(skipped, &cairo),
            Err(SolarError::NonexistentLocalTime { .. })
        ));
    }

    #[test]
    fn sun_events_resolve_on_a_day_whose_midnight_is_skipped() {
        let cairo = Location::from_timezone_name(30.0444, 31.2357, "Africa/Cairo").unwrap();
        let date = NaiveDate::from_ymd_opt(2025, 4, 25).unwrap();
        let events = safe_get_sun_events(date, &cairo).expect("day resolves");
        assert!(events.sunrise.is_some() && events.sunset.is_some());
    }

    #[test]
    fn sun_events_are_ordered_for_mid_latitudes() {
        let location = Location::from_timezone_name(41.0082, 28.9784, "Europe/Istanbul")
            .expect("timezone should parse");
        let date = NaiveDate::from_ymd_opt(2025, 6, 21).expect("date should be valid");

        let events = safe_get_sun_events(date, &location).expect("day resolves");
        let (dawn, sunrise) = (events.dawn.unwrap(), events.sunrise.unwrap());
        let (sunset, dusk) = (events.sunset.unwrap(), events.dusk.unwrap());

        assert!(dawn < sunrise);
        assert!(sunrise < events.noon);
        assert!(events.noon < sunset);
        assert!(sunset < dusk);
        assert_eq!(sunrise.date_naive(), date);
        assert_eq!(sunset.date_naive(), date);
    }

    #[test]
    fn sunset_follows_sunrise_even_after_local_midnight() {
        // Nome keeps a clock three hours ahead of the sun: the June sunset is
        // after 00:00, and the sunset earlier that day belongs to yesterday.
        let nome = Location::from_timezone_name(64.50, -165.41, "America/Nome").unwrap();
        let date = NaiveDate::from_ymd_opt(2026, 6, 21).unwrap();

        let events = safe_get_sun_events(date, &nome).expect("day resolves");
        let (sunrise, sunset) = (events.sunrise.unwrap(), events.sunset.unwrap());

        assert!(sunrise < events.noon && events.noon < sunset);
        assert_eq!(sunset.date_naive(), date.succ_opt().unwrap());
    }

    #[test]
    fn missing_events_are_none_not_errors() {
        let day = |lat, zone, month| {
            let location = Location::from_timezone_name(lat, 15.0, zone).unwrap();
            let date = NaiveDate::from_ymd_opt(2026, month, 21).unwrap();
            safe_get_sun_events(date, &location).expect("day resolves")
        };

        let polar_night = day(82.0, "UTC", 12);
        assert!(polar_night.sunrise.is_none() && polar_night.sunset.is_none());
        let polar_day = day(82.0, "UTC", 6);
        assert!(polar_day.sunrise.is_none() && polar_day.sunset.is_none());
        // Midsummer at 63 N: the sun sets, but it never gets civil-dark.
        let white_night = day(63.4, "Europe/Oslo", 6);
        assert!(white_night.sunrise.is_some() && white_night.sunset.is_some());
        assert!(white_night.dawn.is_none() && white_night.dusk.is_none());
    }
    #[test]
    fn solar_elevation_uses_explicit_timezone() {
        let new_york = Location::from_timezone_name(40.7128, -74.0060, "America/New_York")
            .expect("timezone should parse");
        let utc =
            Location::from_timezone_name(40.7128, -74.0060, "UTC").expect("timezone should parse");

        let ny_local_noon = NaiveDate::from_ymd_opt(2024, 6, 21)
            .expect("date should be valid")
            .and_hms_opt(12, 0, 0)
            .expect("time should be valid");
        let same_instant_utc = NaiveDate::from_ymd_opt(2024, 6, 21)
            .expect("date should be valid")
            .and_hms_opt(16, 0, 0)
            .expect("time should be valid");

        let ny_elevation =
            get_solar_elevation(ny_local_noon, &new_york).expect("elevation should resolve");
        let utc_elevation =
            get_solar_elevation(same_instant_utc, &utc).expect("elevation should resolve");

        assert!((ny_elevation - utc_elevation).abs() < 0.000_001);

        let events = safe_get_sun_events(
            NaiveDate::from_ymd_opt(2024, 6, 21).expect("date should be valid"),
            &new_york,
        )
        .expect("day resolves");
        assert_eq!(
            events.sunrise.unwrap().offset().local_minus_utc(),
            -4 * 60 * 60
        );
    }
    #[test]
    fn sample_at_utc_reads_the_suns_elevation() {
        let location =
            Location::from_timezone_name(0.0, 0.0, "UTC").expect("timezone should parse");
        let noon = Utc
            .with_ymd_and_hms(2024, 3, 20, 12, 0, 0)
            .single()
            .expect("UTC datetime should be valid");

        let sample = sample_at_utc(noon, &location).expect("sample should resolve");
        assert!(sample.elevation_deg > 80.0);
    }

    #[test]
    fn local_datetime_rejects_dst_gap_and_fold() {
        let berlin = Location::from_timezone_name(52.52, 13.405, "Europe/Berlin")
            .expect("timezone should parse");
        let gap = NaiveDate::from_ymd_opt(2024, 3, 31)
            .unwrap()
            .and_hms_opt(2, 30, 0)
            .unwrap();
        let fold = NaiveDate::from_ymd_opt(2024, 10, 27)
            .unwrap()
            .and_hms_opt(2, 30, 0)
            .unwrap();
        assert!(matches!(
            wall_time(gap, &berlin),
            Err(SolarError::NonexistentLocalTime { .. })
        ));
        assert!(matches!(
            wall_time(fold, &berlin),
            Err(SolarError::AmbiguousLocalTime { .. })
        ));
    }

    #[test]
    fn local_datetime_resolves_ordinary_dst_wall_time() {
        let new_york = Location::from_timezone_name(40.7128, -74.006, "America/New_York")
            .expect("timezone should parse");
        let ordinary = NaiveDate::from_ymd_opt(2024, 6, 21)
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap();
        let resolved = wall_time(ordinary, &new_york).expect("ordinary time should resolve");
        assert_eq!(resolved.offset().local_minus_utc(), -4 * 60 * 60);
    }

    #[test]
    fn local_datetime_rejects_new_york_gap_and_fold_and_utc_is_unique() {
        let new_york = Location::from_timezone_name(40.7128, -74.006, "America/New_York")
            .expect("timezone should parse");
        let gap = NaiveDate::from_ymd_opt(2024, 3, 10)
            .unwrap()
            .and_hms_opt(2, 30, 0)
            .unwrap();
        let fold = NaiveDate::from_ymd_opt(2024, 11, 3)
            .unwrap()
            .and_hms_opt(1, 30, 0)
            .unwrap();
        assert!(matches!(
            wall_time(gap, &new_york),
            Err(SolarError::NonexistentLocalTime { .. })
        ));
        assert!(matches!(
            wall_time(fold, &new_york),
            Err(SolarError::AmbiguousLocalTime { .. })
        ));

        let utc = Location::from_timezone_name(0.0, 0.0, "UTC").expect("UTC should parse");
        let ordinary = NaiveDate::from_ymd_opt(2024, 3, 10)
            .unwrap()
            .and_hms_opt(2, 30, 0)
            .unwrap();
        assert_eq!(
            wall_time(ordinary, &utc)
                .expect("UTC local time should be unique")
                .offset()
                .local_minus_utc(),
            0
        );
    }

    #[test]
    fn date_boundary_uses_canonical_unique_midnight_resolution() {
        let berlin = Location::from_timezone_name(52.52, 13.405, "Europe/Berlin")
            .expect("timezone should parse");
        let date = NaiveDate::from_ymd_opt(2024, 1, 15).unwrap();
        let boundary = resolve_date_boundary(date, &berlin.timezone, &berlin.timezone_name)
            .expect("ordinary midnight should resolve");
        assert_eq!(boundary.date_naive(), date);
        assert_eq!(boundary.time().hour(), 0);
    }

    #[test]
    fn lord_howe_half_hour_transition_is_classified_without_hour_assumptions() {
        let lord_howe = Location::from_timezone_name(-31.555, 159.08, "Australia/Lord_Howe")
            .expect("Lord Howe timezone should parse from installed tzdata");
        let spring_gap = NaiveDate::from_ymd_opt(2024, 10, 6)
            .unwrap()
            .and_hms_opt(2, 15, 0)
            .unwrap();
        let autumn_fold = NaiveDate::from_ymd_opt(2024, 4, 7)
            .unwrap()
            .and_hms_opt(1, 45, 0)
            .unwrap();

        assert!(matches!(
            wall_time(spring_gap, &lord_howe),
            Err(SolarError::NonexistentLocalTime { .. })
        ));
        assert!(matches!(
            wall_time(autumn_fold, &lord_howe),
            Err(SolarError::AmbiguousLocalTime { .. })
        ));
    }

    #[test]
    fn solar_position_matches_published_nrel_spa_example_with_model_tolerance() {
        // NREL SPA example vector: 2003-10-17 12:30:30 local time,
        // 39.742_476 N, 105.1786 W, UTC-07:00. The published SPA result is
        // apparent zenith 50.111_622 degrees; SunReactor compares geometric
        // elevation and intentionally does not model SPA atmospheric refraction.
        let location = Location::from_timezone_name(39.742_476, -105.1786, "UTC")
            .expect("UTC timezone should parse");
        let datetime = Utc
            .with_ymd_and_hms(2003, 10, 17, 19, 30, 30)
            .single()
            .expect("SPA example timestamp should be valid");
        let elevation = get_solar_elevation(datetime.naive_utc(), &location)
            .expect("solar elevation should resolve");
        let reference_geometric_elevation = 90.0 - 50.111_622;

        assert!(
            (elevation - reference_geometric_elevation).abs() < 0.05,
            "SunReactor elevation {elevation:.6} differs from the published SPA vector"
        );
    }
}
