//! The widget's sentences, out of its own catalogs, and how a language writes
//! numbers and times.

use chrono::{Local, TimeZone, Timelike};
use sunreactor::ipc::display::DisplayState;
use sunreactor::ipc::{MonitorStatus, ProblemCode};

include!(concat!(env!("OUT_DIR"), "/catalogs.rs"));

#[derive(Debug, Clone, Copy)]
pub struct Words {
    table: &'static [(&'static str, &'static str)],
    language: &'static str,
    hour12: bool,
}

impl Words {
    pub fn new(language: &str, hour12: bool) -> Self {
        let found = CATALOGS.iter().find(|(name, _)| *name == language);
        Self {
            table: found.map_or(&[], |(_, table)| table),
            language: found.map_or("en", |(name, _)| name),
            hour12,
        }
    }

    pub fn right_to_left(self) -> bool {
        matches!(self.language, "ar" | "fa" | "he")
    }

    /// Digits the language writes its numbers with.
    fn digits(self, text: String) -> String {
        let zero = match self.language {
            "ar" => '\u{660}',
            "fa" => '\u{6f0}',
            _ => return text,
        };
        text.chars()
            .map(|c| match c.to_digit(10) {
                Some(d) => char::from_u32(u32::from(zero) + d).unwrap_or(c),
                None => c,
            })
            .collect()
    }

    pub fn number(self, value: impl ToString) -> String {
        self.digits(value.to_string())
    }

    /// `msgid` under `context` (`""` for none) with `%1`, `%2` filled in.
    pub fn with(self, context: &str, msgid: &str, args: &[&str]) -> String {
        let key = format!("{context}\u{4}{msgid}");
        let mut text = self
            .table
            .binary_search_by(|(k, _)| (*k).cmp(key.as_str()))
            .map_or(msgid, |at| self.table[at].1)
            .to_owned();
        for (i, arg) in args.iter().enumerate().rev() {
            text = text.replace(&format!("%{}", i + 1), arg);
        }
        text
    }

    pub fn ctx(self, context: &str, msgid: &str) -> String {
        self.with(context, msgid, &[])
    }

    pub fn tr(self, msgid: &str) -> String {
        self.with("", msgid, &[])
    }

    pub fn percent(self, value: i32) -> String {
        self.with("Percentage", "%1%", &[&self.number(value)])
    }

    pub fn no_percent(self) -> String {
        self.with("Percentage", "%1%", &["--"])
    }

    fn local(epoch: u64) -> Option<chrono::DateTime<Local>> {
        (epoch > 0)
            .then(|| Local.timestamp_opt(i64::try_from(epoch).ok()?, 0).single())
            .flatten()
    }

    /// `4:20 PM` or `16:20`; `space` is what stands before the AM/PM.
    fn clock(self, epoch: u64, space: &str) -> String {
        let Some(at) = Self::local(epoch) else {
            return String::new();
        };
        let text = if self.hour12 {
            let (pm, hour) = at.hour12();
            let half = if pm { "PM" } else { "AM" };
            format!("{hour}:{:02}{space}{half}", at.minute())
        } else {
            format!("{:02}:{:02}", at.hour(), at.minute())
        };
        self.digits(text)
    }

    pub fn time(self, epoch: u64) -> String {
        self.clock(epoch, " ")
    }

    /// The pixel themes' time, without the space before AM/PM.
    pub fn time_tight(self, epoch: u64) -> String {
        self.clock(epoch, "")
    }

    /// An hour mark under a curve: `6A`, `12P` or `06`.
    pub fn hour_mark(self, hour: u32) -> String {
        let text = if self.hour12 {
            match hour % 24 {
                0 => String::from("12A"),
                12 => String::from("12P"),
                h => format!("{}{}", h % 12, if h < 12 { "A" } else { "P" }),
            }
        } else {
            format!("{hour:02}")
        };
        self.digits(text)
    }

    pub fn temperature(self, celsius: f32, fahrenheit: bool) -> (String, String) {
        let value = if fahrenheit {
            f64::from(celsius) * 9.0 / 5.0 + 32.0
        } else {
            f64::from(celsius)
        };
        let number = self.number(value.round() as i64);
        let unit = if fahrenheit { "°F" } else { "°C" };
        let mut full = format!("{number}{unit}");
        if self.right_to_left() {
            full = format!("\u{2066}{full}\u{2069}");
        }
        (number, full)
    }

    pub fn milestone(self, id: &str, label: &str) -> String {
        const CONTEXT: &str = "Name of a step of the day's brightness curve";
        let step = |msgid: &str, at: u8| self.with(CONTEXT, msgid, &[&self.number(at)]);
        match id {
            "rise_start" => self.ctx(CONTEXT, "Rise Start"),
            "rise_25" => step("Rise %1%", 25),
            "rise_50" => step("Rise %1%", 50),
            "rise_75" => step("Rise %1%", 75),
            "peak" => self.ctx(CONTEXT, "Peak"),
            "fall_75" => step("Fall %1%", 75),
            "fall_50" => step("Fall %1%", 50),
            "fall_25" => step("Fall %1%", 25),
            "night_floor" => self.ctx(CONTEXT, "Night Floor"),
            _ => label.to_owned(),
        }
    }

    pub fn hold_age(self, seconds: u64) -> String {
        if seconds < 60 {
            self.ctx("Compact duration: under a minute", "<1m")
        } else {
            let minutes = self.number(seconds.div_ceil(60));
            self.with("Compact duration in minutes", "%1m", &[&minutes])
        }
    }

    pub fn problem_tag(self, code: ProblemCode) -> String {
        let msgid = match code_name(code).as_str() {
            "ddcutil_missing" => "No ddcutil",
            "i2c_dev_missing" => "No i2c-dev",
            "i2c_permission_denied" => "No access",
            "display_not_found" => "Not found",
            "ddc_not_responding" => "No DDC/CI",
            "ddc_timeout" => "Timeout",
            "backlight_not_writable" => "Read-only",
            "write_failed" => "Failed",
            "config_invalid" => "Config error",
            "display_off" => "Display off",
            "display_not_answering" => "Waiting",
            "display_waking" => "Waking",
            _ => "Error",
        };
        self.ctx("Short label for a display problem", msgid)
    }

    pub fn problem_text(self, code: ProblemCode, daemon: &str) -> String {
        let msgid = match code_name(code).as_str() {
            "ddcutil_missing" => "ddcutil is not installed.",
            "i2c_dev_missing" => "i2c-dev module not loaded.",
            "i2c_permission_denied" => "Permission denied: /dev/i2c bus.",
            "display_not_found" => "Display not found.",
            "ddc_not_responding" => "No DDC/CI answer. Enable DDC/CI in the monitor's menu.",
            "ddc_timeout" => "Monitor timed out.",
            "backlight_not_writable" => "Permission denied: backlight.",
            "write_failed" => "Brightness write failed.",
            "display_off" => "The display is off.",
            "display_not_answering" => "Waiting for the display.",
            "display_waking" => "The display is waking.",
            _ => return daemon.to_owned(),
        };
        let sentence = self.tr(msgid);
        let last = daemon
            .split_once("Last known brightness: ")
            .and_then(|(_, rest)| rest.split_once('%'))
            .map(|(number, _)| number);
        match last {
            Some(last) => format!(
                "{sentence} {}",
                self.with("", "Last known brightness: %1%.", &[&self.number(last)])
            ),
            None => sentence,
        }
    }

    /// What the daemon says about a display, in the user's words.
    pub fn notice(self, monitor: &MonitorStatus, state: DisplayState) -> String {
        if let Some(problem) = &monitor.problem {
            return self.problem_text(problem.code, &problem.message);
        }
        match state {
            DisplayState::Contested => self.ctx(
                "Display notice when another app owns DDC",
                "Paused: another app is changing this display",
            ),
            DisplayState::Deferred => self.ctx(
                "Display notice when a write is queued",
                "Queued, applying shortly",
            ),
            _ => {
                let note = monitor.control_path_note.as_deref().unwrap_or("");
                match note.strip_prefix("KDE slider not synced: ") {
                    Some(reason) => self.with(
                        "Display notice; %1 is the daemon's reason",
                        "KDE slider not synced: %1",
                        &[reason],
                    ),
                    None => note.to_owned(),
                }
            }
        }
    }
}

/// The code as it goes over the wire.
fn code_name(code: ProblemCode) -> String {
    serde_json::to_value(code)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogs_answer_for_what_the_panel_asks() {
        let words = Words::new("tr", false);
        assert_ne!(words.tr("Not connected"), "Not connected");
        assert_eq!(Words::new("xx", false).tr("Not connected"), "Not connected");
        assert_eq!(Words::new("en", false).percent(39), "39%");
        assert_eq!(words.percent(39), "%39");
        assert_eq!(Words::new("fa", false).number(12), "۱۲");
    }
}
