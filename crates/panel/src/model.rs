//! The widget's rules for what a popup says, read from the daemon's answers:
//! no theme decides any of it.

use sunreactor::ipc::display::{blocking_problem, DisplayState};
use sunreactor::ipc::{DayCurveMonitor, DayCurveSample, MonitorStatus, StatusResponse};
use sunreactor::state::ForecastPoint;
use sunreactor::weather::{WeatherCondition, WeatherDayPhase, WeatherState};

use crate::session::{Control, Session};
use crate::words::Words;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Brightness,
    Weather,
}

impl Page {
    pub const ALL: [Self; 2] = [Self::Brightness, Self::Weather];

    pub fn other(self) -> Self {
        match self {
            Self::Brightness => Self::Weather,
            Self::Weather => Self::Brightness,
        }
    }

    pub fn title(self, words: &Words) -> String {
        match self {
            Self::Brightness => words.ctx("Tab title: the brightness page", "Brightness"),
            Self::Weather => words.ctx("Tab title: the weather page", "Weather"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Automatic,
    Manual,
    Paused,
}

impl Choice {
    pub const ALL: [Self; 3] = [Self::Automatic, Self::Manual, Self::Paused];

    pub fn label(self, words: &Words) -> String {
        match self {
            Self::Automatic => words.ctx("@action:button Mode: follow the sun again", "Automatic"),
            Self::Manual => words.ctx("@action:button Mode: set brightness by hand", "Manual"),
            Self::Paused => words.ctx("@action:button Mode: stop adjusting for a while", "Paused"),
        }
    }
}

pub fn choice(status: &StatusResponse) -> Choice {
    if status.suspended {
        Choice::Paused
    } else if status.manual_override_active {
        Choice::Manual
    } else {
        Choice::Automatic
    }
}

/// The durations of the menu next to Paused; 0 is until resumed.
pub fn pause_options(words: &Words) -> [(u64, String); 4] {
    let item = |msgid| words.ctx("@action:inmenu Pause for a duration", msgid);
    [
        (30, item("For 30 Minutes")),
        (60, item("For 1 Hour")),
        (120, item("For 2 Hours")),
        (0, words.ctx("@action:inmenu", "Until I Resume")),
    ]
}

fn remaining(words: &Words, now: u64, until: u64) -> Option<String> {
    if now == 0 || until <= now {
        return None;
    }
    let minutes = ((until - now + 30) / 60).max(1);
    let (hours, rest) = (minutes / 60, minutes % 60);
    let n = |v: u64| words.number(v);
    Some(match (hours, rest) {
        (0, _) => words.with("Time left, minutes", "%1 min left", &[&n(minutes)]),
        (_, 0) => words.with("Time left, whole hours", "%1 h left", &[&n(hours)]),
        _ => words.with(
            "Time left, hours and minutes",
            "%1 h %2 min left",
            &[&n(hours), &n(rest)],
        ),
    })
}

/// What stands under the mode buttons.
#[derive(Debug, Default)]
pub struct ModeText {
    pub primary: String,
    pub schedule: String,
    pub note: String,
}

impl ModeText {
    pub fn lines(&self) -> impl Iterator<Item = &str> {
        [&self.primary, &self.schedule, &self.note]
            .into_iter()
            .map(String::as_str)
            .filter(|line| !line.is_empty())
    }
}

pub fn mode_text(session: &Session, words: &Words, hinting: bool, on_slider: bool) -> ModeText {
    let Some(status) = &session.status else {
        return ModeText::default();
    };
    let now = status.now_epoch_s;
    let choice = choice(status);
    let note = if choice == Choice::Automatic && status.desktop_idle_dimmed {
        words.tr("Dimmed while idle")
    } else {
        String::new()
    };
    if hinting {
        return ModeText {
            primary: words.tr(if on_slider {
                "Drag a slider to take over"
            } else {
                "Change a display to take over"
            }),
            schedule: String::new(),
            note,
        };
    }
    let primary = match choice {
        Choice::Paused => match status.suspend_until_epoch_s.filter(|&until| until > now) {
            Some(until) => words.with(
                "Placeholder is a time of day",
                "Paused · resumes %1",
                &[&words.time(until)],
            ),
            None => words.tr("Paused · until you resume it"),
        },
        Choice::Manual => {
            let until = status
                .global_override_until_epoch_s
                .or(status.per_monitor_override_until_epoch_s)
                .unwrap_or(0);
            let held = if until > now {
                words.with(
                    "Placeholder is a time of day",
                    "Set by hand · until %1",
                    &[&words.time(until)],
                )
            } else {
                words.tr("Set by hand · until you switch back")
            };
            match remaining(words, now, until) {
                Some(left) => format!("{held} · {left}"),
                None => held,
            }
        }
        Choice::Automatic => words.tr(if has_reading(status) {
            "Following the sun and the weather"
        } else {
            "Following the sun"
        }),
    };
    let mut schedule = String::new();
    if choice == Choice::Automatic {
        let milestones = session
            .curve
            .as_ref()
            .and_then(|c| c.monitors.first())
            .map_or(&[][..], |m| &m.milestones);
        let next = milestones
            .iter()
            .find(|m| u64::try_from(m.t).is_ok_and(|t| t > now));
        if let Some(next) = next {
            let step = words.with(
                "Milestone name, then the brightness it targets",
                "%1 → %2%",
                &[
                    &words.milestone(&next.id, &next.label),
                    &words.number(next.pct),
                ],
            );
            schedule = words.with(
                "Time of the next step, then what happens then",
                "Next %1 · %2",
                &[&words.time(u64::try_from(next.t).unwrap_or(0)), &step],
            );
        } else if !milestones.is_empty() {
            schedule = words.tr("Nothing more today");
        }
    }
    ModeText {
        primary,
        schedule,
        note,
    }
}

/// One line of the Displays card: a display, or all of them.
#[derive(Debug, Default)]
pub struct Row {
    /// `None` is "All displays".
    pub id: Option<String>,
    pub name: String,
    pub percent: Option<u8>,
    pub controllable: bool,
    pub manual: bool,
    /// The short word next to the name in the pixel themes.
    pub hint: String,
    /// The longer one of the desktop themes.
    pub state_text: String,
    /// Why it cannot be driven, and the command that fixes it.
    pub reason: String,
    pub fix: String,
    pub limits: Option<(u8, u8)>,
    /// What the hint says when pointed at.
    pub notice: String,
    /// Seconds a change made outside SunReactor still holds this display.
    pub hold: Option<u64>,
    /// Silent with its reason shown: nothing to drag.
    pub hidden: bool,
    /// Off, silent or waking: muted calm row, no warning colour, slider disabled.
    pub waiting: bool,
    pub expanded: bool,
}

/// Monitors that have not been proven disconnected (`connected != Some(false)`).
pub fn visible_monitors(status: &StatusResponse) -> Vec<&MonitorStatus> {
    status
        .monitors
        .iter()
        .filter(|m| m.connected != Some(false))
        .collect()
}

/// Saved monitors proven disconnected (`connected == Some(false)`).
pub fn away_monitors(status: &StatusResponse) -> Vec<&MonitorStatus> {
    status
        .monitors
        .iter()
        .filter(|m| m.connected == Some(false))
        .collect()
}

/// True when there are saved monitors and every one of them is disconnected.
pub fn all_away(status: &StatusResponse) -> bool {
    !status.monitors.is_empty() && status.monitors.iter().all(|m| m.connected == Some(false))
}

fn percent_of(session: &Session, m: &MonitorStatus) -> Option<u8> {
    session
        .asked(&Control::Percent(Some(m.logical_id.clone())))
        .map(|a| a.0)
        .or(m.override_percent)
        .or(m.last_applied_percent)
}

pub fn rows(session: &Session, words: &Words, expanded: &[String]) -> Vec<Row> {
    let Some(status) = &session.status else {
        return Vec::new();
    };
    let now = status.now_epoch_s;
    let shown = visible_monitors(status);
    let guide_shows_fix = blocking_problem(&status.monitors).is_some();
    let mut rows = Vec::new();
    if shown.len() > 1 {
        let applied: Vec<u32> = shown
            .iter()
            .filter(|m| m.enabled)
            .filter_map(|m| m.last_applied_percent.map(u32::from))
            .collect();
        let mean = (!applied.is_empty())
            .then(|| {
                (applied.iter().sum::<u32>() + applied.len() as u32 / 2) / applied.len() as u32
            })
            .map(|m| m as u8);
        let manual = status.manual_override_active;
        let tag = if manual {
            words.ctx("Display state: set by hand", "Manual")
        } else {
            String::new()
        };
        rows.push(Row {
            name: words.tr("All displays"),
            percent: session
                .asked(&Control::Percent(None))
                .map(|a| a.0)
                .or(status.global_override_percent)
                .or(mean),
            controllable: true,
            manual,
            state_text: tag,
            ..Row::default()
        });
    }
    for m in shown {
        let state = m.display_state(now);
        let off = state == DisplayState::Off;
        let waiting = state == DisplayState::Waiting;
        let unavailable = state == DisplayState::Unavailable;
        let manual = m.override_percent.is_some();
        let hold = m.external_hold.as_ref().filter(|h| h.remaining_s > 0);
        let held = !manual && hold.is_some();
        let path_note = m.control_path_note.is_some() && !manual && !held;
        let tag = match &m.problem {
            Some(problem) => words.problem_tag(problem.code),
            None => match state {
                DisplayState::Contested => words.ctx(
                    "Compact tag when another app is changing this display",
                    "Paused",
                ),
                DisplayState::Deferred => words.ctx("Compact tag when a write is queued", "Queued"),
                _ if path_note => {
                    words.ctx("Compact tag: the KDE slider does not follow", "Not synced")
                }
                _ => String::new(),
            },
        };
        let notice = words.notice(m, state);
        let age = hold.map_or(String::new(), |h| words.hold_age(h.remaining_s));
        let said = |long: bool| {
            let pick = |context: (&str, &str), msgid: (&str, &str)| {
                if long {
                    words.ctx(context.0, msgid.0)
                } else {
                    words.ctx(context.1, msgid.1)
                }
            };
            if off {
                pick(
                    (
                        "Display state: excluded from automation",
                        "Display state, short: excluded from automation",
                    ),
                    ("Off", "Off"),
                )
            } else if unavailable {
                pick(
                    (
                        "Display state: not answering",
                        "Display state, short: not answering",
                    ),
                    ("Unavailable", "N/A"),
                )
            } else if !tag.is_empty() {
                tag.clone()
            } else if manual {
                pick(
                    (
                        "Display state: set by hand",
                        "Display state, short: set by hand",
                    ),
                    ("Manual", "Man"),
                )
            } else if held && long {
                words.with(
                    "Display state: changed outside SunReactor",
                    "Held · %1",
                    &[&age],
                )
            } else if held {
                words.ctx("Display state, short: changed outside SunReactor", "Held")
            } else {
                String::new()
            }
        };
        let reason = if off {
            String::new()
        } else if m.problem.is_some() {
            notice.clone()
        } else if unavailable {
            words.ctx(
                "Display notice without a reason from the daemon",
                "Not answering. SunReactor retries by itself.",
            )
        } else {
            String::new()
        };
        let fix = match &m.problem {
            Some(problem) if !reason.is_empty() && !guide_shows_fix => {
                problem.fix.clone().unwrap_or_default()
            }
            _ => String::new(),
        };
        let limits = session
            .asked(&Control::Limits(m.logical_id.clone()))
            .or_else(|| Some((m.min_pct?, m.max_pct?)));
        let hint = if !reason.is_empty() {
            String::new()
        } else if off || unavailable {
            said(false)
        } else {
            tag.clone()
        };
        let state_text = if held { String::new() } else { said(true) };
        rows.push(Row {
            id: Some(m.logical_id.clone()),
            name: m.logical_id.clone(),
            percent: percent_of(session, m),
            controllable: !waiting && m.drivable.unwrap_or_else(|| m.is_drivable(now)),
            manual,
            hint,
            state_text,
            notice,
            hold: hold.filter(|_| held).map(|h| h.remaining_s),
            hidden: unavailable && m.problem.is_some(),
            waiting,
            expanded: limits.is_some() && expanded.contains(&m.logical_id),
            reason,
            fix,
            limits,
        });
    }
    rows
}

/// A value of a day curve at `t`, or `None` outside it.
pub fn value_at(samples: &[DayCurveSample], t: f64, clear: bool) -> Option<f64> {
    let value = |s: &DayCurveSample| f64::from(if clear { s.pct_no_weather } else { s.pct });
    let at = samples.partition_point(|s| (s.t as f64) < t);
    let b = samples.get(at)?;
    if at == 0 {
        return (b.t as f64 == t).then(|| value(b));
    }
    let a = &samples[at - 1];
    let f = (t - a.t as f64) / (b.t - a.t).max(1) as f64;
    Some(value(a) + (value(b) - value(a)) * f)
}

/// The curves for connected displays, when there is a day to draw.
pub fn curves(session: &Session) -> Vec<&DayCurveMonitor> {
    let Some(curve) = &session.curve else {
        return Vec::new();
    };
    if !curve.monitors.first().is_some_and(|m| m.samples.len() > 1) {
        return Vec::new();
    }
    let Some(status) = &session.status else {
        return curve.monitors.iter().collect();
    };
    if all_away(status) {
        return Vec::new();
    }
    curve
        .monitors
        .iter()
        .filter(|c| {
            !status
                .monitors
                .iter()
                .any(|m| m.logical_id == c.monitor_id && m.connected == Some(false))
        })
        .collect()
}

/// The short name of a display on a chip.
pub fn short_name(id: &str) -> String {
    id.split(['-', '_', ' ', '.'])
        .find(|part| !part.is_empty())
        .unwrap_or(id)
        .chars()
        .take(4)
        .collect::<String>()
        .to_uppercase()
}

pub fn has_reading(status: &StatusResponse) -> bool {
    status.weather.as_ref().is_some_and(|w| {
        w.enabled && w.condition != WeatherCondition::Unknown && w.temperature.is_some()
    })
}

pub fn condition_name(condition: WeatherCondition) -> &'static str {
    match condition {
        WeatherCondition::Clear => "clear",
        WeatherCondition::PartlyCloudy => "partly_cloudy",
        WeatherCondition::Cloudy => "cloudy",
        WeatherCondition::Drizzle => "drizzle",
        WeatherCondition::Rain => "rain",
        WeatherCondition::HeavyRain => "heavy_rain",
        WeatherCondition::Thunderstorm => "thunderstorm",
        WeatherCondition::Snow => "snow",
        WeatherCondition::Mist => "mist",
        WeatherCondition::Fog => "fog",
        WeatherCondition::Atmospheric => "atmospheric",
        _ => "unknown",
    }
}

pub fn condition_label(words: &Words, condition: WeatherCondition) -> String {
    let msgid = match condition_name(condition) {
        "clear" => "Clear",
        "partly_cloudy" => "Partly cloudy",
        "cloudy" => "Cloudy",
        "drizzle" => "Drizzle",
        "rain" => "Rain",
        "heavy_rain" => "Heavy rain",
        "thunderstorm" => "Thunderstorm",
        "snow" => "Snow",
        "mist" => "Mist",
        "fog" => "Fog",
        "atmospheric" => "Hazy",
        _ => return words.tr("No weather reading"),
    };
    words.ctx("Weather condition", msgid)
}

/// What the weather does to the displays, in one sentence.
pub fn effect(words: &Words, status: &StatusResponse) -> String {
    let Some(w) = &status.weather else {
        return String::new();
    };
    if !has_reading(status) {
        return words.tr(match w.state {
            WeatherState::NoApiKey => "No API key: add one in sunreactorctl tui",
            WeatherState::Loading => "Looking up the current conditions…",
            WeatherState::Unauthorized => "API key rejected: check it in sunreactorctl tui",
            WeatherState::RateLimited => "Request quota used up: retrying later",
            WeatherState::NetworkError => "Offline: check your internet connection",
            _ => "No reading yet",
        });
    }
    if w.stale {
        return words.tr("Last reading is out of date");
    }
    let change = ((1.0 - w.multiplier.unwrap_or(1.0)) * 100.0).round() as i64;
    let by = |msgid, value: i64| {
        words.with(
            "Placeholder is a percentage",
            msgid,
            &[&words.number(value)],
        )
    };
    if change >= 2 {
        by("Dimming displays by %1%", change)
    } else if change <= -2 {
        by("Brightening displays by %1%", -change)
    } else {
        words.tr("Not changing brightness right now")
    }
}

pub fn night(status: &StatusResponse) -> bool {
    let day_phase = status.weather.as_ref().and_then(|w| w.day_phase);
    match day_phase {
        Some(phase) => phase == WeatherDayPhase::Night,
        None => {
            let now = status.now_epoch_s;
            status.sunrise_epoch_s.is_some_and(|rise| now < rise)
                || status.sunset_epoch_s.is_some_and(|set| now >= set)
        }
    }
}

/// The next forecast points.
pub fn upcoming(status: &StatusResponse, slots: usize) -> Vec<&ForecastPoint> {
    status.weather.as_ref().map_or(Vec::new(), |w| {
        w.forecast
            .iter()
            .filter(|p| p.dt_epoch_s > status.now_epoch_s)
            .take(slots)
            .collect()
    })
}
