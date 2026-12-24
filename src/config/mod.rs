mod compat;
mod discovered;
mod edit;
mod error;
mod io;
mod model;
mod template;
mod validate;

pub use discovered::{apply_discovered_transaction, DiscoveredApplyError, DiscoveredApplyResult};
pub(crate) use discovered::{apply_selected_transaction, remove_monitor_transaction};
pub use edit::save_changes_to_path;
pub(crate) use error::hide_secrets;
pub use error::{ConfigError, ConfigReport, ConfigSource, ParseFault, ValidationError};
pub use io::{
    config_exists, load, parse_text, render, save_raw_to_path, save_to_path, write_default,
    LoadProblem,
};
pub use model::{
    Config, ControlPath, DaemonConfig, LocationConfig, LogLevel, MonitorConfig,
    MonitorMilestoneAdjustment, MonitorSelector, MotionLevel, SolarPolicyConfig, TemperatureUnit,
    ThemeId, TuiConfig, WeatherConfig, WeatherProvider,
};
pub use template::DEFAULT_CONFIG_TEMPLATE;
pub use validate::MAX_TRANSITION_GAMMA;

#[cfg(test)]
pub(crate) use io::parse_str;
#[cfg_attr(not(any(test, target_os = "windows")), allow(unused_imports))]
pub(crate) use io::write_default_to;
pub(crate) use io::{load_for_daemon, load_from_path};

#[cfg(test)]
mod tests;
