//! Per-user login autostart on Windows via `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
//!
//! No administrator rights are required. Kept as standalone functions so
//! `sunreactorctl setup` can call them later once the cross-platform setup flow lands.

use std::path::Path;

pub const AUTOSTART_RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const AUTOSTART_VALUE_NAME: &str = "SunReactor";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AutostartError {
    #[error("Windows registry call `{step}` failed (Win32 error {code})")]
    Registry { step: &'static str, code: u32 },
}

/// Formats the quoted command line written to the per-user Run key.
#[must_use]
pub fn autostart_command(exe_path: &Path) -> String {
    format!("\"{}\"", exe_path.to_string_lossy().trim_matches('"'))
}

/// Encodes the quoted Run-key command line directly as NUL-terminated UTF-16
/// so Windows paths never go through a lossy UTF-8 conversion.
#[cfg(any(target_os = "windows", test))]
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn autostart_command_wide(exe_path: &Path) -> Vec<u16> {
    #[cfg(target_os = "windows")]
    let mut wide: Vec<u16> = {
        use std::os::windows::ffi::OsStrExt;
        exe_path.as_os_str().encode_wide().collect()
    };
    #[cfg(not(target_os = "windows"))]
    let mut wide: Vec<u16> = exe_path.to_string_lossy().encode_utf16().collect();

    let quote = u16::from(b'"');
    while wide.first() == Some(&quote) {
        wide.remove(0);
    }
    while wide.last() == Some(&quote) {
        wide.pop();
    }

    let mut out = Vec::with_capacity(wide.len() + 3);
    out.push(quote);
    out.extend(wide);
    out.push(quote);
    out.push(0);
    out
}

#[cfg(target_os = "windows")]
pub use win32::{disable_autostart, enable_autostart, is_autostart_enabled, read_autostart};

#[cfg(target_os = "windows")]
mod win32 {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr::null_mut;

    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
        HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ,
    };

    use super::{autostart_command_wide, AutostartError, AUTOSTART_RUN_KEY};

    fn to_wide_null(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    struct RegKey(HKEY);

    impl Drop for RegKey {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` was opened by `RegOpenKeyExW`.
                unsafe {
                    RegCloseKey(self.0);
                }
            }
        }
    }

    fn open_run_key(access: u32) -> Result<RegKey, AutostartError> {
        let subkey = to_wide_null(AUTOSTART_RUN_KEY);
        let mut hkey: HKEY = null_mut();
        // SAFETY: `subkey` is NUL-terminated and `hkey` is a valid stack pointer.
        let code =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, access, &raw mut hkey) };
        if code != ERROR_SUCCESS {
            return Err(AutostartError::Registry {
                step: "RegOpenKeyExW",
                code,
            });
        }
        Ok(RegKey(hkey))
    }

    /// Reads the configured autostart command line, if present.
    pub fn read_autostart(name: &str) -> Result<Option<String>, AutostartError> {
        let key = open_run_key(KEY_QUERY_VALUE)?;
        let value_name = to_wide_null(name);
        let mut bytes: u32 = 0;
        let mut kind: u32 = 0;
        // SAFETY: first call queries the required buffer length.
        let code = unsafe {
            RegQueryValueExW(
                key.0,
                value_name.as_ptr(),
                null_mut(),
                &raw mut kind,
                null_mut(),
                &raw mut bytes,
            )
        };
        if code == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if code != ERROR_SUCCESS {
            return Err(AutostartError::Registry {
                step: "RegQueryValueExW(size)",
                code,
            });
        }
        let mut buf = vec![0u16; (bytes as usize).div_ceil(2)];
        // SAFETY: `buf` has at least `bytes` writable bytes.
        let code = unsafe {
            RegQueryValueExW(
                key.0,
                value_name.as_ptr(),
                null_mut(),
                &raw mut kind,
                buf.as_mut_ptr().cast(),
                &raw mut bytes,
            )
        };
        if code != ERROR_SUCCESS {
            return Err(AutostartError::Registry {
                step: "RegQueryValueExW(data)",
                code,
            });
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Ok(Some(String::from_utf16_lossy(&buf[..len])))
    }

    /// Returns true when the Run-key entry exists.
    pub fn is_autostart_enabled(name: &str) -> Result<bool, AutostartError> {
        Ok(read_autostart(name)?.is_some())
    }

    /// Registers `exe_path` to run at login for the current user (no admin rights).
    pub fn enable_autostart(name: &str, exe_path: &Path) -> Result<(), AutostartError> {
        let key = open_run_key(KEY_SET_VALUE)?;
        let value_name = to_wide_null(name);
        let data = autostart_command_wide(exe_path);
        let byte_len = (data.len() * std::mem::size_of::<u16>()) as u32;
        // SAFETY: `value_name` and `data` are NUL-terminated UTF-16 buffers.
        let code = unsafe {
            RegSetValueExW(
                key.0,
                value_name.as_ptr(),
                0,
                REG_SZ,
                data.as_ptr().cast(),
                byte_len,
            )
        };
        if code != ERROR_SUCCESS {
            return Err(AutostartError::Registry {
                step: "RegSetValueExW",
                code,
            });
        }
        Ok(())
    }

    /// Removes the per-user Run-key entry if present.
    pub fn disable_autostart(name: &str) -> Result<(), AutostartError> {
        let key = open_run_key(KEY_SET_VALUE)?;
        let value_name = to_wide_null(name);
        // SAFETY: `value_name` is NUL-terminated UTF-16.
        let code = unsafe { RegDeleteValueW(key.0, value_name.as_ptr()) };
        if code == ERROR_SUCCESS || code == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(AutostartError::Registry {
                step: "RegDeleteValueW",
                code,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autostart_command_quotes_paths_with_spaces() {
        let path = Path::new(r"C:\Program Files\SunReactor\sunreactord.exe");
        assert_eq!(
            autostart_command(path),
            r#""C:\Program Files\SunReactor\sunreactord.exe""#
        );
    }

    #[test]
    fn autostart_command_wide_preserves_turkish_characters_and_spaces() {
        let path = Path::new(r"C:\Users\Şükrü Iğdır\SunReactor deneme\sunreactor-tray.exe");
        let wide = autostart_command_wide(path);
        assert_eq!(wide.last(), Some(&0));
        assert_eq!(
            String::from_utf16(&wide[..wide.len() - 1]).expect("valid utf16"),
            r#""C:\Users\Şükrü Iğdır\SunReactor deneme\sunreactor-tray.exe""#
        );
    }
}
