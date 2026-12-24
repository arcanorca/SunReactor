//! Live Windows system settings, DPI helpers, clipboard, sibling process
//! launching (own directory only), and BMP screenshot dump for Wine checks.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
#[cfg(feature = "test-hooks")]
use std::path::Path;
use std::path::PathBuf;
use std::ptr::{null, null_mut};

use sunreactor::ipc::Request;
use sunreactor_panel::{Clock, Settings};
use windows_sys::Win32::Foundation::{GlobalFree, HWND};
use windows_sys::Win32::Globalization::{
    GetLocaleInfoEx, GetUserPreferredUILanguages, LOCALE_SAM, LOCALE_SPM, LOCALE_SSHORTTIME,
    MUI_LANGUAGE_NAME,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows_sys::Win32::System::Ole::CF_UNICODETEXT;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE,
};
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForMonitor, GetDpiForSystem, GetDpiForWindow, GetSystemMetricsForDpi,
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, MDT_EFFECTIVE_DPI,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SM_CXSMICON, SPI_GETCLIENTAREAANIMATION,
};

use super::TrayApp;
use crate::actions::{load_theme_pref, sibling_exe_in_own_dir};
use crate::i18n::map_windows_locale;
use crate::icon::dpi_icon_size;
use crate::placement::max_panel_height;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub(super) fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

pub(super) fn theme_pref_path() -> PathBuf {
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

pub(super) fn system_dark_taskbar() -> bool {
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

fn locale_string(lctype: u32) -> Option<String> {
    // SAFETY: `null()` selects `LOCALE_NAME_USER_DEFAULT`; first call queries required length.
    let needed = unsafe { GetLocaleInfoEx(null(), lctype, null_mut(), 0) };
    if needed <= 0 {
        return None;
    }
    let mut buf = vec![0u16; needed as usize];
    // SAFETY: `buf` has `needed` UTF-16 code units.
    let written = unsafe { GetLocaleInfoEx(null(), lctype, buf.as_mut_ptr(), needed) };
    if written <= 0 {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..end]))
}

/// Reads the user's regional short-time pattern and AM/PM markers verbatim.
fn system_clock() -> Option<Clock> {
    let pattern = locale_string(LOCALE_SSHORTTIME)?;
    if pattern.is_empty() {
        return None;
    }
    Some(Clock {
        pattern,
        am: locale_string(LOCALE_SAM).unwrap_or_default(),
        pm: locale_string(LOCALE_SPM).unwrap_or_default(),
    })
}

pub(super) fn enable_per_monitor_dpi_v2() {
    // SAFETY: process-wide DPI awareness call before creating any windows.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

pub(super) fn icon_pixel_size(hwnd: HWND) -> u32 {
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

pub(super) fn copy_text_to_clipboard(hwnd: HWND, text: &str) {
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

pub(super) fn spawn_sibling(file_name: &str, args: &[&str], no_window: bool) -> bool {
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

pub(super) fn stop_daemon_cleanly() {
    use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, HANDLE};
    use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows_sys::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, OpenProcessToken, WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION,
        PROCESS_SYNCHRONIZE,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GetWindowThreadProcessId, PostMessageW, WM_CLOSE,
    };

    const DAEMON_STOP_TIMEOUT_MS: u32 = 3_000;

    fn process_user_sid(pid: u32) -> Option<String> {
        unsafe {
            let proc_handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if proc_handle.is_null() {
                return None;
            }
            let mut token: HANDLE = null_mut();
            let ok = OpenProcessToken(proc_handle, TOKEN_QUERY, &raw mut token) != 0;
            CloseHandle(proc_handle);
            if !ok || token.is_null() {
                return None;
            }
            let mut len = 0u32;
            let _ = GetTokenInformation(token, TokenUser, null_mut(), 0, &raw mut len);
            if len == 0 {
                CloseHandle(token);
                return None;
            }
            let mut buf = vec![0u64; (len as usize).div_ceil(8)];
            let got =
                GetTokenInformation(token, TokenUser, buf.as_mut_ptr().cast(), len, &raw mut len)
                    != 0;
            CloseHandle(token);
            if !got {
                return None;
            }
            let token_user = &*buf.as_ptr().cast::<TOKEN_USER>();
            let mut sid_ptr: *mut u16 = null_mut();
            if ConvertSidToStringSidW(token_user.User.Sid, &raw mut sid_ptr) == 0
                || sid_ptr.is_null()
            {
                return None;
            }
            let mut n = 0usize;
            while *sid_ptr.add(n) != 0 {
                n += 1;
            }
            let sid = String::from_utf16_lossy(std::slice::from_raw_parts(sid_ptr, n));
            LocalFree(sid_ptr.cast());
            Some(sid)
        }
    }

    let Ok(my_sid) = sunreactor::platform::windows::security::get_current_user_sid() else {
        return;
    };
    let class = to_wide_null("SunReactorEventWindow");
    let title = to_wide_null("SunReactor Events");
    // SAFETY: finds the daemon's hidden event window and verifies same user SID
    // before sending WM_CLOSE; waits up to 3 s, never calls TerminateProcess.
    unsafe {
        let hwnd = FindWindowW(class.as_ptr(), title.as_ptr());
        if hwnd.is_null() {
            return;
        }
        let mut pid: u32 = 0;
        let _ = GetWindowThreadProcessId(hwnd, &raw mut pid);
        if pid == 0 {
            return;
        }
        if process_user_sid(pid).as_deref() != Some(my_sid.as_str()) {
            return;
        }
        let wait_handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        let _ = PostMessageW(hwnd, WM_CLOSE, 0, 0);
        if !wait_handle.is_null() {
            let _ = WaitForSingleObject(wait_handle, DAEMON_STOP_TIMEOUT_MS);
            CloseHandle(wait_handle);
        }
    }
}

pub(super) fn maybe_start_daemon() {
    #[cfg(feature = "test-hooks")]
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

fn fallback_report(reason: &str) -> String {
    let mut out = String::from("# SunReactor bug report (tray fallback)\n\n");
    out.push_str(&format!("- SunReactor: {}\n", sunreactor::version()));
    out.push_str(&format!("- Report collector error: {reason}\n"));
    let daemon_status = match sunreactor::platform::windows::pipe::ControlSocket::from_runtime() {
        Ok(sock) => {
            match sock.send_request(&sunreactor::ipc::RequestEnvelope::new(Request::Ping)) {
                Ok(_) => String::from("Reachable"),
                Err(err) => format!("Not reachable: {err}"),
            }
        }
        Err(err) => format!("Pipe unavailable: {err}"),
    };
    out.push_str(&format!("- Daemon: {daemon_status}\n"));
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = sibling_exe_in_own_dir(&exe, "sunreactord.exe") {
            out.push_str(&format!(
                "- sunreactord.exe beside tray: {}\n",
                if d.is_file() { "present" } else { "MISSING" }
            ));
        }
    }
    if let Ok(dir) = sunreactor::paths::config_dir() {
        let log_path = dir.join(sunreactor::runtime::logging::DAEMON_LOG_FILE_NAME);
        if let Some(tail) = sunreactor::runtime::logging::read_log_tail(&log_path, 25) {
            let ctx = sunreactor::doctor_report::RedactionContext::from_environment();
            out.push_str("\n## Daemon log (tail)\n\n```text\n");
            out.push_str(&sunreactor::doctor_report::redact_log_tail(&tail, &ctx));
            out.push_str("\n```\n");
        }
    }
    out
}

pub(super) fn collect_doctor_report() -> Result<String, String> {
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(e) => return Ok(fallback_report(&e.to_string())),
    };
    let Some(ctl) = sibling_exe_in_own_dir(&exe, "sunreactorctl.exe") else {
        return Ok(fallback_report("could not resolve tray folder"));
    };
    if !ctl.is_file() {
        return Ok(fallback_report(
            "sunreactorctl.exe not found in tray folder",
        ));
    }
    let out = match std::process::Command::new(ctl)
        .args(["doctor", "--report"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        Ok(out) => out,
        Err(e) => return Ok(fallback_report(&e.to_string())),
    };
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let detail = stderr.trim();
        let reason = if detail.is_empty() {
            format!("exit status {}", out.status)
        } else {
            detail.chars().take(160).collect()
        };
        Ok(fallback_report(&reason))
    }
}

#[cfg(feature = "test-hooks")]
pub(super) fn write_bmp_bgra(
    path: &Path,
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
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&(-(height as i32)).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(bgra.len() as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(bgra);
    std::fs::write(path, out)
}

fn system_ui_language() -> &'static str {
    let mut num_langs: u32 = 0;
    let mut buf_len: u32 = 0;
    // SAFETY: queries required buffer size for MUI_LANGUAGE_NAME multi-sz list.
    let ok = unsafe {
        GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &raw mut num_langs,
            null_mut(),
            &raw mut buf_len,
        )
    };
    if ok == 0 || num_langs == 0 || buf_len == 0 {
        return "en";
    }
    let mut buf = vec![0u16; buf_len as usize];
    let ok = unsafe {
        GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &raw mut num_langs,
            buf.as_mut_ptr(),
            &raw mut buf_len,
        )
    };
    if ok == 0 {
        return "en";
    }
    // First NUL-terminated string is the user's top preferred UI language.
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let first = String::from_utf16_lossy(&buf[..end]);
    map_windows_locale(&first)
}

impl TrayApp {
    pub(super) fn refresh_system_settings(&mut self) {
        let (_icon_rect, work, _mon, hmon) = self.anchor_and_monitor_handle();
        let dpi = unsafe {
            let mut dpi_x: u32 = 0;
            let mut dpi_y: u32 = 0;
            if !hmon.is_null()
                && GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &raw mut dpi_x, &raw mut dpi_y) == 0
                && dpi_x >= 96
            {
                dpi_x
            } else {
                let d = GetDpiForWindow(self.popup_hwnd);
                if d == 0 {
                    GetDpiForSystem().max(96)
                } else {
                    d
                }
            }
        };
        self.dpi = dpi;
        let scale = dpi as f32 / 96.0;
        let dark_apps = system_dark_apps();
        let dark_taskbar = system_dark_taskbar();
        let reduced_motion = system_reduced_motion();
        let accent = system_accent_rgb();

        let language = system_ui_language();
        let new_settings = Settings {
            theme: load_theme_pref(&self.theme_path),
            language: String::from(language),
            dark: dark_apps,
            reduced_motion,
            scale,
            clock: system_clock(),
            max_height: max_panel_height(work, dpi),
            start_command: String::from("sunreactord.exe"),
            accent,
        };
        let lang_changed = self.settings.language != new_settings.language;
        self.settings = new_settings.clone();
        if let Some(panel) = &mut self.panel {
            panel.set_settings(new_settings);
        }

        let new_icon_size = icon_pixel_size(self.host_hwnd);
        if dark_taskbar != self.icon_dark_taskbar || new_icon_size != self.icon_size || lang_changed
        {
            self.icon_dark_taskbar = dark_taskbar;
            self.icon_size = new_icon_size;
            self.update_tray_icon();
        }
    }
}
