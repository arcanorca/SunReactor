//! Whether anybody is there, and whether there is a lit display to talk to.
//!
//! logind (and elogind) publish sleep, lid, lock, idle and seat ownership
//! without privileges; the compositor's idle protocol says when the user
//! stopped using the computer. All of it is optional: with none of it the
//! daemon behaves as if the user were present and the displays lit.

use chrono::{DateTime, Utc};

use crate::apply::{self, Presence, AWAY_RESTORE_SECONDS};
use crate::backends::ProcessRunner;
use crate::runtime::orchestrator::DaemonRuntime;
use crate::runtime::wake::WakeReason;

/// A hold this young when the displays go off came from the machine going to
/// sleep, not from a person.
const SHUTDOWN_HOLD_GRACE_SECONDS: u64 = 10;

/// What logind says about the seat. Everything is false when it cannot tell.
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
}

impl DaemonRuntime {
    pub(super) fn presence(&self) -> Presence {
        Presence {
            away: self.away_since.is_some(),
            blanked: self.session.sleeping || self.session.inactive,
            lid_closed: self.session.lid_closed,
        }
    }

    /// Why `logical_id` cannot be read or set right now, if it cannot, and the
    /// last brightness it reported. For status text: "waiting for the display"
    /// or "waking", never "unknown".
    #[must_use]
    pub fn display_wait(&self, logical_id: &str) -> (Option<apply::DisplayWait>, Option<u8>) {
        let (wait, last_known) = apply::monitor_wait(logical_id);
        let off = self
            .config
            .monitors
            .iter()
            .find(|monitor| monitor.logical_id == logical_id)
            .is_some_and(|monitor| self.presence().display_off(monitor));
        (
            if off {
                Some(apply::DisplayWait::DisplayOff)
            } else {
                wait
            },
            last_known,
        )
    }

    /// Takes in the current seat state and acts on what changed.
    pub(super) fn observe_presence<R: ProcessRunner>(
        &mut self,
        session: Session,
        user_idle: bool,
        now_utc: DateTime<Utc>,
        runner: &R,
    ) {
        let previous = std::mem::replace(&mut self.session, session);
        if previous != session {
            self.seat_changed(previous, now_utc.timestamp().max(0) as u64);
        }

        let now = crate::runtime::clock::instant_now();
        let away = user_idle || session.idle || session.locked;
        match self.away_since {
            None if away => {
                // Judge what the user left behind while it is still theirs:
                // the desktop has not dimmed yet.
                let _ = self.run_wake_probe(now_utc, runner);
                self.fade_engine.cancel_all();
                self.away_since = Some(now);
                tracing::debug!("user_away");
            }
            Some(since) if !away => {
                self.away_since = None;
                let long = now.saturating_duration_since(since).as_secs() >= AWAY_RESTORE_SECONDS;
                tracing::debug!(long, "user_returned");
                if std::mem::take(&mut self.changed_while_away) || long {
                    // The desktop restores what it dimmed, sometimes to an old
                    // value of its own.
                    let _ = self.request_wake_reassert(WakeReason::WaylandIdleResume);
                }
            }
            _ => {}
        }
    }

    fn seat_changed(&mut self, previous: Session, now_epoch_s: u64) {
        let session = self.session;
        tracing::info!(?session, "seat_state_changed");
        let turned_off = |was: bool, is: bool| is && !was;
        if turned_off(previous.sleeping, session.sleeping)
            || turned_off(previous.inactive, session.inactive)
            || turned_off(previous.lid_closed, session.lid_closed)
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
