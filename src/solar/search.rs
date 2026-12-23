use crate::solar::ephemeris::solar_elevation_utc;
use crate::solar::types::{CrossingDirection, Location, SolarError};
use crate::solar::{
    validate_location, COARSE_SEARCH_STEP_MINUTES, FINE_SEARCH_STEP_MINUTES,
    NOON_FINAL_WINDOW_SECONDS, NOON_FINE_WINDOW_MINUTES,
};
use chrono::{DateTime, Duration, Utc};

pub(crate) fn find_solar_noon(
    start_utc: DateTime<Utc>,
    end_utc: DateTime<Utc>,
    location: &Location,
) -> Result<DateTime<Utc>, SolarError> {
    validate_location(location)?;

    let best_coarse = scan_maximum(
        start_utc,
        end_utc,
        Duration::minutes(COARSE_SEARCH_STEP_MINUTES),
        location,
    );
    let best_fine = scan_maximum(
        (best_coarse - Duration::minutes(NOON_FINE_WINDOW_MINUTES)).clamp(start_utc, end_utc),
        (best_coarse + Duration::minutes(NOON_FINE_WINDOW_MINUTES)).clamp(start_utc, end_utc),
        Duration::minutes(FINE_SEARCH_STEP_MINUTES),
        location,
    );

    Ok(scan_maximum(
        (best_fine - Duration::seconds(NOON_FINAL_WINDOW_SECONDS)).clamp(start_utc, end_utc),
        (best_fine + Duration::seconds(NOON_FINAL_WINDOW_SECONDS)).clamp(start_utc, end_utc),
        Duration::seconds(1),
        location,
    ))
}

fn scan_maximum(
    start_utc: DateTime<Utc>,
    end_utc: DateTime<Utc>,
    step: Duration,
    location: &Location,
) -> DateTime<Utc> {
    let mut best_time = start_utc;
    let mut best_elevation = solar_elevation_utc(start_utc, location.latitude, location.longitude);
    let mut time = start_utc;

    while time < end_utc {
        let next = (time + step).clamp(start_utc, end_utc);
        let elevation = solar_elevation_utc(next, location.latitude, location.longitude);
        if elevation > best_elevation {
            best_elevation = elevation;
            best_time = next;
        }
        time = next;
    }

    best_time
}

/// The first instant in `start_utc..=end_utc` at which the sun crosses
/// `threshold_deg` in `direction`, if it does.
pub(crate) fn find_event_crossing(
    start_utc: DateTime<Utc>,
    end_utc: DateTime<Utc>,
    location: &Location,
    threshold_deg: f64,
    direction: CrossingDirection,
) -> Option<DateTime<Utc>> {
    let mut previous_time = start_utc;
    let mut previous_elevation =
        solar_elevation_utc(previous_time, location.latitude, location.longitude);

    while previous_time < end_utc {
        let next_time = (previous_time + Duration::minutes(COARSE_SEARCH_STEP_MINUTES))
            .clamp(start_utc, end_utc);
        let next_elevation = solar_elevation_utc(next_time, location.latitude, location.longitude);

        if direction.crossed(previous_elevation, next_elevation, threshold_deg) {
            return Some(refine_crossing(
                previous_time,
                next_time,
                threshold_deg,
                direction,
                location,
            ));
        }

        previous_time = next_time;
        previous_elevation = next_elevation;
    }

    None
}

/// The first whole second in `low..=high` at which the sun has reached the
/// threshold.
fn refine_crossing(
    low: DateTime<Utc>,
    high: DateTime<Utc>,
    threshold_deg: f64,
    direction: CrossingDirection,
    location: &Location,
) -> DateTime<Utc> {
    let mut low_ts = low.timestamp();
    let mut high_ts = high.timestamp();
    // Every second between two instants is itself one.
    let instant = |ts| DateTime::from_timestamp(ts, 0).unwrap_or(high);

    while high_ts - low_ts > 1 {
        let mid_ts = low_ts + (high_ts - low_ts) / 2;
        let elevation = solar_elevation_utc(instant(mid_ts), location.latitude, location.longitude);

        match direction {
            CrossingDirection::Rising => {
                if elevation >= threshold_deg {
                    high_ts = mid_ts;
                } else {
                    low_ts = mid_ts;
                }
            }
            CrossingDirection::Falling => {
                if elevation <= threshold_deg {
                    high_ts = mid_ts;
                } else {
                    low_ts = mid_ts;
                }
            }
        }
    }

    instant(high_ts)
}
