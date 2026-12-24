//! The widget's sentences, out of its own catalogs, and how a language writes
//! numbers and times.

use chrono::{Local, TimeZone, Timelike};
use sunreactor::ipc::display::DisplayState;
use sunreactor::ipc::{MonitorStatus, ProblemCode};

include!(concat!(env!("OUT_DIR"), "/catalogs.rs"));

/// How the system writes a time of day. On Windows these are the user's short
/// time format and its AM and PM texts (`LOCALE_SSHORTTIME`, `LOCALE_SAM`,
/// `LOCALE_SPM`), passed on as they are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clock {
    /// `H` or `HH` for 24 hours, `h` or `hh` for 12, `mm`, and `tt` where the
    /// AM or PM text goes. Text in single quotes stands for itself.
    pub pattern: String,
    pub am: String,
    pub pm: String,
}

/// A piece of a clock pattern.
enum Part {
    Hour { twelve: bool, padded: bool },
    Minute,
    Period,
    Text(char),
}

impl Clock {
    /// What a system set to the language's usual place does (the table is
    /// Qt's, which the widget follows).
    #[must_use]
    pub fn for_language(language: &str) -> Self {
        let (pattern, am, pm) = match language {
            "ar" => ("h:mm tt", "ص", "م"),
            "el" => ("h:mm tt", "π.μ.", "μ.μ."),
            "hi" => ("h:mm tt", "am", "pm"),
            "ko" => ("tt h:mm", "오전", "오후"),
            "zh_TW" => ("tth:mm", "上午", "下午"),
            "bg" | "ca" | "cs" | "es" | "fa" | "he" | "hu" | "ja" | "sk" => ("H:mm", "", ""),
            "da" | "id" => ("HH.mm", "", ""),
            "fi" => ("H.mm", "", ""),
            "de" | "fr" | "hr" | "it" | "nb" | "nl" | "pl" | "pt" | "pt_BR" | "ro" | "ru"
            | "sv" | "tr" | "uk" | "vi" | "zh_CN" => ("HH:mm", "", ""),
            _ => ("h:mm tt", "AM", "PM"),
        };
        Self {
            pattern: pattern.to_owned(),
            am: am.to_owned(),
            pm: pm.to_owned(),
        }
    }

    fn parts(&self) -> Vec<Part> {
        let mut parts = Vec::new();
        let mut chars = self.pattern.chars().peekable();
        while let Some(c) = chars.next() {
            let mut run = 1;
            if matches!(c, 'h' | 'H' | 'm' | 't') {
                while chars.next_if_eq(&c).is_some() {
                    run += 1;
                }
            }
            parts.push(match c {
                'h' | 'H' => Part::Hour {
                    twelve: c == 'h',
                    padded: run > 1,
                },
                'm' => Part::Minute,
                't' => Part::Period,
                '\'' => {
                    parts.extend(chars.by_ref().take_while(|&c| c != '\'').map(Part::Text));
                    continue;
                }
                c => Part::Text(c),
            });
        }
        parts
    }

    pub(crate) fn twelve_hours(&self) -> bool {
        self.parts()
            .iter()
            .any(|p| matches!(p, Part::Hour { twelve: true, .. }))
    }

    fn write(&self, hour: u32, minute: u32) -> String {
        let mut text = String::new();
        for part in self.parts() {
            match part {
                Part::Hour { twelve, padded } => {
                    let hour = if twelve { (hour + 11) % 12 + 1 } else { hour };
                    let width = if padded { 2 } else { 1 };
                    text += &format!("{hour:0width$}");
                }
                Part::Minute => text += &format!("{minute:02}"),
                Part::Period => text += if hour < 12 { &self.am } else { &self.pm },
                Part::Text(c) => text.push(c),
            }
        }
        text
    }
}

#[derive(Debug, Clone)]
pub struct Words {
    table: &'static [(&'static str, &'static str)],
    language: &'static str,
    clock: Clock,
}

impl Words {
    pub fn new(language: &str, clock: Option<Clock>) -> Self {
        let found = CATALOGS.iter().find(|(name, _)| *name == language);
        Self {
            table: found.map_or(&[], |(_, table)| table),
            language: found.map_or("en", |(name, _)| name),
            clock: clock.unwrap_or_else(|| Clock::for_language(language)),
        }
    }

    pub fn right_to_left(&self) -> bool {
        matches!(self.language, "ar" | "fa" | "he")
    }

    /// Digits the language writes its numbers with.
    fn digits(&self, text: String) -> String {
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

    pub fn number(&self, value: impl ToString) -> String {
        self.digits(value.to_string())
    }

    /// `msgid` under `context` (`""` for none) with `%1`, `%2` filled in.
    pub fn with(&self, context: &str, msgid: &str, args: &[&str]) -> String {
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

    pub fn ctx(&self, context: &str, msgid: &str) -> String {
        self.with(context, msgid, &[])
    }

    pub fn tr(&self, msgid: &str) -> String {
        self.with("", msgid, &[])
    }

    pub fn percent(&self, value: i32) -> String {
        self.with("Percentage", "%1%", &[&self.number(value)])
    }

    pub fn no_percent(&self) -> String {
        self.with("Percentage", "%1%", &["--"])
    }

    fn local(epoch: u64) -> Option<chrono::DateTime<Local>> {
        (epoch > 0)
            .then(|| Local.timestamp_opt(i64::try_from(epoch).ok()?, 0).single())
            .flatten()
    }

    /// Capitals as the language writes them.
    pub fn upper(&self, text: &str) -> String {
        if self.language == "tr" {
            text.replace('i', "İ").to_uppercase()
        } else {
            text.to_uppercase()
        }
    }

    pub fn twelve_hours(&self) -> bool {
        self.clock.twelve_hours()
    }

    /// The time as the system writes it, in the language's digits.
    pub fn time(&self, epoch: u64) -> String {
        let Some(at) = Self::local(epoch) else {
            return String::new();
        };
        self.digits(self.clock.write(at.hour(), at.minute()))
    }

    /// The pixel themes' time, `4:20PM` or `16:20`, in their own digits.
    pub fn time_tight(&self, epoch: u64) -> String {
        let Some(at) = Self::local(epoch) else {
            return String::new();
        };
        let (hour, minute) = (at.hour(), at.minute());
        if self.twelve_hours() {
            let period = if hour < 12 {
                &self.clock.am
            } else {
                &self.clock.pm
            };
            format!("{}:{minute:02}{period}", (hour + 11) % 12 + 1)
        } else {
            format!("{hour:02}:{minute:02}")
        }
    }

    /// An hour mark under a pixel curve: `6A`, `12P` or `06`.
    pub fn hour_mark(&self, hour: u32) -> String {
        if self.twelve_hours() {
            let half = if hour % 24 < 12 { "A" } else { "P" };
            format!("{}{half}", (hour + 11) % 12 + 1)
        } else {
            format!("{hour:02}")
        }
    }

    pub fn temperature(&self, celsius: f32, fahrenheit: bool) -> (String, String) {
        let value = if fahrenheit {
            f64::from(celsius) * 9.0 / 5.0 + 32.0
        } else {
            f64::from(celsius)
        };
        // The widget writes the temperature itself in plain digits.
        let number = format!("{}", value.round() as i64);
        let unit = if fahrenheit { "°F" } else { "°C" };
        let mut full = format!("{number}{unit}");
        if self.right_to_left() {
            full = format!("\u{2066}{full}\u{2069}");
        }
        (number, full)
    }

    pub fn milestone(&self, id: &str, label: &str) -> String {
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

    pub fn hold_age(&self, seconds: u64) -> String {
        if seconds < 60 {
            self.ctx("Compact duration: under a minute", "<1m")
        } else {
            let minutes = self.number(seconds.div_ceil(60));
            self.with("Compact duration in minutes", "%1m", &[&minutes])
        }
    }

    pub fn problem_tag(&self, code: ProblemCode) -> String {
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

    pub fn problem_text(&self, code: ProblemCode, daemon: &str) -> String {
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
    pub fn notice(&self, monitor: &MonitorStatus, state: DisplayState) -> String {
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
        let words = Words::new("tr", None);
        assert_ne!(words.tr("Not connected"), "Not connected");
        assert_eq!(Words::new("xx", None).tr("Not connected"), "Not connected");
        assert_eq!(Words::new("en", None).percent(39), "39%");
        assert_eq!(words.percent(39), "%39");
        assert_eq!(words.upper("Kip"), "KİP");
        assert_eq!(Words::new("fa", None).number(12), "۱۲");
    }

    #[test]
    fn a_clock_writes_as_the_system_does() {
        let write = |language: &str| Clock::for_language(language).write(16, 5);
        assert_eq!(write("en"), "4:05 PM");
        assert_eq!(write("tr"), "16:05");
        assert_eq!(write("ko"), "오후 4:05");
        assert_eq!(write("da"), "16.05");
        let quoted = Clock {
            pattern: String::from("HH 'h' mm"),
            am: String::new(),
            pm: String::new(),
        };
        assert_eq!(quoted.write(9, 0), "09 h 00");
        assert!(!quoted.twelve_hours());
        assert!(Clock::for_language("en").twelve_hours());
        let words = Words::new("en", None);
        assert_eq!(words.hour_mark(12), "12P");
        assert_eq!(Words::new("tr", None).hour_mark(6), "06");
    }
}
