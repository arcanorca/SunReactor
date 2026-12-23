use chrono::{DateTime, FixedOffset, NaiveDateTime};
use std::sync::Arc;
use tz::TimeZone;

/// A geographic location and explicit resolved IANA timezone.
///
/// The solar module never guesses the local timezone from the host
/// environment. Callers resolve the timezone once and then reuse this typed
/// location for solar and policy calculations.
#[derive(Debug, Clone, PartialEq)]
pub struct Location {
    pub latitude: f64,
    pub longitude: f64,
    pub timezone: Arc<TimeZone>,
    pub timezone_name: String,
}

impl Location {
    pub fn from_timezone_name(
        latitude: f64,
        longitude: f64,
        timezone_name: &str,
    ) -> Result<Self, SolarError> {
        let timezone_name = timezone_name.trim();
        let tz = crate::timezone::resolve_timezone(timezone_name).ok_or_else(|| {
            SolarError::InvalidTimezone {
                timezone: timezone_name.to_owned(),
            }
        })?;

        Ok(Self {
            latitude,
            longitude,
            timezone: Arc::new(tz),
            timezone_name: timezone_name.to_owned(),
        })
    }
}
/// A solar sample suitable for policy evaluation.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SolarSample {
    pub elevation_deg: f32,
}

/// Structured solar calculation errors.
///
/// `get_solar_elevation()` can fail on invalid coordinates, invalid timezones,
/// or ambiguous/nonexistent local datetimes around timezone transitions.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SolarError {
    #[error("latitude must be within -90..=90, got {latitude}")]
    InvalidLatitude { latitude: f64 },
    #[error("longitude must be within -180..=180, got {longitude}")]
    InvalidLongitude { longitude: f64 },
    #[error("date is out of range")]
    DateOutOfRange,
    #[error("invalid IANA timezone `{timezone}`")]
    InvalidTimezone { timezone: String },
    #[error("local datetime {datetime} is ambiguous in timezone {timezone}")]
    AmbiguousLocalTime {
        datetime: NaiveDateTime,
        timezone: String,
    },
    #[error("local datetime {datetime} does not exist in timezone {timezone}")]
    NonexistentLocalTime {
        datetime: NaiveDateTime,
        timezone: String,
    },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrossingDirection {
    Rising,
    Falling,
}

impl CrossingDirection {
    pub(crate) fn crossed(self, previous: f64, next: f64, threshold: f64) -> bool {
        match self {
            Self::Rising => {
                previous <= threshold
                    && next >= threshold
                    && (previous < threshold || next > threshold)
            }
            Self::Falling => {
                previous >= threshold
                    && next <= threshold
                    && (previous > threshold || next < threshold)
            }
        }
    }
}
/// Daily solar events localized to `Location::timezone`, each carrying its own
/// fixed UTC offset. `None` where the sun never crosses the event threshold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafeSunEvents {
    pub dawn: Option<DateTime<FixedOffset>>,
    pub sunrise: Option<DateTime<FixedOffset>>,
    pub noon: DateTime<FixedOffset>,
    pub sunset: Option<DateTime<FixedOffset>>,
    pub dusk: Option<DateTime<FixedOffset>>,
}

#[cfg(test)]
mod tests {
    use super::CrossingDirection::{Falling, Rising};

    /// A crossing needs both sides of the threshold; touching it counts once,
    /// and resting on it does not.
    #[test]
    fn a_crossing_needs_movement_through_the_threshold() {
        for (previous, next, rising, falling) in [
            (-1.0, 1.0, true, false),
            (1.0, -1.0, false, true),
            (-1.0, 0.0, true, false),
            (0.0, 1.0, true, false),
            (1.0, 0.0, false, true),
            (0.0, -1.0, false, true),
            (0.0, 0.0, false, false),
            (1.0, 2.0, false, false),
            (2.0, 1.0, false, false),
            (-2.0, -1.0, false, false),
            (-1.0, -2.0, false, false),
        ] {
            assert_eq!(
                Rising.crossed(previous, next, 0.0),
                rising,
                "{previous} {next}"
            );
            assert_eq!(
                Falling.crossed(previous, next, 0.0),
                falling,
                "{previous} {next}"
            );
        }
    }
}
