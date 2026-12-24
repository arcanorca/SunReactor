//! Windows notification-area host: hidden message window, layered popup
//! window, single-instance guard, pipe wakeup, and message loop.

mod input;
mod paint;
mod system;
mod tray_icon;

use std::cell::RefCell;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::mpsc::{self, Receiver};
use std::time::Instant;

use sunreactor::ipc::{Response, StatusResponse};
use sunreactor_panel::{Panel, Settings, Tooltip};
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{
    GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, WPARAM,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Power::{
    RegisterPowerSettingNotification, UnregisterPowerSettingNotification, POWERBROADCAST_SETTING,
};
use windows_sys::Win32::System::RemoteDesktop::{
    WTSRegisterSessionNotification, WTSUnRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION,
};
use windows_sys::Win32::System::SystemServices::{
    GUID_CONSOLE_DISPLAY_STATE, GUID_MONITOR_POWER_ON,
};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowW, GetMessageW,
    KillTimer, LoadCursorW, PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW,
    TranslateMessage, CW_USEDEFAULT, HICON, IDC_ARROW, MSG, PBT_APMRESUMEAUTOMATIC,
    PBT_APMRESUMESUSPEND, PBT_APMSUSPEND, PBT_POWERSETTINGCHANGE, WA_INACTIVE, WM_ACTIVATE, WM_APP,
    WM_CREATE, WM_DESTROY, WM_DPICHANGED, WM_DWMCOLORIZATIONCOLORCHANGED, WM_NCCREATE,
    WM_POWERBROADCAST, WM_SETTINGCHANGE, WM_THEMECHANGED, WM_TIMER, WM_WTSSESSION_CHANGE,
    WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
};
#[cfg(feature = "test-hooks")]
use windows_sys::Win32::UI::WindowsAndMessaging::SetTimer;

use crate::click::{map_tray_message, ClickTracker, ToggleAction, TrayIconAction};
use crate::icon::IconState;
use crate::pending::{PendingEvent, PendingQueue};
use crate::pipe_client::{PipeClient, PipeEvent, WindowsPipeBackend};
use paint::DibSurface;
use system::{
    enable_per_monitor_dpi_v2, icon_pixel_size, maybe_start_daemon, system_dark_taskbar,
    theme_pref_path, to_wide_null,
};
#[cfg(feature = "test-hooks")]
use system::write_bmp_bgra;

const HOST_CLASS: &str = "SunReactorTrayHost";
const POPUP_CLASS: &str = "SunReactorTrayPopup";
const MUTEX_NAME: &str = r"Local\SunReactorTraySingleton";

const WM_TRAY_ICON: u32 = WM_APP + 1;
const WM_PIPE_EVENT: u32 = WM_APP + 2;
const WM_DOCTOR_REPORT_DONE: u32 = WM_APP + 3;
const TIMER_PANEL_FRAME: usize = 1;
#[cfg(feature = "test-hooks")]
const TIMER_TEST_HOOK: usize = 2;

thread_local! {
    static APP: RefCell<Option<TrayApp>> = const { RefCell::new(None) };
    static PENDING: RefCell<PendingQueue> = const { RefCell::new(PendingQueue::new()) };
    static MSG_TASKBAR_CREATED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    static MSG_OPEN_PANEL: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

fn enqueue_pending(event: PendingEvent) {
    PENDING.with(|q| {
        if let Ok(mut queue) = q.try_borrow_mut() {
            queue.push(event);
        }
    });
}

fn take_pending() -> Option<PendingEvent> {
    PENDING.with(|q| q.try_borrow_mut().ok()?.pop_front())
}

/// Temporarily takes `TrayApp` out of the thread-local slot so re-entrant Win32
/// messages dispatched synchronously by `ShowWindow`, `SetForegroundWindow`, or
/// `SetWindowPos` never panic on a nested `RefCell` borrow. Any nested messages
/// that arrive while `TrayApp` is taken out are queued and drained right after
/// it returns.
fn with_app<R>(f: impl FnOnce(&mut TrayApp) -> R) -> Option<R> {
    struct Restore(Option<TrayApp>);
    impl Drop for Restore {
        fn drop(&mut self) {
            if let Some(app) = self.0.take() {
                APP.with(|cell| {
                    if let Ok(mut slot) = cell.try_borrow_mut() {
                        *slot = Some(app);
                    }
                });
            }
        }
    }
    let taken = APP.with(|cell| cell.try_borrow_mut().ok()?.take())?;
    let mut guard = Restore(Some(taken));
    let out = {
        let app = guard.0.as_mut()?;
        f(app)
    };
    while let Some(ev) = take_pending() {
        if let Some(app) = guard.0.as_mut() {
            app.apply_pending_event(ev);
        }
    }
    Some(out)
}

fn guid_eq(a: &GUID, b: &GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}

pub(super) struct TrayApp {
    pub(super) host_hwnd: HWND,
    pub(super) popup_hwnd: HWND,
    pub(super) tooltip_hwnd: HWND,
    pub(super) last_tooltip: Option<Tooltip>,
    pub(super) popup_origin: (i32, i32),
    msg_taskbar_created: u32,
    msg_open_panel: u32,
    pub(super) hicon: HICON,
    pub(super) notify_version_4: bool,
    pub(super) icon_state: IconState,
    pub(super) icon_dark_taskbar: bool,
    pub(super) icon_size: u32,
    pub(super) dpi: u32,
    pub(super) click: ClickTracker,
    pub(super) panel: Option<Panel>,
    pub(super) surface: Option<DibSurface>,
    pub(super) last_status: Option<StatusResponse>,
    pub(super) last_offline: bool,
    pub(super) tracking_mouse_leave: bool,
    pub(super) pipe: PipeClient,
    pipe_rx: Receiver<PipeEvent>,
    doctor_tx: mpsc::Sender<Result<String, String>>,
    doctor_rx: Receiver<Result<String, String>>,
    doctor_in_flight: bool,
    power_display_handle: isize,
    power_monitor_handle: isize,
    pub(super) theme_path: PathBuf,
    pub(super) settings: Settings,
    #[cfg(feature = "test-hooks")]
    received_any_pipe_event: bool,
    #[cfg(feature = "test-hooks")]
    screenshot_path: Option<PathBuf>,
    #[cfg(feature = "test-hooks")]
    screenshot_done: bool,
    #[cfg(feature = "test-hooks")]
    memtest_mode: bool,
    #[cfg(feature = "test-hooks")]
    memtest_stage: u8,
}

impl TrayApp {
    fn apply_pending_event(&mut self, event: PendingEvent) {
        match event {
            PendingEvent::TaskbarCreated => self.add_tray_icon(),
            PendingEvent::OpenPanel => {
                if self.click.on_external_open() == ToggleAction::Open {
                    self.open_panel(false);
                }
            }
            PendingEvent::PipeEvent => self.drain_pipe_events(),
            PendingEvent::SessionLocked(locked) => self.pipe.set_session_locked(locked),
            PendingEvent::DisplayOff(off) => self.pipe.set_display_off(off),
            PendingEvent::SystemSettingsChanged | PendingEvent::DpiChanged => {
                self.refresh_system_settings();
                if self.panel.is_some() {
                    self.present_panel(false);
                }
            }
            PendingEvent::DoctorReportDone => self.drain_doctor_report(),
            PendingEvent::Destroy => {
                self.remove_tray_icon();
                unsafe {
                    PostQuitMessage(0);
                }
            }
        }
    }

    pub(super) fn start_doctor_report(&mut self) {
        if self.doctor_in_flight {
            return;
        }
        self.doctor_in_flight = true;
        let tx = self.doctor_tx.clone();
        let notify_hwnd = self.host_hwnd as usize;
        let spawned = std::thread::Builder::new()
            .name(String::from("tray-doctor-report"))
            .spawn(move || {
                let res = system::collect_doctor_report();
                let _ = tx.send(res);
                unsafe {
                    PostMessageW(notify_hwnd as HWND, WM_DOCTOR_REPORT_DONE, 0, 0);
                }
            });
        if let Err(err) = spawned {
            self.doctor_in_flight = false;
            self.show_tray_notice(
                "SunReactor",
                &format!("Could not start diagnostic report: {err}"),
                true,
            );
        }
    }

    fn drain_doctor_report(&mut self) {
        while let Ok(result) = self.doctor_rx.try_recv() {
            self.doctor_in_flight = false;
            match result {
                Ok(text) => {
                    system::copy_text_to_clipboard(self.popup_hwnd, &text);
                    self.show_tray_notice(
                        "SunReactor",
                        "Diagnostic report copied to clipboard.",
                        false,
                    );
                }
                Err(err) => {
                    self.show_tray_notice(
                        "SunReactor",
                        &format!("Diagnostic report failed: {err}"),
                        true,
                    );
                }
            }
        }
    }

    fn drain_pipe_events(&mut self) {
        let now = Instant::now();
        let mut icon_dirty = false;
        let mut panel_dirty = false;

        while let Ok(ev) = self.pipe_rx.try_recv() {
            #[cfg(feature = "test-hooks")]
            {
                self.received_any_pipe_event = true;
            }
            match ev {
                PipeEvent::Response { reply_to, response } => {
                    let response = *response;
                    if reply_to.is_none() {
                        if let Response::Status { ref status } = response {
                            self.last_status = Some(status.clone());
                            self.last_offline = false;
                            icon_dirty = true;
                        }
                    }
                    if let Some(panel) = &mut self.panel {
                        panel.receive(reply_to, response, now);
                        let actions = panel.take_actions();
                        if !actions.is_empty() {
                            self.dispatch_actions(actions);
                        }
                        panel_dirty = true;
                    }
                }
                PipeEvent::Disconnected { reply_to } => {
                    if reply_to.is_none() {
                        self.last_status = None;
                        self.last_offline = true;
                        icon_dirty = true;
                    }
                    if let Some(panel) = &mut self.panel {
                        panel.disconnected(now);
                        panel_dirty = true;
                    }
                }
            }
        }

        if icon_dirty {
            self.update_tray_icon();
        }
        if panel_dirty && self.panel.is_some() {
            self.present_panel(false);
        }
        #[cfg(feature = "test-hooks")]
        self.maybe_run_test_hook();
    }

    #[cfg(feature = "test-hooks")]
    fn maybe_run_test_hook(&mut self) {
        if self.screenshot_done || !self.received_any_pipe_event {
            return;
        }
        let Some(path) = self.screenshot_path.clone() else {
            return;
        };
        let Some(panel) = &mut self.panel else {
            return;
        };
        let frame = panel.render(Instant::now());
        if frame.width == 0 || frame.height == 0 {
            return;
        }
        let _ = write_bmp_bgra(&path, frame.pixels, frame.width, frame.height);
        eprintln!(
            "TRAY_SHOT {} {}x{}",
            path.display(),
            frame.width,
            frame.height
        );
        self.screenshot_done = true;
        if self.memtest_mode {
            self.memtest_stage = 1;
            unsafe {
                SetTimer(self.host_hwnd, TIMER_TEST_HOOK, 500, None);
            }
        } else {
            unsafe {
                PostQuitMessage(0);
            }
        }
    }
}

unsafe fn decode_power_display_off(wparam: WPARAM, lparam: LPARAM) -> Option<bool> {
    match wparam as u32 {
        PBT_APMSUSPEND => Some(true),
        PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => Some(false),
        PBT_POWERSETTINGCHANGE if lparam != 0 => {
            let setting = &*(lparam as *const POWERBROADCAST_SETTING);
            if (guid_eq(&setting.PowerSetting, &GUID_CONSOLE_DISPLAY_STATE)
                || guid_eq(&setting.PowerSetting, &GUID_MONITOR_POWER_ON))
                && setting.DataLength >= 4
            {
                // SAFETY: `POWERBROADCAST_SETTING::Data` is a trailing flexible byte
                // array whose length is guaranteed by `DataLength >= 4`.
                let val = std::ptr::read_unaligned(setting.Data.as_ptr().cast::<u32>());
                Some(val == 0)
            } else {
                None
            }
        }
        _ => None,
    }
}

unsafe extern "system" fn host_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        return 1;
    }
    if msg == WM_CREATE {
        return 0;
    }

    let mut handled = false;
    let mut result = 0isize;
    let mut deferred_menu: Option<(tray_icon::MenuSnapshot, Option<usize>)> = None;

    let entered = with_app(|app| {
        if msg == app.msg_taskbar_created {
            app.add_tray_icon();
            handled = true;
            return;
        }
        if msg == app.msg_open_panel {
            if app.click.on_external_open() == ToggleAction::Open {
                app.open_panel(false);
            }
            handled = true;
            return;
        }

        match msg {
            WM_TRAY_ICON => {
                let ev = (lparam as u32) & 0xFFFF;
                match map_tray_message(ev, app.notify_version_4) {
                    TrayIconAction::Activate {
                        from_keyboard: false,
                    } => match app.click.on_icon_activate(Instant::now()) {
                        ToggleAction::Open => app.open_panel(false),
                        ToggleAction::Close => app.close_panel(),
                        ToggleAction::Ignore => {}
                    },
                    TrayIconAction::Activate {
                        from_keyboard: true,
                    } => match app.click.on_icon_key_activate(Instant::now()) {
                        ToggleAction::Open => app.open_panel(true),
                        ToggleAction::Close => app.close_panel(),
                        ToggleAction::Ignore => {}
                    },
                    TrayIconAction::ContextMenu => {
                        let anchor = app.notify_version_4.then_some(wparam);
                        deferred_menu = Some((app.prepare_context_menu(), anchor));
                    }
                    TrayIconAction::None => {}
                }
                handled = true;
            }
            WM_PIPE_EVENT => {
                app.drain_pipe_events();
                handled = true;
            }
            WM_DOCTOR_REPORT_DONE => {
                app.drain_doctor_report();
                handled = true;
            }
            WM_WTSSESSION_CHANGE => {
                if wparam as u32 == WTS_SESSION_LOCK {
                    app.pipe.set_session_locked(true);
                } else if wparam as u32 == WTS_SESSION_UNLOCK {
                    app.pipe.set_session_locked(false);
                }
                handled = true;
            }
            WM_POWERBROADCAST => {
                if let Some(off) = decode_power_display_off(wparam, lparam) {
                    app.pipe.set_display_off(off);
                }
                handled = true;
                result = 1;
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED | WM_DWMCOLORIZATIONCOLORCHANGED => {
                app.refresh_system_settings();
                if app.panel.is_some() {
                    app.present_panel(false);
                }
                handled = true;
            }
            #[cfg(feature = "test-hooks")]
            WM_TIMER if wparam == TIMER_TEST_HOOK => {
                KillTimer(hwnd, TIMER_TEST_HOOK);
                if app.memtest_stage == 1 {
                    eprintln!("TRAY_MEM_STAGE open_done");
                    app.click.on_explicit_close();
                    app.close_panel();
                    app.memtest_stage = 2;
                    SetTimer(hwnd, TIMER_TEST_HOOK, 5200, None);
                } else if app.memtest_stage == 2 {
                    eprintln!("TRAY_MEM_STAGE closed_5s");
                    PostQuitMessage(0);
                }
                handled = true;
            }
            WM_DESTROY => {
                app.remove_tray_icon();
                PostQuitMessage(0);
                handled = true;
            }
            _ => {}
        }
    });

    if entered.is_none() {
        // Queue nested events that arrive while `TrayApp` is borrowed out.
        let taskbar_msg = MSG_TASKBAR_CREATED.with(std::cell::Cell::get);
        let open_msg = MSG_OPEN_PANEL.with(std::cell::Cell::get);
        if taskbar_msg != 0 && msg == taskbar_msg {
            enqueue_pending(PendingEvent::TaskbarCreated);
            return 0;
        }
        if open_msg != 0 && msg == open_msg {
            enqueue_pending(PendingEvent::OpenPanel);
            return 0;
        }
        match msg {
            WM_PIPE_EVENT => {
                enqueue_pending(PendingEvent::PipeEvent);
                return 0;
            }
            WM_DOCTOR_REPORT_DONE => {
                enqueue_pending(PendingEvent::DoctorReportDone);
                return 0;
            }
            WM_WTSSESSION_CHANGE => {
                if wparam as u32 == WTS_SESSION_LOCK {
                    enqueue_pending(PendingEvent::SessionLocked(true));
                } else if wparam as u32 == WTS_SESSION_UNLOCK {
                    enqueue_pending(PendingEvent::SessionLocked(false));
                }
                return 0;
            }
            WM_POWERBROADCAST => {
                if let Some(off) = decode_power_display_off(wparam, lparam) {
                    enqueue_pending(PendingEvent::DisplayOff(off));
                }
                return 1;
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED | WM_DWMCOLORIZATIONCOLORCHANGED => {
                enqueue_pending(PendingEvent::SystemSettingsChanged);
                return 0;
            }
            WM_DESTROY => {
                enqueue_pending(PendingEvent::Destroy);
                return 0;
            }
            _ => {}
        }
    }

    // Run the modal context menu outside `with_app` so pipe answers, session
    // events, and TaskbarCreated are processed while the menu stays open.
    if let Some((snapshot, anchor)) = deferred_menu {
        let cmd = tray_icon::track_context_menu(&snapshot, anchor);
        if cmd != 0 {
            let _ = with_app(|app| app.apply_context_menu_command(cmd, &snapshot));
        }
    }

    if handled {
        result
    } else {
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

unsafe extern "system" fn popup_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        return 1;
    }

    let mut handled = false;
    let entered = with_app(|app| {
        if app.handle_popup_input_msg(hwnd, msg, wparam, lparam) {
            handled = true;
            return;
        }

        match msg {
            WM_ACTIVATE => {
                let state = (wparam as u32) & 0xFFFF;
                if state == WA_INACTIVE {
                    if app.click.on_focus_lost(Instant::now()) {
                        app.close_panel();
                    }
                } else {
                    app.handle_panel_input(sunreactor_panel::Input::Focus(true));
                }
                handled = true;
            }
            WM_DPICHANGED => {
                app.refresh_system_settings();
                if app.panel.is_some() {
                    app.present_panel(false);
                }
                handled = true;
            }
            WM_TIMER if wparam == TIMER_PANEL_FRAME => {
                KillTimer(hwnd, TIMER_PANEL_FRAME);
                app.present_panel(false);
                handled = true;
            }
            _ => {}
        }
    });

    if entered.is_none() && msg == WM_DPICHANGED {
        enqueue_pending(PendingEvent::DpiChanged);
        return 0;
    }

    if handled {
        0
    } else {
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

pub fn run() -> i32 {
    enable_per_monitor_dpi_v2();

    let host_class = to_wide_null(HOST_CLASS);
    let popup_class = to_wide_null(POPUP_CLASS);
    let mutex_name = to_wide_null(MUTEX_NAME);
    let open_msg_name = to_wide_null("SunReactorTrayOpenPanel");
    let taskbar_msg_name = to_wide_null("TaskbarCreated");

    // SAFETY: standard single-instance mutex + class registration + message loop.
    unsafe {
        let msg_open_panel = RegisterWindowMessageW(open_msg_name.as_ptr());
        let msg_taskbar_created = RegisterWindowMessageW(taskbar_msg_name.as_ptr());
        MSG_OPEN_PANEL.with(|c| c.set(msg_open_panel));
        MSG_TASKBAR_CREATED.with(|c| c.set(msg_taskbar_created));

        let mutex = CreateMutexW(null(), 0, mutex_name.as_ptr());
        if !mutex.is_null() && GetLastError() == ERROR_ALREADY_EXISTS {
            let existing = FindWindowW(host_class.as_ptr(), null());
            if !existing.is_null() {
                PostMessageW(existing, msg_open_panel, 0, 0);
            }
            return 0;
        }

        let hinstance = GetModuleHandleW(null());
        let wc_host = WNDCLASSW {
            lpfnWndProc: Some(host_wndproc),
            hInstance: hinstance,
            lpszClassName: host_class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassW(&wc_host);

        let wc_popup = WNDCLASSW {
            lpfnWndProc: Some(popup_wndproc),
            hInstance: hinstance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: popup_class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassW(&wc_popup);

        let host_title = to_wide_null("SunReactor Tray");
        let host_hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            host_class.as_ptr(),
            host_title.as_ptr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            hinstance,
            null(),
        );
        if host_hwnd.is_null() {
            return 1;
        }

        let popup_title = to_wide_null("SunReactor");
        let popup_hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            popup_class.as_ptr(),
            popup_title.as_ptr(),
            WS_POPUP,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            320,
            400,
            host_hwnd,
            null_mut(),
            hinstance,
            null(),
        );
        if popup_hwnd.is_null() {
            DestroyWindow(host_hwnd);
            return 1;
        }

        let _ = WTSRegisterSessionNotification(host_hwnd, NOTIFY_FOR_THIS_SESSION);
        let power_display_handle =
            RegisterPowerSettingNotification(host_hwnd.cast(), &GUID_CONSOLE_DISPLAY_STATE, 0);
        let power_monitor_handle =
            RegisterPowerSettingNotification(host_hwnd.cast(), &GUID_MONITOR_POWER_ON, 0);

        let (tx, rx) = mpsc::channel();
        let (doctor_tx, doctor_rx) = mpsc::channel();
        let notify_hwnd = host_hwnd as usize;
        let pipe = PipeClient::spawn(WindowsPipeBackend, move |ev| {
            let _ = tx.send(ev);
            PostMessageW(notify_hwnd as HWND, WM_PIPE_EVENT, 0, 0);
        });

        #[cfg(feature = "test-hooks")]
        let screenshot_path = std::env::var_os("SUNREACTOR_TRAY_SCREENSHOT").map(PathBuf::from);
        #[cfg(feature = "test-hooks")]
        let memtest_mode = std::env::var_os("SUNREACTOR_TRAY_MEMTEST").is_some();
        #[cfg(feature = "test-hooks")]
        let auto_open = std::env::var_os("SUNREACTOR_TRAY_AUTO_OPEN").is_some();

        let mut app = TrayApp {
            host_hwnd,
            popup_hwnd,
            tooltip_hwnd: null_mut(),
            last_tooltip: None,
            popup_origin: (0, 0),
            msg_taskbar_created,
            msg_open_panel,
            hicon: null_mut(),
            notify_version_4: true,
            icon_state: IconState::Offline,
            icon_dark_taskbar: system_dark_taskbar(),
            icon_size: icon_pixel_size(host_hwnd),
            dpi: 96,
            click: ClickTracker::new(),
            panel: None,
            surface: None,
            last_status: None,
            last_offline: false,
            tracking_mouse_leave: false,
            pipe,
            pipe_rx: rx,
            doctor_tx,
            doctor_rx,
            doctor_in_flight: false,
            power_display_handle,
            power_monitor_handle,
            theme_path: theme_pref_path(),
            settings: Settings::default(),
            #[cfg(feature = "test-hooks")]
            received_any_pipe_event: false,
            #[cfg(feature = "test-hooks")]
            screenshot_path,
            #[cfg(feature = "test-hooks")]
            screenshot_done: false,
            #[cfg(feature = "test-hooks")]
            memtest_mode,
            #[cfg(feature = "test-hooks")]
            memtest_stage: 0,
        };
        app.refresh_system_settings();
        app.add_tray_icon();
        app.maybe_migrate_autostart();
        // Ping / start the daemon off the UI thread so the first icon appears immediately.
        let _ = std::thread::Builder::new()
            .name(String::from("tray-start-daemon"))
            .spawn(maybe_start_daemon);
        #[cfg(feature = "test-hooks")]
        if auto_open && app.click.on_external_open() == ToggleAction::Open {
            app.open_panel(false);
        }

        APP.with(|cell| {
            *cell.borrow_mut() = Some(app);
        });

        let mut msg = MSG::default();
        while GetMessageW(&raw mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&raw const msg);
            DispatchMessageW(&raw const msg);
        }

        APP.with(|cell| {
            if let Some(mut app) = cell.borrow_mut().take() {
                app.close_panel();
                app.remove_tray_icon();
                app.pipe.shutdown();
                if !app.tooltip_hwnd.is_null() {
                    DestroyWindow(app.tooltip_hwnd);
                    app.tooltip_hwnd = null_mut();
                }
                if app.power_display_handle != 0 {
                    let _ = UnregisterPowerSettingNotification(app.power_display_handle);
                }
                if app.power_monitor_handle != 0 {
                    let _ = UnregisterPowerSettingNotification(app.power_monitor_handle);
                }
            }
        });
        let _ = WTSUnRegisterSessionNotification(host_hwnd);
        DestroyWindow(popup_hwnd);
        DestroyWindow(host_hwnd);
    }
    0
}
