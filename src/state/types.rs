use crate::backends::{BackendKind, FailureKind};
use crate::config::{MonitorConfig, MonitorSelector};
use crate::paths::PathError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;

pub(crate) const STATE_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Default)]
pub struct DaemonState {
    pub last_applied_percent: Option<u8>,
    pub last_reason: Option<String>,
    pub discovered_targets: usize,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RuntimeState {
    pub schema_version: u32,
    pub monitors: BTreeMap<String, MonitorRuntimeState>,
    pub suspend_indefinite: bool,
    pub suspend_until_epoch_s: Option<u64>,
    pub desktop_idle_dimmed: bool,
    pub manual_override: Option<ManualOverrideState>,
    pub weather: Option<WeatherSnapshotMetadata>,
    /// External-change holds (a person adjusted the monitor), persisted so a
    /// restart does not "correct" the user's manual choice. Backward
    /// compatible: absent in older files. Sanitized on load, see
    /// [`RuntimeState::restorable_holds`].
    pub external_holds: BTreeMap<String, PersistedHold>,
    /// Where automatic display adoption stands; absent until monitors exist.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_run: Option<FirstRun>,
    /// Every display the daemon has known. One of these that is not in the
    /// config was removed by the user and stays out; absent until the first
    /// complete observation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seen: Option<Vec<SeenDisplay>>,
    /// What has been observed of each monitor since the daemon started.
    #[serde(skip)]
    pub(crate) health: super::health::Health,
}

/// How a display was told apart when it was last known.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeenDisplay {
    pub backend: BackendKind,
    pub selector: MonitorSelector,
}

impl SeenDisplay {
    #[must_use]
    pub fn of(monitor: &MonitorConfig) -> Self {
        Self {
            backend: monitor.backend,
            selector: monitor.selector.clone(),
        }
    }
}

/// See `runtime::first_run` for the rule.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FirstRun {
    /// The ids the daemon added by itself.
    pub adopted: Vec<String>,
    /// The monitor list belongs to the user now; never add to it again.
    pub done: bool,
}

/// Persisted form of a runtime external-change hold.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PersistedHold {
    pub since_epoch_s: u64,
    pub until_epoch_s: u64,
    pub observed_percent: u8,
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EffectiveControlState {
    pub suspended: bool,
    pub suspend_indefinite: bool,
    pub suspend_until_epoch_s: Option<u64>,
    pub desktop_idle_dimmed: bool,
    pub manual_override_active: bool,
    /// When the last per-monitor override ends; `None` also if one has no end.
    pub per_monitor_override_until_epoch_s: Option<u64>,
    pub(crate) per_monitor_override_ends: BTreeMap<String, u64>,
    pub global_override_percent: Option<u8>,
    pub global_override_until_epoch_s: Option<u64>,
    pub(crate) per_monitor_overrides: BTreeMap<String, u8>,
}
impl Default for RuntimeState {
    fn default() -> Self {
        Self {
            schema_version: STATE_SCHEMA_VERSION,
            monitors: BTreeMap::new(),
            suspend_indefinite: false,
            suspend_until_epoch_s: None,
            desktop_idle_dimmed: false,
            manual_override: None,
            weather: None,
            external_holds: BTreeMap::new(),
            first_run: None,
            seen: None,
            health: super::health::Health::default(),
        }
    }
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MonitorRuntimeState {
    pub last_applied_percent: Option<u8>,
    pub last_applied_at_epoch_s: Option<u64>,
    /// The connector this display was last the only match on. It tells the
    /// monitor apart when an identical one is plugged in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connector: Option<String>,
    /// A second display matching the entry has been seen, so a lone one on
    /// another connector is no proof that the monitor moved.
    #[serde(default)]
    pub look_alike_seen: bool,
    /// It has been observed or read at least once, so silence means off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub worked: bool,
    #[serde(default)]
    pub last_integrity_check_at_epoch_s: Option<u64>,
    pub backoff: Option<FailureBackoffState>,
    /// Write accounting. Only the rolling budget events are persisted (so a
    /// restart cannot hand out a fresh write budget); the rest is in-memory.
    pub ledger: WriteLedger,
    /// Why the last write failed, for status. In-memory only.
    #[serde(skip)]
    pub last_problem: Option<crate::ipc::ProblemCode>,
}

impl MonitorRuntimeState {
    /// What was last written is no evidence any more: the next read is adopted
    /// or corrected, never taken for the user's change.
    pub(crate) fn drop_baseline(&mut self) {
        self.last_applied_percent = None;
        self.last_applied_at_epoch_s = None;
    }
}

/// Ephemeral per-monitor write accounting used by the write budget, learned
/// quantization and tracing counters.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WriteLedger {
    /// Hardware write attempts since the daemon started.
    #[serde(skip)]
    pub writes_total: u64,
    /// Epochs of budgeted write events inside the rolling window (persisted).
    pub recent_events: Vec<u64>,
    /// `(requested, observed, times_seen, last_seen_epoch_s)` of the most
    /// recent correction.
    #[serde(skip)]
    pub correction_streak: Option<(u8, u8, u8, u64)>,
    /// `(requested, observed)` readback accepted as the monitor's own rounding.
    #[serde(skip)]
    pub accepted_quantization: Option<(u8, u8)>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, from = "StoredOverrides")]
pub struct ManualOverrideState {
    pub global_percent: Option<u8>,
    pub global_expires_at_epoch_s: Option<u64>,
    /// By logical id. The key is new in the state file: an older version finds
    /// no per-monitor override here, rather than one it cannot read.
    #[serde(rename = "monitor_overrides")]
    pub monitors: BTreeMap<String, MonitorOverride>,
}

/// One display held at a value; each has its own end.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonitorOverride {
    pub percent: u8,
    /// `None` lasts until it is cleared.
    #[serde(default)]
    pub expires_at_epoch_s: Option<u64>,
}

/// What a state file can hold. 0.14 and earlier wrote `targets`, all ending at
/// one `expires_at_epoch_s`.
#[derive(Default, Deserialize)]
#[serde(default)]
struct StoredOverrides {
    global_percent: Option<u8>,
    global_expires_at_epoch_s: Option<u64>,
    monitor_overrides: BTreeMap<String, MonitorOverride>,
    targets: BTreeMap<String, u8>,
    expires_at_epoch_s: Option<u64>,
}

impl From<StoredOverrides> for ManualOverrideState {
    fn from(stored: StoredOverrides) -> Self {
        let mut monitors = stored.monitor_overrides;
        for (logical_id, percent) in stored.targets {
            monitors.entry(logical_id).or_insert(MonitorOverride {
                percent,
                expires_at_epoch_s: stored.expires_at_epoch_s,
            });
        }
        Self {
            global_percent: stored.global_percent,
            global_expires_at_epoch_s: stored.global_expires_at_epoch_s,
            monitors,
        }
    }
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ForecastPoint {
    pub dt_epoch_s: u64,
    pub cloud_cover_percent: u8,
    pub temperature: f32,
    #[serde(default)]
    pub condition: crate::weather::WeatherCondition,
    #[serde(default, deserialize_with = "crate::ipc::protocol::known_or_none")]
    pub day_phase: Option<crate::weather::WeatherDayPhase>,
    /// Probability of precipitation for the interval.
    #[serde(default)]
    pub precipitation_percent: Option<u8>,
}

/// Secondary readings for the forecast interval in use. Every value is
/// optional: providers and older state files may not supply them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WeatherDetails {
    pub feels_like: Option<f32>,
    pub humidity_percent: Option<u8>,
    pub pressure_hpa: Option<u16>,
    pub wind_speed_mps: Option<f32>,
    pub wind_direction_deg: Option<u16>,
    pub visibility_m: Option<u32>,
    pub precipitation_percent: Option<u8>,
    pub air_quality: Option<AirQuality>,
}

/// Air quality near the configured location.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AirQuality {
    /// US EPA air quality index derived from PM2.5.
    pub us_aqi: u16,
    pub pm2_5: f32,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WeatherSnapshotMetadata {
    pub provider: String,
    #[serde(alias = "observed_at_epoch_s")]
    pub fetched_at_epoch_s: u64,
    #[serde(default)]
    pub valid_at_epoch_s: u64,
    #[serde(default)]
    pub source_kind: crate::weather::WeatherSourceKind,
    pub cloud_cover_percent: Option<u8>,
    pub smoothed_cloud_cover_percent: Option<u8>,
    pub temperature: Option<f32>,
    #[serde(default)]
    pub condition: crate::weather::WeatherCondition,
    #[serde(default)]
    pub condition_description: Option<String>,
    #[serde(default)]
    pub day_phase: Option<crate::weather::WeatherDayPhase>,
    pub forecast: Vec<ForecastPoint>,
    pub details: WeatherDetails,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FailureBackoffState {
    pub backend: BackendKind,
    pub failure_kind: FailureKind,
    pub consecutive_failures: u32,
    pub suppress_until_epoch_s: Option<u64>,
}
impl Default for FailureBackoffState {
    fn default() -> Self {
        Self {
            backend: BackendKind::Backlight,
            failure_kind: FailureKind::Transient,
            consecutive_failures: 0,
            suppress_until_epoch_s: None,
        }
    }
}
#[derive(Debug, thiserror::Error)]
pub enum StateError {
    #[error(transparent)]
    Path(#[from] PathError),
    #[error("failed to access {}: {}", path.display(), source)]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("failed to serialize runtime state: {source}")]
    Serialize {
        #[source]
        source: serde_json::Error,
    },
    #[error(
        "runtime-state file {} uses unsupported schema version {found}; this build supports schema version {supported}. The state file was not modified",
        path.display()
    )]
    UnsupportedSchemaVersion {
        path: PathBuf,
        found: u64,
        supported: u32,
    },
}
