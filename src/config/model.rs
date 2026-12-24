use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::backends::BackendKind;
use crate::policy::AutomationMilestone;

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub daemon: DaemonConfig,
    pub location: LocationConfig,
    #[serde(rename = "solar_policy")]
    pub solar_policy: SolarPolicyConfig,
    pub monitors: Vec<MonitorConfig>,
    pub weather: WeatherConfig,
    pub tui: TuiConfig,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct DaemonConfig {
    pub tick_seconds: u64,
    pub dry_run: bool,
    /// Enable multi-step brightness fades. Disabled by default because rapidly
    /// issuing DDC/CI writes can destabilize some external displays.
    pub smooth_transition: bool,
    pub desktop_idle_sync: bool,
    pub desktop_idle_timeout_minutes: u64,
    pub log_level: LogLevel,
    pub apply_reassert_minutes: u64,
    /// Minutes to respect an external brightness change before resuming
    /// automatic control. Zero preserves the legacy correction behaviour.
    pub external_change_hold_minutes: u32,
    /// Seconds between brightness read-backs. This is how SunReactor notices
    /// that a monitor woke up or that something else changed its brightness,
    /// without depending on desktop or distribution signals. `0` disables it.
    pub probe_seconds: u64,
    pub ddc_timeout_seconds: u64,
    pub backlight_timeout_seconds: u64,
}

impl Default for DaemonConfig {
    fn default() -> Self {
        Self {
            tick_seconds: 60,
            dry_run: false,
            smooth_transition: false,
            desktop_idle_sync: true,
            desktop_idle_timeout_minutes: 0,
            log_level: LogLevel::Info,
            apply_reassert_minutes: 2,
            external_change_hold_minutes: 30,
            probe_seconds: 15,
            ddc_timeout_seconds: 4,
            backlight_timeout_seconds: 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct LocationConfig {
    pub city: String,
    pub latitude: f64,
    pub longitude: f64,
    pub timezone: String,
}

impl Default for LocationConfig {
    fn default() -> Self {
        Self {
            city: String::new(),
            latitude: 0.0,
            longitude: 0.0,
            timezone: String::from("UTC"),
        }
    }
}

impl LocationConfig {
    /// The location to compute with, and whether it is only an estimate from
    /// the timezone because coordinates and city were never set. The estimate
    /// is never written back to the config.
    #[must_use]
    pub fn effective(&self) -> (Self, bool) {
        // Unit tests must not depend on the machine's timezone.
        if cfg!(test) {
            return (self.clone(), false);
        }
        #[cfg(target_os = "windows")]
        let system = crate::timezone::windows_system_timezone_name();
        #[cfg(not(target_os = "windows"))]
        let system = crate::timezone::system_timezone_name(
            std::path::Path::new("/etc/localtime"),
            std::path::Path::new("/etc/timezone"),
        );
        self.effective_from(
            system.as_deref(),
            std::path::Path::new("/usr/share/zoneinfo"),
        )
    }

    pub(super) fn effective_from(
        &self,
        system_zone: Option<&str>,
        zoneinfo: &std::path::Path,
    ) -> (Self, bool) {
        let unset = self.latitude == 0.0 && self.longitude == 0.0 && self.city.trim().is_empty();
        let configured = self.timezone.trim();
        let zone = if configured.is_empty() || configured == "UTC" {
            system_zone
        } else {
            Some(configured)
        };
        let estimate = zone.filter(|_| unset).and_then(|zone| {
            let (latitude, longitude) = crate::timezone::zone_coordinates(zoneinfo, zone)?;
            Some(Self {
                city: String::new(),
                latitude,
                longitude,
                timezone: zone.to_owned(),
            })
        });
        estimate.map_or_else(|| (self.clone(), false), |estimate| (estimate, true))
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct SolarPolicyConfig {
    pub twilight_elevation_start: f64,
    pub day_elevation_full: f64,
    pub use_adaptive_zenith: bool,

    pub max_step_pct_per_tick: u8,
    pub min_write_delta_pct: u8,
}

impl Default for SolarPolicyConfig {
    fn default() -> Self {
        Self {
            twilight_elevation_start: -6.0,
            day_elevation_full: 20.0,
            use_adaptive_zenith: true,

            max_step_pct_per_tick: 6,
            min_write_delta_pct: 1,
        }
    }
}

fn default_transition_gamma() -> f64 {
    0.5
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct MonitorConfig {
    pub logical_id: String,
    pub backend: BackendKind,
    pub enabled: bool,
    #[serde(default)]
    pub allow_topology_retargeting: bool,
    pub min_pct: u8,
    pub max_pct: u8,
    pub gain: f64,
    #[serde(default = "default_transition_gamma")]
    pub transition_gamma: f64,
    pub milestone_adjustments: Vec<MonitorMilestoneAdjustment>,
    /// Pins how this monitor is driven. Unset picks the best path at runtime.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub control_path: Option<ControlPath>,
    #[serde(flatten)]
    pub selector: MonitorSelector,
}

/// A brightness path, see `docs/DESKTOPS.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ControlPath {
    Logind,
    Sysfs,
    Brightnessctl,
    Ddcutil,
}

impl Default for MonitorConfig {
    fn default() -> Self {
        Self {
            logical_id: String::new(),
            backend: BackendKind::Backlight,
            enabled: true,
            allow_topology_retargeting: false,
            min_pct: 15,
            max_pct: 50,
            gain: 1.0,
            transition_gamma: 0.5,
            milestone_adjustments: Vec::new(),
            control_path: None,
            selector: MonitorSelector::default(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct MonitorMilestoneAdjustment {
    pub milestone: AutomationMilestone,
    pub minutes_offset: i16,
}

impl Default for MonitorMilestoneAdjustment {
    fn default() -> Self {
        Self {
            milestone: AutomationMilestone::RiseStart,
            minutes_offset: 0,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct MonitorSelector {
    pub connector: Option<String>,
    pub serial: Option<String>,
    pub model: Option<String>,
    pub edid: Option<String>,
    pub sysfs_path: Option<String>,
    pub ddc_bus: Option<u8>,
    pub ddc_address: Option<u16>,
}

impl MonitorSelector {
    pub(super) fn has_any(&self) -> bool {
        selector_text_present(&self.connector)
            || selector_text_present(&self.serial)
            || selector_text_present(&self.model)
            || selector_text_present(&self.edid)
            || selector_text_present(&self.sysfs_path)
            || self.ddc_bus.is_some()
            || self.ddc_address.is_some()
    }
}

#[derive(Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct WeatherConfig {
    pub enabled: bool,
    pub provider: Option<WeatherProvider>,
    pub api_key_env: Option<String>,
    pub api_key: Option<String>,
    pub refresh_minutes: u32,
    pub min_multiplier: f64,
}

/// The key never reaches a log through `{:?}`, wherever it was written.
impl std::fmt::Debug for WeatherConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WeatherConfig")
            .field("enabled", &self.enabled)
            .field("provider", &self.provider)
            .field(
                "api_key_env",
                &self.api_key_env.as_deref().map(super::hide_secrets),
            )
            .field("api_key", &self.api_key.as_ref().map(|_| "<redacted>"))
            .field("refresh_minutes", &self.refresh_minutes)
            .field("min_multiplier", &self.min_multiplier)
            .finish()
    }
}

impl WeatherConfig {
    /// Maximum daylight reduction at full cloud cover, as a user-facing percent.
    #[must_use]
    pub fn cloud_dimming_percent(&self) -> u8 {
        ((1.0 - self.min_multiplier) * 100.0)
            .round()
            .clamp(0.0, 50.0) as u8
    }

    /// Set the maximum daylight reduction and preserve the canonical persisted field.
    pub fn set_cloud_dimming_percent(&mut self, percent: u8) -> Result<(), String> {
        if percent > 50 {
            return Err(String::from("cloud dimming percent must be within 0..=50"));
        }
        // Divide last, so 43% is stored as 0.57 and not 0.5700000000000001.
        self.min_multiplier = f64::from(100 - percent) / 100.0;
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
#[derive(Default)]
pub enum TemperatureUnit {
    #[default]
    Celsius,
    Fahrenheit,
}

/// `tui.theme`: the id of a theme in the [theme registry](crate::theme).
///
/// Deserialisation accepts any id or alias the registry knows (built-ins,
/// user themes, legacy names such as `workbench` or `vfdhifi`) and stores
/// the canonical id, so re-saving a config writes the canonical spelling.
/// Unknown names are kept verbatim and rejected by [`Config::validate`]
/// with nearest-match suggestions.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct ThemeId(String);

impl ThemeId {
    /// Wraps a raw name without consulting the registry.
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Resolves against the process-wide registry.
    pub fn resolve(&self) -> Result<Arc<crate::theme::Theme>, crate::theme::UnknownTheme> {
        crate::theme::registry().resolve(&self.0).map(Arc::clone)
    }

    /// Resolves against the process-wide registry, never failing: see
    /// [`crate::theme::Registry::resolve_or_fallback`].
    #[must_use]
    pub fn resolve_or_default(&self) -> Arc<crate::theme::Theme> {
        self.resolve_with_warning().0
    }

    /// Like [`Self::resolve_or_default`], plus a human-readable warning when
    /// the configured theme could not be used as-is (unknown name, or its
    /// user theme file is invalid).
    #[must_use]
    pub fn resolve_with_warning(&self) -> (Arc<crate::theme::Theme>, Option<String>) {
        crate::theme::registry().resolve_or_fallback(&self.0)
    }
}

impl Config {
    /// Normalize values that remain backward compatible but exceed the
    /// current user-facing control range before validation and runtime use.
    /// Returns warnings for the config report.
    pub(crate) fn normalize(&mut self) -> Vec<String> {
        self.weather.normalize();
        self.daemon.clamp_legacy_operational_values()
    }

    /// Strict check of `tui.theme` for `sunreactorctl config validate` and
    /// `doctor`. Deliberately not part of [`Config::validate`]: the theme is
    /// cosmetic, so the daemon loads such configs, falls back to a built-in
    /// theme and reports the problem in `status.theme_warning` instead of
    /// refusing to run automatic brightness.
    pub fn validate_theme_with(
        &self,
        registry: &crate::theme::Registry,
    ) -> Result<(), super::ValidationError> {
        match registry.resolve_or_fallback(self.tui.theme.as_str()).1 {
            None => Ok(()),
            Some(problem) => Err(super::ValidationError::new(
                "tui.theme",
                format!("{problem} (run `sunreactorctl theme list` / `theme validate`)"),
            )),
        }
    }
}

impl WeatherConfig {
    pub(crate) fn normalize(&mut self) {
        if self.min_multiplier.is_finite() && self.min_multiplier > 0.0 && self.min_multiplier < 0.5
        {
            tracing::warn!(
                "weather.min_multiplier below 0.5 clamped to 0.5 (max cloud dimming is 50%)"
            );
            self.min_multiplier = 0.5;
        }
    }
}

impl Default for ThemeId {
    fn default() -> Self {
        Self::new(crate::theme::DEFAULT_THEME_ID)
    }
}

impl std::fmt::Display for ThemeId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for ThemeId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        let registry = crate::theme::registry();
        Ok(Self(
            registry
                .canonical_id(&raw)
                .map_or_else(|| raw.trim().to_owned(), str::to_owned),
        ))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MotionLevel {
    #[default]
    Instrument,
    Reduced,
    Off,
}

impl MotionLevel {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            // Keep the serialized variant stable while presenting a clear
            // appliance-like setting to users.
            Self::Instrument => "Full",
            Self::Reduced => "Reduced",
            Self::Off => "Off",
        }
    }

    #[must_use]
    pub fn next(self) -> Self {
        match self {
            Self::Instrument => Self::Reduced,
            Self::Reduced => Self::Off,
            Self::Off => Self::Instrument,
        }
    }

    #[must_use]
    pub fn previous(self) -> Self {
        match self {
            Self::Instrument => Self::Off,
            Self::Reduced => Self::Instrument,
            Self::Off => Self::Reduced,
        }
    }
}

impl std::fmt::Display for MotionLevel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.label())
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct TuiConfig {
    pub fps: u32,
    pub use_12h_time: bool,
    pub temperature_unit: TemperatureUnit,
    pub theme: ThemeId,
    pub effects: MotionLevel,
    /// Keep the original SunReactor masthead visible on terminals with room for it.
    pub show_logo: bool,
}

impl Default for TuiConfig {
    fn default() -> Self {
        Self {
            fps: 1,
            use_12h_time: false,
            temperature_unit: TemperatureUnit::Celsius,
            theme: ThemeId::default(),
            effects: MotionLevel::default(),
            show_logo: true,
        }
    }
}

impl Default for WeatherConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: Some(WeatherProvider::OpenWeather),
            api_key_env: Some(String::from("OPENWEATHER_API_KEY")),
            api_key: None,
            refresh_minutes: 30,
            min_multiplier: 0.75,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum WeatherProvider {
    OpenWeather,
}

fn selector_text_present(value: &Option<String>) -> bool {
    value
        .as_deref()
        .map(str::trim)
        .is_some_and(|entry| !entry.is_empty())
}
