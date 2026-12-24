//! Windows notification-area host, layered popup window, live system settings,
//! single-instance guard, and native context menu.

use std::cell::RefCell;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::mpsc::{self, Receiver};
use std::time::Instant;

use sunreactor::ipc::{Request, Response, StatusResponse};
use sunreactor::platform::windows::autostart::{
    disable_autostart, enable_autostart, is_autostart_enabled, AUTOSTART_VALUE_NAME,
};
use sunreactor_panel::{Action, Input, Key, Panel, Rect, Settings};
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{
    GetLastError, GlobalFree, COLORREF, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, RECT,
    SIZE, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    CreateBitmap, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetMonitorInfoW,
    MonitorFromPoint, ScreenToClient, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC, MONITORINFO,
    MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows_sys::Win32::System::Ole::CF_UNICODETEXT;
use windows_sys::Win32::System::Power::{
    RegisterPowerSettingNotification, UnregisterPowerSettingNotification, POWERBROADCAST_SETTING,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE,
};
use windows_sys::Win32::System::RemoteDesktop::{
    WTSRegisterSessionNotification, WTSUnRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION,
};
use windows_sys::Win32::System::SystemServices::{
    GUID_CONSOLE_DISPLAY_STATE, GUID_MONITOR_POWER_ON,
};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForSystem, GetDpiForWindow, GetSystemMetricsForDpi, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_DOWN,
    VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SHIFT,
    VK_SPACE, VK_TAB, VK_UP,
};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconGetRect, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD,
    NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NIN_SELECT, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER,
    NOTIFYICON_VERSION_4,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon,
    DestroyMenu, DestroyWindow, DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW,
    KillTimer, LoadCursorW, PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW,
    SetForegroundWindow, SetTimer, SetWindowPos, ShowWindow, SystemParametersInfoW, TrackPopupMenu,
    TranslateMessage, UpdateLayeredWindow, UpdateLayeredWindowIndirect, CREATESTRUCTW,
    CW_USEDEFAULT, GWLP_USERDATA, HICON, HWND_TOPMOST, ICONINFO, IDC_ARROW, MF_CHECKED,
    MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND,
    PBT_APMSUSPEND, PBT_POWERSETTINGCHANGE, SM_CXSMICON, SPI_GETCLIENTAREAANIMATION,
    SWP_NOACTIVATE, SW_HIDE, SW_SHOW, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, ULW_ALPHA, UPDATELAYEREDWINDOWINFO, WA_INACTIVE, WM_ACTIVATE, WM_APP,
    WM_CAPTURECHANGED, WM_CONTEXTMENU, WM_CREATE, WM_DESTROY, WM_DPICHANGED,
    WM_DWMCOLORIZATIONCOLORCHANGED, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_NCCREATE, WM_POWERBROADCAST, WM_RBUTTONUP, WM_SETTINGCHANGE, WM_THEMECHANGED,
    WM_TIMER, WM_WTSSESSION_CHANGE, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP, WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
};

// `shellapi.h`: NIN_KEYSELECT = WM_USER + 1; `winuser.h`: WM_MOUSELEAVE = 0x02A3.
const NIN_KEYSELECT: u32 = 0x0401;
const WM_MOUSELEAVE: u32 = 0x02A3;

fn guid_eq(a: &GUID, b: &GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}

use crate::actions::{
    automatic_requests, load_theme_pref, save_theme_pref, sibling_exe_in_own_dir,
};
use crate::click::{ClickTracker, ToggleAction};
use crate::icon::{dpi_icon_size, render_icon_bgra, IconState};
use crate::pipe_client::{PipeClient, PipeEvent, WindowsPipeBackend};
use crate::placement::{place_panel, ScreenRect};
use crate::tooltip::format_tooltip;

const HOST_CLASS: &str = "SunReactorTrayHost";
const POPUP_CLASS: &str = "SunReactorTrayPopup";
const MUTEX_NAME: &str = r"Local\SunReactorTraySingleton";
const TRAY_ICON_ID: u32 = 1;

const WM_TRAY_ICON: u32 = WM_APP + 1;
const WM_PIPE_EVENT: u32 = WM_APP + 2;
const TIMER_PANEL_FRAME: usize = 1;
const TIMER_TEST_HOOK: usize = 2;

const MENU_AUTO: u32 = 1001;
const MENU_PAUSE_1H: u32 = 1002;
const MENU_TERMINAL: u32 = 1003;
const MENU_AUTOSTART: u32 = 1004;
const MENU_QUIT: u32 = 1005;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const WHEEL_DELTA: f32 = 120.0;

thread_local! {
    static APP: RefCell<Option<TrayApp>> = const { RefCell::new(None) };
}

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn theme_pref_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("SunReactor").join("tray-theme")
}

fn read_hkcu_dword(subkey: &str, value_name: &str) -> Option<u32> {
    let sub = to_wide_null(subkey);
    let val = to_wide_null(value_name);
    let mut hkey: HKEY = null_mut();
    // SAFETY: NUL-terminated UTF-16 key path, valid out-pointer.
    let code = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            sub.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &raw mut hkey,
        )
    };
    if code != 0 || hkey.is_null() {
        return None;
    }
    let mut data: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    let mut kind: u32 = 0;
    // SAFETY: `data` has `size` writable bytes.
    let res = unsafe {
        RegQueryValueExW(
            hkey,
            val.as_ptr(),
            null_mut(),
            &raw mut kind,
            (&raw mut data).cast(),
            &raw mut size,
        )
    };
    // SAFETY: matches successful `RegOpenKeyExW`.
    unsafe {
        RegCloseKey(hkey);
    }
    (res == 0).then_some(data)
}

fn system_dark_apps() -> bool {
    read_hkcu_dword(
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "AppsUseLightTheme",
    )
    .is_none_or(|v| v == 0)
}

fn system_dark_taskbar() -> bool {
    read_hkcu_dword(
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "SystemUsesLightTheme",
    )
    .is_none_or(|v| v == 0)
}

fn system_accent_rgb() -> Option<[u8; 3]> {
    // `AccentColor` is stored as ABGR (0xAABBGGRR).
    if let Some(abgr) = read_hkcu_dword(r"Software\Microsoft\Windows\DWM", "AccentColor") {
        let r = (abgr & 0xFF) as u8;
        let g = ((abgr >> 8) & 0xFF) as u8;
        let b = ((abgr >> 16) & 0xFF) as u8;
        return Some([r, g, b]);
    }
    // Fallback `ColorizationColor` is stored as ARGB (0xAARRGGBB).
    read_hkcu_dword(r"Software\Microsoft\Windows\DWM", "ColorizationColor").map(|argb| {
        [
            ((argb >> 16) & 0xFF) as u8,
            ((argb >> 8) & 0xFF) as u8,
            (argb & 0xFF) as u8,
        ]
    })
}

fn system_reduced_motion() -> bool {
    let mut enabled: i32 = 1;
    // SAFETY: `enabled` is a valid `BOOL` output pointer for `SPI_GETCLIENTAREAANIMATION`.
    let ok = unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut enabled).cast(), 0)
    };
    ok != 0 && enabled == 0
}

fn enable_per_monitor_dpi_v2() {
    // SAFETY: process-wide DPI awareness call before creating any windows.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

fn icon_pixel_size(hwnd: HWND) -> u32 {
    // SAFETY: queries current monitor/system DPI.
    let dpi = unsafe {
        let d = if !hwnd.is_null() {
            GetDpiForWindow(hwnd)
        } else {
            GetDpiForSystem()
        };
        if d == 0 {
            96
        } else {
            d
        }
    };
    // SAFETY: `SM_CXSMICON` returns the recommended notification-area icon width for `dpi`.
    let sm = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, dpi) };
    if sm > 0 {
        sm as u32
    } else {
        dpi_icon_size(dpi)
    }
}

fn create_hicon_from_bgra(bgra: &[u8], size: u32) -> HICON {
    let mut color_bits: *mut core::ffi::c_void = null_mut();
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size as i32,
            biHeight: -(size as i32), // top-down DIB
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

fn copy_text_to_clipboard(hwnd: HWND, text: &str) {
    let wide = to_wide_null(text);
    let byte_len = wide.len() * std::mem::size_of::<u16>();
    // SAFETY: standard Win32 clipboard protocol with `GMEM_MOVEABLE` owned by OS after `SetClipboardData`.
    unsafe {
        if OpenClipboard(hwnd) == 0 {
            return;
        }
        let _ = EmptyClipboard();
        let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len);
        if !hmem.is_null() {
            let ptr = GlobalLock(hmem);
            if !ptr.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr.cast(), wide.len());
                let _ = GlobalUnlock(hmem);
                if SetClipboardData(CF_UNICODETEXT as u32, hmem).is_null() {
                    let _ = GlobalFree(hmem);
                }
            } else {
                let _ = GlobalFree(hmem);
            }
        }
        let _ = CloseClipboard();
    }
}

fn spawn_sibling(file_name: &str, args: &[&str], no_window: bool) -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let Some(target) = sibling_exe_in_own_dir(&exe, file_name) else {
        return false;
    };
    if !target.is_file() {
        return false;
    }
    let mut cmd = std::process::Command::new(target);
    cmd.args(args);
    if no_window {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.spawn().is_ok()
}

fn maybe_start_daemon() {
    if std::env::var_os("SUNREACTOR_TRAY_NO_AUTOSTART").is_some() {
        return;
    }
    // Check quickly if daemon is already listening on its named pipe.
    if let Ok(sock) = sunreactor::platform::windows::pipe::ControlSocket::from_runtime() {
        if sock
            .send_request(&sunreactor::ipc::RequestEnvelope::new(Request::Ping))
            .is_ok()
        {
            return;
        }
    }
    let _ = spawn_sibling("sunreactord.exe", &[], true);
}

fn copy_doctor_report(hwnd: HWND) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(ctl) = sibling_exe_in_own_dir(&exe, "sunreactorctl.exe") else {
        return;
    };
    if !ctl.is_file() {
        return;
    }
    if let Ok(out) = std::process::Command::new(ctl)
        .args(["doctor", "--report"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            copy_text_to_clipboard(hwnd, &text);
        }
    }
}

fn write_bmp_bgra(
    path: &std::path::Path,
    bgra: &[u8],
    width: u32,
    height: u32,
) -> std::io::Result<()> {
    let mut out = Vec::with_capacity(54 + bgra.len());
    let file_size = (54 + bgra.len()) as u32;
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&file_size.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes()); // BITMAPINFOHEADER size
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&(-(height as i32)).to_le_bytes()); // top-down
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&32u16.to_le_bytes()); // bpp
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    out.extend_from_slice(&(bgra.len() as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(bgra);
    std::fs::write(path, out)
}

struct DibSurface {
    hdc: HDC,
    bitmap: HBITMAP,
    old_obj: *mut core::ffi::c_void,
    bits: *mut u8,
    width: u32,
    height: u32,
}

impl DibSurface {
    fn new(width: u32, height: u32) -> Option<Self> {
        let mut bits: *mut core::ffi::c_void = null_mut();
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32), // top-down premultiplied BGRA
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
        // SAFETY: creates a compatible DC + top-down 32-bit DIB section.
        unsafe {
            let hdc = CreateCompatibleDC(null_mut());
            if hdc.is_null() {
                return None;
            }
            let bitmap = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &raw mut bits, null_mut(), 0);
            if bitmap.is_null() || bits.is_null() {
                if !bitmap.is_null() {
                    DeleteObject(bitmap.cast());
                }
                DeleteDC(hdc);
                return None;
            }
            let old_obj = SelectObject(hdc, bitmap.cast());
            Some(Self {
                hdc,
                bitmap,
                old_obj,
                bits: bits.cast(),
                width,
                height,
            })
        }
    }

    fn upload(&self, pixels: &[u8]) {
        let expected = self.width as usize * self.height as usize * 4;
        if pixels.len() >= expected {
            // SAFETY: `self.bits` holds `expected` writable bytes matching `width x height x 4`.
            unsafe {
                std::ptr::copy_nonoverlapping(pixels.as_ptr(), self.bits, expected);
            }
        }
    }
}

impl Drop for DibSurface {
    fn drop(&mut self) {
        // SAFETY: restores original bitmap selection and frees GDI handles.
        unsafe {
            SelectObject(self.hdc, self.old_obj);
            DeleteObject(self.bitmap.cast());
            DeleteDC(self.hdc);
        }
    }
}

struct TrayApp {
    host_hwnd: HWND,
    popup_hwnd: HWND,
    msg_taskbar_created: u32,
    msg_open_panel: u32,
    hicon: HICON,
    icon_state: IconState,
    icon_dark_taskbar: bool,
    icon_size: u32,
    dpi: u32,
    click: ClickTracker,
    panel: Option<Panel>,
    surface: Option<DibSurface>,
    last_status: Option<StatusResponse>,
    last_offline: bool,
    received_any_pipe_event: bool,
    tracking_mouse_leave: bool,
    pipe: PipeClient,
    pipe_rx: Receiver<PipeEvent>,
    power_display_handle: isize,
    power_monitor_handle: isize,
    theme_path: PathBuf,
    settings: Settings,
    screenshot_path: Option<PathBuf>,
    screenshot_done: bool,
    memtest_mode: bool,
    memtest_stage: u8,
}

impl TrayApp {
    fn refresh_system_settings(&mut self) {
        let dpi = unsafe {
            let d = GetDpiForWindow(self.popup_hwnd);
            if d == 0 {
                GetDpiForSystem().max(96)
            } else {
                d
            }
        };
        self.dpi = dpi;
        let scale = dpi as f32 / 96.0;
        let dark_apps = system_dark_apps();
        let dark_taskbar = system_dark_taskbar();
        let reduced_motion = system_reduced_motion();
        let accent = system_accent_rgb();

        let new_settings = Settings {
            theme: load_theme_pref(&self.theme_path),
            language: String::from("en"),
            dark: dark_apps,
            reduced_motion,
            scale,
            hour12: false,
            max_height: (720.0 * scale).round() as u32,
            start_command: String::from("sunreactord.exe"),
            accent,
        };
        self.settings = new_settings.clone();
        if let Some(panel) = &mut self.panel {
            panel.set_settings(new_settings);
        }

        let new_icon_size = icon_pixel_size(self.host_hwnd);
        if dark_taskbar != self.icon_dark_taskbar || new_icon_size != self.icon_size {
            self.icon_dark_taskbar = dark_taskbar;
            self.icon_size = new_icon_size;
            self.update_tray_icon();
        }
    }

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
        let tip = format_tooltip(self.last_status.as_ref());
        let wide: Vec<u16> = tip.encode_utf16().take(data.szTip.len() - 1).collect();
        data.szTip[..wide.len()].copy_from_slice(&wide);
        data
    }

    fn add_tray_icon(&mut self) {
        self.rebuild_hicon();
        let mut data = self.build_notify_data();
        // SAFETY: valid initialized `NOTIFYICONDATAW`.
        unsafe {
            Shell_NotifyIconW(NIM_ADD, &raw mut data);
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            Shell_NotifyIconW(NIM_SETVERSION, &raw mut data);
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

    fn update_tray_icon(&mut self) {
        self.icon_state = IconState::from_status(self.last_status.as_ref());
        self.rebuild_hicon();
        let mut data = self.build_notify_data();
        // SAFETY: valid initialized `NOTIFYICONDATAW`.
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &raw mut data);
        }
    }

    fn remove_tray_icon(&mut self) {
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

    fn anchor_and_monitor(&self) -> (ScreenRect, ScreenRect, ScreenRect) {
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
        (icon_rect, work, mon)
    }

    fn open_panel(&mut self, from_keyboard: bool) {
        self.refresh_system_settings();
        let now = Instant::now();
        let mut panel = Panel::new(self.settings.clone());
        if let Some(status) = &self.last_status {
            panel.receive(
                None,
                Response::Status {
                    status: status.clone(),
                },
                now,
            );
        } else if self.last_offline {
            panel.disconnected(now);
        }
        panel.input(Input::Focus(true), now);
        if from_keyboard {
            panel.input(
                Input::Key {
                    key: Key::Tab,
                    shift: false,
                },
                now,
            );
        }
        let actions = panel.take_actions();
        self.panel = Some(panel);
        self.pipe.set_panel_open(true);
        self.dispatch_actions(actions);
        self.present_panel(true);
        unsafe {
            ShowWindow(self.popup_hwnd, SW_SHOW);
            SetForegroundWindow(self.popup_hwnd);
        }
    }

    fn close_panel(&mut self) {
        unsafe {
            ShowWindow(self.popup_hwnd, SW_HIDE);
            KillTimer(self.popup_hwnd, TIMER_PANEL_FRAME);
        }
        self.tracking_mouse_leave = false;
        self.pipe.set_panel_open(false);
        // Drop the panel AND its backing DIB surface so all open-panel memory is freed.
        self.panel = None;
        self.surface = None;
    }

    fn present_panel(&mut self, first_show: bool) {
        let now = Instant::now();
        let (width, height, changed, next_frame, full_update, actions) = {
            let Some(panel) = &mut self.panel else {
                return;
            };
            let frame = panel.render(now);
            let (width, height, changed, next_frame) =
                (frame.width, frame.height, frame.changed, frame.next_frame);
            let mut full_update = first_show;
            if width > 0 && height > 0 {
                let need_new_surface = self
                    .surface
                    .as_ref()
                    .is_none_or(|s| s.width != width || s.height != height);
                if need_new_surface {
                    self.surface = DibSurface::new(width, height);
                    full_update = true;
                }
                if let Some(surface) = &self.surface {
                    surface.upload(frame.pixels);
                }
            }
            let actions = panel.take_actions();
            (width, height, changed, next_frame, full_update, actions)
        };

        if width > 0 && height > 0 {
            if let Some(surface) = &self.surface {
                self.blit_layered(surface, width, height, changed, full_update);
            }
        }

        if let Some(wait) = next_frame {
            let ms = (wait.as_millis() as u32).max(16);
            unsafe {
                SetTimer(self.popup_hwnd, TIMER_PANEL_FRAME, ms, None);
            }
        } else {
            unsafe {
                KillTimer(self.popup_hwnd, TIMER_PANEL_FRAME);
            }
        }

        if !actions.is_empty() {
            self.dispatch_actions(actions);
        }
    }

    fn blit_layered(
        &self,
        surface: &DibSurface,
        width: u32,
        height: u32,
        changed: Option<Rect>,
        full_update: bool,
    ) {
        if !full_update && changed.is_none() {
            return;
        }
        let (icon_rect, work, mon) = self.anchor_and_monitor();
        let (x, y) = place_panel(icon_rect, work, mon, width, height, self.dpi);
        let dst = POINT { x, y };
        let size = SIZE {
            cx: width as i32,
            cy: height as i32,
        };
        let src = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };

        unsafe {
            SetWindowPos(
                self.popup_hwnd,
                HWND_TOPMOST,
                x,
                y,
                width as i32,
                height as i32,
                SWP_NOACTIVATE,
            );
            if !full_update {
                if let Some(r) = changed {
                    let dirty = RECT {
                        left: r.x as i32,
                        top: r.y as i32,
                        right: (r.x + r.width) as i32,
                        bottom: (r.y + r.height) as i32,
                    };
                    let info = UPDATELAYEREDWINDOWINFO {
                        cbSize: std::mem::size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
                        hdcDst: null_mut(),
                        pptDst: &dst,
                        psize: &size,
                        hdcSrc: surface.hdc,
                        pptSrc: &src,
                        crKey: 0 as COLORREF,
                        pblend: &blend,
                        dwFlags: ULW_ALPHA,
                        prcDirty: &dirty,
                    };
                    if UpdateLayeredWindowIndirect(self.popup_hwnd, &info) != 0 {
                        return;
                    }
                }
            }
            let _ = UpdateLayeredWindow(
                self.popup_hwnd,
                null_mut(),
                &dst,
                &size,
                surface.hdc,
                &src,
                0,
                &blend,
                ULW_ALPHA,
            );
        }
    }

    fn dispatch_actions(&mut self, actions: Vec<Action>) {
        let mut should_close = false;
        for action in actions {
            match action {
                Action::Send { id, request } => self.pipe.send(Some(id), request),
                Action::ThemeChosen(theme) => {
                    let _ = save_theme_pref(&self.theme_path, &theme);
                    self.settings.theme = crate::actions::normalize_theme(&theme);
                    if let Some(panel) = &mut self.panel {
                        panel.set_settings(self.settings.clone());
                    }
                }
                Action::CopyText(text) => copy_text_to_clipboard(self.popup_hwnd, &text),
                Action::CopyDoctorReport => copy_doctor_report(self.popup_hwnd),
                Action::OpenTerminalInterface => {
                    let _ = spawn_sibling("sunreactorctl.exe", &[], false);
                }
                Action::Close => should_close = true,
            }
        }
        if should_close {
            self.click.on_explicit_close();
            self.close_panel();
        }
    }

    fn drain_pipe_events(&mut self) {
        let now = Instant::now();
        let mut icon_dirty = false;
        let mut panel_dirty = false;

        while let Ok(ev) = self.pipe_rx.try_recv() {
            self.received_any_pipe_event = true;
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
        self.maybe_run_test_hook();
    }

    fn maybe_run_test_hook(&mut self) {
        if self.screenshot_done || !self.received_any_pipe_event {
            return;
        }
        if let Some(path) = self.screenshot_path.clone() {
            if let Some(panel) = &mut self.panel {
                let frame = panel.render(Instant::now());
                if frame.width > 0 && frame.height > 0 {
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
        }
    }

    fn show_context_menu(&mut self) {
        self.click.on_explicit_close();
        self.close_panel();
        let paused = self.last_status.as_ref().is_some_and(|s| s.suspended);
        let autostart = is_autostart_enabled(AUTOSTART_VALUE_NAME).unwrap_or(false);

        unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return;
            }
            let append = |id: u32, label: &str, checked: bool| {
                let wide = to_wide_null(label);
                let flags = MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED };
                AppendMenuW(menu, flags, id as usize, wide.as_ptr());
            };
            append(
                MENU_AUTO,
                "Automatic",
                self.last_status
                    .as_ref()
                    .is_some_and(|s| !s.suspended && !s.manual_override_active),
            );
            append(
                MENU_PAUSE_1H,
                if paused { "Resume" } else { "Pause for 1 hour" },
                paused,
            );
            append(MENU_TERMINAL, "Terminal interface", false);
            append(MENU_AUTOSTART, "Start at login", autostart);
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            append(MENU_QUIT, "Quit", false);

            let mut pt = POINT::default();
            let _ = GetCursorPos(&raw mut pt);
            SetForegroundWindow(self.host_hwnd);
            let cmd = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON,
                pt.x,
                pt.y,
                0,
                self.host_hwnd,
                null(),
            ) as u32;
            DestroyMenu(menu);

            match cmd {
                MENU_AUTO => {
                    for req in automatic_requests(self.last_status.as_ref()) {
                        self.pipe.send(None, req);
                    }
                    self.pipe.request_status_now();
                }
                MENU_PAUSE_1H => {
                    let req = if paused {
                        Request::Resume
                    } else {
                        Request::Suspend { minutes: Some(60) }
                    };
                    self.pipe.send(None, req);
                    self.pipe.request_status_now();
                }
                MENU_TERMINAL => {
                    let _ = spawn_sibling("sunreactorctl.exe", &[], false);
                }
                MENU_AUTOSTART => {
                    if autostart {
                        let _ = disable_autostart(AUTOSTART_VALUE_NAME);
                    } else if let Ok(exe) = std::env::current_exe() {
                        if let Some(daemon) = sibling_exe_in_own_dir(&exe, "sunreactord.exe") {
                            let _ = enable_autostart(AUTOSTART_VALUE_NAME, &daemon);
                        }
                    }
                }
                MENU_QUIT => {
                    self.remove_tray_icon();
                    PostQuitMessage(0);
                }
                _ => {}
            }
        }
    }

    fn handle_panel_input(&mut self, input: Input) {
        let now = Instant::now();
        if let Some(panel) = &mut self.panel {
            panel.input(input, now);
            let actions = panel.take_actions();
            if !actions.is_empty() {
                self.dispatch_actions(actions);
            }
        }
        if self.panel.is_some() {
            self.present_panel(false);
        }
    }
}

fn map_virtual_key(vk: u16) -> Option<Key> {
    match vk {
        VK_TAB => Some(Key::Tab),
        VK_LEFT => Some(Key::Left),
        VK_RIGHT => Some(Key::Right),
        VK_UP => Some(Key::Up),
        VK_DOWN => Some(Key::Down),
        VK_PRIOR => Some(Key::PageUp),
        VK_NEXT => Some(Key::PageDown),
        VK_HOME => Some(Key::Home),
        VK_END => Some(Key::End),
        VK_RETURN => Some(Key::Enter),
        VK_SPACE => Some(Key::Space),
        VK_ESCAPE => Some(Key::Escape),
        _ => None,
    }
}

fn mouse_xy(lparam: LPARAM) -> (f32, f32) {
    let x = (lparam as u32 & 0xFFFF) as i16 as f32;
    let y = ((lparam as u32 >> 16) & 0xFFFF) as i16 as f32;
    (x, y)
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

    APP.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let Some(app) = borrow.as_mut() else {
            return;
        };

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
                match ev {
                    NIN_SELECT | WM_LBUTTONUP => match app.click.on_icon_activate(Instant::now()) {
                        ToggleAction::Open => app.open_panel(false),
                        ToggleAction::Close => app.close_panel(),
                        ToggleAction::Ignore => {}
                    },
                    NIN_KEYSELECT => match app.click.on_icon_activate(Instant::now()) {
                        ToggleAction::Open => app.open_panel(true),
                        ToggleAction::Close => app.close_panel(),
                        ToggleAction::Ignore => {}
                    },
                    WM_CONTEXTMENU | WM_RBUTTONUP => app.show_context_menu(),
                    _ => {}
                }
                handled = true;
            }
            WM_PIPE_EVENT => {
                app.drain_pipe_events();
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
                match wparam as u32 {
                    PBT_APMSUSPEND => app.pipe.set_display_off(true),
                    PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => {
                        app.pipe.set_display_off(false);
                    }
                    PBT_POWERSETTINGCHANGE if lparam != 0 => {
                        let setting = &*(lparam as *const POWERBROADCAST_SETTING);
                        if (guid_eq(&setting.PowerSetting, &GUID_CONSOLE_DISPLAY_STATE)
                            || guid_eq(&setting.PowerSetting, &GUID_MONITOR_POWER_ON))
                            && setting.DataLength >= 4
                        {
                            // SAFETY: `POWERBROADCAST_SETTING::Data` is a trailing flexible byte
                            // array whose length is guaranteed by `DataLength >= 4`.
                            let val = unsafe {
                                std::ptr::read_unaligned(setting.Data.as_ptr().cast::<u32>())
                            };
                            app.pipe.set_display_off(val == 0);
                        }
                    }
                    _ => {}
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
        let cs = &*(lparam as *const CREATESTRUCTW);
        let _ = cs;
        return 1;
    }

    let mut handled = false;
    let result = 0isize;

    APP.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let Some(app) = borrow.as_mut() else {
            return;
        };

        match msg {
            WM_ACTIVATE => {
                let state = (wparam as u32) & 0xFFFF;
                if state == WA_INACTIVE {
                    if app.click.on_focus_lost(Instant::now()) {
                        app.close_panel();
                    }
                } else {
                    app.handle_panel_input(Input::Focus(true));
                }
                handled = true;
            }
            WM_MOUSEMOVE => {
                if !app.tracking_mouse_leave {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    if TrackMouseEvent(&raw mut tme) != 0 {
                        app.tracking_mouse_leave = true;
                    }
                }
                let (x, y) = mouse_xy(lparam);
                app.handle_panel_input(Input::PointerMoved { x, y });
                handled = true;
            }
            WM_MOUSELEAVE => {
                app.tracking_mouse_leave = false;
                app.handle_panel_input(Input::PointerLeft);
                handled = true;
            }
            WM_LBUTTONDOWN => {
                SetCapture(hwnd);
                let (x, y) = mouse_xy(lparam);
                app.handle_panel_input(Input::PointerDown { x, y });
                handled = true;
            }
            WM_LBUTTONUP => {
                let _ = ReleaseCapture();
                let (x, y) = mouse_xy(lparam);
                app.handle_panel_input(Input::PointerUp { x, y });
                handled = true;
            }
            WM_CAPTURECHANGED => {
                app.handle_panel_input(Input::PointerLeft);
                handled = true;
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam as u32 >> 16) & 0xFFFF) as i16 as f32;
                let mut pt = POINT {
                    x: (lparam as u32 & 0xFFFF) as i16 as i32,
                    y: ((lparam as u32 >> 16) & 0xFFFF) as i16 as i32,
                };
                let _ = ScreenToClient(hwnd, &raw mut pt);
                app.handle_panel_input(Input::Wheel {
                    x: pt.x as f32,
                    y: pt.y as f32,
                    steps: delta / WHEEL_DELTA,
                });
                handled = true;
            }
            WM_KEYDOWN => {
                if let Some(key) = map_virtual_key(wparam as u16) {
                    let shift = GetKeyState(VK_SHIFT as i32) < 0;
                    app.handle_panel_input(Input::Key { key, shift });
                    handled = true;
                }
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

    if handled {
        result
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

        let mutex = CreateMutexW(null(), 0, mutex_name.as_ptr());
        if !mutex.is_null() && GetLastError() == ERROR_ALREADY_EXISTS {
            let existing = FindWindowW(host_class.as_ptr(), null());
            if !existing.is_null() {
                PostMessageW(existing, msg_open_panel, 0, 0);
            }
            return 0;
        }

        maybe_start_daemon();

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
        let notify_hwnd = host_hwnd as usize;
        let pipe = PipeClient::spawn(WindowsPipeBackend, move |ev| {
            let _ = tx.send(ev);
            PostMessageW(notify_hwnd as HWND, WM_PIPE_EVENT, 0, 0);
        });

        let screenshot_path = std::env::var_os("SUNREACTOR_TRAY_SCREENSHOT").map(PathBuf::from);
        let memtest_mode = std::env::var_os("SUNREACTOR_TRAY_MEMTEST").is_some();
        let auto_open = std::env::var_os("SUNREACTOR_TRAY_AUTO_OPEN").is_some();

        let mut app = TrayApp {
            host_hwnd,
            popup_hwnd,
            msg_taskbar_created,
            msg_open_panel,
            hicon: null_mut(),
            icon_state: IconState::Offline,
            icon_dark_taskbar: system_dark_taskbar(),
            icon_size: icon_pixel_size(host_hwnd),
            dpi: 96,
            click: ClickTracker::new(),
            panel: None,
            surface: None,
            last_status: None,
            last_offline: false,
            received_any_pipe_event: false,
            tracking_mouse_leave: false,
            pipe,
            pipe_rx: rx,
            power_display_handle,
            power_monitor_handle,
            theme_path: theme_pref_path(),
            settings: Settings::default(),
            screenshot_path,
            screenshot_done: false,
            memtest_mode,
            memtest_stage: 0,
        };
        app.refresh_system_settings();
        app.add_tray_icon();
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
        let _ = GWLP_USERDATA;
    }
    0
}
