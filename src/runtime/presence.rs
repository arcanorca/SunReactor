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

use chrono::{DateTime, Utc};

use crate::apply::{self, Presence};
use crate::backends::ProcessRunner;
use crate::runtime::orchestrator::DaemonRuntime;
use crate::runtime::returning::Absence;
use crate::runtime::wake::WakeReason;

/// A hold this young when the displays go off came from the machine going to
/// sleep, not from a person.
const SHUTDOWN_HOLD_GRACE_SECONDS: u64 = 10;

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

    /// Every display is out of the user's hands. A closed lid takes only the
    /// built-in panel.
    fn displays_taken(self) -> bool {
        self.taken() || self.sleeping || self.inactive || self.screens_off
    }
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
        self.settle_returned_holds(now, false, runner);

        let away = input_idle || session.taken();
        let leaving = away && self.absence.is_none();
        // Judge what the user left behind while it is still theirs, on the seat
        // as it was: nothing has dimmed yet. An idle hint arrives after the dim
        // and dark displays are not read. At start there is no "as it was": the
        // daemon may have come up behind a lock screen.
        let seen_before = self.seat_known_since.is_some();
        let known_since = *self.seat_known_since.get_or_insert(now);
        if leaving
            && seen_before
            && !(session.idle || session.sleeping || session.inactive || session.screens_off)
        {
            self.settle_returned_holds(now, true, runner);
            let _ = self.run_wake_probe(now_utc, runner);
        }

        if away || session.displays_taken() {
            // The clock starts again when the user is back.
            self.silent_since.clear();
        }
        let previous = std::mem::replace(&mut self.session, session);
        if previous != session {
            self.seat_changed(previous, now_epoch_s);
        }

        if leaving {
            let found = self.all_left_showing(now_epoch_s);
            self.absence = Some(Absence::starting(now, known_since, found));
            tracing::debug!("user_away");
        }
        if let Some(absence) = self.absence.as_mut() {
            absence.taken |= session.displays_taken();
            absence.lid_closed |= session.lid_closed;
        }
        if !away {
            if let Some(absence) = self.absence.take() {
                self.user_returned(&absence, now, now_epoch_s, runner);
            }
        }
    }

    pub(super) fn fades_corrections(&self) -> bool {
        self.config.daemon.smooth_transition
            && self
                .returned_until
                .is_some_and(|until| crate::runtime::clock::instant_now() < until)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_way_of_losing_the_displays_counts() {
        let takes: [fn(&mut Session); 5] = [
            |s| s.sleeping = true,
            |s| s.locked = true,
            |s| s.idle = true,
            |s| s.inactive = true,
            |s| s.screens_off = true,
        ];
        for (index, take) in takes.iter().enumerate() {
            let mut session = Session::default();
            take(&mut session);
            assert!(session.displays_taken(), "{index}");
        }
        let lid_closed = Session {
            lid_closed: true,
            ..Session::default()
        };
        assert!(!lid_closed.displays_taken());
        assert!(!Session::default().displays_taken());
    }
}
