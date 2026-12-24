//! Open/close click state machine and notification-message mapping for the
//! Windows notification-area icon.
//!
//! On Windows, clicking the tray icon while the popup is open first triggers
//! `WM_ACTIVATE(WA_INACTIVE)` (focus loss), which closes the popup, and only
//! milliseconds later delivers the icon click (`NIN_SELECT`). With
//! `NOTIFYICON_VERSION_4`, the shell sends both mouse messages *and*
//! `NIN_SELECT` / `WM_CONTEXTMENU`; only the version-4 notifications may be
//! acted upon unless `NIM_SETVERSION` failed.

use std::time::{Duration, Instant};

// Win32 message constants duplicated so mapping stays pure and testable on Linux.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub const MSG_NIN_SELECT: u32 = 0x0400; // WM_USER
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub const MSG_NIN_KEYSELECT: u32 = 0x0401; // WM_USER + 1
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub const MSG_WM_CONTEXTMENU: u32 = 0x007B;
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub const MSG_WM_LBUTTONUP: u32 = 0x0202;
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub const MSG_WM_RBUTTONUP: u32 = 0x0205;

/// Time window after a focus-loss close during which an icon click is treated
/// as the closing click rather than a new open request.
pub const REOPEN_GUARD: Duration = Duration::from_millis(350);
/// Explorer emits `NIN_KEYSELECT` twice for a single Enter press on the icon.
pub const KEYSELECT_DEBOUNCE: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayIconAction {
    None,
    Activate { from_keyboard: bool },
    ContextMenu,
}

/// Maps a callback notification message `(loword(lparam), version_4)` to the
/// single action the tray should take.
#[must_use]
pub const fn map_tray_message(event: u32, version_4: bool) -> TrayIconAction {
    if version_4 {
        match event {
            MSG_NIN_SELECT => TrayIconAction::Activate {
                from_keyboard: false,
            },
            MSG_NIN_KEYSELECT => TrayIconAction::Activate {
                from_keyboard: true,
            },
            MSG_WM_CONTEXTMENU => TrayIconAction::ContextMenu,
            _ => TrayIconAction::None,
        }
    } else {
        match event {
            MSG_WM_LBUTTONUP => TrayIconAction::Activate {
                from_keyboard: false,
            },
            MSG_WM_RBUTTONUP => TrayIconAction::ContextMenu,
            _ => TrayIconAction::None,
        }
    }
}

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
    last_keyselect_at: Option<Instant>,
}

impl ClickTracker {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            open: false,
            closed_by_focus_at: None,
            last_keyselect_at: None,
        }
    }

    #[cfg(test)]
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// Handles a left-click (`NIN_SELECT` / fallback `WM_LBUTTONUP`) on the icon.
    pub fn on_icon_activate(&mut self, now: Instant) -> ToggleAction {
        self.activate_inner(now, false)
    }

    /// Handles Enter / Space (`NIN_KEYSELECT`), ignoring the duplicate message
    /// Windows sends immediately after the first.
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub fn on_icon_key_activate(&mut self, now: Instant) -> ToggleAction {
        self.activate_inner(now, true)
    }

    fn activate_inner(&mut self, now: Instant, from_keyboard: bool) -> ToggleAction {
        if from_keyboard {
            if let Some(prev) = self.last_keyselect_at {
                if now.saturating_duration_since(prev) <= KEYSELECT_DEBOUNCE {
                    return ToggleAction::Ignore;
                }
            }
            self.last_keyselect_at = Some(now);
        }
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

    #[test]
    fn version_4_maps_real_click_and_menu_sequences_once() {
        const WM_LBUTTONDOWN: u32 = 0x0201;
        const WM_RBUTTONDOWN: u32 = 0x0204;

        let left_seq = [WM_LBUTTONDOWN, MSG_WM_LBUTTONUP, MSG_NIN_SELECT];
        let left_actions: Vec<_> = left_seq
            .into_iter()
            .map(|m| map_tray_message(m, true))
            .filter(|a| *a != TrayIconAction::None)
            .collect();
        assert_eq!(
            left_actions,
            vec![TrayIconAction::Activate {
                from_keyboard: false
            }]
        );

        let right_seq = [WM_RBUTTONDOWN, MSG_WM_RBUTTONUP, MSG_WM_CONTEXTMENU];
        let right_actions: Vec<_> = right_seq
            .into_iter()
            .map(|m| map_tray_message(m, true))
            .filter(|a| *a != TrayIconAction::None)
            .collect();
        assert_eq!(right_actions, vec![TrayIconAction::ContextMenu]);

        // Fallback (NIM_SETVERSION failed): act on mouse messages only.
        assert_eq!(
            map_tray_message(MSG_WM_LBUTTONUP, false),
            TrayIconAction::Activate {
                from_keyboard: false
            }
        );
        assert_eq!(
            map_tray_message(MSG_NIN_SELECT, false),
            TrayIconAction::None
        );
        assert_eq!(
            map_tray_message(MSG_WM_RBUTTONUP, false),
            TrayIconAction::ContextMenu
        );
        assert_eq!(
            map_tray_message(MSG_WM_CONTEXTMENU, false),
            TrayIconAction::None
        );
    }

    #[test]
    fn double_nin_keyselect_from_enter_is_debounced() {
        let mut tracker = ClickTracker::new();
        let t0 = Instant::now();
        assert_eq!(tracker.on_icon_key_activate(t0), ToggleAction::Open);
        assert_eq!(
            tracker.on_icon_key_activate(t0 + Duration::from_millis(20)),
            ToggleAction::Ignore
        );
        assert!(tracker.is_open());

        // Later Enter press closes normally.
        assert_eq!(
            tracker.on_icon_key_activate(t0 + KEYSELECT_DEBOUNCE + Duration::from_millis(10)),
            ToggleAction::Close
        );
        assert!(!tracker.is_open());
    }
}
