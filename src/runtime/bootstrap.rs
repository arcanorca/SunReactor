//! Loads config and state, takes the instance lock and builds the runtime.

#[cfg(target_os = "linux")]
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use chrono::Utc;

use crate::apply;
use crate::config::{self, ConfigReport, ConfigSource};
use crate::ipc::ControlSocket;
use crate::paths;
use crate::runtime::capabilities::CapabilityRefreshState;
use crate::runtime::fade::FadeEngine;
use crate::runtime::logging::AcceptLog;
use crate::runtime::orchestrator::{DaemonRuntime, RuntimeError};
use crate::runtime::presence::Session;
use crate::runtime::runtime_config::RuntimeConfig;
#[cfg(test)]
use crate::runtime::topology::CapabilitySnapshot;
use crate::runtime::wake::ProbeSchedule;
use crate::runtime::weather_refresh::WeatherRefreshState;
use crate::state::{self, RuntimeState};
use crate::weather;

#[cfg(target_os = "linux")]
const RUNTIME_DIR_MODE: u32 = 0o700;

impl DaemonRuntime {
    /// Bootstraps the daemon by loading configuration, establishing paths,
    /// and instantiating the runtime.
    pub fn bootstrap() -> Result<Self, RuntimeError> {
        let config_path = paths::config_file().map_err(config::ConfigError::from)?;
        let state_path = paths::state_file()?;
        let socket_path = paths::runtime_socket_path()?;
        Self::bootstrap_from_file(&config_path, state_path, socket_path)
    }

    /// The long-running daemon starts whatever the config file holds: exiting
    /// would leave every display uncontrolled with nothing to say why.
    pub(crate) fn bootstrap_from_file(
        config_path: &Path,
        state_path: PathBuf,
        socket_path: PathBuf,
    ) -> Result<Self, RuntimeError> {
        #[cfg(target_os = "windows")]
        if matches!(config::config_exists(config_path), Ok(false)) {
            if let Err(error) = config::write_default_to(config_path) {
                tracing::warn!(
                    path = %config_path.display(),
                    error = %error,
                    "default_config_not_written"
                );
            }
        }
        let (config, problem) = config::load_for_daemon(config_path);
        if let Some(problem) = &problem {
            tracing::error!(problem = ?problem, "config_invalid_at_start");
        }
        Self::bootstrap_with_paths_mode(config, problem, state_path, socket_path, true)
    }

    /// Bootstraps one-shot mode without resolving or creating the IPC socket
    /// directory. Hardware apply remains available; only the persistent state
    /// directory is initialized.
    pub fn bootstrap_once() -> Result<Self, RuntimeError> {
        let config = config::load()?;
        let state_path = paths::state_file()?;
        let socket_path = state_path.with_file_name("once-control.sock");
        Self::bootstrap_with_paths_mode(config, None, state_path, socket_path, false)
    }

    #[must_use]
    /// Generates a human-readable startup message summarizing the active
    /// configuration source, connected monitors, and runtime paths.
    pub fn startup_message(&self) -> String {
        let config_source = match self.config.source {
            ConfigSource::Defaults => "defaults",
            ConfigSource::FilePresent => "file",
        };

        format!(
            "config={config_source} monitors={} state_file={} socket={}",
            self.config.monitors.len(),
            self.state_path.display(),
            self.socket.display_target(),
        )
    }
    /// Performs the internal setup steps, including creating the runtime socket directory,
    /// loading the persistent state file, and normalizing monitor configurations.
    #[cfg(test)]
    pub(crate) fn bootstrap_with_paths(
        config: ConfigReport,
        state_path: PathBuf,
        socket_path: PathBuf,
    ) -> Result<Self, RuntimeError> {
        Self::bootstrap_with_paths_mode(config, None, state_path, socket_path, true)
    }

    #[cfg_attr(not(target_os = "linux"), allow(clippy::needless_pass_by_value))]
    pub(super) fn bootstrap_with_paths_mode(
        config: ConfigReport,
        config_problem: Option<config::LoadProblem>,
        state_path: PathBuf,
        socket_path: PathBuf,
        create_socket_dir: bool,
    ) -> Result<Self, RuntimeError> {
        for warning in &config.warnings {
            tracing::info!(warning = %warning, "config_compat_warning");
        }

        ensure_runtime_dirs(&state_path, &socket_path, create_socket_dir)?;

        // A second daemon must fail here, before it can rewrite the state file
        // the running one owns.
        #[cfg(target_os = "linux")]
        let instance_lock = if create_socket_dir {
            Some(
                ControlSocket {
                    path: socket_path.clone(),
                }
                .acquire_instance_lock()?,
            )
        } else {
            None
        };

        let state = RuntimeState::load_from_path(&state_path)?;

        // Force a physical hardware sync on daemon startup.
        // If we trust the persisted `last_applied_percent`, the first tick might
        // silently skip applying brightness due to hysteresis if the calculated
        // target matches the persisted value, even if the physical monitor was
        // manually changed while the daemon was offline.
        #[cfg(target_os = "linux")]
        let socket = ControlSocket { path: socket_path };
        #[cfg(target_os = "windows")]
        let socket = ControlSocket {
            endpoint: crate::paths::IpcEndpoint::NamedPipe(socket_path.display().to_string()),
        };
        let config = RuntimeConfig::from_report(config)?;
        let probe_schedule = ProbeSchedule::new(
            Duration::from_secs(config.daemon.probe_seconds),
            Instant::now(),
        );
        let persisted_state_snapshot = state.normalized_for_persistence();
        let initial_weather = state.weather.clone();

        let weather_engine = weather::WeatherEngine::new(
            config.weather.clone(),
            config.location.clone(),
            initial_weather,
        );

        let mut runtime = Self {
            config,
            socket,
            state_path,
            state,
            weather_refresh: WeatherRefreshState::default(),
            persisted_state_snapshot,
            last_solar_elevation: None,
            fade_engine: FadeEngine::new(),
            external_holds: BTreeMap::new(),
            #[cfg(any(target_os = "linux", test))]
            desktop_holds: BTreeMap::new(),
            recovery_until_epoch_s: Some(
                state::current_epoch_s().saturating_add(apply::RECOVERY_WINDOW_SECONDS),
            ),
            unreachable_monitors: BTreeSet::new(),
            weather_engine,
            config_problem,
            log_level_handle: None,
            last_capabilities: None,
            adopted_monitors: None,
            silent_since: BTreeMap::new(),
            capability_refresh: CapabilityRefreshState::default(),
            probe_schedule,
            display_events: None,
            day_curve_cache: None,
            #[cfg(target_os = "linux")]
            instance_lock,
            last_deferred_kick: None,
            accept_log: AcceptLog::default(),
            session: Session::default(),
            seat_known_since: None,
            absence: None,
            settling: None,
            returned_until: None,
            clock_watch: crate::runtime::clock::ClockWatch::new(
                Utc::now().timestamp_millis(),
                crate::runtime::clock::boottime_ms(),
            ),
            clock_warned: false,
            pending_apply: false,
            pending_apply_force: false,
            pending_apply_clear_backoff: false,
        };

        runtime.restore_persisted_windows();
        runtime.prepare_apply_resync(false);

        #[cfg(test)]
        runtime.seed_test_capabilities();

        // With an unusable file the monitors are unknown, not removed.
        if !matches!(runtime.config_problem, Some(config::LoadProblem::File(_))) {
            runtime.state.prune_to_configured_monitors(
                runtime
                    .config
                    .monitors
                    .iter()
                    .map(|monitor| monitor.logical_id.as_str()),
            );
        }
        runtime.persist_state_if_changed()?;

        Ok(runtime)
    }

    /// Unit fixtures historically invoke ticks directly. Give those
    /// fixtures an explicit safe observation; production bootstrap remains
    /// fail-closed until the daemon loop publishes a real snapshot.
    #[cfg(test)]
    fn seed_test_capabilities(&mut self) {
        if self.config.monitors.iter().any(|monitor| {
            monitor.backend == crate::backends::BackendKind::Backlight
                && monitor.selector.sysfs_path.is_some()
        }) {
            self.last_capabilities = Some(CapabilitySnapshot {
                ddc_present: Vec::new(),
                backlights_present: vec![crate::discovery::BacklightDeviceDiscovery {
                    stable_id: String::from("test:backlight"),
                    device_name: String::from("intel_backlight"),
                    class: String::from("backlight"),
                    max_brightness: Some(100),
                    backlight_type: Some(String::from("raw")),
                    probe_source: String::from("test-fixture"),
                    sysfs_path: String::from("/sys/class/backlight/intel_backlight"),
                    ddcci_connector: None,
                    backend_viable: true,
                    note: None,
                }],
                ..CapabilitySnapshot::default()
            });
        }
    }
}

fn ensure_runtime_dirs(
    state_path: &Path,
    socket_path: &Path,
    create_socket_dir: bool,
) -> Result<(), RuntimeError> {
    if let Some(state_dir) = state_path.parent() {
        create_runtime_dir(state_dir)?;
    }
    #[cfg(target_os = "linux")]
    if create_socket_dir {
        if let Some(socket_dir) = socket_path.parent() {
            create_runtime_dir(socket_dir)?;
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (socket_path, create_socket_dir);
    Ok(())
}

pub(super) fn create_runtime_dir(path: &Path) -> Result<(), RuntimeError> {
    #[cfg(target_os = "linux")]
    {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true).mode(RUNTIME_DIR_MODE);
        builder.create(path).map_err(|source| RuntimeError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(RUNTIME_DIR_MODE));
        Ok(())
    }
    #[cfg(not(target_os = "linux"))]
    {
        fs::create_dir_all(path).map_err(|source| RuntimeError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Ok(())
    }
}
