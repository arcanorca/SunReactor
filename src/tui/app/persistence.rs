use crate::tui::i18n::tr;
use std::time::{Duration, Instant};

use crate::config::{self as app_config, Config, ConfigError};
use crate::ipc::Request;
use crate::tui::globe::{rotation_duration, GlobeCenter};
use crate::tui::model::{
    ActionKind, ActionState, ActiveModal, DaemonConnection, ErrorCategory, InputMode, Model,
    WAITING_FOR_DISPLAY,
};
use crate::tui::worker::IpcCommand;

impl Model {
    pub fn send_command(&mut self, action: ActionKind, request: Request) -> u64 {
        self.next_command_id = self.next_command_id.wrapping_add(1);
        let command_id = self.next_command_id;
        let _ = self.ipc_tx.try_send(IpcCommand::Send {
            command_id,
            action,
            request,
        });
        command_id
    }

    /// Whether this action was sent and is still expected to be answered at
    /// once. One waiting for a display may be sent again with a new value.
    fn in_flight(&self, action: ActionKind) -> bool {
        matches!(
            &self.action_state,
            ActionState::Pending { action: pending, description, .. }
                if *pending == action && description != WAITING_FOR_DISPLAY
        )
    }

    pub fn check_debounced_save(&mut self) {
        // Saving rebuilds the form, which would overwrite a value being typed
        // and persist a theme that is only being previewed.
        if self.input_mode == InputMode::Editing || !matches!(self.active_modal, ActiveModal::None)
        {
            return;
        }
        if self.config_dirty {
            if let Some(mutation_time) = self.last_config_mutation {
                if mutation_time.elapsed() >= Duration::from_millis(400) {
                    self.save_config();
                }
            }
        }
    }

    pub fn check_action_state_expiration(&mut self) {
        let now = Instant::now();
        match &self.action_state {
            ActionState::Success { completed_at, .. } => {
                if now.duration_since(*completed_at) >= Duration::from_secs(3) {
                    self.action_state = ActionState::Idle;
                }
            }
            ActionState::Warning { completed_at, .. } => {
                if now.duration_since(*completed_at) >= Duration::from_secs(6) {
                    self.action_state = ActionState::Idle;
                }
            }
            ActionState::Error { completed_at, .. } => {
                if now.duration_since(*completed_at) >= Duration::from_secs(6) {
                    self.action_state = ActionState::Idle;
                }
            }
            ActionState::Pending {
                command_id,
                started_at,
                action,
                description,
            } => {
                // The worker reports the end of a wait itself.
                let limit = if description == WAITING_FOR_DISPLAY {
                    Duration::from_secs(75)
                } else {
                    Duration::from_secs(8)
                };
                if now.duration_since(*started_at) >= limit {
                    let timed_out_action = *action;
                    if timed_out_action == ActionKind::SaveConfig {
                        tracing::warn!(
                            command_id = *command_id,
                            category = ?ErrorCategory::Timeout,
                            "daemon_reload_failed"
                        );
                        tracing::warn!(
                            command_id = *command_id,
                            category = ?ErrorCategory::Timeout,
                            "config_saved_daemon_unsynced"
                        );
                        self.action_state = ActionState::Warning {
                            action: timed_out_action,
                            category: ErrorCategory::Timeout,
                            message: String::from(tr("Saved — daemon did not respond")),
                            completed_at: now,
                        };
                    } else {
                        if timed_out_action == ActionKind::SetCloudDimming {
                            self.rollback_cloud_dimming();
                        }
                        self.action_state = ActionState::Error {
                            action: timed_out_action,
                            category: ErrorCategory::Timeout,
                            message: crate::tr_format!(
                                "{}: daemon did not respond (timeout)",
                                timed_out_action.label()
                            ),
                            completed_at: now,
                        };
                    }
                }
            }
            ActionState::Idle => {}
        }
    }

    /// Quits, saving a pending edit first. An edit that cannot be saved is
    /// reported once; asking again quits without it.
    pub(crate) fn request_quit(&mut self) {
        if self.reload_waiting && !self.quit_refused {
            self.quit_refused = true;
            self.action_state = ActionState::Warning {
                action: ActionKind::SaveConfig,
                category: ErrorCategory::Busy,
                message: String::from(tr("Daemon not told yet · quit again to leave")),
                completed_at: Instant::now(),
            };
            return;
        }
        if !self.config_dirty || self.quit_refused || self.save_config() {
            self.should_quit = true;
            return;
        }
        self.quit_refused = true;
        if let ActionState::Error { message, .. } = &mut self.action_state {
            message.push_str(tr(" · quit again to discard"));
        }
    }

    /// Picks up changes made by the widget, the CLI or an editor while the
    /// view is idle. Unsaved and half-typed values are never replaced.
    pub(crate) fn reload_config_if_changed(&mut self) {
        if self.config_dirty
            || self.input_mode == InputMode::Editing
            || !matches!(self.active_modal, ActiveModal::None)
            || self.config_checked_at.elapsed() < Duration::from_secs(1)
        {
            return;
        }
        self.config_checked_at = Instant::now();
        let Some(path) = self.config_source.clone() else {
            return;
        };
        let stamp = config_stamp(&path);
        if stamp == self.config_stamp {
            return;
        }
        self.config_stamp = stamp;
        match app_config::load_from_path(&path) {
            Ok(report) => self.adopt_saved_config(report.config),
            Err(error) => self.config_error = Some(error.to_string()),
        }
    }

    /// The unsaved edit, in a form another thread can write.
    pub(crate) fn pending_save(&self) -> Option<PendingSave> {
        if !self.config_dirty || self.form.validate_values(&self.config).is_err() {
            return None;
        }
        let mut candidate = self.config.clone();
        self.form.apply_to_config(&mut candidate);
        Some(PendingSave {
            saved: self.saved_config.clone(),
            candidate,
            path: self.save_path().ok()?,
        })
    }

    fn save_path(&self) -> Result<std::path::PathBuf, ConfigError> {
        match &self.config_save_path {
            Some(path) => Ok(path.clone()),
            None => crate::paths::config_file().map_err(ConfigError::from),
        }
    }

    pub fn save_config(&mut self) -> bool {
        if let Err(error) = self.form.validate_values(&self.config) {
            tracing::warn!(error = %error, "validation_failed");
            self.config_error = Some(error.clone());
            self.config_dirty = true;
            self.last_config_mutation = None;
            self.action_state = ActionState::Error {
                action: ActionKind::SaveConfig,
                category: ErrorCategory::Validation,
                message: crate::tr_format!("Invalid value: {error}"),
                completed_at: Instant::now(),
            };
            return false;
        }

        let mut candidate = self.config.clone();
        self.form.apply_to_config(&mut candidate);

        self.commit_config(&candidate, String::from(tr("Saving configuration…")))
    }

    pub(crate) fn commit_config(&mut self, candidate: &Config, description: String) -> bool {
        tracing::info!("config_write_started");
        let path = self.save_path();
        // Only the edited keys are written, onto the file as it is now.
        let saved = path.as_ref().map_or_else(
            |error| Err(error.to_string()),
            |path| {
                app_config::save_changes_to_path(&self.saved_config, candidate, path)
                    .map_err(|error| error.to_string())
            },
        );
        match saved {
            Ok(on_disk) => {
                tracing::info!("config_write_succeeded");
                self.adopt_saved_config(on_disk);
                self.config_stamp = self.config_source.as_deref().and_then(config_stamp);
                let command_id = self.send_command(ActionKind::SaveConfig, Request::ReloadConfig);
                tracing::info!(command_id, "daemon_reload_requested");
                self.action_state = ActionState::Pending {
                    command_id,
                    action: ActionKind::SaveConfig,
                    description,
                    started_at: Instant::now(),
                };
                true
            }
            Err(error) => {
                tracing::error!(error = %error, "config_write_failed");
                // A file that does not load cannot be fixed from here, so it
                // must not block leaving the view or quitting.
                let unreadable = path.is_ok_and(|path| app_config::load_from_path(&path).is_err());
                let (shown, message) = if unreadable {
                    (
                        crate::tr_format!("Not saved, fix config.toml first: {error}"),
                        String::from(tr("Not saved: config.toml cannot be read, fix it first")),
                    )
                } else {
                    (error.clone(), crate::tr_format!("Save failed: {error}"))
                };
                self.config_error = Some(shown);
                self.last_config_mutation = None;
                self.config_dirty = !unreadable;
                self.action_state = ActionState::Error {
                    action: ActionKind::SaveConfig,
                    category: ErrorCategory::ConfigWrite,
                    message,
                    completed_at: Instant::now(),
                };
                false
            }
        }
    }

    fn adopt_saved_config(&mut self, on_disk: Config) {
        let previous_center = GlobeCenter::new(
            self.config.location.longitude,
            self.config.location.latitude,
        );
        let next_center = GlobeCenter::new(on_disk.location.longitude, on_disk.location.latitude);
        if (previous_center.lon_deg - next_center.lon_deg).abs() > 1e-9
            || (previous_center.lat_deg - next_center.lat_deg).abs() > 1e-9
        {
            self.motion.trigger(
                crate::tui::motion::TransientKind::GlobeRotation {
                    from_lon: previous_center.lon_deg,
                    from_lat: previous_center.lat_deg,
                    to_lon: next_center.lon_deg,
                    to_lat: next_center.lat_deg,
                },
                Instant::now(),
                rotation_duration(previous_center, next_center),
            );
        }
        self.saved_config = on_disk.clone();
        self.config = on_disk;
        self.timezone_cache = location_timezone(&self.config);
        self.motion.level = self.config.tui.effects;
        self.config_error = None;
        self.config_dirty = false;
        self.last_config_mutation = None;

        self.form.refresh_from_config(&self.config);
        self.request_preview_refresh();
        self.clamp_monitor_selection();
    }

    pub fn suspend_writes(&mut self) {
        if self.in_flight(ActionKind::Suspend) {
            return;
        }

        match self.form.suspend_duration_minutes() {
            Ok(minutes) => {
                let desc = match minutes {
                    Some(m) => crate::tr_format!("Suspending writes for {m}m…"),
                    None => String::from(tr("Suspending writes until resume…")),
                };
                let command_id =
                    self.send_command(ActionKind::Suspend, Request::Suspend { minutes });
                self.action_state = ActionState::Pending {
                    command_id,
                    action: ActionKind::Suspend,
                    description: desc,
                    started_at: Instant::now(),
                };
            }
            Err(error) => {
                self.action_state = ActionState::Error {
                    action: ActionKind::Suspend,
                    category: ErrorCategory::Validation,
                    message: crate::tr_format!("Invalid value: {error}"),
                    completed_at: Instant::now(),
                };
            }
        }
    }

    pub fn resume_writes(&mut self) {
        if self.in_flight(ActionKind::Resume) {
            return;
        }

        let command_id = self.send_command(ActionKind::Resume, Request::Resume);
        self.action_state = ActionState::Pending {
            command_id,
            action: ActionKind::Resume,
            description: String::from(tr("Resuming daemon writes…")),
            started_at: Instant::now(),
        };
    }

    /// Whether the selected display is saved but not connected.
    pub(crate) fn can_forget(&self, logical_id: &str) -> bool {
        self.status.as_ref().is_some_and(|status| {
            status
                .monitors
                .iter()
                .any(|monitor| monitor.logical_id == logical_id && monitor.connected == Some(false))
        })
    }

    pub(crate) fn ask_to_forget(&mut self) {
        if let Some(id) = self.selected_monitor_logical_id().map(str::to_owned) {
            if self.can_forget(&id) {
                self.active_modal = ActiveModal::Forget(id);
            }
        }
    }

    pub(crate) fn forget_display(&mut self, monitor_id: String) {
        if self.in_flight(ActionKind::Forget) {
            return;
        }
        let command_id = self.send_command(ActionKind::Forget, Request::Forget { monitor_id });
        self.action_state = ActionState::Pending {
            command_id,
            action: ActionKind::Forget,
            description: String::from(tr("Forgetting the display…")),
            started_at: Instant::now(),
        };
    }

    pub fn retry_weather(&mut self) {
        if self.in_flight(ActionKind::RefreshWeather) {
            return;
        }

        let command_id = self.send_command(ActionKind::RefreshWeather, Request::RefreshWeather);
        self.action_state = ActionState::Pending {
            command_id,
            action: ActionKind::RefreshWeather,
            description: String::from(tr("Refreshing weather…")),
            started_at: Instant::now(),
        };
    }

    pub fn commit_cloud_dimming_value(&mut self, percent: u8) -> bool {
        if percent > 50 {
            self.action_state = ActionState::Error {
                action: ActionKind::SetCloudDimming,
                category: ErrorCategory::Validation,
                message: String::from(tr("Cloud dimming must be between 0 and 50%")),
                completed_at: Instant::now(),
            };
            return false;
        }

        // With a change still unanswered, the rollback target stays the value
        // the daemon last had.
        let previous = self.pending_cloud_dimming.map_or_else(
            || self.config.weather.cloud_dimming_percent(),
            |(_, previous)| previous,
        );
        if self.daemon_connection == DaemonConnection::Connected
            && self
                .status
                .as_ref()
                .is_some_and(|status| status.daemon_alive)
        {
            let _ = self.config.weather.set_cloud_dimming_percent(percent);
            // The daemon writes this one; other unsaved edits stay pending.
            let _ = self.saved_config.weather.set_cloud_dimming_percent(percent);
            let command_id = self.send_command(
                ActionKind::SetCloudDimming,
                Request::SetCloudDimming { percent },
            );
            self.pending_cloud_dimming = Some((command_id, previous));
            self.action_state = ActionState::Pending {
                command_id,
                action: ActionKind::SetCloudDimming,
                description: crate::tr_format!("Setting cloud dimming to {percent}%…"),
                started_at: Instant::now(),
            };
            true
        } else {
            self.save_config()
        }
    }

    pub(crate) fn rollback_cloud_dimming(&mut self) {
        if let Some((_, previous)) = self.pending_cloud_dimming.take() {
            let _ = self.config.weather.set_cloud_dimming_percent(previous);
            let _ = self
                .saved_config
                .weather
                .set_cloud_dimming_percent(previous);
            self.form.cloud_dimming_input =
                tui_input::Input::default().with_value(previous.to_string());
        }
    }
}

/// An edit not yet on disk. Only the Unix hangup guard holds one.
#[cfg_attr(not(unix), allow(dead_code))]
pub(crate) struct PendingSave {
    saved: Config,
    candidate: Config,
    path: std::path::PathBuf,
}

#[cfg_attr(not(unix), allow(dead_code))]
impl PendingSave {
    pub(crate) fn write(&self) {
        if let Err(error) =
            app_config::save_changes_to_path(&self.saved, &self.candidate, &self.path)
        {
            tracing::error!(error = %error, "config_write_failed");
        }
    }
}

/// What tells a rewritten configuration file from the one last read.
pub(super) fn config_stamp(path: &std::path::Path) -> Option<(std::time::SystemTime, u64)> {
    let metadata = std::fs::metadata(path).ok()?;
    Some((metadata.modified().ok()?, metadata.len()))
}

/// The zone the clock and schedule are shown in: the configured one, or the
/// estimate the daemon also uses while no location is set.
pub(super) fn location_timezone(config: &Config) -> Option<tz::TimeZone> {
    crate::timezone::resolve_timezone(&config.location.effective().0.timezone)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use crate::config as app_config;
    use crate::tui::model::{ActionKind, ActionState, ErrorCategory};
    use crate::tui::update::{self, Message};
    use crate::tui::worker::IpcEvent;
    use crate::tui::Model;

    #[test]
    fn test_validation_error_does_not_invoke_ipc() {
        let mut model = Model::new();

        // Type invalid zero duration into suspend input
        model.form.suspend_minutes_input = tui_input::Input::new(String::from("0"));

        model.suspend_writes();

        // Action state reflects validation error
        assert!(matches!(
            model.action_state,
            ActionState::Error {
                action: ActionKind::Suspend,
                category: ErrorCategory::Validation,
                ..
            }
        ));
    }

    #[test]
    fn test_duplicate_command_suppression() {
        let mut model = Model::new();

        // First suspend sets Pending
        model.suspend_writes();
        assert!(matches!(
            model.action_state,
            ActionState::Pending {
                action: ActionKind::Suspend,
                ..
            }
        ));

        let initial_pending_time = match &model.action_state {
            ActionState::Pending { started_at, .. } => *started_at,
            _ => unreachable!(),
        };

        // Second suspend is suppressed
        model.suspend_writes();
        let second_pending_time = match &model.action_state {
            ActionState::Pending { started_at, .. } => *started_at,
            _ => unreachable!(),
        };

        assert_eq!(initial_pending_time, second_pending_time);
    }

    #[test]
    fn test_action_state_expiration() {
        let mut model = Model::new();

        // Success expires after 3 seconds
        model.action_state = ActionState::Success {
            action: ActionKind::Suspend,
            message: String::from("Done"),
            completed_at: Instant::now().checked_sub(Duration::from_secs(4)).unwrap(),
        };
        model.check_action_state_expiration();
        assert_eq!(model.action_state, ActionState::Idle);

        // Warning expires after 6 seconds
        model.action_state = ActionState::Warning {
            action: ActionKind::SaveConfig,
            category: ErrorCategory::DaemonUnavailable,
            message: String::from("Saved to disk — daemon offline"),
            completed_at: Instant::now().checked_sub(Duration::from_secs(7)).unwrap(),
        };
        model.check_action_state_expiration();
        assert_eq!(model.action_state, ActionState::Idle);

        // Error expires after 6 seconds
        model.action_state = ActionState::Error {
            action: ActionKind::Suspend,
            category: ErrorCategory::Transport,
            message: String::from("failed"),
            completed_at: Instant::now().checked_sub(Duration::from_secs(7)).unwrap(),
        };
        model.check_action_state_expiration();
        assert_eq!(model.action_state, ActionState::Idle);

        // Pending times out after 8 seconds
        model.action_state = ActionState::Pending {
            command_id: 1,
            action: ActionKind::Suspend,
            description: String::from("Waiting"),
            started_at: Instant::now().checked_sub(Duration::from_secs(9)).unwrap(),
        };
        model.check_action_state_expiration();
        assert!(matches!(
            model.action_state,
            ActionState::Error {
                action: ActionKind::Suspend,
                category: ErrorCategory::Timeout,
                ..
            }
        ));
    }

    #[test]
    fn test_save_config_validation_failure_surfaces_error_without_claiming_success() {
        let mut model = Model::new();
        model.config_dirty = true;

        // Invalid FPS (out of range 1..=120)
        model.form.fps_input = tui_input::Input::new(String::from("9999"));
        let saved = model.save_config();
        assert!(!saved);
        assert!(matches!(
            model.action_state,
            ActionState::Error {
                action: ActionKind::SaveConfig,
                category: ErrorCategory::Validation,
                ..
            }
        ));

        // Must not claim success or clear dirty flag
        assert!(model.config_dirty);
    }

    #[test]
    fn test_save_config_full_success_flow() {
        let mut model = Model::new();
        model.config_dirty = true;

        // Trigger save
        let saved = model.save_config();
        assert!(saved);
        assert!(!model.config_dirty);

        let ActionState::Pending {
            command_id,
            action: ActionKind::SaveConfig,
            ..
        } = model.action_state
        else {
            panic!("expected pending save_config");
        };

        // Daemon acknowledges reload
        update::update(
            &mut model,
            Message::Ipc(IpcEvent::CommandSucceeded {
                command_id,
                action: ActionKind::SaveConfig,
                message: String::from("reloaded config"),
            }),
        );

        match &model.action_state {
            ActionState::Success { message, .. } => {
                assert_eq!(message, "Settings saved and applied");
            }
            _ => panic!("expected Success action_state"),
        }
    }

    #[test]
    fn test_save_config_persisted_but_timeout_yields_warning() {
        let mut model = Model::new();
        let command_id =
            model.send_command(ActionKind::SaveConfig, crate::ipc::Request::ReloadConfig);

        model.action_state = ActionState::Pending {
            command_id,
            action: ActionKind::SaveConfig,
            description: String::from("Saving configuration…"),
            started_at: Instant::now().checked_sub(Duration::from_secs(9)).unwrap(),
        };

        model.check_action_state_expiration();

        // Must be Warning because config is already saved on disk
        match &model.action_state {
            ActionState::Warning {
                action,
                category,
                message,
                ..
            } => {
                assert_eq!(*action, ActionKind::SaveConfig);
                assert_eq!(*category, ErrorCategory::Timeout);
                assert_eq!(message, "Saved — daemon did not respond");
            }
            _ => panic!("expected Warning state for save_config timeout"),
        }
    }

    /// A model loaded from, and saving to, a file holding `raw`.
    fn model_on_file(raw: &str) -> (Model, std::path::PathBuf, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, raw).unwrap();
        let mut environment = crate::tui::app::environment::ModelEnvironment::isolated();
        environment.config_source = Some(path.clone());
        environment.config_save_path = Some(path.clone());
        (Model::with_environment(environment), path, dir)
    }

    #[test]
    fn test_save_keeps_comments_and_changes_made_outside_the_tui() {
        let raw = "# mine\n[tui]\nfps = 8 # calm\n\n[weather]\nmin_multiplier = 0.75\n";
        let (mut model, path, _dir) = model_on_file(raw);
        // The widget changes cloud dimming while the TUI is open.
        std::fs::write(&path, raw.replace("0.75", "0.6")).unwrap();

        model.form.fps_input = tui_input::Input::new(String::from("30"));
        assert!(model.save_config());

        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            text,
            raw.replace("0.75", "0.6").replace("fps = 8", "fps = 30")
        );
        assert_eq!(model.config.weather.cloud_dimming_percent(), 40);
        assert_eq!(model.form.cloud_dimming_input.value(), "40");
    }

    #[test]
    fn test_save_refuses_a_file_it_could_not_read_without_trapping_the_user() {
        let typo = "[tui]\nfps = \"eight\n";
        let (mut model, path, _dir) = model_on_file(typo);
        assert!(model.config_error.is_some());
        model.form.fps_input = tui_input::Input::new(String::from("30"));
        model.config_dirty = true;

        assert!(!model.save_config());

        assert_eq!(std::fs::read_to_string(&path).unwrap(), typo);
        assert!(!model.config_dirty, "leaving the view must stay possible");
        let error = model.config_error.clone().unwrap();
        assert!(
            error.starts_with("Not saved, fix config.toml first"),
            "{error}"
        );
        assert!(matches!(
            model.action_state,
            ActionState::Error {
                action: ActionKind::SaveConfig,
                category: ErrorCategory::ConfigWrite,
                ..
            }
        ));

        // Once the file is fixed the pending edit saves.
        std::fs::write(&path, "[tui]\nfps = 8\n").unwrap();
        assert!(model.save_config());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "[tui]\nfps = 30\n");
    }

    #[test]
    fn test_save_without_an_edit_leaves_the_file_byte_for_byte() {
        let raw = format!(
            "{}\n[[monitors]]\nlogical_id = \"panel\"\nbackend = \"backlight\"\n\
             sysfs_path = \"/sys/class/backlight/x\"\ntransition_gamma = 0.625\n",
            app_config::DEFAULT_CONFIG_TEMPLATE
                .replace("min_multiplier = 0.75", "min_multiplier = 0.57")
        );
        let (mut model, path, _dir) = model_on_file(&raw);

        assert!(model.save_config());

        assert_eq!(std::fs::read_to_string(&path).unwrap(), raw);
        assert!(model.config.daemon.desktop_idle_sync);
    }

    #[test]
    fn test_manual_hold_row_saves_and_rejects_out_of_range_minutes() {
        let (mut model, path, _dir) = model_on_file("# mine\n");

        model.form.manual_hold_minutes_input = tui_input::Input::new(String::from("1441"));
        assert!(!model.save_config());

        model.form.manual_hold_minutes_input = tui_input::Input::new(String::from("90"));
        assert!(model.save_config());
        assert_eq!(model.config.daemon.external_change_hold_minutes, 90);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("external_change_hold_minutes = 90"), "{text}");
    }
}
