use crate::solar::ephemeris::solar_elevation_utc;
use crate::solar::types::{CrossingDirection, Location, SolarError};
use crate::solar::{
    validate_location, COARSE_SEARCH_STEP_MINUTES, FINE_SEARCH_STEP_MINUTES,
    NOON_FINAL_WINDOW_SECONDS, NOON_FINE_WINDOW_MINUTES,
};
use chrono::{DateTime, Duration, TimeZone, Utc};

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
        clamp_utc(
            best_coarse - Duration::minutes(NOON_FINE_WINDOW_MINUTES),
            start_utc,
            end_utc,
        ),
        clamp_utc(
            best_coarse + Duration::minutes(NOON_FINE_WINDOW_MINUTES),
            start_utc,
            end_utc,
        ),
        Duration::minutes(FINE_SEARCH_STEP_MINUTES),
        location,
    );

    Ok(scan_maximum(
        clamp_utc(
            best_fine - Duration::seconds(NOON_FINAL_WINDOW_SECONDS),
            start_utc,
            end_utc,
        ),
        clamp_utc(
            best_fine + Duration::seconds(NOON_FINAL_WINDOW_SECONDS),
            start_utc,
            end_utc,
        ),
        Duration::seconds(1),
        location,
    ))
}

pub(crate) fn scan_maximum(
    start_utc: DateTime<Utc>,
    end_utc: DateTime<Utc>,
    step: Duration,
    location: &Location,
) -> DateTime<Utc> {
    let mut best_time = start_utc;
    let mut best_elevation = solar_elevation_utc(start_utc, location.latitude, location.longitude);
    let mut time = start_utc;

    while time < end_utc {
        let next = clamp_utc(time + step, start_utc, end_utc);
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
        let next_time = clamp_utc(
            previous_time + Duration::minutes(COARSE_SEARCH_STEP_MINUTES),
            start_utc,
            end_utc,
        );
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

pub(crate) fn refine_crossing(
    low: DateTime<Utc>,
    high: DateTime<Utc>,
    threshold_deg: f64,
    direction: CrossingDirection,
    location: &Location,
) -> DateTime<Utc> {
    let mut low_ts = low.timestamp();
    let mut high_ts = high.timestamp();

    while high_ts - low_ts > 1 {
        let mid_ts = low_ts + (high_ts - low_ts) / 2;
        let mid = Utc
            .timestamp_opt(mid_ts, 0)
            .single()
            .unwrap_or_else(Utc::now); // Infallible inside loop bounding
        let elevation = solar_elevation_utc(mid, location.latitude, location.longitude);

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

    let low_dt = Utc
        .timestamp_opt(low_ts, 0)
        .single()
        .unwrap_or_else(Utc::now);
    let high_dt = Utc
        .timestamp_opt(high_ts, 0)
        .single()
        .unwrap_or_else(Utc::now);
    let low_error =
        (solar_elevation_utc(low_dt, location.latitude, location.longitude) - threshold_deg).abs();
    let high_error =
        (solar_elevation_utc(high_dt, location.latitude, location.longitude) - threshold_deg).abs();

    if high_error < low_error {
        high_dt
    } else {
        low_dt
    }
}

pub(crate) fn clamp_utc(
    value: DateTime<Utc>,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
) -> DateTime<Utc> {
    if value < start {
        start
    } else if value > end {
        end
    } else {
        value
    }
}
