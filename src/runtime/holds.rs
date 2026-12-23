//! External holds: taken from the desktop's sliders, saved with the state and
//! restored after a restart.

use crate::apply;
use crate::runtime::orchestrator::{DaemonRuntime, RuntimeError};
use crate::state;

impl DaemonRuntime {
    pub(super) fn clear_external_holds(&mut self, monitor_id: Option<&str>) {
        if let Some(monitor_id) = monitor_id {
            self.external_holds.remove(monitor_id);
            self.fade_engine.active_fades.remove(monitor_id);
        } else {
            self.external_holds.clear();
            self.fade_engine.cancel_all();
        }
        let _ = self.persist_state_if_changed();
    }

    /// Takes over what the user changed with the desktop's own controls, then
    /// tells the desktop what was written to the hardware since.
    #[cfg(target_os = "linux")]
    pub fn follow_desktop(&mut self) {
        if let Some(link) = crate::backends::desktop::link() {
            self.follow_desktop_with(link, &crate::process::RealProcessRunner);
        }
    }

    #[cfg(target_os = "linux")]
    pub(super) fn follow_desktop_with<R: crate::process::ProcessRunner>(
        &mut self,
        link: &crate::backends::desktop::Link,
        runner: &R,
    ) {
        let changes = link.take_user_changes(runner, &self.config.monitors);
        self.adopt_desktop_changes(changes);
        // A fade is told once, when it is over.
        if self.fade_engine.is_fading() {
            return;
        }
        let now = state::current_epoch_s();
        // Once a hold moves on from what the desktop announced, the desktop no
        // longer has its value.
        self.desktop_holds.retain(|logical_id, percent| {
            self.external_holds
                .get(logical_id)
                .is_some_and(|hold| hold.observed_percent == *percent)
        });
        link.sync(runner, &self.config.monitors, |logical_id| {
            // Telling the desktop writes the monitor: not one that is off,
            // silent or still waking.
            if self.display_wait(logical_id).0.is_some() {
                return None;
            }
            // A held value is told as well, so what the desktop restores after
            // a wake is the user's choice.
            if let Some(hold) = self
                .external_holds
                .get(logical_id)
                .filter(|hold| hold.until_epoch_s > now)
            {
                // Told while it still proves itself, a dim would be written
                // back over the script's restore.
                if self
                    .settling
                    .as_ref()
                    .is_some_and(|settling| settling.proven(logical_id, *hold) != Some(*hold))
                {
                    return None;
                }
                return (!self.desktop_holds.contains_key(logical_id))
                    .then_some((hold.observed_percent, hold.since_epoch_s));
            }
            let monitor = self.state.monitor(logical_id)?;
            Some((
                monitor.last_applied_percent?,
                monitor.last_applied_at_epoch_s?,
            ))
        });
    }

    /// A brightness the user chose with the desktop's own controls is held at
    /// once, instead of waiting for a probe to notice it.
    #[cfg(any(target_os = "linux", test))]
    pub(super) fn adopt_desktop_changes(&mut self, changes: Vec<(String, u8)>) {
        let hold_seconds = self.max_hold_seconds();
        if changes.is_empty() || hold_seconds == 0 {
            return;
        }
        let now = state::current_epoch_s();
        for (logical_id, percent) in changes {
            // A display that is off or waking has no user in front of it: the
            // desktop restored something.
            if self.display_wait(&logical_id).0.is_some() {
                continue;
            }
            let current = self
                .external_holds
                .get(&logical_id)
                .map(|hold| hold.observed_percent)
                .or_else(|| {
                    self.state
                        .monitor(&logical_id)
                        .and_then(|monitor| monitor.last_applied_percent)
                });
            if current == Some(percent) {
                continue;
            }
            tracing::info!(
                logical_id = %logical_id,
                observed_percent = percent,
                "desktop_brightness_change; holding"
            );
            self.fade_engine.active_fades.remove(&logical_id);
            self.desktop_holds.insert(logical_id.clone(), percent);
            self.external_holds.insert(
                logical_id,
                apply::ExternalHold {
                    since_epoch_s: now,
                    until_epoch_s: now.saturating_add(hold_seconds),
                    observed_percent: percent,
                },
            );
        }
        let _ = self.persist_state_if_changed();
    }

    pub(super) fn max_hold_seconds(&self) -> u64 {
        u64::from(self.config.daemon.external_change_hold_minutes).saturating_mul(60)
    }

    /// Restores holds and the write-budget ledger saved by the previous
    /// process. Anything implausible (future timestamps, over-long holds,
    /// expired windows) is discarded. A restored hold keeps the monitor held,
    /// so the startup resync never "corrects" a person's manual choice.
    pub(super) fn restore_persisted_windows(&mut self) {
        let now = state::current_epoch_s();
        self.state
            .sanitize_restored_ledgers(now, crate::apply::types::WRITE_BUDGET_WINDOW_SECONDS);
        let restorable = self.state.restorable_holds(
            now,
            self.max_hold_seconds(),
            self.config
                .monitors
                .iter()
                .map(|monitor| monitor.logical_id.as_str()),
        );
        for (logical_id, hold) in restorable {
            tracing::info!(
                logical_id = %logical_id,
                until_epoch_s = hold.until_epoch_s,
                "external_hold_restored"
            );
            self.external_holds.insert(
                logical_id,
                apply::ExternalHold {
                    since_epoch_s: hold.since_epoch_s,
                    until_epoch_s: hold.until_epoch_s,
                    observed_percent: hold.observed_percent,
                },
            );
        }
        self.sync_holds_into_state();
    }

    pub(super) fn sync_holds_into_state(&mut self) {
        let now = state::current_epoch_s();
        self.state.external_holds = self
            .external_holds
            .iter()
            // A hold still proving itself is not saved: a restart would keep
            // it without ever judging it.
            .filter_map(|(id, hold)| match self.settling.as_ref() {
                Some(settling) => Some((id, settling.proven(id, *hold)?)),
                None => Some((id, *hold)),
            })
            .filter(|(_, hold)| hold.until_epoch_s > now)
            .map(|(id, hold)| {
                (
                    id.clone(),
                    state::PersistedHold {
                        since_epoch_s: hold.since_epoch_s,
                        until_epoch_s: hold.until_epoch_s,
                        observed_percent: hold.observed_percent,
                    },
                )
            })
            .collect();
    }

    pub(super) fn persist_state_if_changed(&mut self) -> Result<bool, RuntimeError> {
        self.sync_holds_into_state();
        let candidate = self.state.normalized_for_persistence();
        if candidate == self.persisted_state_snapshot {
            return Ok(false);
        }

        self.state.save_to_path(&self.state_path)?;
        self.persisted_state_snapshot = candidate;
        Ok(true)
    }
}
