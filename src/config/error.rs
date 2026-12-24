use std::fmt::Write as _;
use std::io;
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
    #[error("failed to parse {}: {source}", path.display())]
    Parse {
        path: PathBuf,
        #[source]
        source: toml::de::Error,
    },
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

impl ConfigError {
    /// Formats the error without echoing any raw source line from the config
    /// file (which can contain secrets such as an OpenWeather API key).
    #[must_use]
    pub fn without_source_line(&self) -> String {
        match self {
            Self::Parse { path, source } => {
                let full = source.to_string();
                let location = full
                    .lines()
                    .next()
                    .filter(|line| line.starts_with("TOML parse error at "))
                    .map_or("TOML parse error", str::trim);
                let message = redact_double_quoted(source.message());
                format!("failed to parse {}: {location}: {message}", path.display())
            }
            other => other.to_string(),
        }
    }
}

fn redact_double_quoted(message: &str) -> String {
    let mut out = String::with_capacity(message.len());
    let mut chars = message.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '"' {
            out.push_str("\"<redacted>\"");
            let mut escaped = false;
            for inner in chars.by_ref() {
                if escaped {
                    escaped = false;
                } else if inner == '\\' {
                    escaped = true;
                } else if inner == '"' {
                    break;
                }
            }
        } else {
            out.push(ch);
        }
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
