use std::collections::BTreeMap;
use std::fs;
#[cfg(target_os = "linux")]
use std::fs::File;
#[cfg(target_os = "linux")]
use std::io::Write;
#[cfg(target_os = "linux")]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::paths;

use super::{
    Config, ConfigError, ConfigReport, ConfigSource, MonitorConfig, DEFAULT_CONFIG_TEMPLATE,
};

/// What kept part of the config file from being used when the daemon started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadProblem {
    /// These monitors, by logical id, are left alone; everything else applies.
    Monitors(BTreeMap<String, String>),
    /// Nothing of the file can be used, so no display is driven.
    File(String),
}

/// [`load_from_path`] for a daemon that has no earlier configuration to keep:
/// it never fails. A monitor with invalid values is disabled and the others
/// keep working; anything else wrong means no monitors at all, so that no
/// hardware is written on a guess.
pub(crate) fn load_for_daemon(path: &Path) -> (ConfigReport, Option<LoadProblem>) {
    let error = match load_from_path(path) {
        Ok(report) => return (report, None),
        Err(error) => error,
    };
    let (config, warnings, problem) = without_invalid_monitors(path).unwrap_or_else(|| {
        let reason = error.to_string();
        (Config::default(), Vec::new(), LoadProblem::File(reason))
    });
    let report = ConfigReport {
        path: path.to_path_buf(),
        source: ConfigSource::FilePresent,
        config,
        warnings,
    };
    (report, Some(problem))
}

fn without_invalid_monitors(path: &Path) -> Option<(Config, Vec<String>, LoadProblem)> {
    let raw = fs::read_to_string(path).ok()?;
    super::compat::reject_removed_legacy_fields(&raw).ok()?;
    let mut config: Config = toml::from_str(&raw).ok()?;
    let warnings = config.normalize();
    let mut left_alone = BTreeMap::new();
    for (index, reason) in config.invalid_monitors()? {
        let monitor = &mut config.monitors[index];
        left_alone.insert(monitor.logical_id.clone(), reason);
        *monitor = MonitorConfig {
            logical_id: std::mem::take(&mut monitor.logical_id),
            backend: monitor.backend,
            enabled: false,
            ..MonitorConfig::default()
        };
    }
    config.validate().ok()?;
    Some((config, warnings, LoadProblem::Monitors(left_alone)))
}

pub fn load() -> Result<ConfigReport, ConfigError> {
    let path = paths::config_file()?;
    load_from_path(&path)
}

pub fn parse_text(raw: &str, path: &Path) -> Result<Config, ConfigError> {
    parse_str(raw, path)
}

pub fn render(config: &Config) -> Result<String, ConfigError> {
    toml::to_string_pretty(config).map_err(|source| ConfigError::Serialize { source })
}

pub fn save_to_path(config: &Config, path: &Path) -> Result<PathBuf, ConfigError> {
    config.validate()?;
    let rendered = render(config)?;
    write_rendered_to_path(path, &rendered)
}

pub fn save_raw(raw: &str) -> Result<PathBuf, ConfigError> {
    let path = paths::config_file()?;
    save_raw_to_path(raw, &path)
}

pub fn save_raw_to_path(raw: &str, path: &Path) -> Result<PathBuf, ConfigError> {
    parse_str(raw, path)?;
    write_rendered_to_path(path, raw)
}

pub fn write_default() -> Result<PathBuf, ConfigError> {
    let path = paths::config_file()?;
    write_default_to(&path)
}

pub(crate) fn load_from_path(path: &Path) -> Result<ConfigReport, ConfigError> {
    if path.exists() {
        let raw = fs::read_to_string(path).map_err(|source| ConfigError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let (config, warnings) = parse_str_with_warnings(&raw, path)?;

        Ok(ConfigReport {
            path: path.to_path_buf(),
            source: ConfigSource::FilePresent,
            config,
            warnings,
        })
    } else {
        let config = Config::default();
        config.validate()?;

        Ok(ConfigReport {
            path: path.to_path_buf(),
            source: ConfigSource::Defaults,
            config,
            warnings: Vec::new(),
        })
    }
}

pub(crate) fn parse_str(raw: &str, path: &Path) -> Result<Config, ConfigError> {
    parse_str_with_warnings(raw, path).map(|(config, _)| config)
}

/// Parses, normalizes and validates `raw`, also returning the normalization
/// warnings (legacy values that were clamped).
fn parse_str_with_warnings(raw: &str, path: &Path) -> Result<(Config, Vec<String>), ConfigError> {
    super::compat::reject_removed_legacy_fields(raw)?;
    let mut config: Config = toml::from_str(raw).map_err(|source| ConfigError::Parse {
        path: path.to_path_buf(),
        source,
    })?;
    let warnings = config.normalize();
    config.validate()?;
    Ok((config, warnings))
}

pub(crate) fn write_default_to(path: &Path) -> Result<PathBuf, ConfigError> {
    if path.exists() {
        return Err(ConfigError::AlreadyExists(path.to_path_buf()));
    }
    write_rendered_to_path(path, DEFAULT_CONFIG_TEMPLATE)
}

#[cfg(target_os = "linux")]
fn write_rendered_to_path(path: &Path, rendered: &str) -> Result<PathBuf, ConfigError> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    if !parent.exists() {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        builder.mode(0o700);
        builder.create(parent).map_err(|source| ConfigError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }

    let mut temp_file = tempfile::Builder::new()
        .prefix("sunreactor_config_")
        .suffix(".tmp")
        .tempfile_in(parent)
        .map_err(|source| ConfigError::Io {
            path: parent.to_path_buf(),
            source,
        })?;

    let _ = fs::set_permissions(temp_file.path(), fs::Permissions::from_mode(0o600));

    temp_file
        .write_all(rendered.as_bytes())
        .map_err(|source| ConfigError::Io {
            path: temp_file.path().to_path_buf(),
            source,
        })?;
    temp_file
        .as_file()
        .sync_all()
        .map_err(|source| ConfigError::Io {
            path: temp_file.path().to_path_buf(),
            source,
        })?;

    temp_file.persist(path).map_err(|source| ConfigError::Io {
        path: path.to_path_buf(),
        source: source.error,
    })?;

    sync_parent_dir(path)?;
    Ok(path.to_path_buf())
}

#[cfg(target_os = "windows")]
fn write_rendered_to_path(path: &Path, rendered: &str) -> Result<PathBuf, ConfigError> {
    crate::platform::windows::atomic_write_file(path, rendered.as_bytes()).map_err(|source| {
        ConfigError::Io {
            path: path.to_path_buf(),
            source,
        }
    })?;
    Ok(path.to_path_buf())
}

#[cfg(target_os = "linux")]
fn sync_parent_dir(path: &Path) -> Result<(), ConfigError> {
    let Some(parent) = path.parent() else {
        return Ok(());
    };

    let directory = File::open(parent).map_err(|source| ConfigError::Io {
        path: parent.to_path_buf(),
        source,
    })?;
    directory.sync_all().map_err(|source| ConfigError::Io {
        path: parent.to_path_buf(),
        source,
    })?;
    Ok(())
}
