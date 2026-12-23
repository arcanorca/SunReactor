mod compat;
mod discovered;
mod edit;
mod error;
mod io;
mod model;
mod template;
mod validate;

pub use discovered::{apply_discovered_transaction, DiscoveredApplyError, DiscoveredApplyResult};
pub use edit::save_changes_to_path;
pub use error::{ConfigError, ConfigReport, ConfigSource, ValidationError};
pub use io::{
    load, parse_text, render, save_raw, save_raw_to_path, save_to_path, write_default, LoadProblem,
};
pub use model::{
    Config, ControlPath, DaemonConfig, LocationConfig, LogLevel, MonitorConfig,
    MonitorMilestoneAdjustment, MonitorSelector, MotionLevel, SolarPolicyConfig, TemperatureUnit,
    ThemeId, TuiConfig, WeatherConfig, WeatherProvider,
};
pub use template::DEFAULT_CONFIG_TEMPLATE;
pub use validate::MAX_TRANSITION_GAMMA;

pub fn validate(config: &Config) -> Result<(), ConfigError> {
    config.validate()
}

pub(crate) use io::{load_for_daemon, load_from_path};
#[cfg(test)]
pub(crate) use io::{parse_str, write_default_to};

#[cfg(test)]
mod tests;
