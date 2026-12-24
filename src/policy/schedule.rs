//! The sun-driven brightness curve. Tick targets, milestones and the day curve
//! all read it from here.
//!
//! The curve is one continuous function of time. A day takes over from the one
//! before where its own value is zero: the sun climbing past
//! `twilight_elevation_start`. It then follows the sun until sunset and ramps
//! down to zero, at the latest when the next day takes over. Where the sun
//! never gets that dark (white nights, polar day) there is no ramp, and the
//! plain sun curve runs through the night.

use std::cell::{OnceCell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use chrono::{DateTime, Duration, FixedOffset, NaiveDate, Utc};

use crate::config::SolarPolicyConfig;
use crate::policy::compute_smoothstep_daylight_factor;
use crate::solar::ephemeris::solar_elevation_utc;
use crate::solar::{self, Location, SafeSunEvents, SolarError};

/// Brightness reaches the minimum this long after sunset...
const MINIMUM_AFTER_SUNSET_MINUTES: i64 = 90;
/// ...and no earlier than this long after civil dusk.
const MINIMUM_AFTER_DUSK_MINUTES: i64 = 30;

pub(crate) type LocalTime = DateTime<FixedOffset>;

/// What one local date contributes to the curve.
pub(crate) struct DaySchedule {
    pub(crate) date: NaiveDate,
    pub(crate) sun: SafeSunEvents,
    /// Sun elevation at which this date is at full daylight.
    plateau_deg: f64,
    /// The sun climbing past `twilight_elevation_start` before this noon;
    /// `None` after a night that does not get that dark.
    rise: Option<LocalTime>,
    /// Unadjusted milestone times, filled by `milestones::base_milestones`.
    pub(crate) milestones: OnceCell<Option<[LocalTime; 9]>>,
    /// How far this date's milestones may be moved, filled by
    /// `milestones::adjustment_bounds`.
    pub(crate) bounds: OnceCell<(LocalTime, LocalTime)>,
}

impl DaySchedule {
    fn build(
        date: NaiveDate,
        location: &Location,
        config: &SolarPolicyConfig,
    ) -> Result<Self, SolarError> {
        let sun = solar::safe_get_sun_events(date, location)?;
        let twilight = config.twilight_elevation_start;
        // Adaptive: full brightness is reached at this day's solar noon, if the
        // sun is up then. A noon below the horizon stays short of it, so the
        // peak fades into the night through the polar winter.
        let full = if config.use_adaptive_zenith {
            elevation_at(sun.noon, location).max(solar::SUNRISE_SUNSET_ELEVATION_DEG)
        } else {
            config.day_elevation_full
        };
        let noon = sun.noon.with_timezone(&Utc);
        let rise = solar::rising_crossing(noon - Duration::hours(12), noon, location, twilight)
            .map(|at| solar::local_datetime_at_utc(at, location))
            .transpose()?;
        Ok(Self {
            date,
            plateau_deg: full.max(twilight + 0.1),
            sun,
            rise,
            milestones: OnceCell::new(),
            bounds: OnceCell::new(),
        })
    }

    /// From this instant on this date's curve applies: its dawn, or the solar
    /// midnight before its noon after a night that does not get dark.
    pub(crate) fn takeover(&self) -> LocalTime {
        self.rise.unwrap_or(self.sun.noon - Duration::hours(12))
    }
}

/// The days one evaluation needs, each built once.
pub(crate) struct Calendar<'a> {
    pub(crate) location: &'a Location,
    pub(crate) config: &'a SolarPolicyConfig,
    days: RefCell<BTreeMap<NaiveDate, Rc<DaySchedule>>>,
}

impl<'a> Calendar<'a> {
    pub(crate) fn new(location: &'a Location, config: &'a SolarPolicyConfig) -> Self {
        Self {
            location,
            config,
            days: RefCell::new(BTreeMap::new()),
        }
    }

    pub(crate) fn day(&self, date: NaiveDate) -> Result<Rc<DaySchedule>, SolarError> {
        if let Some(day) = self.days.borrow().get(&date) {
            return Ok(Rc::clone(day));
        }
        let day = Rc::new(DaySchedule::build(date, self.location, self.config)?);
        self.days.borrow_mut().insert(date, Rc::clone(&day));
        Ok(day)
    }

    /// The day whose curve applies at `at`.
    pub(crate) fn cycle_at(&self, at: LocalTime) -> Result<Rc<DaySchedule>, SolarError> {
        let date = at.date_naive();
        // The solar midnight before tomorrow's noon can fall on today's date.
        if let Some(tomorrow) = date.succ_opt() {
            let tomorrow = self.day(tomorrow)?;
            if tomorrow.takeover() <= at {
                return Ok(tomorrow);
            }
        }
        let today = self.day(date)?;
        if today.takeover() <= at {
            return Ok(today);
        }
        self.day(date.pred_opt().ok_or(SolarError::DateOutOfRange)?)
    }

    /// The evening ramp of `day`, from sunset to the instant it reaches zero.
    /// `None` without a sunrise, a sunset or a civil dusk, and where the night
    /// after does not get dark enough for the next day to start from zero.
    pub(crate) fn evening_ramp(&self, day: &DaySchedule) -> Option<(LocalTime, LocalTime)> {
        day.sun.sunrise?;
        let sunset = day.sun.sunset?;
        let dusk = day.sun.dusk?;
        let next_dawn = self.day(day.date.succ_opt()?).ok()?.rise?;
        let minimum = (sunset + Duration::minutes(MINIMUM_AFTER_SUNSET_MINUTES))
            .max(dusk + Duration::minutes(MINIMUM_AFTER_DUSK_MINUTES));
        Some((sunset, minimum.min(next_dawn)))
    }

    /// Daylight factor at `at` for a monitor with `gamma`, before weather and
    /// range.
    pub(crate) fn factor(&self, at: LocalTime, gamma: f64) -> f64 {
        let ramp = self
            .cycle_at(at)
            .ok()
            .and_then(|day| self.evening_ramp(&day));
        match ramp {
            Some((sunset, end)) if at >= sunset => {
                if at >= end {
                    return 0.0;
                }
                let share = (at - sunset).num_milliseconds() as f64
                    / (end - sunset).num_milliseconds() as f64;
                self.sun_curve(sunset, gamma) * (1.0 - share)
            }
            _ => self.sun_curve(at, gamma),
        }
    }

    /// The curve of the sun's elevation alone.
    fn sun_curve(&self, at: LocalTime, gamma: f64) -> f64 {
        compute_smoothstep_daylight_factor(
            elevation_at(at, self.location),
            self.plateau_at(at),
            self.config.twilight_elevation_start,
            gamma,
        )
    }

    /// Full-daylight elevation at `at`: each noon has its own, blended linearly
    /// from one noon to the next so that it never steps.
    fn plateau_at(&self, at: LocalTime) -> f64 {
        let configured = self.config.day_elevation_full;
        if !self.config.use_adaptive_zenith {
            return configured;
        }
        match self.noons_around(at) {
            Ok((from, to)) => {
                let share = (at - from.sun.noon).num_milliseconds() as f64
                    / (to.sun.noon - from.sun.noon).num_milliseconds() as f64;
                from.plateau_deg + (to.plateau_deg - from.plateau_deg) * share.clamp(0.0, 1.0)
            }
            Err(_) => configured,
        }
    }

    /// The two consecutive days whose solar noons enclose `at`.
    fn noons_around(
        &self,
        at: LocalTime,
    ) -> Result<(Rc<DaySchedule>, Rc<DaySchedule>), SolarError> {
        let step = |date: NaiveDate, forward: bool| {
            let next = if forward {
                date.succ_opt()
            } else {
                date.pred_opt()
            };
            self.day(next.ok_or(SolarError::DateOutOfRange)?)
        };
        let mut from = self.day(at.date_naive())?;
        // A noon is within a day of its date, so this takes a step or two.
        while at < from.sun.noon {
            from = step(from.date, false)?;
        }
        let mut to = step(from.date, true)?;
        while at >= to.sun.noon {
            from = to;
            to = step(from.date, true)?;
        }
        Ok((from, to))
    }
}

fn elevation_at(at: LocalTime, location: &Location) -> f64 {
    solar_elevation_utc(
        at.with_timezone(&Utc),
        location.latitude,
        location.longitude,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn location(latitude: f64) -> Location {
        Location::from_timezone_name(latitude, 19.0, "Europe/Oslo").expect("timezone")
    }

    fn config(adaptive: bool) -> SolarPolicyConfig {
        SolarPolicyConfig {
            use_adaptive_zenith: adaptive,
            ..SolarPolicyConfig::default()
        }
    }

    fn date(month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, month, day).expect("date")
    }

    #[test]
    fn the_minimum_waits_for_both_sunset_and_dusk() {
        let config = config(true);
        // Civil twilight is short at 41° north and over an hour at 58°.
        for (latitude, dusk_decides) in [(41.0, false), (58.0, true)] {
            let location = location(latitude);
            let calendar = Calendar::new(&location, &config);
            let day = calendar.day(date(6, 1)).expect("day");
            let sunset = day.sun.sunset.expect("sunset");
            let after_sunset = sunset + Duration::minutes(90);
            let after_dusk = day.sun.dusk.expect("dusk") + Duration::minutes(30);
            assert_eq!(after_dusk > after_sunset, dusk_decides);

            let end = if dusk_decides {
                after_dusk
            } else {
                after_sunset
            };
            assert_eq!(calendar.evening_ramp(&day), Some((sunset, end)));
        }
    }

    #[test]
    fn a_day_after_a_white_night_takes_over_at_the_solar_midnight_before_it() {
        let location = location(65.0);
        let config = config(true);
        let calendar = Calendar::new(&location, &config);
        let day = calendar.day(date(6, 21)).expect("day");
        let midnight = day.sun.noon - Duration::hours(12);

        assert_eq!(day.takeover(), midnight);
        let cycle = calendar.cycle_at(midnight).expect("cycle");
        assert_eq!(cycle.date, date(6, 21));
    }

    #[test]
    fn the_adaptive_plateau_runs_straight_from_one_noon_to_the_next() {
        let location = location(52.0);
        let config = config(true);
        let calendar = Calendar::new(&location, &config);
        let days = [19, 20, 21].map(|day| calendar.day(date(3, day)).expect("day"));

        for pair in days.windows(2) {
            let (from, to) = (&pair[0], &pair[1]);
            assert!(to.plateau_deg - from.plateau_deg > 0.3);
            assert!((calendar.plateau_at(from.sun.noon) - from.plateau_deg).abs() < 1e-6);
            for quarter in 1..4 {
                let at = from.sun.noon + (to.sun.noon - from.sun.noon) * quarter / 4;
                let expected = from.plateau_deg
                    + (to.plateau_deg - from.plateau_deg) * f64::from(quarter) / 4.0;
                assert!((calendar.plateau_at(at) - expected).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn a_noon_below_the_horizon_stays_short_of_full_daylight() {
        let config = config(true);
        let december = date(12, 21);
        let factor_at_noon = |latitude| {
            let location = location(latitude);
            let calendar = Calendar::new(&location, &config);
            let day = calendar.day(december).expect("day");
            calendar.factor(day.sun.noon, 1.0)
        };

        // About -3.4°: between the night threshold and the horizon.
        let dim = factor_at_noon(70.0);
        assert!(dim > 0.3 && dim < 0.7, "{dim}");
        // Never above the threshold at all.
        assert!(factor_at_noon(75.0) < 0.001);
    }

    #[test]
    fn a_noon_sun_that_rises_is_full_daylight() {
        let config = config(true);
        let mut checked = 0;
        for latitude in [-60.0, 0.0, 41.0, 60.0, 66.0, 67.0] {
            let location = location(latitude);
            let calendar = Calendar::new(&location, &config);
            for month in 1..=12 {
                let day = calendar.day(date(month, 21)).expect("day");
                let noon = elevation_at(day.sun.noon, &location);
                if noon < solar::SUNRISE_SUNSET_ELEVATION_DEG {
                    continue;
                }
                checked += 1;
                assert!((day.plateau_deg - noon).abs() < 1e-9, "{latitude} {month}");
                assert!(calendar.factor(day.sun.noon, 1.0) > 0.999);
            }
        }
        assert!(checked > 60, "{checked}");
    }
}
