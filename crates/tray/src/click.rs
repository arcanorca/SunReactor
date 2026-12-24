//! Open/close click state machine for the notification-area icon.
//!
//! On Windows, clicking the tray icon while the popup is open first triggers
//! `WM_ACTIVATE(WA_INACTIVE)` (focus loss), which closes the popup, and only
//! milliseconds later delivers the icon click (`NIN_SELECT` / `WM_LBUTTONUP`).
//! Without a short guard window the popup immediately re-opens.

use std::time::{Duration, Instant};

/// Time window after a focus-loss close during which an icon click is treated
/// as the closing click rather than a new open request.
pub const REOPEN_GUARD: Duration = Duration::from_millis(350);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToggleAction {
    Open,
    Close,
    Ignore,
}

#[derive(Debug, Default)]
pub struct ClickTracker {
    open: bool,
    closed_by_focus_at: Option<Instant>,
}

impl ClickTracker {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            open: false,
            closed_by_focus_at: None,
        }
    }

    #[cfg(test)]
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// Handles a left-click or Enter (`NIN_SELECT` / `NIN_KEYSELECT`) on the icon.
    pub fn on_icon_activate(&mut self, now: Instant) -> ToggleAction {
        if self.open {
            self.open = false;
            self.closed_by_focus_at = None;
            return ToggleAction::Close;
        }
        if let Some(at) = self.closed_by_focus_at.take() {
            if now.saturating_duration_since(at) <= REOPEN_GUARD {
                return ToggleAction::Ignore;
            }
        }
        self.open = true;
        ToggleAction::Open
    }

    /// Called when the popup loses keyboard focus (`WM_ACTIVATE(WA_INACTIVE)`).
    /// Returns `true` if the popup should close.
    pub fn on_focus_lost(&mut self, now: Instant) -> bool {
        if !self.open {
            return false;
        }
        self.open = false;
        self.closed_by_focus_at = Some(now);
        true
    }

    /// Called when the popup closes explicitly (Escape, Quit, menu open).
    pub fn on_explicit_close(&mut self) {
        self.open = false;
        self.closed_by_focus_at = None;
    }

    /// Called by single-instance activation (second launch asks first to open).
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub fn on_external_open(&mut self) -> ToggleAction {
        self.closed_by_focus_at = None;
        if self.open {
            ToggleAction::Ignore
        } else {
            self.open = true;
            ToggleAction::Open
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicking_icon_while_open_closes_even_after_focus_loss() {
        let mut tracker = ClickTracker::new();
        let t0 = Instant::now();

        assert_eq!(tracker.on_icon_activate(t0), ToggleAction::Open);
        assert!(tracker.is_open());

        // Windows delivers focus loss first when clicking the tray icon.
        assert!(tracker.on_focus_lost(t0 + Duration::from_secs(2)));
        assert!(!tracker.is_open());

        // The icon click arrives 40 ms later and must NOT re-open the panel.
        assert_eq!(
            tracker.on_icon_activate(t0 + Duration::from_millis(2040)),
            ToggleAction::Ignore
        );
        assert!(!tracker.is_open());

        // A second deliberate click right after opens normally because the guard was consumed.
        assert_eq!(
            tracker.on_icon_activate(t0 + Duration::from_millis(2060)),
            ToggleAction::Open
        );
        assert!(tracker.is_open());
    }

    #[test]
    fn clicking_after_guard_expires_reopens() {
        let mut tracker = ClickTracker::new();
        let t0 = Instant::now();
        assert_eq!(tracker.on_icon_activate(t0), ToggleAction::Open);
        assert!(tracker.on_focus_lost(t0 + Duration::from_secs(1)));
        assert_eq!(
            tracker.on_icon_activate(
                t0 + Duration::from_secs(1) + REOPEN_GUARD + Duration::from_millis(10)
            ),
            ToggleAction::Open
        );
    }

    #[test]
    fn direct_icon_click_without_focus_loss_closes() {
        let mut tracker = ClickTracker::new();
        let t0 = Instant::now();
        assert_eq!(tracker.on_icon_activate(t0), ToggleAction::Open);
        assert_eq!(
            tracker.on_icon_activate(t0 + Duration::from_millis(50)),
            ToggleAction::Close
        );
        assert!(!tracker.is_open());
    }

    #[test]
    fn explicit_close_does_not_arm_reopen_guard() {
        let mut tracker = ClickTracker::new();
        let t0 = Instant::now();
        assert_eq!(tracker.on_icon_activate(t0), ToggleAction::Open);
        tracker.on_explicit_close();
        assert_eq!(
            tracker.on_icon_activate(t0 + Duration::from_millis(20)),
            ToggleAction::Open
        );
    }
}
