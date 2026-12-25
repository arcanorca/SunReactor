//! A new display must just work: the daemon adds every display it has never
//! seen and discovery proves safe, through the same transaction as
//! `sunreactorctl discover --apply`.
//!
//! The rule that protects a user's choices: a display seen before and not in
//! the config was removed by the user and stays out (see `known`). On the
//! first run, while display access is incomplete, everything found is adopted
//! until the user touches the list (`first_run.done` in the state file).

use super::capabilities::{ACCESS_RETRY_INTERVAL, UNCONFIGURED_RETRY_INTERVAL};
use super::known::{self, Standing};
use super::orchestrator::DaemonRuntime;
use crate::config;
use crate::discovery::DiscoveryReport;
use crate::ipc::ProblemCode;
use crate::state::{FirstRun, SeenDisplay};

impl DaemonRuntime {
    fn configured_ids(&self) -> Vec<String> {
        self.config
            .monitors
            .iter()
            .map(|monitor| monitor.logical_id.clone())
            .collect()
    }

    /// Records that the monitor list is the user's once it no longer is what
    /// the daemon left there. Call after a config reload and on each
    /// observation (the first one covers startup).
    pub(super) fn note_configured_monitors(&mut self) {
        // An unusable file says nothing about the user's monitor list.
        if matches!(self.config_problem, Some(config::LoadProblem::File(_))) {
            return;
        }
        let ids = self.configured_ids();
        match &mut self.state.first_run {
            None if ids.is_empty() => {}
            None => {
                self.state.first_run = Some(FirstRun {
                    adopted: Vec::new(),
                    done: true,
                });
            }
            Some(first_run) => first_run.done |= first_run.adopted != ids,
        }
        if let Err(error) = self.persist_state_if_changed() {
            tracing::warn!(error = %error, "first_run_state_not_saved");
        }
    }

    fn adoption_open(&self) -> bool {
        self.state
            .first_run
            .as_ref()
            .map_or(self.config.monitors.is_empty(), |first_run| !first_run.done)
    }

    /// Takes a display that is not connected out of the config and out of
    /// everything remembered about it, so that it is new if it returns.
    pub(super) fn forget_monitor(&mut self, logical_id: &str) -> Result<String, String> {
        let Some(monitor) = self
            .config
            .monitors
            .iter()
            .find(|monitor| monitor.logical_id == logical_id)
            .cloned()
        else {
            return Err(format!("no saved display `{logical_id}`"));
        };
        if self.config_problem.is_some() {
            return Err(String::from("fix config.toml first; nothing was changed"));
        }
        let connected = crate::apply::connection(&monitor);
        if connected == Some(true)
            || connected.is_none() && self.present_monitors().iter().any(|id| id == logical_id)
        {
            return Err(format!(
                "`{logical_id}` is connected now and would come straight back; \
                 set enabled = false in its entry instead"
            ));
        }
        let path = self.config.path.clone();
        config::remove_monitor_transaction(&path, logical_id, || {
            self.reload_config_with(|| config::load_from_path(&path))
                .map_err(|error| error.to_string())
        })
        .map_err(|error| error.to_string())?;
        if let Some(seen) = self.state.seen.as_mut() {
            seen.retain(|known| !known::is_memory_of(known, &monitor));
        }
        self.state.monitors.remove(logical_id);
        if let Some(manual) = self.state.manual_override.as_mut() {
            manual.monitors.remove(logical_id);
        }
        self.external_holds.remove(logical_id);
        self.state.external_holds.remove(logical_id);
        self.silent_since.remove(logical_id);
        self.persist_state_if_changed()
            .map_err(|error| error.to_string())?;
        tracing::info!(logical_id, "display_forgotten");
        Ok(format!("forgot `{logical_id}`"))
    }

    /// Adopts what a published observation found and sets the retry cadence.
    pub(super) fn finish_observation(&mut self, report: &DiscoveryReport) {
        self.note_configured_monitors();
        // Never write into a file that is waiting for the user to fix it.
        if self.config_problem.is_none() {
            self.take_in_displays(report);
        }
        let blocked = matches!(
            report.ddc_problem,
            Some(
                ProblemCode::I2cPermissionDenied
                    | ProblemCode::I2cDevMissing
                    | ProblemCode::DdcutilMissing
            )
        );
        let retry = if blocked && (self.adoption_open() || self.has_ddc_monitor()) {
            Some(ACCESS_RETRY_INTERVAL)
        } else {
            self.config
                .monitors
                .is_empty()
                .then_some(UNCONFIGURED_RETRY_INTERVAL)
                .filter(|_| self.adoption_open())
        };
        self.note_worked(&self.present_monitors());
        self.track_silence();
        if let Err(error) = self.persist_state_if_changed() {
            tracing::warn!(error = %error, "display_state_not_saved");
        }
        let missing = self.missing_monitors();
        let again = self
            .capability_refresh
            .note_missing(&missing, super::clock::instant_now());
        // A blocked machine has its own retry, and no display to wait for.
        let again = again.filter(|_| !blocked);
        self.capability_refresh
            .set_retry([retry, again].into_iter().flatten().min());
    }

    fn has_ddc_monitor(&self) -> bool {
        self.config
            .monitors
            .iter()
            .any(|monitor| monitor.backend == crate::backends::BackendKind::Ddc)
    }

    /// Adds the displays nobody has seen yet and remembers what is known.
    fn take_in_displays(&mut self, report: &DiscoveryReport) {
        let open = self.adoption_open();
        if self.state.seen.is_none() && !open {
            // An update starts keeping track: what is there now is not new.
            if !report.ddc_observation_complete {
                return;
            }
            self.remember(known::everything(report));
        } else if open || report.ddc_observation_complete {
            self.adopt_displays(report, open);
        }
        let configured: Vec<_> = self.config.monitors.iter().map(SeenDisplay::of).collect();
        self.remember(configured);
    }

    fn remember(&mut self, displays: Vec<SeenDisplay>) {
        let seen = self.state.seen.get_or_insert_with(Vec::new);
        for display in displays {
            if !seen.contains(&display) {
                seen.push(display);
            }
        }
    }

    fn adopt_displays(&mut self, report: &DiscoveryReport, first_run: bool) {
        let found = known::candidates(report);
        let standings = known::standings(
            &found,
            &self.config.monitors,
            self.state.seen.as_deref().unwrap_or_default(),
        );
        if !standings.contains(&Standing::New) {
            return;
        }
        let path = self.config.path.clone();
        let new = |index: usize| standings.get(index) == Some(&Standing::New);
        let result = config::apply_selected_transaction(&path, report, new, || {
            self.reload_config_with(|| config::load_from_path(&path))
                .map_err(|error| error.to_string())
        });
        let added = match result {
            Ok(result) => result.added_monitor_ids,
            Err(error) => {
                tracing::warn!(error = %error, "first_run_adoption_failed");
                return;
            }
        };
        let ids = self.configured_ids();
        if first_run && !ids.is_empty() {
            // Complete observation: nothing is hidden, so this was the one time.
            self.state.first_run = Some(FirstRun {
                adopted: ids,
                done: report.ddc_observation_complete,
            });
        }
        if !added.is_empty() {
            tracing::info!(
                monitors = %added.join(","),
                config = %path.display(),
                "display_added"
            );
            self.mark_pending_apply(true, false);
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use crate::config::{self, DEFAULT_CONFIG_TEMPLATE};
    use crate::discovery::DiscoveryReport;
    use crate::runtime::orchestrator::DaemonRuntime;

    fn runtime(dir: &std::path::Path) -> DaemonRuntime {
        let config = config::load_from_path(&dir.join("config.toml")).expect("config");
        DaemonRuntime::bootstrap_with_paths(
            config,
            dir.join("state.json"),
            dir.join("control.sock"),
        )
        .expect("bootstrap")
    }

    /// One viable display per serial; `complete` false means access is limited.
    fn report(serials: &[&str], complete: bool) -> DiscoveryReport {
        let mut report = crate::discovery::discover_with_runner(
            &crate::backends::testutil::FakeRunner::new(),
            std::path::Path::new("/nonexistent"),
        );
        report.ddc_observation_complete = complete;
        report.ddc_problem = (!complete).then_some(crate::ipc::ProblemCode::I2cPermissionDenied);
        report.config_snippet = serials
            .iter()
            .map(|serial| {
                format!(
                    "[[monitors]]\nlogical_id = \"m-{serial}\"\nbackend = \"ddc\"\n\
                     serial = \"{serial}\"\n"
                )
            })
            .collect::<Vec<_>>()
            .concat();
        report
    }

    fn edit_config(runtime: &mut DaemonRuntime, text: &str) {
        let path = runtime.config.path.clone();
        std::fs::write(&path, text).expect("edit");
        runtime
            .reload_config_with(|| config::load_from_path(&path))
            .expect("reload");
    }

    fn ids(runtime: &DaemonRuntime) -> Vec<String> {
        runtime.configured_ids()
    }

    #[test]
    fn missing_config_adopts_and_removed_monitors_stay_removed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut daemon = runtime(dir.path());
        daemon.finish_observation(&report(&["A"], true));
        assert_eq!(ids(&daemon), ["m-A"]);

        // The user removes everything; neither now nor after a restart.
        edit_config(&mut daemon, DEFAULT_CONFIG_TEMPLATE);
        daemon.finish_observation(&report(&["A"], true));
        assert!(ids(&daemon).is_empty());
        drop(daemon);
        let mut restarted = runtime(dir.path());
        restarted.finish_observation(&report(&["A"], true));
        assert!(ids(&restarted).is_empty());
    }

    #[test]
    fn limited_access_keeps_adopting_until_the_user_edits_the_list() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut daemon = runtime(dir.path());
        daemon.finish_observation(&report(&["A"], false));
        daemon.finish_observation(&report(&["A", "B"], false));
        assert_eq!(ids(&daemon), ["m-A", "m-B"]);

        let text = std::fs::read_to_string(&daemon.config.path).expect("read");
        let first_only = &text[..text.rfind("[[monitors]]").expect("second block")];
        edit_config(&mut daemon, first_only);
        daemon.finish_observation(&report(&["A", "B"], false));
        assert_eq!(ids(&daemon), ["m-A"]);
    }

    #[test]
    fn a_hand_written_list_is_never_extended_even_when_disabled() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(
            dir.path().join("config.toml"),
            "[[monitors]]\nlogical_id = \"off\"\nbackend = \"ddc\"\nenabled = false\n\
             serial = \"Z\"\n",
        )
        .expect("config");
        let mut daemon = runtime(dir.path());
        daemon.finish_observation(&report(&["A"], true));
        assert_eq!(ids(&daemon), ["off"]);
    }

    /// How long after a failed or empty observation the next one is due.
    fn retry(daemon: &mut DaemonRuntime, report: &DiscoveryReport) -> u64 {
        let started = std::time::Instant::now();
        daemon.capability_refresh.note_started(started);
        daemon.finish_observation(report);
        daemon
            .capability_refresh
            .next_due(true)
            .map_or(0, |at| (at - started).as_secs())
    }

    #[test]
    fn a_blocked_machine_is_looked_at_again_soon_only_while_that_can_help() {
        let safety_net = 30 * 60;
        let hand_written = |backend: &str, selector: &str| {
            let dir = tempfile::tempdir().expect("tempdir");
            std::fs::write(
                dir.path().join("config.toml"),
                format!("[[monitors]]\nlogical_id = \"m\"\nbackend = \"{backend}\"\n{selector}\n"),
            )
            .expect("config");
            let daemon = runtime(dir.path());
            (dir, daemon)
        };

        let (_dir, mut ddc) = hand_written("ddc", "serial = \"Z\"");
        assert_eq!(retry(&mut ddc, &report(&[], false)), 30);
        assert_eq!(retry(&mut ddc, &report(&[], true)), safety_net);
        let (_dir, mut panel) =
            hand_written("backlight", "sysfs_path = \"/sys/class/backlight/x\"");
        assert_eq!(retry(&mut panel, &report(&[], false)), safety_net);

        // Nothing configured yet: retry while adoption can still happen.
        let dir = tempfile::tempdir().expect("tempdir");
        let mut fresh = runtime(dir.path());
        assert_eq!(retry(&mut fresh, &report(&[], false)), 30);
        assert_eq!(retry(&mut fresh, &report(&[], true)), 5 * 60);
        assert_eq!(retry(&mut fresh, &report(&["A"], true)), safety_net);
        assert!(
            fresh.has_pending_apply(),
            "the adopted display is set at once"
        );
    }

    /// A display as discovery reports it, with the entry it would add.
    fn found(displays: &[(&str, &str, &str)]) -> DiscoveryReport {
        let mut report = report(&[], true);
        report.config_snippet = displays
            .iter()
            .enumerate()
            .map(|(index, (model, serial, connector))| {
                let serial = if serial.is_empty() {
                    String::new()
                } else {
                    format!("serial = \"{serial}\"\n")
                };
                format!(
                    "[[monitors]]\nlogical_id = \"{model}-{index}\"\nbackend = \"ddc\"\n\
                     model = \"{model}\"\nconnector = \"{connector}\"\n{serial}"
                )
            })
            .collect::<Vec<_>>()
            .concat();
        report
    }

    fn remove_all(runtime: &mut DaemonRuntime) {
        edit_config(runtime, DEFAULT_CONFIG_TEMPLATE);
    }

    #[test]
    fn a_new_display_is_added_and_a_removed_one_stays_out() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut daemon = runtime(dir.path());
        daemon.finish_observation(&found(&[("Mi", "1", "card1-DP-1")]));
        daemon.finish_observation(&found(&[
            ("Mi", "1", "card1-DP-1"),
            ("LEN", "2", "card1-DP-2"),
        ]));
        assert_eq!(ids(&daemon), ["Mi-0", "LEN-1"]);

        remove_all(&mut daemon);
        let both = found(&[("Mi", "1", "card1-DP-1"), ("LEN", "2", "card1-DP-2")]);
        daemon.finish_observation(&both);
        assert!(ids(&daemon).is_empty(), "removed stays removed");
        // Behind a dock it is on another connector: still the removed one.
        daemon.finish_observation(&found(&[("Mi", "1", "card1-DP-5")]));
        assert!(ids(&daemon).is_empty());
        daemon.finish_observation(&found(&[("DELL", "3", "card1-DP-1")]));
        assert_eq!(ids(&daemon), ["DELL-0"], "another one in its place is new");
    }

    #[test]
    fn without_a_serial_a_moved_display_is_not_guessed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut daemon = runtime(dir.path());
        daemon.finish_observation(&found(&[("Twin", "", "card1-DP-1")]));
        let moved = found(&[("Twin", "", "card1-DP-3")]);
        daemon.finish_observation(&moved);
        assert_eq!(ids(&daemon), ["Twin-0"]);
        let said = crate::runtime::known::describe(
            &moved,
            &daemon.config.monitors,
            daemon.state.seen.as_deref().unwrap_or_default(),
        );
        assert!(said.contains("not added"), "{said}");
        // Both at once: the one on the new connector is a second display.
        daemon.finish_observation(&found(&[
            ("Twin", "", "card1-DP-1"),
            ("Twin", "", "card1-DP-3"),
        ]));
        assert_eq!(ids(&daemon).len(), 2);
    }

    #[test]
    fn an_update_brings_no_removed_monitor_back() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut daemon = runtime(dir.path());
        daemon.finish_observation(&found(&[("Mi", "1", "card1-DP-1")]));
        // As a daemon that did not keep track left it: the list is the user's.
        daemon.state.seen = None;
        remove_all(&mut daemon);
        let old = found(&[("Mi", "1", "card1-DP-1"), ("LEN", "2", "card1-DP-2")]);
        let mut incomplete = old.clone();
        incomplete.ddc_observation_complete = false;
        daemon.finish_observation(&incomplete);
        daemon.finish_observation(&old);
        daemon.finish_observation(&old);
        assert!(ids(&daemon).is_empty());
        daemon.finish_observation(&found(&[("DELL", "3", "card1-DP-3")]));
        assert_eq!(ids(&daemon), ["DELL-0"]);
    }
}
