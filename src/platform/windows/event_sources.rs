//! Windows display, power, lid, and session event sources.
//!
//! Runs a hidden top-level tool window (`WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`)
//! on a lightweight thread. Top-level (not `HWND_MESSAGE`) is required so
//! Windows delivers broadcast messages such as `WM_DISPLAYCHANGE` and
//! `WM_POWERBROADCAST`. Every change updates the shared [`Session`] or queues
//! a [`DisplayRecoveryRequest`] and rings [`crate::runtime::waker::wake_loop`],
//! feeding the exact same runtime paths as the Linux signals.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use crate::runtime::presence::Session;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayRecoveryReason {
    DrmHotplug,
    DrmConnectorChange,
    Resume,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayRecoveryRequest {
    pub reason: DisplayRecoveryReason,
}

/// Which power setting changed, normalized from Win32 GUIDs for testing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerSetting {
    ConsoleDisplayState,
    MonitorPowerOn,
    LidSwitchState,
}

/// Which session notification arrived, normalized from `WTS_*` constants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionEvent {
    Lock,
    Unlock,
    Disconnect,
    Connect,
}

/// Shared state updated by the window procedure and read by the daemon loop.
#[derive(Debug, Default)]
pub struct EventState {
    inner: Mutex<EventStateInner>,
}

#[derive(Debug, Default)]
struct EventStateInner {
    session: Session,
    pending: Option<DisplayRecoveryRequest>,
}

impl EventState {
    fn lock(&self) -> std::sync::MutexGuard<'_, EventStateInner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn session(&self) -> Session {
        self.lock().session
    }

    pub fn drain(&self) -> Option<DisplayRecoveryRequest> {
        self.lock().pending.take()
    }

    /// Returns true when state changed or a recovery request was queued.
    pub fn apply_display_change(&self) -> bool {
        let mut inner = self.lock();
        super::topology::mark_display_change();
        inner.pending = Some(DisplayRecoveryRequest {
            reason: DisplayRecoveryReason::DrmHotplug,
        });
        true
    }

    /// Handles `PBT_APMSUSPEND` (`suspend = true`) and resume broadcasts.
    pub fn apply_suspend_resume(&self, suspend: bool) -> bool {
        let mut inner = self.lock();
        let before = inner.session;
        if suspend {
            inner.session.sleeping = true;
            super::topology::set_session_state(inner.session);
            inner.session != before
        } else {
            inner.session.sleeping = false;
            super::topology::set_session_state(inner.session);
            inner.pending = Some(DisplayRecoveryRequest {
                reason: DisplayRecoveryReason::Resume,
            });
            true
        }
    }

    /// Handles `GUID_CONSOLE_DISPLAY_STATE`, `GUID_MONITOR_POWER_ON`, and
    /// `GUID_LIDSWITCH_STATE_CHANGE` payloads.
    pub fn apply_power_setting(&self, setting: PowerSetting, value: u32) -> bool {
        let mut inner = self.lock();
        let before = inner.session;
        match setting {
            PowerSetting::ConsoleDisplayState | PowerSetting::MonitorPowerOn => {
                inner.session.screens_off = value == 0;
            }
            PowerSetting::LidSwitchState => {
                inner.session.lid_closed = value == 0;
            }
        }
        let changed = inner.session != before;
        if changed {
            super::topology::set_session_state(inner.session);
        }
        changed
    }

    /// Handles `WM_WTSSESSION_CHANGE`.
    pub fn apply_session_event(&self, event: SessionEvent) -> bool {
        let mut inner = self.lock();
        let before = inner.session;
        match event {
            SessionEvent::Lock => inner.session.locked = true,
            SessionEvent::Unlock => inner.session.locked = false,
            SessionEvent::Disconnect => inner.session.inactive = true,
            SessionEvent::Connect => inner.session.inactive = false,
        }
        let changed = inner.session != before;
        if changed {
            super::topology::set_session_state(inner.session);
        }
        changed
    }
}

#[derive(Debug)]
pub struct DisplayEventSources {
    state: Arc<EventState>,
    hwnd: Arc<std::sync::atomic::AtomicIsize>,
    stopping: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl DisplayEventSources {
    #[must_use]
    pub fn spawn() -> Self {
        let state = Arc::new(EventState::default());
        let hwnd = Arc::new(std::sync::atomic::AtomicIsize::new(0));
        let stopping = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel(1);

        let thread_state = Arc::clone(&state);
        let thread_hwnd = Arc::clone(&hwnd);
        let thread_stopping = Arc::clone(&stopping);
        let thread = std::thread::Builder::new()
            .name(String::from("sunreactor-win-events"))
            .spawn(move || {
                win32::run_message_loop(thread_state, &thread_hwnd, &thread_stopping, &ready_tx);
            })
            .ok();

        if thread.is_some() {
            let _ = ready_rx.recv_timeout(std::time::Duration::from_secs(2));
        }

        Self {
            state,
            hwnd,
            stopping,
            thread,
        }
    }

    #[must_use]
    pub fn drain(&self) -> Option<DisplayRecoveryRequest> {
        self.state.drain()
    }

    #[must_use]
    pub fn take_pending(&self) -> Option<DisplayRecoveryRequest> {
        self.drain()
    }

    #[must_use]
    pub(crate) fn session(&self) -> Session {
        self.state.session()
    }
}

impl Drop for DisplayEventSources {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        let raw_hwnd = self.hwnd.load(Ordering::Acquire);
        if raw_hwnd != 0 {
            win32::post_stop(raw_hwnd);
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

mod win32 {
    use std::cell::RefCell;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
    use std::sync::mpsc::SyncSender;
    use std::sync::Arc;

    use windows_sys::core::GUID;
    use windows_sys::Win32::Foundation::{
        GetLastError, ERROR_CLASS_ALREADY_EXISTS, HWND, LPARAM, LRESULT, WPARAM,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Power::{
        RegisterPowerSettingNotification, UnregisterPowerSettingNotification,
        POWERBROADCAST_SETTING,
    };
    use windows_sys::Win32::System::RemoteDesktop::{
        WTSRegisterSessionNotification, WTSUnRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION,
    };
    use windows_sys::Win32::System::SystemServices::{
        GUID_CONSOLE_DISPLAY_STATE, GUID_LIDSWITCH_STATE_CHANGE, GUID_MONITOR_POWER_ON,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
        PostMessageW, PostQuitMessage, RegisterClassW, TranslateMessage,
        DEVICE_NOTIFY_WINDOW_HANDLE, MSG, PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND,
        PBT_APMSUSPEND, PBT_POWERSETTINGCHANGE, WM_APP, WM_CLOSE, WM_DESTROY, WM_DISPLAYCHANGE,
        WM_POWERBROADCAST, WM_WTSSESSION_CHANGE, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        WTS_CONSOLE_CONNECT, WTS_CONSOLE_DISCONNECT, WTS_REMOTE_CONNECT, WTS_REMOTE_DISCONNECT,
        WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
    };

    use super::{EventState, PowerSetting, SessionEvent};

    const WINDOW_CLASS: &str = "SunReactorEventWindow";
    /// Internal teardown message sent by `DisplayEventSources::drop` so dropping
    /// the window does not set the global daemon shutdown flag.
    const WM_APP_STOP: u32 = WM_APP + 1;

    thread_local! {
        static ACTIVE_STATE: RefCell<Option<Arc<EventState>>> = const { RefCell::new(None) };
        static ACTIVE_STOPPING: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
    }

    fn to_wide_null(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn guid_eq(a: &GUID, b: &GUID) -> bool {
        a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
    }

    fn classify_power_setting(guid: &GUID) -> Option<PowerSetting> {
        if guid_eq(guid, &GUID_CONSOLE_DISPLAY_STATE) {
            Some(PowerSetting::ConsoleDisplayState)
        } else if guid_eq(guid, &GUID_MONITOR_POWER_ON) {
            Some(PowerSetting::MonitorPowerOn)
        } else if guid_eq(guid, &GUID_LIDSWITCH_STATE_CHANGE) {
            Some(PowerSetting::LidSwitchState)
        } else {
            None
        }
    }

    fn classify_session_event(wparam: WPARAM) -> Option<SessionEvent> {
        match wparam as u32 {
            WTS_SESSION_LOCK => Some(SessionEvent::Lock),
            WTS_SESSION_UNLOCK => Some(SessionEvent::Unlock),
            WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT => Some(SessionEvent::Disconnect),
            WTS_CONSOLE_CONNECT | WTS_REMOTE_CONNECT => Some(SessionEvent::Connect),
            _ => None,
        }
    }

    pub(super) fn post_stop(raw_hwnd: isize) {
        // SAFETY: `raw_hwnd` was published by `CreateWindowExW` and cleared
        // before `DestroyWindow` returns.
        unsafe {
            let _ = PostMessageW(raw_hwnd as HWND, WM_APP_STOP, 0, 0);
        }
    }

    /// Returns whether an incoming `WM_CLOSE` should trigger daemon shutdown.
    ///
    /// Win32 does not attach a sender PID or SID to posted `WM_CLOSE` messages
    /// and HWNDs have no per-window DACL; cross-user isolation is enforced by
    /// the interactive desktop (`WinSta0\Default`) DACL and UIPI.
    fn should_shutdown_on_close() -> bool {
        ACTIVE_STOPPING.with(|slot| {
            slot.borrow()
                .as_ref()
                .is_none_or(|flag| !flag.load(Ordering::Acquire))
        })
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_CLOSE => {
                if should_shutdown_on_close() {
                    crate::platform::windows::console::request_shutdown();
                }
                // SAFETY: closes our own hidden event window.
                unsafe {
                    DestroyWindow(hwnd);
                }
                return 0;
            }
            WM_APP_STOP => {
                // SAFETY: internal teardown posted by `DisplayEventSources::drop`.
                unsafe {
                    DestroyWindow(hwnd);
                }
                return 0;
            }
            WM_DESTROY => {
                // SAFETY: exits this event thread's message loop.
                unsafe {
                    PostQuitMessage(0);
                }
                return 0;
            }
            _ => {}
        }

        let mut changed = false;
        let state = ACTIVE_STATE.with(|slot| slot.borrow().clone());
        if let Some(state) = state {
            match msg {
                WM_DISPLAYCHANGE => {
                    changed = state.apply_display_change();
                }
                WM_POWERBROADCAST => match wparam as u32 {
                    PBT_APMSUSPEND => {
                        changed = state.apply_suspend_resume(true);
                    }
                    PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => {
                        changed = state.apply_suspend_resume(false);
                    }
                    PBT_POWERSETTINGCHANGE if lparam != 0 => {
                        // SAFETY: Win32 passes a live POWERBROADCAST_SETTING
                        // pointer for PBT_POWERSETTINGCHANGE.
                        let setting = unsafe { &*(lparam as *const POWERBROADCAST_SETTING) };
                        if let Some(kind) = classify_power_setting(&setting.PowerSetting) {
                            let value = if setting.DataLength >= 4 {
                                // SAFETY: DataLength >= 4 guarantees 4 readable bytes.
                                let bytes =
                                    unsafe { std::slice::from_raw_parts(setting.Data.as_ptr(), 4) };
                                u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
                            } else if setting.DataLength >= 1 {
                                u32::from(setting.Data[0])
                            } else {
                                1
                            };
                            changed = state.apply_power_setting(kind, value);
                        }
                    }
                    _ => {}
                },
                WM_WTSSESSION_CHANGE => {
                    if let Some(event) = classify_session_event(wparam) {
                        changed = state.apply_session_event(event);
                    }
                }
                _ => {}
            }
        }

        if changed {
            crate::runtime::waker::wake_loop();
        }
        // SAFETY: forwards unhandled messages to the default window procedure.
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    pub(super) fn run_message_loop(
        state: Arc<EventState>,
        hwnd_out: &Arc<AtomicIsize>,
        stopping: &Arc<AtomicBool>,
        ready_tx: &SyncSender<()>,
    ) {
        ACTIVE_STATE.with(|slot| *slot.borrow_mut() = Some(state));
        ACTIVE_STOPPING.with(|slot| *slot.borrow_mut() = Some(Arc::clone(stopping)));
        let class_name = to_wide_null(WINDOW_CLASS);
        // SAFETY: null requests the current executable's module handle.
        let hinstance = unsafe { GetModuleHandleW(null()) };

        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance,
            lpszClassName: class_name.as_ptr(),
            ..Default::default()
        };
        // SAFETY: `wc` and `class_name` are valid for the duration of registration.
        let atom = unsafe { RegisterClassW(&raw const wc) };
        if atom == 0 {
            let err = unsafe { GetLastError() };
            if err != ERROR_CLASS_ALREADY_EXISTS {
                tracing::warn!(error = err, "windows_event_class_register_failed");
                let _ = ready_tx.try_send(());
                return;
            }
        }

        let title = to_wide_null("SunReactor Events");
        // Hidden top-level tool window (not HWND_MESSAGE) so broadcast messages
        // like WM_DISPLAYCHANGE and WM_POWERBROADCAST are delivered.
        // SAFETY: valid strings, class, and module handle.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                class_name.as_ptr(),
                title.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                hinstance,
                null(),
            )
        };
        if hwnd.is_null() {
            let err = unsafe { GetLastError() };
            tracing::warn!(error = err, "windows_event_window_create_failed");
            let _ = ready_tx.try_send(());
            return;
        }

        hwnd_out.store(hwnd as isize, Ordering::Release);
        let mut power_handles = Vec::new();
        for guid in [
            &GUID_CONSOLE_DISPLAY_STATE,
            &GUID_MONITOR_POWER_ON,
            &GUID_LIDSWITCH_STATE_CHANGE,
        ] {
            // SAFETY: `hwnd` is a live top-level window handle.
            let handle = unsafe {
                RegisterPowerSettingNotification(hwnd, guid, DEVICE_NOTIFY_WINDOW_HANDLE)
            };
            if handle != 0 {
                power_handles.push(handle);
            } else {
                let err = unsafe { GetLastError() };
                tracing::debug!(error = err, "power_setting_notification_unavailable");
            }
        }

        // SAFETY: `hwnd` is a live top-level window handle.
        let wts_ok = unsafe { WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) } != 0;
        if !wts_ok {
            let err = unsafe { GetLastError() };
            tracing::debug!(error = err, "wts_session_notification_unavailable");
        }

        let _ = ready_tx.try_send(());
        if stopping.load(Ordering::Acquire) {
            post_stop(hwnd as isize);
        }

        let mut msg = MSG::default();
        // SAFETY: standard Win32 GetMessageW loop on the window's owning thread.
        loop {
            let status = unsafe { GetMessageW(&raw mut msg, null_mut(), 0, 0) };
            if status <= 0 {
                break;
            }
            unsafe {
                TranslateMessage(&raw const msg);
                DispatchMessageW(&raw const msg);
            }
        }

        hwnd_out.store(0, Ordering::Release);
        for handle in power_handles {
            unsafe {
                let _ = UnregisterPowerSettingNotification(handle);
            }
        }
        if wts_ok {
            unsafe {
                let _ = WTSUnRegisterSessionNotification(hwnd);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_state_translates_power_lid_session_and_display_events() {
        let state = EventState::default();
        assert_eq!(state.session(), Session::default());
        assert_eq!(state.drain(), None);

        assert!(state.apply_power_setting(PowerSetting::ConsoleDisplayState, 0));
        assert!(state.session().screens_off);
        assert!(state.apply_power_setting(PowerSetting::MonitorPowerOn, 1));
        assert!(!state.session().screens_off);

        assert!(state.apply_power_setting(PowerSetting::LidSwitchState, 0));
        assert!(state.session().lid_closed);
        assert!(state.apply_power_setting(PowerSetting::LidSwitchState, 1));
        assert!(!state.session().lid_closed);

        assert!(state.apply_session_event(SessionEvent::Lock));
        assert!(state.session().locked);
        assert!(state.apply_session_event(SessionEvent::Unlock));
        assert!(!state.session().locked);
        assert!(state.apply_session_event(SessionEvent::Disconnect));
        assert!(state.session().inactive);
        assert!(state.apply_session_event(SessionEvent::Connect));
        assert!(!state.session().inactive);

        assert!(state.apply_suspend_resume(true));
        assert!(state.session().sleeping);
        assert!(state.apply_suspend_resume(false));
        assert!(!state.session().sleeping);
        assert_eq!(
            state.drain(),
            Some(DisplayRecoveryRequest {
                reason: DisplayRecoveryReason::Resume,
            })
        );

        assert!(state.apply_display_change());
        assert_eq!(
            state.drain(),
            Some(DisplayRecoveryRequest {
                reason: DisplayRecoveryReason::DrmHotplug,
            })
        );
        assert_eq!(state.drain(), None);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn wm_close_requests_shutdown_while_drop_does_not() {
        use std::time::{Duration, Instant};
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};

        let flag = Arc::new(AtomicBool::new(false));
        crate::platform::windows::console::install_console_ctrl_handler(Arc::clone(&flag))
            .expect("register shutdown handler");

        // Dropping DisplayEventSources posts WM_APP_STOP, not WM_CLOSE.
        let dropped = DisplayEventSources::spawn();
        assert_ne!(dropped.hwnd.load(Ordering::Acquire), 0);
        drop(dropped);
        assert!(!flag.load(Ordering::SeqCst));

        // An external WM_CLOSE triggers the same shutdown path as Ctrl+C.
        let sources = DisplayEventSources::spawn();
        let raw_hwnd = sources.hwnd.load(Ordering::Acquire);
        assert_ne!(raw_hwnd, 0);
        unsafe {
            assert_ne!(PostMessageW(raw_hwnd as HWND, WM_CLOSE, 0, 0), 0);
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        while !flag.load(Ordering::SeqCst) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            flag.load(Ordering::SeqCst),
            "WM_CLOSE did not set shutdown flag"
        );
        drop(sources);
    }
}
