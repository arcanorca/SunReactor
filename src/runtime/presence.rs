//! Whether anybody is there, and whether there is a lit display to talk to.
//!
//! logind (and elogind) publish sleep, lid, lock, idle and seat ownership
//! without privileges; the compositor says when input stopped and when it
//! powered the screens off. All of it is optional: with none of it the daemon
//! behaves as if the user were present and the displays lit.
//!
//! Missing input alone proves nothing: someone may be reading. It only decides
//! whose doing a deviation is, while the daemon keeps following the sun on
//! monitors that still show what it wrote.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};

use crate::apply::{
    self, ExternalHold, Presence, AWAY_RESTORE_SECONDS, EXTERNAL_CHANGE_THRESHOLD_PCT,
};
use crate::backends::ProcessRunner;
use crate::runtime::orchestrator::DaemonRuntime;
use crate::runtime::wake::WakeReason;

/// A hold this young when the displays go off came from the machine going to
/// sleep, not from a person.
const SHUTDOWN_HOLD_GRACE_SECONDS: u64 = 10;

/// How long after input returns a desktop gets to undo what it did, before a
/// value brighter than we left is taken for the user's.
const BUTTON_SETTLE: Duration = Duration::from_secs(10);

/// How long after the user's return corrections may fade.
const RETURN_FADE_WINDOW: Duration = Duration::from_mins(2);

/// What the seat reports. Everything is false when nothing can tell.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Session {
    /// Between `PrepareForSleep(true)` and `(false)`.
    pub sleeping: bool,
    pub lid_closed: bool,
    pub locked: bool,
    /// `IdleHint` of a graphical session.
    pub idle: bool,
    /// Another session (login screen, other user, other VT) owns the seat.
    pub inactive: bool,
    /// The compositor powered every output off.
    pub screens_off: bool,
}

impl Session {
    /// The desktop has the display: the lock screen, or a desktop that calls
    /// the session idle (GNOME does so as it blanks; Plasma never does).
    fn taken(self) -> bool {
        self.locked || self.idle
    }

    fn displays_taken(self) -> bool {
        self.taken() || self.sleeping || self.inactive || self.screens_off || self.lid_closed
    }
}

/// One stretch without the user.
#[derive(Debug)]
pub(super) struct Absence {
    since: Instant,
    /// The desktop changed a monitor.
    changed: bool,
    /// Something else had the displays at some point (lock, blank, sleep):
    /// nothing seen during this absence was a person.
    taken: bool,
    /// Monitors that stopped answering: what they show now is their own doing.
    silent: BTreeSet<String>,
    /// Brighter than we left them: nothing dims upwards, so maybe someone is
    /// using the monitor's buttons.
    brighter: BTreeMap<String, u8>,
}

/// Holds taken on the user's return that still have to prove themselves.
#[derive(Debug)]
pub(super) struct Settling {
    until: Instant,
    held: BTreeMap<String, u8>,
}

impl DaemonRuntime {
    pub(super) fn presence(&self) -> Presence {
        Presence {
            away: self.absence.is_some(),
            taken: self.session.taken(),
            blanked: self.session.sleeping || self.session.inactive,
            screens_off: self.session.screens_off,
            lid_closed: self.session.lid_closed,
        }
    }

    /// Why `logical_id` cannot be read or set right now, if it cannot, and the
    /// last brightness it reported. For status text: "waiting for the display"
    /// or "waking", never "unknown".
    #[must_use]
    pub fn display_wait(&self, logical_id: &str) -> (Option<apply::DisplayWait>, Option<u8>) {
        let (wait, last_known) = self
            .state
            .health
            .monitor_wait(logical_id, crate::state::current_epoch_s());
        let Some(monitor) = self
            .config
            .monitors
            .iter()
            .find(|monitor| monitor.logical_id == logical_id)
        else {
            return (None, last_known);
        };
        let wait = if self.presence().display_off(monitor) {
            Some(apply::DisplayWait::DisplayOff)
        } else {
            // An unplugged monitor is missing, not sleeping.
            wait.filter(|wait| {
                *wait != apply::DisplayWait::NotAnswering || !apply::connector_off(monitor)
            })
        };
        (wait, last_known)
    }

    /// Takes in the current seat state and acts on what changed.
    pub(super) fn observe_presence<R: ProcessRunner>(
        &mut self,
        session: Session,
        input_idle: bool,
        now_utc: DateTime<Utc>,
        runner: &R,
    ) {
        let now = crate::runtime::clock::instant_now();
        let now_epoch_s = now_utc.timestamp().max(0) as u64;
        self.settle_returned_holds(now, runner);

        let away = input_idle || session.taken();
        let leaving = away && self.absence.is_none();
        // Judge what the user left behind while it is still theirs, on the seat
        // as it was: nothing has dimmed yet. An idle hint arrives after the dim
        // and dark displays are not read.
        if leaving && !(session.idle || session.sleeping || session.inactive || session.screens_off)
        {
            let _ = self.run_wake_probe(now_utc, runner);
        }

        let previous = std::mem::replace(&mut self.session, session);
        if previous != session {
            self.seat_changed(previous, now_epoch_s);
        }

        if leaving {
            self.absence = Some(Absence {
                since: now,
                changed: false,
                taken: false,
                silent: BTreeSet::new(),
                brighter: BTreeMap::new(),
            });
            tracing::debug!("user_away");
        }
        if let Some(absence) = self.absence.as_mut() {
            absence.taken |= session.displays_taken();
        }
        if !away {
            if let Some(absence) = self.absence.take() {
                self.user_returned(absence, now, now_epoch_s);
            }
        }
    }

    pub(super) fn fades_corrections(&self) -> bool {
        self.config.daemon.smooth_transition
            && self
                .returned_until
                .is_some_and(|until| crate::runtime::clock::instant_now() < until)
    }

    /// What a probe saw on monitors it left alone while the user was away.
    pub(super) fn note_while_away(&mut self, left_alone: &[(String, u8)], silent: &[String]) {
        let Some(absence) = self.absence.as_mut() else {
            return;
        };
        absence.silent.extend(silent.iter().cloned());
        for (logical_id, observed) in left_alone {
            absence.changed = true;
            let left_at = self
                .state
                .monitor(logical_id)
                .and_then(|monitor| monitor.last_applied_percent);
            // 50 and 100 are also what a monitor resets itself to.
            let brighter = left_at
                .is_some_and(|left| *observed > left.saturating_add(EXTERNAL_CHANGE_THRESHOLD_PCT))
                && !matches!(observed, 50 | 100);
            if brighter {
                absence.brighter.insert(logical_id.clone(), *observed);
            } else {
                absence.brighter.remove(logical_id);
            }
        }
    }

    fn user_returned(&mut self, absence: Absence, now: Instant, now_epoch_s: u64) {
        let long = now.saturating_duration_since(absence.since).as_secs() >= AWAY_RESTORE_SECONDS;
        tracing::debug!(long, changed = absence.changed, "user_returned");

        let hold_s = u64::from(self.config.daemon.external_change_hold_minutes).saturating_mul(60);
        if !absence.taken && hold_s > 0 {
            let held: BTreeMap<String, u8> = absence
                .brighter
                .into_iter()
                .filter(|(logical_id, _)| !absence.silent.contains(logical_id))
                .collect();
            for (logical_id, observed) in &held {
                self.external_holds.insert(
                    logical_id.clone(),
                    ExternalHold {
                        since_epoch_s: now_epoch_s,
                        until_epoch_s: now_epoch_s.saturating_add(hold_s),
                        observed_percent: *observed,
                    },
                );
            }
            if !held.is_empty() {
                self.settling = Some(Settling {
                    until: now + BUTTON_SETTLE,
                    held,
                });
            }
        }
        if !absence.taken {
            self.returned_until = Some(now + RETURN_FADE_WINDOW);
        }
        if absence.changed || long {
            // The desktop restores what it dimmed, sometimes to an old value of
            // its own.
            let _ = self.request_wake_reassert(WakeReason::WaylandIdleResume);
        }
        let _ = self.persist_state_if_changed();
    }

    /// A value that is gone by now was not the user's: drop its hold.
    fn settle_returned_holds<R: ProcessRunner>(&mut self, now: Instant, runner: &R) {
        if self
            .settling
            .as_ref()
            .is_none_or(|settling| now < settling.until)
        {
            return;
        }
        let Some(settling) = self.settling.take() else {
            return;
        };
        let settings = self.force_apply_settings();
        for (logical_id, value) in settling.held {
            let stayed = self
                .config
                .monitors
                .iter()
                .find(|monitor| monitor.logical_id == logical_id)
                .and_then(|monitor| {
                    crate::apply::dispatch::probe_monitor_percent(runner, monitor, &settings)
                        .ok()?
                })
                .is_some_and(|observation| {
                    observation.percent.abs_diff(value) <= EXTERNAL_CHANGE_THRESHOLD_PCT
                });
            if stayed {
                tracing::info!(logical_id = %logical_id, percent = value, "change_while_idle_kept");
            } else {
                self.external_holds.remove(&logical_id);
            }
        }
        let _ = self.persist_state_if_changed();
    }

    fn seat_changed(&mut self, previous: Session, now_epoch_s: u64) {
        let session = self.session;
        tracing::info!(?session, "seat_state_changed");
        let turned_on = |was: bool, is: bool| is && !was;
        if turned_on(previous.taken(), session.taken()) {
            self.fade_engine.cancel_all();
        }
        if turned_on(previous.sleeping, session.sleeping)
            || turned_on(previous.inactive, session.inactive)
            || turned_on(previous.screens_off, session.screens_off)
            || turned_on(previous.lid_closed, session.lid_closed)
        {
            let presence = self.presence();
            for monitor in &self.config.monitors {
                if !presence.display_off(monitor) {
                    continue;
                }
                self.fade_engine.active_fades.remove(&monitor.logical_id);
                if self
                    .external_holds
                    .get(&monitor.logical_id)
                    .is_some_and(|hold| {
                        now_epoch_s < hold.since_epoch_s + SHUTDOWN_HOLD_GRACE_SECONDS
                    })
                {
                    self.external_holds.remove(&monitor.logical_id);
                }
            }
        }
        for (returned, reason) in [
            (
                previous.sleeping && !session.sleeping,
                WakeReason::SystemResume,
            ),
            (
                previous.inactive && !session.inactive,
                WakeReason::SessionActivated,
            ),
            (
                previous.screens_off && !session.screens_off,
                WakeReason::ScreensOn,
            ),
            (
                previous.lid_closed && !session.lid_closed,
                WakeReason::LidOpened,
            ),
        ] {
            if returned {
                let _ = self.request_wake_reassert(reason);
            }
        }
    }
}
