use std::fs;
#[cfg(target_os = "linux")]
use std::fs::File;
use std::io;
#[cfg(target_os = "linux")]
use std::io::Write;
#[cfg(target_os = "linux")]
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::state::types::{RuntimeState, StateError};

pub(crate) const RUNTIME_STATE_FILE_NAME: &str = "runtime-state.json";

impl RuntimeState {
    pub fn load_from_path(path: &Path) -> Result<Self, StateError> {
        let raw = match fs::read(path) {
            Ok(raw) => raw,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(error) => {
                return Err(StateError::Io {
                    path: path.to_path_buf(),
                    source: error,
                });
            }
        };

        let Ok(document) = serde_json::from_slice::<serde_json::Value>(&raw) else {
            repair_corrupt_state_file(path, &Self::default());
            return Ok(Self::default());
        };

        let Some(schema_value) = document.get("schema_version") else {
            // schema_version has existed since the first persisted state
            // format. An absent version is therefore not a legacy format.
            repair_corrupt_state_file(path, &Self::default());
            return Ok(Self::default());
        };
        let Some(found) = schema_value.as_u64() else {
            repair_corrupt_state_file(path, &Self::default());
            return Ok(Self::default());
        };
        if found != u64::from(crate::state::types::STATE_SCHEMA_VERSION) {
            // A newer (or unknown) schema must never block startup: keep the
            // file aside for a later downgrade/upgrade and start from defaults.
            tracing::warn!(
                path = %path.display(),
                found,
                supported = crate::state::types::STATE_SCHEMA_VERSION,
                "state_schema_unsupported; moving file aside and starting with defaults"
            );
            move_future_state_aside(path, found);
            return Ok(Self::default());
        }

        let Ok(state) = serde_json::from_value::<RuntimeState>(document) else {
            repair_corrupt_state_file(path, &Self::default());
            return Ok(Self::default());
        };
        Ok(state.normalized())
    }

    pub fn save_to_path(&self, path: &Path) -> Result<PathBuf, StateError> {
        atomic_write_json(path, &self.clone().normalized())?;
        Ok(path.to_path_buf())
    }

    pub(crate) fn normalized_for_persistence(&self) -> Self {
        self.clone().normalized()
    }
}

pub(crate) fn atomic_write_json(path: &Path, state: &RuntimeState) -> Result<(), StateError> {
    let canonical_state = state.clone().normalized();
    let bytes = serde_json::to_vec_pretty(&canonical_state)
        .map_err(|source| StateError::Serialize { source })?;

    #[cfg(target_os = "windows")]
    {
        crate::platform::windows::atomic_write_file(path, &bytes).map_err(|source| StateError::Io {
            path: path.to_path_buf(),
            source,
        })
    }

    #[cfg(target_os = "linux")]
    {
        let parent = path.parent().unwrap_or_else(|| Path::new("."));
        if !parent.exists() {
            let mut builder = fs::DirBuilder::new();
            builder.recursive(true).mode(0o700);
            builder.create(parent).map_err(|source| StateError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
            let _ =
                fs::set_permissions(parent, std::os::unix::fs::PermissionsExt::from_mode(0o700));
        }

        let mut temp_file = tempfile::Builder::new()
            .prefix("sunreactor_state_")
            .suffix(".tmp")
            .tempfile_in(parent)
            .map_err(|source| StateError::Io {
                path: parent.to_path_buf(),
                source,
            })?;

        let _ = fs::set_permissions(temp_file.path(), fs::Permissions::from_mode(0o600));

        temp_file
            .write_all(&bytes)
            .map_err(|source| StateError::Io {
                path: temp_file.path().to_path_buf(),
                source,
            })?;
        temp_file
            .write_all(b"\n")
            .map_err(|source| StateError::Io {
                path: temp_file.path().to_path_buf(),
                source,
            })?;
        temp_file
            .as_file()
            .sync_all()
            .map_err(|source| StateError::Io {
                path: temp_file.path().to_path_buf(),
                source,
            })?;

        temp_file.persist(path).map_err(|source| StateError::Io {
            path: path.to_path_buf(),
            source: source.error,
        })?;

        sync_parent_dir(path)?;

        Ok(())
    }
}

pub(crate) fn repair_corrupt_state_file(path: &Path, default_state: &RuntimeState) {
    if !path.exists() {
        return;
    }

    if fs::rename(path, corrupt_backup_path(path)).is_err() {
        return;
    }

    let _ = atomic_write_json(path, default_state);
    prune_corrupt_backups(path);
}

/// How many set-aside files are kept: enough to see what went wrong, and a
/// state that breaks on every start cannot fill the disk.
const KEPT_CORRUPT_FILES: usize = 3;

fn prune_corrupt_backups(path: &Path) {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return;
    };
    let Some(entries) = path.parent().and_then(|parent| fs::read_dir(parent).ok()) else {
        return;
    };
    let prefix = format!("{name}.corrupt-");
    let mut backups: Vec<(u128, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name();
            let written = name.to_str()?.strip_prefix(&prefix)?.parse().ok()?;
            Some((written, entry.path()))
        })
        .collect();
    backups.sort_unstable_by_key(|(written, _)| std::cmp::Reverse(*written));
    for (_, old) in backups.into_iter().skip(KEPT_CORRUPT_FILES) {
        let _ = fs::remove_file(old);
    }
}

/// Renames a state file written by an unknown schema to
/// `runtime-state.json.future-<ver>-<ts>` and writes fresh defaults, reusing
/// the corrupt-file repair path when the rename is impossible.
fn move_future_state_aside(path: &Path, found: u64) {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(RUNTIME_STATE_FILE_NAME);
    let aside = path.with_file_name(format!("{file_name}.future-{found}-{unique}"));
    if fs::rename(path, &aside).is_ok() {
        let _ = atomic_write_json(path, &RuntimeState::default());
    } else {
        repair_corrupt_state_file(path, &RuntimeState::default());
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn sync_parent_dir(path: &Path) -> Result<(), StateError> {
    let Some(parent) = path.parent() else {
        return Ok(());
    };

    let directory = File::open(parent).map_err(|source| StateError::Io {
        path: parent.to_path_buf(),
        source,
    })?;
    directory.sync_all().map_err(|source| StateError::Io {
        path: parent.to_path_buf(),
        source,
    })?;
    Ok(())
}

pub(crate) fn corrupt_backup_path(path: &Path) -> PathBuf {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let file_name = format!(
        "{}.corrupt-{unique}",
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(RUNTIME_STATE_FILE_NAME)
    );
    path.with_file_name(file_name)
}

#[cfg(test)]
mod tests {
    use crate::state::MonitorOverride;
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::{SystemTime, UNIX_EPOCH};

    use crate::backends::{BackendKind, FailureKind};

    use crate::state::persist::RUNTIME_STATE_FILE_NAME;
    use crate::state::{
        FailureBackoffState, ManualOverrideState, MonitorRuntimeState, RuntimeState,
        WeatherSnapshotMetadata,
    };

    fn held(percent: u8, expires_at_epoch_s: Option<u64>) -> MonitorOverride {
        MonitorOverride {
            percent,
            expires_at_epoch_s,
        }
    }

    #[test]
    fn cold_start_returns_default_state_when_file_is_missing() {
        let temp = TempDir::new();
        let path = temp.path().join(RUNTIME_STATE_FILE_NAME);

        let state = RuntimeState::load_from_path(&path).expect("missing state file should load");

        assert_eq!(state, RuntimeState::default());
    }

    #[test]
    fn a_state_file_that_cannot_be_read_is_an_error_not_a_fresh_start() {
        let temp = TempDir::new();
        // A directory in the file's place: reading it fails, and not with
        // "not found".
        assert!(RuntimeState::load_from_path(temp.path()).is_err());
    }

    #[test]
    fn loads_valid_persisted_state() {
        let temp = TempDir::new();
        let path = temp.path().join(RUNTIME_STATE_FILE_NAME);
        let mut state = RuntimeState {
            suspend_until_epoch_s: Some(2_000),
            manual_override: Some(ManualOverrideState {
                global_percent: Some(48),
                global_expires_at_epoch_s: Some(2_050),
                monitors: BTreeMap::from([
                    (String::from("desk"), held(64, Some(2_100))),
                    (String::from("internal"), held(33, Some(2_100))),
                ]),
            }),
            weather: Some(WeatherSnapshotMetadata {
                provider: String::from("openweather"),
                fetched_at_epoch_s: 1_950,
                valid_at_epoch_s: 1_900,
                source_kind: crate::weather::WeatherSourceKind::Forecast,
                cloud_cover_percent: Some(81),
                smoothed_cloud_cover_percent: Some(79),
                temperature: Some(0.0),
                condition: crate::weather::WeatherCondition::Cloudy,
                condition_description: Some(String::from("overcast clouds")),
                day_phase: Some(crate::weather::WeatherDayPhase::Day),
                forecast: vec![],
                ..Default::default()
            }),
            ..RuntimeState::default()
        };
        state.monitors.insert(
            String::from("desk"),
            MonitorRuntimeState {
                last_applied_percent: Some(58),
                last_applied_at_epoch_s: Some(1_900),
                last_integrity_check_at_epoch_s: None,
                backoff: Some(FailureBackoffState {
                    backend: BackendKind::Ddc,
                    failure_kind: FailureKind::Persistent,
                    consecutive_failures: 2,
                    suppress_until_epoch_s: Some(1_930),
                }),
                ..MonitorRuntimeState::default()
            },
        );

        state.save_to_path(&path).expect("state should save");
        let loaded = RuntimeState::load_from_path(&path).expect("state should load");

        assert_eq!(loaded, state);
    }

    /// 0.14 kept one end for all per-monitor overrides. An older version reads
    /// the new file without them, and without failing.
    #[test]
    fn a_shared_override_end_goes_to_each_monitor_of_an_old_file() {
        let temp = TempDir::new();
        let path = temp.path().join(RUNTIME_STATE_FILE_NAME);
        let old = br#"{"schema_version":1,"monitors":{},"manual_override":
            {"global_percent":null,"targets":{"a":40,"b":60},"expires_at_epoch_s":2000}}"#;
        fs::write(&path, old).expect("old state should write");

        let state = RuntimeState::load_from_path(&path).expect("old state should load");
        let monitors = &state.manual_override.as_ref().expect("override").monitors;
        assert_eq!(monitors["a"], held(40, Some(2_000)));
        assert_eq!(monitors["b"], held(60, Some(2_000)));

        state.save_to_path(&path).expect("state should save");
        let saved: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).expect("read")).expect("json");
        let written = &saved["manual_override"];
        assert_eq!(saved["schema_version"], 1);
        assert!(written.get("targets").is_none() && written.get("expires_at_epoch_s").is_none());
        assert_eq!(written["monitor_overrides"]["a"]["percent"], 40);
    }

    #[test]
    fn legacy_weather_timestamp_maps_to_fetch_time_and_unknown_validity() {
        let temp = TempDir::new();
        let path = temp.path().join(RUNTIME_STATE_FILE_NAME);
        let legacy = br#"{
  "schema_version": 1,
  "monitors": {},
  "weather": {
    "provider": "openweather",
    "observed_at_epoch_s": 1800000000,
    "cloud_cover_percent": 55,
    "smoothed_cloud_cover_percent": 50,
    "temperature": 12.0,
    "forecast": []
  }
}
"#;
        fs::write(&path, legacy).expect("legacy state should write");

        let state = RuntimeState::load_from_path(&path).expect("legacy state should load");
        let weather = state
            .weather
            .as_ref()
            .expect("legacy weather should survive load");
        assert_eq!(weather.fetched_at_epoch_s, 1_800_000_000);
        assert_eq!(weather.valid_at_epoch_s, 0);
        assert_eq!(
            weather.source_kind,
            crate::weather::WeatherSourceKind::Unknown
        );
        assert_eq!(weather.condition, crate::weather::WeatherCondition::Unknown);
        assert_eq!(weather.condition_description, None);
        assert_eq!(weather.day_phase, None);

        state.save_to_path(&path).expect("legacy state should save");
        let canonical = fs::read_to_string(&path).expect("canonical state should read");
        assert!(canonical.contains("fetched_at_epoch_s"));
        assert!(!canonical.contains("observed_at_epoch_s"));
        let reloaded = RuntimeState::load_from_path(&path).expect("canonical state should load");
        assert_eq!(
            reloaded
                .weather
                .expect("weather should remain")
                .fetched_at_epoch_s,
            1_800_000_000
        );
    }

    #[test]
    fn future_schema_is_moved_aside_and_defaults_start() {
        let temp = TempDir::new();
        let path = temp.path().join(RUNTIME_STATE_FILE_NAME);
        let original = br#"{"schema_version":2,"future":{"new":true},"monitors":{}}
"#;
        fs::write(&path, original).expect("future state should write");

        let state = RuntimeState::load_from_path(&path).expect("future state must not block");

        assert_eq!(state, RuntimeState::default());
        let aside: Vec<_> = fs::read_dir(temp.path())
            .expect("dir")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with("runtime-state.json.future-2-"))
            .collect();
        assert_eq!(aside.len(), 1, "{aside:?}");
        assert_eq!(
            fs::read(temp.path().join(&aside[0])).expect("aside file"),
            original
        );
        // Fresh defaults replaced the live file, so the next load is clean.
        assert_eq!(
            RuntimeState::load_from_path(&path).expect("reload"),
            RuntimeState::default()
        );
    }

    #[test]
    fn holds_and_budget_events_round_trip_and_old_files_still_load() {
        let temp = TempDir::new();
        let path = temp.path().join(RUNTIME_STATE_FILE_NAME);
        let mut state = RuntimeState::default();
        state.monitor_mut("desk").last_applied_percent = Some(40);
        state.record_budget_event("desk", 1_000, 600);
        state.external_holds.insert(
            String::from("desk"),
            crate::state::PersistedHold {
                since_epoch_s: 990,
                until_epoch_s: 2_000,
                observed_percent: 77,
            },
        );
        state.save_to_path(&path).expect("save");
        let loaded = RuntimeState::load_from_path(&path).expect("load");
        assert_eq!(
            loaded.monitor("desk").expect("desk").ledger.recent_events,
            vec![1_000]
        );
        assert_eq!(loaded.external_holds["desk"].observed_percent, 77);

        fs::write(
            &path,
            br#"{"schema_version":1,"monitors":{"desk":{"last_applied_percent":10}}}"#,
        )
        .expect("write old file");
        let old = RuntimeState::load_from_path(&path).expect("old file loads");
        assert!(old.external_holds.is_empty());
        assert!(old
            .monitor("desk")
            .expect("desk")
            .ledger
            .recent_events
            .is_empty());
    }

    #[test]
    fn missing_schema_is_treated_as_corrupt_not_as_current_state() {
        let temp = TempDir::new();
        let path = temp.path().join(RUNTIME_STATE_FILE_NAME);
        let original = br#"{"monitors":{}}
"#;
        fs::write(&path, original).expect("unversioned state should write");

        assert_eq!(
            RuntimeState::load_from_path(&path).expect("unversioned state should recover"),
            RuntimeState::default()
        );
        assert_eq!(
            fs::read(first_corrupt_backup(temp.path())).expect("backup should be readable"),
            original
        );
        assert_eq!(
            serde_json::from_slice::<RuntimeState>(&fs::read(&path).expect("default should exist"))
                .expect("repaired state should be valid")
                .schema_version,
            crate::state::types::STATE_SCHEMA_VERSION
        );
    }

    #[test]
    fn corrupted_state_file_falls_back_to_default_and_repairs_file() {
        let temp = TempDir::new();
        let path = temp.path().join(RUNTIME_STATE_FILE_NAME);
        fs::create_dir_all(temp.path()).expect("temp dir should exist");
        fs::write(&path, "{\"schema_version\":1,\"monitors\":")
            .expect("corrupt state should write");

        let state = RuntimeState::load_from_path(&path).expect("corrupt state should recover");

        assert_eq!(state, RuntimeState::default());
        let repaired = RuntimeState::load_from_path(&path).expect("repaired state should load");
        assert_eq!(repaired, RuntimeState::default());

        let backup_count = fs::read_dir(temp.path())
            .expect("temp dir should be readable")
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("runtime-state.json.corrupt-")
            })
            .count();
        assert_eq!(backup_count, 1);
    }

    #[test]
    fn save_canonicalizes_schema_version_and_round_trips_complete_json() {
        let temp = TempDir::new();
        let path = temp.path().join(RUNTIME_STATE_FILE_NAME);
        let state = RuntimeState {
            schema_version: 999,
            suspend_until_epoch_s: Some(2_000),
            ..RuntimeState::default()
        };

        state.save_to_path(&path).expect("state should save");

        let bytes = fs::read(&path).expect("saved state should exist");
        let value: serde_json::Value =
            serde_json::from_slice(&bytes).expect("json should be complete");
        assert_eq!(
            value["schema_version"],
            crate::state::types::STATE_SCHEMA_VERSION
        );
        assert_eq!(
            RuntimeState::load_from_path(&path).expect("state should load"),
            state.normalized()
        );
    }

    #[test]
    fn only_the_newest_corrupt_files_are_kept() {
        let temp = TempDir::new();
        let path = temp.path().join(RUNTIME_STATE_FILE_NAME);
        let other = temp.path().join("runtime-state.json.corrupt-notes");
        fs::write(&other, "mine").expect("write");
        for round in 0..5 {
            fs::write(&path, format!("broken {round}")).expect("write");
            RuntimeState::load_from_path(&path).expect("recovers");
        }

        let mut kept: Vec<String> = fs::read_dir(temp.path())
            .expect("list")
            .map(|entry| entry.expect("entry").path())
            .filter(|file| *file != path && *file != other)
            .map(|file| fs::read_to_string(file).expect("read"))
            .collect();
        kept.sort();
        assert_eq!(kept, ["broken 2", "broken 3", "broken 4"]);
        assert!(
            other.exists(),
            "only the files SunReactor named are removed"
        );
    }

    fn first_corrupt_backup(path: &Path) -> PathBuf {
        fs::read_dir(path)
            .expect("temp dir should be readable")
            .filter_map(Result::ok)
            .find(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("runtime-state.json.corrupt-")
            })
            .expect("corrupt backup should exist")
            .path()
    }

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new() -> Self {
            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("time should work")
                .as_nanos();
            let path = std::env::temp_dir().join(format!("sunreactor-state-test-{unique}"));
            fs::create_dir_all(&path).expect("temp dir should be created");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.path).ok();
        }
    }
}
