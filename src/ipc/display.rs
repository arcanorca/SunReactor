//! What a display's status fields mean. Decided here, once: the daemon sends
//! the result, and the TUI, `sunreactorctl` and the widget only choose words.

use serde::{Deserialize, Serialize};

use super::{DisplayProblem, MonitorStatus, ProblemCode};

/// The one thing to say about a display, most important first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DisplayState {
    /// Excluded from automation.
    Off,
    /// Off, silent or waking: it comes back by itself.
    Waiting,
    /// It cannot be driven: in backoff or gone from the topology.
    Unavailable,
    /// It has a problem but still takes writes.
    Failing,
    /// Another app keeps changing it; automatic writes are backed off.
    Contested,
    /// A write is queued behind the write budget or the manual rate cap.
    Deferred,
    /// The same panel as another entry; not written on its own.
    Duplicate,
    /// Which hardware this entry names cannot be told safely.
    Ambiguous,
    /// The monitor moved to another connector and retargeting is off.
    Retargeted,
    /// Set by hand.
    Manual,
    /// Changed outside SunReactor, which holds its own writes for a while.
    Held,
    /// Follows the automatic curve.
    Following,
    /// A state sent by a newer daemon.
    #[serde(other)]
    Unknown,
}

impl MonitorStatus {
    /// The daemon's verdict, derived from the other fields when it sent none
    /// this build knows (an older or newer daemon).
    #[must_use]
    pub fn display_state(&self, now_epoch_s: u64) -> DisplayState {
        match self.state {
            Some(state) if state != DisplayState::Unknown => state,
            _ => self.derive_state(now_epoch_s),
        }
    }

    /// The verdict from the fields it is made of. The daemon fills `state`
    /// with this.
    #[must_use]
    pub fn derive_state(&self, now_epoch_s: u64) -> DisplayState {
        let later = |until: Option<u64>| until.is_some_and(|until| until > now_epoch_s);
        let code = self.problem.as_ref().map(|problem| problem.code);
        let topology = self.topology.as_deref();
        // A display left alone for a config error is disabled, but the user
        // has to see the error rather than "off".
        if code == Some(ProblemCode::ConfigInvalid) {
            DisplayState::Failing
        } else if !self.enabled {
            DisplayState::Off
        } else if code.is_some_and(ProblemCode::is_waiting) {
            DisplayState::Waiting
        } else if later(self.backoff_until_epoch_s) || topology == Some("temporarily_unavailable") {
            DisplayState::Unavailable
        } else if code.is_some_and(|code| !code.is_left_alone()) {
            DisplayState::Failing
        } else if self.contested {
            DisplayState::Contested
        } else if later(self.manual_deferred_until_epoch_s)
            || self.writes.is_some_and(|writes| writes.deferred)
        {
            DisplayState::Deferred
        } else if topology == Some("suppressed_proven_alias") {
            DisplayState::Duplicate
        } else if topology == Some("ambiguous_or_unsafe") {
            DisplayState::Ambiguous
        } else if topology == Some("topology_retargeting_disabled") {
            DisplayState::Retargeted
        } else if self.override_percent.is_some() {
            DisplayState::Manual
        } else if self.external_hold.is_some_and(|hold| hold.remaining_s > 0) {
            DisplayState::Held
        } else {
            DisplayState::Following
        }
    }

    /// Whether a control for this display may write. A waiting display may,
    /// even while gone or backing off: the value is applied when it is back.
    #[must_use]
    pub fn is_drivable(&self, now_epoch_s: u64) -> bool {
        self.enabled
            && !matches!(
                self.display_state(now_epoch_s),
                DisplayState::Unavailable
                    | DisplayState::Duplicate
                    | DisplayState::Ambiguous
                    | DisplayState::Retargeted
            )
    }
}

/// The problem that blocks every enabled display until the user acts. A display
/// that is asleep, waking, timing out or in backoff is not blocked.
#[must_use]
pub fn blocking_problem(monitors: &[MonitorStatus]) -> Option<&DisplayProblem> {
    let mut first = None;
    for monitor in monitors.iter().filter(|monitor| monitor.enabled) {
        let problem = monitor.problem.as_ref()?;
        if !matches!(
            problem.code,
            ProblemCode::DdcutilMissing
                | ProblemCode::I2cDevMissing
                | ProblemCode::I2cPermissionDenied
                | ProblemCode::DisplayNotFound
        ) {
            return None;
        }
        first.get_or_insert(problem);
    }
    first
}

#[cfg(test)]
mod tests;
