//! The nine daily milestones: named points read off the brightness curve.
//! Moving one only re-times the curve around it, so an offset of zero leaves
//! the curve exactly as it is.

use crate::policy::schedule::{Calendar, DaySchedule, LocalTime};
use crate::policy::{compute_monitor_target_percent, PolicyContext, PolicyError};
use crate::solar::{self, SolarError};
use chrono::{DateTime, Duration, Timelike};
use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AutomationMilestone {
    #[serde(rename = "rise_start")]
    RiseStart,
    #[serde(rename = "rise_25")]
    Rise25,
    #[serde(rename = "rise_50")]
    Rise50,
    #[serde(rename = "rise_75")]
    Rise75,
    #[serde(rename = "peak")]
    Peak,
    #[serde(rename = "fall_75")]
    Fall75,
    #[serde(rename = "fall_50")]
    Fall50,
    #[serde(rename = "fall_25")]
    Fall25,
    #[serde(rename = "night_floor")]
    NightFloor,
}
impl AutomationMilestone {
    pub const ALL: [Self; 9] = [
        Self::RiseStart,
        Self::Rise25,
        Self::Rise50,
        Self::Rise75,
        Self::Peak,
        Self::Fall75,
        Self::Fall50,
        Self::Fall25,
        Self::NightFloor,
    ];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RiseStart => "rise_start",
            Self::Rise25 => "rise_25",
            Self::Rise50 => "rise_50",
            Self::Rise75 => "rise_75",
            Self::Peak => "peak",
            Self::Fall75 => "fall_75",
            Self::Fall50 => "fall_50",
            Self::Fall25 => "fall_25",
            Self::NightFloor => "night_floor",
        }
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::RiseStart => "Rise Start",
            Self::Rise25 => "Rise 25%",
            Self::Rise50 => "Rise 50%",
            Self::Rise75 => "Rise 75%",
            Self::Peak => "Peak",
            Self::Fall75 => "Fall 75%",
            Self::Fall50 => "Fall 50%",
            Self::Fall25 => "Fall 25%",
            Self::NightFloor => "Night Floor",
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorMilestone {
    pub milestone: AutomationMilestone,
    pub base_time_local: DateTime<chrono::FixedOffset>,
    pub adjusted_time_local: DateTime<chrono::FixedOffset>,
    pub target_percent: u8,
    pub minutes_offset: i16,
}

impl MonitorMilestone {
    /// Computes the unconstrained requested time: `base_time_local + requested_offset`.
    #[must_use]
    pub fn requested_time_local(&self, requested_offset: i16) -> DateTime<chrono::FixedOffset> {
        self.base_time_local + chrono::Duration::minutes(i64::from(requested_offset))
    }

    /// Determines whether the effective scheduled time was clamped by adjacent
    /// milestone ordering or day boundaries, differing from the requested time.
    #[must_use]
    pub fn is_constrained(&self, requested_offset: i16) -> bool {
        self.requested_time_local(requested_offset) != self.adjusted_time_local
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorMilestoneSchedule {
    pub logical_id: String,
    pub milestones: Vec<MonitorMilestone>,
}
/// Unadjusted milestone times of one day in [`AutomationMilestone::ALL`]
/// order; `None` when the sun does not both rise and set.
pub(crate) fn base_milestones(calendar: &Calendar, day: &DaySchedule) -> Option<[LocalTime; 9]> {
    *day.milestones
        .get_or_init(|| scan_base_milestones(calendar, day))
}

/// Reads the milestones off the curve minute by minute, exactly as the daemon
/// samples it. Rise start is where the day takes over, night floor where the
/// curve reaches its lowest before the next day takes over, and the others are
/// the first minute that reaches their share of the peak.
fn scan_base_milestones(calendar: &Calendar, day: &DaySchedule) -> Option<[LocalTime; 9]> {
    day.sun.sunrise?;
    day.sun.sunset?;
    let noon = day.sun.noon;
    let next = calendar.day(day.date.succ_opt()?).ok()?.takeover();
    let factor = |at| calendar.factor(at, 1.0);
    let peak = factor(noon);
    let lowest = factor(next);

    // The curve only rises until noon and only falls after it, so the first
    // minute that reaches a value is found by halving.
    let first_minute = |from: LocalTime, to: LocalTime, reached: &dyn Fn(f64) -> bool| {
        let start = next_whole_minute(from);
        let (mut low, mut high) = (0, ((to - start).num_seconds() + 59).max(0) / 60);
        while low < high {
            let middle = i64::midpoint(low, high);
            if reached(factor(start + Duration::minutes(middle))) {
                high = middle;
            } else {
                low = middle + 1;
            }
        }
        (start + Duration::minutes(low)).min(to)
    };
    let start = next_whole_minute(day.takeover()).min(noon);
    let floor = first_minute(noon, next, &|value| value <= lowest + 1e-9);
    let rising = |share: f64| first_minute(start, noon, &|value| value >= peak * share);
    let falling = |share: f64| first_minute(noon, floor, &|value| value <= peak * share);

    Some([
        start,
        rising(0.25),
        rising(0.50),
        rising(0.75),
        noon,
        falling(0.75),
        falling(0.50),
        falling(0.25),
        floor,
    ])
}

/// `at` itself on a whole minute, else the start of the following one.
fn next_whole_minute(at: LocalTime) -> LocalTime {
    let into_minute = i64::from(at.second()) * 1_000_000_000 + i64::from(at.nanosecond());
    if into_minute == 0 {
        at
    } else {
        at + Duration::nanoseconds(60_000_000_000 - into_minute)
    }
}

/// The range a date's milestones may be moved within: from local midnight to
/// one minute before the next cycle starts.
fn adjustment_bounds(
    calendar: &Calendar,
    day: &DaySchedule,
) -> Result<(LocalTime, LocalTime), SolarError> {
    // Retiming asks for these every evaluation, and local midnight is a search
    // through the timezone's transitions.
    if let Some(&bounds) = day.bounds.get() {
        return Ok(bounds);
    }
    let location = calendar.location;
    let midnight =
        solar::resolve_date_boundary(day.date, &location.timezone, &location.timezone_name)?;
    let next = day.date.succ_opt().ok_or(SolarError::DateOutOfRange)?;
    let next_start = next_whole_minute(calendar.day(next)?.takeover());
    Ok(*day.bounds.get_or_init(|| {
        (
            midnight.min(next_whole_minute(day.takeover())),
            next_start - Duration::minutes(1),
        )
    }))
}

/// Applies a monitor's offsets, keeping the milestones in order and within
/// `bounds`. The unadjusted times are never moved.
fn apply_offsets(
    monitor: &crate::config::MonitorConfig,
    base: &[LocalTime; 9],
    (lower, upper): (LocalTime, LocalTime),
) -> [LocalTime; 9] {
    let mut adjusted = *base;
    for adjustment in &monitor.milestone_adjustments {
        for ((time, base), milestone) in adjusted.iter_mut().zip(base).zip(AutomationMilestone::ALL)
        {
            if milestone == adjustment.milestone {
                *time = *base + Duration::minutes(i64::from(adjustment.minutes_offset));
            }
        }
    }
    let mut earliest = lower.min(base[0]);
    for time in &mut adjusted {
        earliest = earliest.max(*time);
        *time = earliest;
    }
    let mut latest = upper.max(base[8]);
    for time in adjusted.iter_mut().rev() {
        latest = latest.min(*time);
        *time = latest;
    }
    adjusted
}

pub(crate) fn compute_monitor_milestones(
    input: &PolicyContext,
) -> Result<Vec<MonitorMilestoneSchedule>, PolicyError> {
    let calendar = Calendar::new(input.location, input.config);
    let now_local = solar::local_datetime_at_utc(input.now_utc, input.location)?;
    // Before today's cycle begins, yesterday's is still running.
    let day = calendar.cycle_at(now_local)?;
    let date = day.date;
    let base = base_milestones(&calendar, &day).ok_or(PolicyError::NoSunCycle { date })?;
    let bounds = adjustment_bounds(&calendar, &day)?;
    let peak = calendar.factor(day.sun.noon, 1.0);

    Ok(input
        .monitors
        .iter()
        .map(|monitor| MonitorMilestoneSchedule {
            logical_id: monitor.logical_id.clone(),
            milestones: AutomationMilestone::ALL
                .into_iter()
                .zip(base)
                .zip(apply_offsets(monitor, &base, bounds))
                .map(|((milestone, base_time_local), adjusted_time_local)| {
                    let linear = match milestone {
                        // The ends are not always dark: read what they are.
                        AutomationMilestone::RiseStart | AutomationMilestone::NightFloor => {
                            calendar.factor(base_time_local, 1.0)
                        }
                        _ => milestone_factor(milestone, peak),
                    };
                    let gamma_factor =
                        crate::policy::math::apply_gamma(linear, monitor.transition_gamma);
                    MonitorMilestone {
                        milestone,
                        base_time_local,
                        adjusted_time_local,
                        target_percent: compute_monitor_target_percent(monitor, gamma_factor),
                        minutes_offset: (adjusted_time_local - base_time_local).num_minutes()
                            as i16,
                    }
                })
                .collect(),
        })
        .collect())
}

/// Where `at` falls on the unadjusted curve once `monitor`'s milestones have
/// moved: time is stretched linearly between neighbouring milestones of
/// yesterday, today and tomorrow. Days without a sunrise and sunset are left
/// untouched.
pub(crate) fn unadjusted_instant(
    calendar: &Calendar,
    monitor: &crate::config::MonitorConfig,
    at: LocalTime,
) -> LocalTime {
    if monitor
        .milestone_adjustments
        .iter()
        .all(|adjustment| adjustment.minutes_offset == 0)
    {
        return at;
    }

    // (moved time, curve time) pairs.
    let mut anchors: Vec<(LocalTime, LocalTime)> = Vec::with_capacity(27);
    let date = at.date_naive();
    for date in [date.pred_opt(), Some(date), date.succ_opt()]
        .into_iter()
        .flatten()
    {
        let Ok(day) = calendar.day(date) else {
            continue;
        };
        let moved = base_milestones(calendar, &day).zip(adjustment_bounds(calendar, &day).ok());
        match moved {
            Some((base, bounds)) => {
                anchors.extend(apply_offsets(monitor, &base, bounds).into_iter().zip(base));
            }
            None => anchors.push((day.sun.noon, day.sun.noon)),
        }
    }
    // One day's moved night floor may pass the next day's moved rise start.
    // The unmoved times are in order already.
    for index in 1..anchors.len() {
        anchors[index].0 = anchors[index].0.max(anchors[index - 1].0);
    }

    // The last anchor at or before `at`, and the one after it: milestones moved
    // onto one minute are all reached in that minute.
    let end = anchors.partition_point(|(moved, _)| *moved <= at);
    let Some(&[(moved_from, base_from), (moved_to, base_to)]) =
        anchors.get(end.wrapping_sub(1)..=end)
    else {
        return at;
    };
    let shift_from = (moved_from - base_from).num_seconds() as f64;
    let shift_to = (moved_to - base_to).num_seconds() as f64;
    let share = (at - moved_from).as_seconds_f64() / (moved_to - moved_from).as_seconds_f64();
    let shift = shift_from + (shift_to - shift_from) * share;
    at - Duration::seconds(shift.round() as i64)
}

fn milestone_factor(milestone: AutomationMilestone, peak_factor: f64) -> f64 {
    match milestone {
        AutomationMilestone::RiseStart | AutomationMilestone::NightFloor => 0.0,
        AutomationMilestone::Rise25 | AutomationMilestone::Fall25 => peak_factor * 0.25,
        AutomationMilestone::Rise50 | AutomationMilestone::Fall50 => peak_factor * 0.50,
        AutomationMilestone::Rise75 | AutomationMilestone::Fall75 => peak_factor * 0.75,
        AutomationMilestone::Peak => peak_factor,
    }
}

#[cfg(test)]
mod tests {
    use chrono::{NaiveDate, Utc};

    use super::*;
    use crate::config::{MonitorConfig, MonitorMilestoneAdjustment, SolarPolicyConfig};
    use crate::solar::Location;

    fn istanbul() -> Location {
        Location::from_timezone_name(41.0082, 28.9784, "Europe/Istanbul").unwrap()
    }

    fn monitor(offsets: &[(AutomationMilestone, i16)]) -> MonitorConfig {
        MonitorConfig {
            logical_id: String::from("m"),
            min_pct: 0,
            max_pct: 100,
            transition_gamma: 1.0,
            milestone_adjustments: offsets
                .iter()
                .map(|&(milestone, minutes_offset)| MonitorMilestoneAdjustment {
                    milestone,
                    minutes_offset,
                })
                .collect(),
            ..MonitorConfig::default()
        }
    }

    fn date() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 10, 13).unwrap()
    }

    fn schedule_at(at: LocalTime, monitor: MonitorConfig) -> Vec<MonitorMilestone> {
        compute_monitor_milestones(&PolicyContext {
            now_utc: at.with_timezone(&Utc),
            location: &istanbul(),
            config: &SolarPolicyConfig::default(),
            monitors: &[monitor],
            weather_multiplier: None,
        })
        .unwrap()
        .remove(0)
        .milestones
    }

    #[test]
    fn each_milestone_carries_its_share_of_the_range() {
        let location = istanbul();
        let config = SolarPolicyConfig::default();
        let noon = Calendar::new(&location, &config)
            .day(date())
            .unwrap()
            .sun
            .noon;
        let targets: Vec<u8> = schedule_at(noon, monitor(&[]))
            .iter()
            .map(|milestone| milestone.target_percent)
            .collect();
        assert_eq!(targets, [0, 25, 50, 75, 100, 75, 50, 25, 0]);
    }

    #[test]
    fn a_cycle_runs_from_its_dawn_to_the_next() {
        let location = istanbul();
        let config = SolarPolicyConfig::default();
        let dawn = Calendar::new(&location, &config)
            .day(date())
            .unwrap()
            .takeover();
        let date_of = |at| {
            schedule_at(at, monitor(&[]))[4]
                .base_time_local
                .date_naive()
        };

        assert_eq!(date_of(dawn), date());
        assert_eq!(
            date_of(dawn - Duration::seconds(1)),
            date().pred_opt().unwrap()
        );
    }

    /// A moved milestone shows the value the unmoved curve has at its own
    /// time, and the time in between is stretched evenly.
    #[test]
    fn moved_milestones_stretch_the_time_between_them() {
        use AutomationMilestone::{Fall50, Rise50};
        let location = istanbul();
        let config = SolarPolicyConfig::default();
        let calendar = Calendar::new(&location, &config);
        let noon = calendar.day(date()).unwrap().sun.noon;
        let moved = monitor(&[(Rise50, 40), (Fall50, -30)]);
        let schedule = schedule_at(noon, moved.clone());
        assert_eq!(schedule[2].minutes_offset, 40);
        assert_eq!(schedule[6].minutes_offset, -30);

        let close = |left: LocalTime, right: LocalTime| (left - right).num_seconds().abs() <= 1;
        for pair in schedule.windows(2) {
            for quarter in 0..=4 {
                let along = |from: LocalTime, to: LocalTime| from + (to - from) * quarter / 4;
                let at = along(pair[0].adjusted_time_local, pair[1].adjusted_time_local);
                let expected = along(pair[0].base_time_local, pair[1].base_time_local);
                let actual = unadjusted_instant(&calendar, &moved, at);
                assert!(close(actual, expected), "{pair:?} {quarter}: {actual}");
            }
        }
        assert_eq!(unadjusted_instant(&calendar, &monitor(&[]), noon), noon);
    }

    #[test]
    fn offsets_stop_at_local_midnight_and_before_the_next_dawn() {
        use AutomationMilestone::{NightFloor, RiseStart};
        let location = istanbul();
        let config = SolarPolicyConfig::default();
        let calendar = Calendar::new(&location, &config);
        let noon = calendar.day(date()).unwrap().sun.noon;
        let schedule = schedule_at(noon, monitor(&[(RiseStart, -720), (NightFloor, 720)]));

        let start = schedule[0].adjusted_time_local;
        assert_eq!(start.date_naive(), date());
        assert_eq!((start.hour(), start.minute()), (0, 0));

        let next = calendar.day(date().succ_opt().unwrap()).unwrap().takeover();
        let gap = next - schedule[8].adjusted_time_local;
        assert!(
            gap > Duration::zero() && gap <= Duration::minutes(2),
            "{gap}"
        );
    }

    fn place(latitude: f64, longitude: f64, zone: &str) -> Location {
        Location::from_timezone_name(latitude, longitude, zone).unwrap()
    }

    /// The halving search finds exactly what sampling every minute finds.
    #[test]
    fn milestones_are_the_first_minute_the_curve_reaches_them() {
        let config = SolarPolicyConfig::default();
        for location in [
            istanbul(),
            place(64.1, -21.9, "Atlantic/Reykjavik"),
            place(-33.4, -70.6, "America/Santiago"),
        ] {
            let calendar = Calendar::new(&location, &config);
            for week in 0..52 {
                let date = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap() + Duration::weeks(week);
                let day = calendar.day(date).unwrap();
                let Some(base) = scan_base_milestones(&calendar, &day) else {
                    continue;
                };
                let factor = |at| calendar.factor(at, 1.0);
                let next = calendar.day(date.succ_opt().unwrap()).unwrap().takeover();
                let noon = day.sun.noon;
                let first = |from, to, reached: &dyn Fn(f64) -> bool| {
                    let mut at: LocalTime = next_whole_minute(from);
                    while at < to && !reached(factor(at)) {
                        at += Duration::minutes(1);
                    }
                    at.min(to)
                };
                let peak = factor(noon);
                let floor = first(noon, next, &|value| value <= factor(next) + 1e-9);
                let rising = |share| first(base[0], noon, &|value| value >= peak * share);
                let falling = |share| first(noon, floor, &|value| value <= peak * share);
                let expected = [
                    next_whole_minute(day.takeover()),
                    rising(0.25),
                    rising(0.50),
                    rising(0.75),
                    noon,
                    falling(0.75),
                    falling(0.50),
                    falling(0.25),
                    floor,
                ];
                assert_eq!(base, expected, "{} {date}", location.timezone_name);
            }
        }
    }

    #[test]
    fn the_next_whole_minute_is_never_earlier() {
        let whole = solar::local_datetime_at_utc(
            date().and_hms_opt(4, 7, 0).unwrap().and_utc(),
            &istanbul(),
        )
        .unwrap();
        assert_eq!(next_whole_minute(whole), whole);
        for late in [
            Duration::nanoseconds(1),
            Duration::seconds(30),
            Duration::milliseconds(59_999),
        ] {
            assert_eq!(
                next_whole_minute(whole + late),
                whole + Duration::minutes(1)
            );
        }
    }

    /// Where the night never gets dark the ends carry what the curve reads
    /// there, not zero.
    #[test]
    fn the_ends_of_a_white_night_are_not_dark() {
        let location = place(64.1, -21.9, "Atlantic/Reykjavik");
        let config = SolarPolicyConfig::default();
        let noon = Calendar::new(&location, &config)
            .day(NaiveDate::from_ymd_opt(2026, 6, 10).unwrap())
            .unwrap()
            .sun
            .noon;
        let schedule = compute_monitor_milestones(&PolicyContext {
            now_utc: noon.with_timezone(&Utc),
            location: &location,
            config: &config,
            monitors: &[monitor(&[])],
            weather_multiplier: None,
        })
        .unwrap()
        .remove(0)
        .milestones;
        assert!(schedule[0].target_percent > 0, "{:?}", schedule[0]);
        assert!(schedule[8].target_percent > 0, "{:?}", schedule[8]);
    }

    #[test]
    fn milestones_pushed_onto_one_minute_are_reached_together() {
        use AutomationMilestone::Rise25;
        let location = istanbul();
        let config = SolarPolicyConfig::default();
        let calendar = Calendar::new(&location, &config);
        let day = calendar.day(date()).unwrap();
        let base = base_milestones(&calendar, &day).unwrap();
        let (rise25, peak) = (base[1], base[4]);
        // Delaying the first quarter past solar noon takes the others with it.
        let delay = (peak - rise25).num_minutes() + 30;
        let moved = monitor(&[(Rise25, i16::try_from(delay).unwrap())]);
        let together = rise25 + Duration::minutes(delay);

        assert_eq!(unadjusted_instant(&calendar, &moved, together), peak);
    }

    /// Offsets that push one night floor past the next rise start never make
    /// the curve's time run backwards.
    #[test]
    fn retimed_instants_never_run_backwards() {
        use AutomationMilestone::{NightFloor, RiseStart};
        let location = istanbul();
        let config = SolarPolicyConfig::default();
        let calendar = Calendar::new(&location, &config);
        let moved = monitor(&[(RiseStart, -720), (NightFloor, 720)]);
        let start = calendar.day(date()).unwrap().sun.noon - Duration::days(1);
        let mut previous = unadjusted_instant(&calendar, &moved, start);
        for minute in 1..=3 * 24 * 60 {
            let at = start + Duration::minutes(minute);
            let now = unadjusted_instant(&calendar, &moved, at);
            assert!(now >= previous, "{at}: {now} < {previous}");
            previous = now;
        }
        // The night floor wins: at 03:00 the monitor is still dimming along
        // yesterday evening's curve.
        let noon = calendar.day(date()).unwrap().sun.noon;
        let retimed = unadjusted_instant(&calendar, &moved, noon - Duration::hours(9));
        assert!(retimed < noon - Duration::hours(12), "{retimed}");
        assert!(calendar.factor(retimed, 1.0) > 0.0);
    }
}
