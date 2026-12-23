use std::path::PathBuf;

use crate::apply::ApplySettings;
use crate::config::{
    ConfigReport, ConfigSource, LogLevel, MonitorConfig, TemperatureUnit, WeatherConfig,
};
use crate::runtime::orchestrator::RuntimeError;
use crate::solar::Location;

#[derive(Debug, Clone)]
pub(super) struct RuntimeConfig {
    pub path: PathBuf,
    pub source: ConfigSource,
    pub daemon: RuntimeDaemonConfig,
    pub solar: crate::config::SolarPolicyConfig,
    pub apply: ApplySettings,
    pub location: Location,
    pub monitors: Vec<MonitorConfig>,
    pub weather: WeatherConfig,
    /// The saved `tui.theme`, resolved against the theme registry (with
    /// fallback; a theme problem never stops the daemon).
    pub tui_theme: std::sync::Arc<crate::theme::Theme>,
    /// Why `tui_theme` is a fallback, surfaced as `status.theme_warning`.
    pub tui_theme_warning: Option<String>,
    /// Configured `tui.temperature_unit`, surfaced in `status.temperature_unit`.
    pub tui_temperature_unit: TemperatureUnit,
    /// Optional configured `location.city`, surfaced in `status.location_city`.
    pub location_city: Option<String>,
    /// `location` was estimated from the system timezone.
    pub location_approximate: bool,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct RuntimeDaemonConfig {
    pub tick_seconds: u64,
    pub dry_run: bool,
    pub smooth_transition: bool,
    pub desktop_idle_sync: bool,
    pub desktop_idle_timeout_minutes: u64,
    pub log_level: LogLevel,
    pub apply_reassert_minutes: u64,
    pub external_change_hold_minutes: u32,
    pub probe_seconds: u64,
    pub ddc_timeout_seconds: u64,
    pub backlight_timeout_seconds: u64,
}

impl RuntimeConfig {
    pub(super) fn from_report(report: ConfigReport) -> Result<Self, RuntimeError> {
        Self::from_report_with_themes(report, &crate::theme::registry())
    }

    /// Resolves `report` with an explicit theme registry. Theme problems are
    /// logged and turned into a fallback + warning, never an error.
    pub(super) fn from_report_with_themes(
        report: ConfigReport,
        registry: &crate::theme::Registry,
    ) -> Result<Self, RuntimeError> {
        let (configured_location, location_approximate) = report.config.location.effective();
        let location = Location::from_timezone_name(
            configured_location.latitude,
            configured_location.longitude,
            &configured_location.timezone,
        )?;
        let apply = ApplySettings::from_config(&report.config);
        for diagnostic in registry.diagnostics() {
            tracing::warn!(
                file = %diagnostic
                    .path
                    .as_ref()
                    .map_or_else(|| diagnostic.stem.clone(), |path| path.display().to_string()),
                error = %diagnostic,
                "theme_file_skipped"
            );
        }
        let (tui_theme, tui_theme_warning) =
            registry.resolve_or_fallback(report.config.tui.theme.as_str());
        if let Some(warning) = &tui_theme_warning {
            tracing::warn!(
                configured = %report.config.tui.theme,
                using = %tui_theme.id,
                warning = %warning,
                "tui_theme_fallback"
            );
        }
        let location_city = {
            let trimmed = report.config.location.city.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        };
        Ok(Self {
            path: report.path,
            source: report.source,
            daemon: RuntimeDaemonConfig {
                tick_seconds: report.config.daemon.tick_seconds,
                dry_run: report.config.daemon.dry_run,
                smooth_transition: report.config.daemon.smooth_transition,
                desktop_idle_sync: report.config.daemon.desktop_idle_sync,
                desktop_idle_timeout_minutes: report.config.daemon.desktop_idle_timeout_minutes,
                log_level: report.config.daemon.log_level,
                apply_reassert_minutes: report.config.daemon.apply_reassert_minutes,
                external_change_hold_minutes: report.config.daemon.external_change_hold_minutes,
                probe_seconds: report.config.daemon.probe_seconds,
                ddc_timeout_seconds: report.config.daemon.ddc_timeout_seconds,
                backlight_timeout_seconds: report.config.daemon.backlight_timeout_seconds,
            },
            solar: report.config.solar_policy,
            apply,
            monitors: report.config.monitors,
            weather: report.config.weather,
            tui_theme,
            tui_theme_warning,
            tui_temperature_unit: report.config.tui.temperature_unit,
            location_city,
            location_approximate,
            location,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, LocationConfig, MonitorSelector, SolarPolicyConfig};

    #[test]
    fn converts_raw_config_into_resolved_runtime_config() {
        let config = Config {
            location: LocationConfig {
                city: String::new(),
                latitude: 41.0082,
                longitude: 28.9784,
                timezone: String::from("Europe/Istanbul"),
            },
            solar_policy: SolarPolicyConfig {
                use_adaptive_zenith: true,
                ..SolarPolicyConfig::default()
            },
            monitors: vec![
                MonitorConfig {
                    logical_id: String::from("desk"),
                    min_pct: 12,
                    max_pct: 38,
                    selector: MonitorSelector {
                        sysfs_path: Some(String::from("/sys/class/backlight/mock")),
                        ..MonitorSelector::default()
                    },
                    ..MonitorConfig::default()
                },
                MonitorConfig {
                    logical_id: String::from("disabled"),
                    enabled: false,
                    ..MonitorConfig::default()
                },
            ],
            ..Config::default()
        };
        config.validate().expect("test config should validate");

        let runtime = RuntimeConfig::from_report(ConfigReport {
            path: PathBuf::from("/tmp/sunreactor-config.toml"),
            source: ConfigSource::FilePresent,
            config,
            warnings: Vec::new(),
        })
        .expect("runtime config should resolve");

        assert_eq!(runtime.location.timezone_name, "Europe/Istanbul");
        assert_eq!(runtime.monitors.len(), 2);
    }
}
