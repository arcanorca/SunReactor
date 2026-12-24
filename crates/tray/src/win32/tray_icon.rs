//! Notification-area icon (`Shell_NotifyIconW`, `Shell_NotifyIconGetRect`)
//! and native context menu.

use std::ptr::{null, null_mut};

use sunreactor::ipc::Request;
use sunreactor::platform::windows::autostart::{
    disable_autostart, enable_autostart, read_autostart, AUTOSTART_VALUE_NAME,
};
use windows_sys::Win32::Foundation::{POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    CreateBitmap, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetMonitorInfoW,
    MonitorFromPoint, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HDC, HMONITOR,
    MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconGetRect, Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP,
    NIIF_ERROR, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NOTIFYICONDATAW,
    NOTIFYICONIDENTIFIER, NOTIFYICON_VERSION_4,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos,
    PostMessageW, PostQuitMessage, SetForegroundWindow, TrackPopupMenu, HICON, ICONINFO,
    MF_CHECKED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, TPM_BOTTOMALIGN, TPM_LEFTALIGN,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_NULL,
};

use super::system::{spawn_sibling, to_wide_null};
use super::{TrayApp, WM_TRAY_ICON};
use crate::actions::{automatic_requests, is_legacy_daemon_autostart};
use crate::i18n::{pause_one_hour_label, tr};
use crate::icon::{render_icon_bgra, IconState};
use crate::placement::ScreenRect;
use crate::tooltip::format_tooltip;

const TRAY_ICON_ID: u32 = 1;
const MENU_AUTO: u32 = 1001;
const MENU_PAUSE_1H: u32 = 1002;
const MENU_TERMINAL: u32 = 1003;
const MENU_COPY_REPORT: u32 = 1004;
const MENU_AUTOSTART: u32 = 1005;
const MENU_QUIT: u32 = 1006;

fn create_hicon_from_bgra(bgra: &[u8], size: u32) -> HICON {
    let mut color_bits: *mut core::ffi::c_void = null_mut();
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size as i32,
            biHeight: -(size as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        },
        bmiColors: [Default::default()],
    };
    // SAFETY: creates a temporary compatible DC and 32-bit DIB section, then converts to HICON.
    unsafe {
        let hdc_mem: HDC = CreateCompatibleDC(null_mut());
        let hbm_color = CreateDIBSection(
            hdc_mem,
            &bmi,
            DIB_RGB_COLORS,
            &raw mut color_bits,
            null_mut(),
            0,
        );
        if !hbm_color.is_null() && !color_bits.is_null() {
            std::ptr::copy_nonoverlapping(bgra.as_ptr(), color_bits.cast(), bgra.len());
        }
        let mask_stride = (size as usize).div_ceil(16) * 2;
        let mask = vec![0u8; mask_stride * size as usize];
        let hbm_mask = CreateBitmap(size as i32, size as i32, 1, 1, mask.as_ptr().cast());
        let mut ii = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };
        let hicon = CreateIconIndirect(&raw mut ii);
        if !hbm_mask.is_null() {
            DeleteObject(hbm_mask.cast());
        }
        if !hbm_color.is_null() {
            DeleteObject(hbm_color.cast());
        }
        if !hdc_mem.is_null() {
            DeleteDC(hdc_mem);
        }
        hicon
    }
}

impl TrayApp {
    fn build_notify_data(&self) -> NOTIFYICONDATAW {
        let mut data = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.host_hwnd,
            uID: TRAY_ICON_ID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_TRAY_ICON,
            hIcon: self.hicon,
            ..unsafe { std::mem::zeroed() }
        };
        let tip = format_tooltip(self.last_status.as_ref(), &self.settings.language);
        let wide: Vec<u16> = tip.encode_utf16().take(data.szTip.len() - 1).collect();
        data.szTip[..wide.len()].copy_from_slice(&wide);
        data
    }

    pub(super) fn add_tray_icon(&mut self) {
        self.rebuild_hicon();
        let mut data = self.build_notify_data();
        // SAFETY: valid initialized `NOTIFYICONDATAW`.
        unsafe {
            Shell_NotifyIconW(NIM_ADD, &raw mut data);
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            self.notify_version_4 = Shell_NotifyIconW(NIM_SETVERSION, &raw mut data) != 0;
        }
    }

    fn rebuild_hicon(&mut self) {
        let size = self.icon_size.max(16);
        let bgra = render_icon_bgra(self.icon_state, size, self.icon_dark_taskbar);
        let new_icon = create_hicon_from_bgra(&bgra, size);
        let old = self.hicon;
        self.hicon = new_icon;
        if !old.is_null() {
            // SAFETY: destroys our previous icon handle after replacement.
            unsafe {
                DestroyIcon(old);
            }
        }
    }

    pub(super) fn update_tray_icon(&mut self) {
        self.icon_state = IconState::from_status(self.last_status.as_ref());
        self.rebuild_hicon();
        let mut data = self.build_notify_data();
        // SAFETY: valid initialized `NOTIFYICONDATAW`.
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &raw mut data);
        }
    }

    pub(super) fn remove_tray_icon(&mut self) {
        let mut data = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.host_hwnd,
            uID: TRAY_ICON_ID,
            ..unsafe { std::mem::zeroed() }
        };
        // SAFETY: removes our icon from the notification area.
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &raw mut data);
            if !self.hicon.is_null() {
                DestroyIcon(self.hicon);
                self.hicon = null_mut();
            }
        }
    }

    pub(super) fn anchor_and_monitor_handle(
        &self,
    ) -> (ScreenRect, ScreenRect, ScreenRect, HMONITOR) {
        let mut icon_rc = RECT::default();
        let ident = NOTIFYICONIDENTIFIER {
            cbSize: std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: self.host_hwnd,
            uID: TRAY_ICON_ID,
            guidItem: Default::default(),
        };
        // SAFETY: queries notification icon rect; falls back to cursor position if unavailable.
        let ok = unsafe { Shell_NotifyIconGetRect(&ident, &raw mut icon_rc) };
        let icon_rect = if ok == 0 && icon_rc.right > icon_rc.left && icon_rc.bottom > icon_rc.top {
            ScreenRect {
                left: icon_rc.left,
                top: icon_rc.top,
                right: icon_rc.right,
                bottom: icon_rc.bottom,
            }
        } else {
            let mut pt = POINT::default();
            unsafe {
                let _ = GetCursorPos(&raw mut pt);
            }
            let sz = self.icon_size.max(16) as i32;
            ScreenRect {
                left: pt.x - sz / 2,
                top: pt.y - sz / 2,
                right: pt.x + sz / 2,
                bottom: pt.y + sz / 2,
            }
        };

        let anchor_pt = POINT {
            x: icon_rect.center_x(),
            y: icon_rect.center_y(),
        };
        // SAFETY: resolves the monitor owning the tray icon anchor.
        let hmon = unsafe { MonitorFromPoint(anchor_pt, MONITOR_DEFAULTTONEAREST) };
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..unsafe { std::mem::zeroed() }
        };
        let (work, mon) = if unsafe { GetMonitorInfoW(hmon, &raw mut mi) } != 0 {
            (
                ScreenRect {
                    left: mi.rcWork.left,
                    top: mi.rcWork.top,
                    right: mi.rcWork.right,
                    bottom: mi.rcWork.bottom,
                },
                ScreenRect {
                    left: mi.rcMonitor.left,
                    top: mi.rcMonitor.top,
                    right: mi.rcMonitor.right,
                    bottom: mi.rcMonitor.bottom,
                },
            )
        } else {
            let fallback = ScreenRect {
                left: 0,
                top: 0,
                right: 1280,
                bottom: 720,
            };
            (fallback, fallback)
        };
        (icon_rect, work, mon, hmon)
    }

    pub(super) fn anchor_and_monitor(&self) -> (ScreenRect, ScreenRect, ScreenRect) {
        let (icon_rect, work, mon, _hmon) = self.anchor_and_monitor_handle();
        (icon_rect, work, mon)
    }
}

/// Snapshot of everything `TrackPopupMenu` needs so the modal loop runs
/// completely outside `with_app`.
pub(super) struct MenuSnapshot {
    host_hwnd: windows_sys::Win32::Foundation::HWND,
    auto_checked: bool,
    paused: bool,
    autostart: bool,
    language: String,
}

impl TrayApp {
    pub(super) fn show_tray_notice(&self, title: &str, body: &str, is_error: bool) {
        let mut data = self.build_notify_data();
        data.uFlags |= NIF_INFO;
        data.dwInfoFlags = if is_error { NIIF_ERROR } else { NIIF_INFO };
        let title_w: Vec<u16> = title
            .encode_utf16()
            .take(data.szInfoTitle.len() - 1)
            .collect();
        data.szInfoTitle[..title_w.len()].copy_from_slice(&title_w);
        let body_w: Vec<u16> = body.encode_utf16().take(data.szInfo.len() - 1).collect();
        data.szInfo[..body_w.len()].copy_from_slice(&body_w);
        // SAFETY: valid initialized `NOTIFYICONDATAW` with NUL-terminated UTF-16 buffers.
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &raw mut data);
        }
    }

    pub(super) fn maybe_migrate_autostart(&self) {
        if let Ok(Some(cmd)) = read_autostart(AUTOSTART_VALUE_NAME) {
            if is_legacy_daemon_autostart(&cmd) {
                match std::env::current_exe() {
                    Ok(exe) => {
                        if let Err(err) = enable_autostart(AUTOSTART_VALUE_NAME, &exe) {
                            self.show_tray_notice(
                                "SunReactor",
                                &format!("Could not update login autostart: {err}"),
                                true,
                            );
                        }
                    }
                    Err(err) => {
                        self.show_tray_notice(
                            "SunReactor",
                            &format!("Could not update login autostart: {err}"),
                            true,
                        );
                    }
                }
            }
        }
    }

    pub(super) fn prepare_context_menu(&mut self) -> MenuSnapshot {
        self.click.on_explicit_close();
        self.close_panel();
        let paused = self.last_status.as_ref().is_some_and(|s| s.suspended);
        let auto_checked = self
            .last_status
            .as_ref()
            .is_some_and(|s| !s.suspended && !s.manual_override_active);
        let autostart = match read_autostart(AUTOSTART_VALUE_NAME) {
            Ok(Some(cmd)) => !is_legacy_daemon_autostart(&cmd),
            Ok(None) => false,
            Err(err) => {
                self.show_tray_notice(
                    "SunReactor",
                    &format!("Could not read login autostart: {err}"),
                    true,
                );
                false
            }
        };
        MenuSnapshot {
            host_hwnd: self.host_hwnd,
            auto_checked,
            paused,
            autostart,
            language: self.settings.language.clone(),
        }
    }

    pub(super) fn apply_context_menu_command(&mut self, cmd: u32, snapshot: &MenuSnapshot) {
        match cmd {
            MENU_AUTO => {
                for req in automatic_requests(self.last_status.as_ref()) {
                    self.pipe.send(None, req);
                }
                self.pipe.request_status_now();
            }
            MENU_PAUSE_1H => {
                let req = if snapshot.paused {
                    Request::Resume
                } else {
                    Request::Suspend { minutes: Some(60) }
                };
                self.pipe.send(None, req);
                self.pipe.request_status_now();
            }
            MENU_TERMINAL => {
                if !spawn_sibling("sunreactorctl.exe", &[], false) {
                    self.show_tray_notice(
                        "SunReactor",
                        "Could not start sunreactorctl.exe from the tray folder.",
                        true,
                    );
                }
            }
            MENU_COPY_REPORT => self.start_doctor_report(),
            MENU_AUTOSTART => {
                let res = if snapshot.autostart {
                    disable_autostart(AUTOSTART_VALUE_NAME).map_err(|e| e.to_string())
                } else {
                    std::env::current_exe()
                        .map_err(|e| e.to_string())
                        .and_then(|exe| {
                            enable_autostart(AUTOSTART_VALUE_NAME, &exe).map_err(|e| e.to_string())
                        })
                };
                if let Err(err) = res {
                    self.show_tray_notice(
                        "SunReactor",
                        &format!("Could not change login autostart: {err}"),
                        true,
                    );
                }
            }
            MENU_QUIT => {
                self.close_panel();
                self.remove_tray_icon();
                super::system::stop_daemon_cleanly();
                unsafe {
                    PostQuitMessage(0);
                }
            }
            _ => {}
        }
    }
}

pub(super) fn track_context_menu(snapshot: &MenuSnapshot, v4_wparam: Option<usize>) -> u32 {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return 0;
        }
        let append = |id: u32, label: &str, checked: bool| {
            let wide = to_wide_null(label);
            let flags = MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED };
            AppendMenuW(menu, flags, id as usize, wide.as_ptr());
        };
        let lang = snapshot.language.as_str();
        let pause_label = if snapshot.paused {
            tr(lang, "Resume Automatic Brightness").to_owned()
        } else {
            pause_one_hour_label(lang)
        };
        append(MENU_AUTO, tr(lang, "Automatic"), snapshot.auto_checked);
        append(MENU_PAUSE_1H, &pause_label, snapshot.paused);
        append(MENU_TERMINAL, tr(lang, "Open in Terminal…"), false);
        append(MENU_COPY_REPORT, tr(lang, "Copy report"), false);
        append(
            MENU_AUTOSTART,
            tr(lang, "Start at login"),
            snapshot.autostart,
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        append(MENU_QUIT, tr(lang, "Quit"), false);

        let pt = match v4_wparam.filter(|&w| w != 0) {
            Some(w) => POINT {
                x: (w as u32 & 0xFFFF) as i16 as i32,
                y: ((w as u32 >> 16) & 0xFFFF) as i16 as i32,
            },
            None => {
                let mut p = POINT::default();
                let _ = GetCursorPos(&raw mut p);
                p
            }
        };
        SetForegroundWindow(snapshot.host_hwnd);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            0,
            snapshot.host_hwnd,
            null(),
        ) as u32;
        // Required by Microsoft's TrackPopupMenu contract so the menu
        // dismisses cleanly on subsequent clicks.
        PostMessageW(snapshot.host_hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
        cmd
    }
}
