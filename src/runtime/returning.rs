//! What the user finds changed when input returns, and whose doing it was.
//!
//! A person can use the monitor's own buttons while the computer sees no
//! input. So every monitor that could only have been changed by a person is
//! read once on return, and what stands a few seconds later is held:
//!
//! * brighter than left, on any monitor: nothing dims upwards;
//! * darker than left, on an external DDC monitor: KDE dims those in software
//!   only and GNOME has no DDC at all (`docs/DESKTOPS.md`). A script that dims
//!   them with `ddcutil` restores within the settling time.
//!
//! Never after a lock, blank or sleep, never for the panel after its lid was
//! closed, never for a monitor that stopped answering, and never for 0, 50 or
//! 100, which is what a monitor resets itself to. A monitor that cannot be
//! read on return from a lock, blank or sleep loses its baseline, so that the
//! next tick cannot take what it finds for the user's change either.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use crate::apply::{
    self, is_reset_shaped, ExternalHold, Presence, AWAY_RESTORE_SECONDS,
    EXTERNAL_CHANGE_THRESHOLD_PCT, QUANTIZATION_LEARN_MAX_DELTA_PCT,
};
use crate::backends::{BackendKind, ProcessRunner};
use crate::config::MonitorConfig;
use crate::runtime::orchestrator::DaemonRuntime;
use crate::runtime::wake::WakeReason;

/// A new idle watcher reports 30 seconds without input after its own start, so
/// an absence this close to the daemon's start may have begun before it.
const START_UNSURE: Duration = Duration::from_mins(1);

/// How long after input returns a desktop or script gets to undo what it did,
/// before a value found on return is taken for the user's.
const SETTLE: Duration = Duration::from_secs(10);

/// How long after the user's return corrections may fade.
const RETURN_FADE_WINDOW: Duration = Duration::from_mins(2);

/// One stretch without the user.
#[derive(Debug)]
pub(super) struct Absence {
    since: Instant,
    /// Something else had every display at some point (lock, blank, sleep):
    /// nothing seen after this absence was a person.
    pub(super) taken: bool,
    /// The lid was closed at some point, which takes only the built-in panel.
    pub(super) lid_closed: bool,
    /// Monitors that stopped answering: what they show now is their own doing.
    silent: BTreeSet<String>,
    /// What each monitor was left showing. A desktop that dims saves that and
    /// puts it back, even over a dim of ours that came later.
    found: BTreeMap<String, u8>,
    /// The daemon started into it: a desktop may still restore what it saved
    /// before, which looks like a person's change.
    from_start: bool,
}

impl Absence {
    pub(super) fn starting(
        since: Instant,
        daemon_since: Instant,
        found: BTreeMap<String, u8>,
    ) -> Self {
        Self {
            since,
            taken: false,
            lid_closed: false,
            silent: BTreeSet::new(),
            from_start: since.saturating_duration_since(daemon_since) < START_UNSURE,
            found,
        }
    }
}

/// Holds taken on the user's return that still have to prove themselves.
#[derive(Debug)]
pub(super) struct Settling {
    until: Instant,
    held: BTreeMap<String, Unproven>,
}

#[derive(Debug, Clone, Copy)]
struct Unproven {
    /// What the monitor showed when input returned.
    shows: u8,
    /// What it was left at before.
    left: u8,
    /// What it showed when the user went.
    found: Option<u8>,
    /// The hold this one replaced.
    previous: Option<ExternalHold>,
}

impl Unproven {
    /// Still there, or moved further the same way: nobody undid it. A move
    /// back towards what was left is a restore.
    fn stands(self, now_shows: u8) -> bool {
        let further = if self.shows > self.left {
            now_shows > self.shows
        } else {
            now_shows < self.shows
        };
        !is_reset_shaped(now_shows)
            && !restored(self.found, now_shows)
            && (further || now_shows.abs_diff(self.shows) <= EXTERNAL_CHANGE_THRESHOLD_PCT)
    }
}

impl Settling {
    /// What `hold` on `logical_id` stands for while it is unproven: the hold it
    /// replaced, if any.
    pub(super) fn proven(&self, logical_id: &str, hold: ExternalHold) -> Option<ExternalHold> {
        match self.held.get(logical_id) {
            Some(unproven) if unproven.shows == hold.observed_percent => unproven.previous,
            _ => Some(hold),
        }
    }
}

impl DaemonRuntime {
    /// What `logical_id` should be showing: the person's value while it is
    /// held, else the last one written.
    fn left_showing(&self, logical_id: &str, now_epoch_s: u64) -> Option<u8> {
        self.external_holds
            .get(logical_id)
            .filter(|hold| hold.until_epoch_s > now_epoch_s)
            .map(|hold| hold.observed_percent)
            .or_else(|| self.state.monitor(logical_id)?.last_applied_percent)
    }

    /// [`Self::left_showing`] for every monitor, as the user leaves.
    pub(super) fn all_left_showing(&self, now_epoch_s: u64) -> BTreeMap<String, u8> {
        self.config
            .monitors
            .iter()
            .filter_map(|monitor| {
                let id = &monitor.logical_id;
                Some((id.clone(), self.left_showing(id, now_epoch_s)?))
            })
            .collect()
    }

    /// Monitors that did not answer while the user was away.
    pub(super) fn note_silent_while_away(&mut self, silent: &[String]) {
        if let Some(absence) = self.absence.as_mut() {
            absence.silent.extend(silent.iter().cloned());
        }
    }

    pub(super) fn user_returned<R: ProcessRunner>(
        &mut self,
        absence: &Absence,
        now: Instant,
        now_epoch_s: u64,
        runner: &R,
    ) {
        let long = now.saturating_duration_since(absence.since).as_secs() >= AWAY_RESTORE_SECONDS;
        let changed = self.hold_what_a_person_changed(absence, now, now_epoch_s, runner);
        tracing::debug!(long, changed, "user_returned");

        if !absence.taken {
            self.returned_until = Some(now + RETURN_FADE_WINDOW);
        }
        if changed || long || absence.from_start {
            // The desktop restores what it dimmed, sometimes to an old value of
            // its own.
            let _ = self.request_wake_reassert(WakeReason::WaylandIdleResume);
        }
        let _ = self.persist_state_if_changed();
    }

    /// Reads the monitors and holds what only a person can have done. Returns
    /// whether any monitor shows something else than it was left at.
    fn hold_what_a_person_changed<R: ProcessRunner>(
        &mut self,
        absence: &Absence,
        now: Instant,
        now_epoch_s: u64,
        runner: &R,
    ) -> bool {
        let hold_s = u64::from(self.config.daemon.external_change_hold_minutes).saturating_mul(60);
        let settings = self.force_apply_settings();
        let presence = self.presence();
        let panel_was_shut = Presence {
            lid_closed: absence.lid_closed,
            ..Presence::default()
        };
        let mut changed = false;
        let mut held = BTreeMap::new();
        for monitor in &self.config.monitors {
            let id = &monitor.logical_id;
            if !monitor.enabled {
                continue;
            }
            let observation = (!presence.display_off(monitor) && !absence.silent.contains(id))
                .then(|| apply::dispatch::probe_monitor_percent(runner, monitor, &settings))
                .and_then(|read| read.ok().flatten());
            let Some(observation) = observation else {
                // Unread now, and the desktop had it meanwhile: whatever a
                // later tick finds is not the user's doing.
                if absence.taken && !self.external_holds.contains_key(id) {
                    if let Some(state) = self.state.monitors.get_mut(id) {
                        state.drop_baseline();
                    }
                }
                continue;
            };
            let shows = observation.percent;
            let previous = self
                .external_holds
                .get(id)
                .copied()
                .filter(|hold| hold.until_epoch_s > now_epoch_s);
            let Some(left) = self.left_showing(id, now_epoch_s) else {
                // A write is still owed (a resync behind the lock screen).
                changed = true;
                continue;
            };
            // A value we wrote comes back rounded to the monitor's own grid;
            // a person's value was read, not written.
            let rounding = if previous.is_some() {
                EXTERNAL_CHANGE_THRESHOLD_PCT
            } else {
                QUANTIZATION_LEARN_MAX_DELTA_PCT
            };
            if shows.abs_diff(left) <= rounding || self.state.quantization_accepted(id, left, shows)
            {
                continue;
            }
            changed = true;
            if absence.taken
                || absence.from_start
                || hold_s == 0
                || panel_was_shut.display_off(monitor)
                || !a_person_can_have_set(monitor, left, shows)
            {
                continue;
            }
            held.insert(
                id.clone(),
                Unproven {
                    shows,
                    left,
                    found: absence.found.get(id).copied(),
                    previous,
                },
            );
        }
        for (logical_id, unproven) in &held {
            self.external_holds.insert(
                logical_id.clone(),
                ExternalHold {
                    since_epoch_s: now_epoch_s,
                    until_epoch_s: now_epoch_s.saturating_add(hold_s),
                    observed_percent: unproven.shows,
                },
            );
        }
        if !held.is_empty() {
            self.settling = Some(Settling {
                until: now + SETTLE,
                held,
            });
        }
        changed
    }

    /// When the holds taken on return are judged.
    pub(super) fn settling_deadline(&self) -> Option<Instant> {
        self.settling.as_ref().map(|settling| settling.until)
    }

    /// Drops the holds whose value is gone by now: it was not the user's.
    /// `at_once` judges before the settling time is over, because the desktop
    /// is about to take the displays.
    pub(super) fn settle_returned_holds<R: ProcessRunner>(
        &mut self,
        now: Instant,
        at_once: bool,
        runner: &R,
    ) {
        if self
            .settling
            .as_ref()
            .is_none_or(|settling| now < settling.until && !at_once)
        {
            return;
        }
        let Some(settling) = self.settling.take() else {
            return;
        };
        let settings = self.force_apply_settings();
        let presence = self.presence();
        let now_epoch_s = crate::state::current_epoch_s();
        for (logical_id, unproven) in settling.held {
            let Some(monitor) = self
                .config
                .monitors
                .iter()
                .find(|monitor| monitor.logical_id == logical_id)
                .filter(|monitor| !presence.display_off(monitor))
            else {
                continue;
            };
            // Released or replaced since: nothing left to judge.
            let Some(hold) = self
                .external_holds
                .get(&logical_id)
                .copied()
                .filter(|hold| hold.observed_percent == unproven.shows)
            else {
                continue;
            };
            let shows = apply::dispatch::probe_monitor_percent(runner, monitor, &settings)
                .ok()
                .flatten()
                .map(|observation| observation.percent);
            match shows {
                Some(shows) if unproven.stands(shows) => {
                    tracing::info!(logical_id = %logical_id, percent = shows, "change_while_idle_kept");
                    self.external_holds.insert(
                        logical_id,
                        ExternalHold {
                            observed_percent: shows,
                            ..hold
                        },
                    );
                }
                _ => {
                    if let Some(previous) = unproven
                        .previous
                        .filter(|previous| previous.until_epoch_s > now_epoch_s)
                    {
                        self.external_holds.insert(logical_id, previous);
                    } else {
                        self.external_holds.remove(&logical_id);
                        if let Some(shows) = shows {
                            self.state.note_unchosen(&logical_id, shows);
                        }
                    }
                }
            }
        }
        let _ = self.persist_state_if_changed();
    }
}

/// Back at what the user left behind: something restored it, nobody set it.
fn restored(found: Option<u8>, shows: u8) -> bool {
    found.is_some_and(|found| shows.abs_diff(found) <= EXTERNAL_CHANGE_THRESHOLD_PCT)
}

/// Brighter was not a dim. Darker counts only where no desktop dims the
/// hardware itself.
fn a_person_can_have_set(monitor: &MonitorConfig, left: u8, shows: u8) -> bool {
    !is_reset_shaped(shows) && (shows > left || monitor.backend == BackendKind::Ddc)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unproven(shows: u8, left: u8) -> Unproven {
        Unproven {
            shows,
            left,
            found: None,
            previous: None,
        }
    }

    #[test]
    fn a_value_stands_unless_it_moves_back() {
        let brighter = unproven(70, 40);
        for (now_shows, stands) in [(70, true), (80, true), (68, true), (67, false), (40, false)] {
            assert_eq!(brighter.stands(now_shows), stands, "70 now {now_shows}");
        }
        let darker = unproven(20, 60);
        for (now_shows, stands) in [(20, true), (10, true), (22, true), (23, false), (0, false)] {
            assert_eq!(darker.stands(now_shows), stands, "20 now {now_shows}");
        }
    }

    #[test]
    fn only_the_hold_that_is_still_unproven_stands_for_the_one_it_replaced() {
        let hold = |observed_percent| ExternalHold {
            since_epoch_s: 1,
            until_epoch_s: 2,
            observed_percent,
        };
        let settling = Settling {
            until: Instant::now(),
            held: BTreeMap::from([(
                String::from("desk"),
                Unproven {
                    previous: Some(hold(30)),
                    ..unproven(70, 40)
                },
            )]),
        };
        assert_eq!(settling.proven("desk", hold(70)), Some(hold(30)));
        assert_eq!(settling.proven("desk", hold(55)), Some(hold(55)));
        assert_eq!(settling.proven("panel", hold(70)), Some(hold(70)));
    }
}
