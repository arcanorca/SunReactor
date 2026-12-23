//! The nine daily milestones: named points read off the brightness curve.
//! Moving one only re-times the curve around it, so an offset of zero leaves
//! the curve exactly as it is.

use crate::config::SolarPolicyConfig;
use crate::policy::schedule::{day_schedule, factor_at, DaySchedule, LocalTime};
use crate::policy::{compute_monitor_target_percent, PolicyContext, PolicyError};
use crate::solar::{self, Location, SolarError};
use chrono::{DateTime, Duration, NaiveDate};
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
pub(crate) fn base_milestones(
    day: &DaySchedule,
    location: &Location,
    config: &SolarPolicyConfig,
) -> Option<[LocalTime; 9]> {
    *day.milestones
        .get_or_init(|| scan_base_milestones(day, location, config))
}

/// Reads the milestones off the curve minute by minute, exactly as the daemon
/// samples it: each is the first minute that reaches its target, and a target
/// never reached keeps its phase end (noon when rising, the minimum-brightness
/// start when falling).
fn scan_base_milestones(
    day: &DaySchedule,
    location: &Location,
    config: &SolarPolicyConfig,
) -> Option<[LocalTime; 9]> {
    day.sun.sunrise?;
    let end = day.minimum_start()?;
    let noon = day.sun.noon;
    let factor = |at| factor_at(at, location, config, 1.0);
    let peak = factor(noon);

    let first_minute = |from: LocalTime, to: LocalTime, reached: &dyn Fn(f64) -> bool| {
        let mut at = from;
        while at <= to {
            if reached(factor(at)) {
                return at;
            }
            at += Duration::minutes(1);
        }
        to
    };
    let start = day.rise_start().min(noon);
    let rising = |share: f64| first_minute(start, noon, &|value| value >= peak * share);
    let falling = |share: f64| first_minute(noon, end, &|value| value <= peak * share);

    Some([
        start,
        rising(0.25),
        rising(0.50),
        rising(0.75),
        noon,
        falling(0.75),
        falling(0.50),
        falling(0.25),
        end,
    ])
}

/// The range a date's milestones may be moved within: from local midnight to
/// one minute before the next cycle starts.
fn adjustment_bounds(
    day: &DaySchedule,
    location: &Location,
    config: &SolarPolicyConfig,
) -> Result<(LocalTime, LocalTime), SolarError> {
    let midnight =
        solar::resolve_date_boundary(day.date, &location.timezone, &location.timezone_name)?;
    let next = day.date.succ_opt().ok_or(SolarError::DateOutOfRange)?;
    let next_start = day_schedule(next, location, config)?.rise_start();
    Ok((
        midnight.min(day.rise_start()),
        next_start - Duration::minutes(1),
    ))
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
    let (location, config) = (input.location, input.config);
    let now_local = solar::local_datetime_at_utc(input.now_utc, location)?;
    let mut date: NaiveDate = now_local.date_naive();
    let mut day = day_schedule(date, location, config)?;
    if now_local < day.rise_start() {
        // Before today's cycle begins, yesterday's is still running.
        date = date.pred_opt().ok_or(SolarError::DateOutOfRange)?;
        day = day_schedule(date, location, config)?;
    }
    let base = base_milestones(&day, location, config).ok_or(PolicyError::NoSunCycle { date })?;
    let bounds = adjustment_bounds(&day, location, config)?;
    let peak = factor_at(day.sun.noon, location, config, 1.0);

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
                    let gamma_factor = crate::policy::math::apply_gamma(
                        milestone_factor(milestone, peak),
                        monitor.transition_gamma,
                    );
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
    monitor: &crate::config::MonitorConfig,
    location: &Location,
    config: &SolarPolicyConfig,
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
        let Ok(day) = day_schedule(date, location, config) else {
            continue;
        };
        let moved = base_milestones(&day, location, config)
            .zip(adjustment_bounds(&day, location, config).ok());
        match moved {
            Some((base, bounds)) => {
                anchors.extend(apply_offsets(monitor, &base, bounds).into_iter().zip(base));
            }
            None => anchors.push((day.sun.noon, day.sun.noon)),
        }
    }
    for index in 1..anchors.len() {
        anchors[index].0 = anchors[index].0.max(anchors[index - 1].0);
        anchors[index].1 = anchors[index].1.max(anchors[index - 1].1);
    }

    for pair in anchors.windows(2) {
        let [(moved_from, base_from), (moved_to, base_to)] = [pair[0], pair[1]];
        let span = (moved_to - moved_from).num_seconds();
        if at < moved_from || at > moved_to || span <= 0 {
            continue;
        }
        let shift_from = (moved_from - base_from).num_seconds() as f64;
        let shift_to = (moved_to - base_to).num_seconds() as f64;
        let share = (at - moved_from).num_seconds() as f64 / span as f64;
        let shift = shift_from + (shift_to - shift_from) * share;
        return at - Duration::seconds(shift.round() as i64);
    }
    at
}

pub(crate) fn milestone_factor(milestone: AutomationMilestone, peak_factor: f64) -> f64 {
    match milestone {
        AutomationMilestone::RiseStart | AutomationMilestone::NightFloor => 0.0,
        AutomationMilestone::Rise25 | AutomationMilestone::Fall25 => peak_factor * 0.25,
        AutomationMilestone::Rise50 | AutomationMilestone::Fall50 => peak_factor * 0.50,
        AutomationMilestone::Rise75 | AutomationMilestone::Fall75 => peak_factor * 0.75,
        AutomationMilestone::Peak => peak_factor,
    }
}
