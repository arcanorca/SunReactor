//! One local day's sun schedule, and the brightness curve read from it.
//!
//! Tick targets, milestones, the day curve and status all come from here.
//! Building a schedule never fails for a valid location: a missing twilight, a
//! skipped midnight or a polar day leaves the event `None`, and the curve falls
//! back to the plain sun-elevation curve.

use std::cell::{OnceCell, RefCell};
use std::rc::Rc;

use chrono::{DateTime, Duration, FixedOffset, NaiveDate, Timelike, Utc};

use crate::config::SolarPolicyConfig;
use crate::policy::compute_smoothstep_daylight_factor;
use crate::solar::{self, Location, SafeSunEvents, SolarError};

/// Brightness reaches the minimum this long after sunset...
pub(crate) const MINIMUM_AFTER_SUNSET_MINUTES: i64 = 90;
/// ...and no earlier than this long after civil dusk.
pub(crate) const MINIMUM_AFTER_DUSK_MINUTES: i64 = 30;
/// Room for yesterday, today, tomorrow of two configurations.
const CACHE_SLOTS: usize = 8;

pub(crate) type LocalTime = DateTime<FixedOffset>;

pub(crate) struct DaySchedule {
    pub(crate) date: NaiveDate,
    /// Sun elevation at which this date is at full daylight.
    pub(crate) plateau_deg: f64,
    pub(crate) sun: SafeSunEvents,
    /// Unadjusted milestone times, filled by `milestones::base_milestones`.
    pub(crate) milestones: OnceCell<Option<[LocalTime; 9]>>,
    rise_start: OnceCell<LocalTime>,
    location: Location,
    twilight_deg: f64,
    day_full_deg: f64,
    adaptive: bool,
}

impl DaySchedule {
    fn build(
        date: NaiveDate,
        location: &Location,
        config: &SolarPolicyConfig,
    ) -> Result<Self, SolarError> {
        let sun = solar::safe_get_sun_events(date, location)?;
        let twilight_deg = config.twilight_elevation_start;
        let configured = config.day_elevation_full.max(twilight_deg + 0.001);
        // Adaptive: full brightness is reached at this day's solar noon.
        let plateau_deg = if config.use_adaptive_zenith {
            let noon = elevation_deg(sun.noon.with_timezone(&Utc), location, config)?;
            if noon.is_finite() {
                noon.max(twilight_deg + 0.1)
            } else {
                configured
            }
        } else {
            configured
        };
        Ok(Self {
            date,
            plateau_deg,
            sun,
            milestones: OnceCell::new(),
            rise_start: OnceCell::new(),
            location: location.clone(),
            twilight_deg,
            day_full_deg: config.day_elevation_full,
            adaptive: config.use_adaptive_zenith,
        })
    }

    fn matches(&self, date: NaiveDate, location: &Location, config: &SolarPolicyConfig) -> bool {
        self.date == date
            && self.location == *location
            && self.twilight_deg.to_bits() == config.twilight_elevation_start.to_bits()
            && self.day_full_deg.to_bits() == config.day_elevation_full.to_bits()
            && self.adaptive == config.use_adaptive_zenith
    }

    /// When this date's cycle takes over from the previous one: sunrise, or
    /// the solar midnight before its noon when the sun does not rise.
    pub(crate) fn start(&self) -> LocalTime {
        self.sun
            .sunrise
            .unwrap_or(self.sun.noon - Duration::hours(12))
    }

    /// The first whole minute of this date's milestone cycle: the sun climbing
    /// past `twilight_elevation_start`. Where it never gets that dark the cycle
    /// starts at sunrise.
    pub(crate) fn rise_start(&self) -> LocalTime {
        *self.rise_start.get_or_init(|| {
            let midnight = whole_minute(self.sun.noon - Duration::hours(12));
            let is_light = |at: LocalTime| {
                elevation_at(at.with_timezone(&Utc), &self.location) >= self.twilight_deg
            };
            if is_light(midnight) {
                return whole_minute(self.start() + Duration::seconds(59));
            }
            let mut at = midnight;
            while at < self.sun.noon && !is_light(at) {
                at += Duration::minutes(1);
            }
            if is_light(at) {
                at
            } else {
                midnight
            }
        })
    }

    /// When the evening should be down to minimum brightness.
    pub(crate) fn minimum_start(&self) -> Option<LocalTime> {
        let after_sunset = self.sun.sunset? + Duration::minutes(MINIMUM_AFTER_SUNSET_MINUTES);
        Some(self.sun.dusk.map_or(after_sunset, |dusk| {
            after_sunset.max(dusk + Duration::minutes(MINIMUM_AFTER_DUSK_MINUTES))
        }))
    }

    /// The evening ramp from the sunset level down to zero. `None` while the
    /// plain curve applies: before sunset, or on a day without a sunrise, a
    /// sunset or a civil dusk.
    fn evening_factor(&self, at: LocalTime, gamma: f64) -> Option<f64> {
        let sunset = self.sun.sunset?;
        if self.sun.sunrise.is_none() || self.sun.dusk.is_none() || at < sunset {
            return None;
        }
        let end = self.minimum_start()?;
        if at >= end {
            return Some(0.0);
        }
        let total = (end - sunset).num_seconds();
        let elapsed = (at - sunset).num_seconds().clamp(0, total);
        let at_sunset = self.plain_factor(
            elevation_at(sunset.with_timezone(&Utc), &self.location),
            self.plateau_deg,
            gamma,
        );
        Some((at_sunset * (1.0 - elapsed as f64 / total as f64)).clamp(0.0, 1.0))
    }

    fn plain_factor(&self, elevation_deg: f64, plateau_deg: f64, gamma: f64) -> f64 {
        plain_factor(elevation_deg, self.twilight_deg, plateau_deg, gamma)
    }
}

fn whole_minute(at: LocalTime) -> LocalTime {
    let into_minute = i64::from(at.second()) * 1_000_000_000 + i64::from(at.nanosecond());
    at - Duration::nanoseconds(into_minute)
}

/// The schedule of `date`, built once and shared by every consumer.
pub(crate) fn day_schedule(
    date: NaiveDate,
    location: &Location,
    config: &SolarPolicyConfig,
) -> Result<Rc<DaySchedule>, SolarError> {
    thread_local! {
        static CACHE: RefCell<Vec<Rc<DaySchedule>>> = const { RefCell::new(Vec::new()) };
    }
    let hit = CACHE.with(|cache| {
        cache
            .borrow()
            .iter()
            .find(|day| day.matches(date, location, config))
            .map(Rc::clone)
    });
    if let Some(day) = hit {
        return Ok(day);
    }
    let day = Rc::new(DaySchedule::build(date, location, config)?);
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() == CACHE_SLOTS {
            cache.remove(0);
        }
        cache.push(Rc::clone(&day));
    });
    Ok(day)
}

/// Daylight factor of one instant for a monitor with `gamma`, before weather
/// and range. `elevation_deg` and `plateau_deg` describe the plain curve that
/// applies until the evening ramp of the latest sunrise takes over.
pub(crate) fn curve_factor(
    at: LocalTime,
    location: &Location,
    config: &SolarPolicyConfig,
    elevation_deg: f64,
    plateau_deg: f64,
    gamma: f64,
) -> f64 {
    let date = at.date_naive();
    // Tomorrow first: a clock far off the sun can put its sunrise on today.
    [date.succ_opt(), Some(date), date.pred_opt()]
        .into_iter()
        .flatten()
        .filter_map(|date| day_schedule(date, location, config).ok())
        .find(|day| day.start() <= at)
        .and_then(|day| day.evening_factor(at, gamma))
        .unwrap_or_else(|| {
            plain_factor(
                elevation_deg,
                config.twilight_elevation_start,
                plateau_deg,
                gamma,
            )
        })
}

/// [`curve_factor`] of an instant, sampling the sun there.
pub(crate) fn factor_at(
    at: LocalTime,
    location: &Location,
    config: &SolarPolicyConfig,
    gamma: f64,
) -> f64 {
    let plateau = day_schedule(at.date_naive(), location, config)
        .map_or(config.day_elevation_full, |day| day.plateau_deg);
    let elevation = elevation_at(at.with_timezone(&Utc), location);
    curve_factor(at, location, config, elevation, plateau, gamma)
}

fn plain_factor(elevation_deg: f64, twilight_deg: f64, plateau_deg: f64, gamma: f64) -> f64 {
    compute_smoothstep_daylight_factor(
        elevation_deg,
        plateau_deg.max(twilight_deg + 0.1),
        twilight_deg,
        gamma,
    )
}

/// Sun elevation at the precision the brightness curve has always used.
fn elevation_at(at: DateTime<Utc>, location: &Location) -> f64 {
    // The thresholds only classify the phase, which is not read here.
    solar::sample_at_utc(at, location, -6.0, 0.0)
        .map_or(-90.0, |sample| f64::from(sample.elevation_deg))
}

fn elevation_deg(
    at: DateTime<Utc>,
    location: &Location,
    config: &SolarPolicyConfig,
) -> Result<f64, SolarError> {
    let sample = solar::sample_at_utc(
        at,
        location,
        config.twilight_elevation_start,
        config.day_elevation_full,
    )?;
    Ok(f64::from(sample.elevation_deg))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn cached_schedule_matches_a_fresh_one_whenever_inputs_change() {
        let kazan = Location::from_timezone_name(55.79, 49.12, "Europe/Moscow").unwrap();
        let sydney = Location::from_timezone_name(-33.87, 151.21, "Australia/Sydney").unwrap();
        let start = Utc.with_ymd_and_hms(2026, 3, 20, 21, 30, 0).unwrap();
        for step in 0..12 {
            let date = (start + Duration::hours(step * 5)).date_naive();
            for location in [&kazan, &sydney, &kazan] {
                for (day_full, twilight, adaptive) in
                    [(40.0, -6.0, true), (30.0, -4.0, true), (30.0, -4.0, false)]
                {
                    let config = SolarPolicyConfig {
                        day_elevation_full: day_full,
                        twilight_elevation_start: twilight,
                        use_adaptive_zenith: adaptive,
                        ..SolarPolicyConfig::default()
                    };
                    let fresh = DaySchedule::build(date, location, &config).unwrap();
                    let cached = day_schedule(date, location, &config).unwrap();
                    assert_eq!(cached.plateau_deg.to_bits(), fresh.plateau_deg.to_bits());
                    assert_eq!(cached.sun, fresh.sun);
                }
            }
        }
    }
}
