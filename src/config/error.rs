use std::fmt::{self, Write as _};
use std::io;
use std::ops::Range;
use std::path::PathBuf;

use crate::paths::PathError;

use super::Config;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigSource {
    Defaults,
    FilePresent,
}

#[derive(Debug, Clone)]
pub struct ConfigReport {
    pub path: PathBuf,
    pub source: ConfigSource,
    pub config: Config,
    pub warnings: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("config file already exists at {}", .0.display())]
    AlreadyExists(PathBuf),
    #[error("failed to read or write {}: {source}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("failed to parse {}: {fault}", path.display())]
    Parse { path: PathBuf, fault: ParseFault },
    #[error("failed to render config TOML: {source}")]
    Serialize {
        #[source]
        source: toml::ser::Error,
    },
    #[error(transparent)]
    Path(#[from] PathError),
    #[error("config validation failed{}", format_validation_errors(.0))]
    Validation(Vec<ValidationError>),
}

/// Where a TOML text failed and why, without any of the text: a config line can
/// hold the weather API key, and these messages end up in logs and bug reports.
/// `toml::de::Error` keeps the whole file, so it is never stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseFault {
    /// 1-based line and column.
    pub at: Option<(usize, usize)>,
    pub key: Option<String>,
    pub message: String,
}

impl ParseFault {
    pub(crate) fn new(raw: &str, span: Option<Range<usize>>, message: &str) -> Self {
        let mut at = None;
        let mut key = None;
        if let Some(head) = span.and_then(|span| raw.get(..span.start)) {
            let start = head.rfind('\n').map_or(0, |newline| newline + 1);
            at = Some((
                head.matches('\n').count() + 1,
                head[start..].chars().count() + 1,
            ));
            key = raw[start..]
                .lines()
                .next()
                .and_then(|line| line.split_once('='))
                .map(|(name, _)| name.trim())
                .filter(|name| is_key_name(name))
                .map(hide_secrets);
        }
        let mut message = message.trim().lines().collect::<Vec<_>>().join("; ");
        // serde quotes a wrong value; only its kind and what was expected matter.
        if let (Some(quote), Some(expected)) =
            (message.find(['"', '`']), message.rfind(", expected "))
        {
            let kind = message[..quote].trim_end();
            if ["invalid type:", "invalid value:", "unknown variant"]
                .iter()
                .any(|wrong| kind.starts_with(wrong))
            {
                message = format!("{kind}{}", &message[expected..]);
            }
        }
        Self {
            at,
            key,
            message: hide_secrets(&message),
        }
    }
}

impl fmt::Display for ParseFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some((line, column)) = self.at {
            write!(f, "line {line}, column {column}")?;
            if let Some(key) = &self.key {
                write!(f, ", key `{key}`")?;
            }
            f.write_str(": ")?;
        }
        f.write_str(&self.message)
    }
}

fn is_key_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-.\"'".contains(c))
}

/// `text` with every run that could be a key or token replaced: 16 or more
/// ASCII letters and digits together, digits among them.
#[must_use]
pub(crate) fn hide_secrets(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        let run = rest
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(rest.len());
        if run == 0 {
            let other = rest.chars().next().map_or(1, char::len_utf8);
            out.push_str(&rest[..other]);
            rest = &rest[other..];
            continue;
        }
        let (word, after) = rest.split_at(run);
        if run >= 16 && word.bytes().any(|b| b.is_ascii_digit()) {
            out.push_str("<hidden>");
        } else {
            out.push_str(word);
        }
        rest = after;
    }
    out
}

fn format_validation_errors(errors: &[ValidationError]) -> String {
    let mut message = String::new();
    for error in errors {
        let _ = writeln!(message, "\n- {error}");
    }
    message
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{field}: {message}")]
pub struct ValidationError {
    pub field: String,
    pub message: String,
}

impl ValidationError {
    pub(crate) fn new(field: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            message: message.into(),
        }
    }
}
