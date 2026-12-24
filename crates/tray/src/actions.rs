//! Small pure helpers for tray actions: sibling executable resolution
//! (own directory only, never `PATH`), theme preference persistence, and
//! mode-switching request lists.

use std::path::{Path, PathBuf};

use sunreactor::ipc::{Request, StatusResponse};

/// Resolves a helper executable (`sunreactord.exe` or `sunreactorctl.exe`)
/// strictly inside the directory containing the tray binary. Never searches `PATH`.
#[must_use]
pub fn sibling_exe_in_own_dir(current_exe: &Path, file_name: &str) -> Option<PathBuf> {
    let dir = current_exe.parent()?;
    if dir.as_os_str().is_empty() {
        return None;
    }
    Some(dir.join(file_name))
}

/// Requests to return the daemon to automatic mode from any state.
#[must_use]
pub fn automatic_requests(status: Option<&StatusResponse>) -> Vec<Request> {
    let mut out = Vec::new();
    let suspended = status.is_none_or(|s| s.suspended);
    let manual = status.is_none_or(|s| s.manual_override_active);
    if suspended {
        out.push(Request::Resume);
    }
    if manual {
        out.push(Request::ClearOverride {
            monitor_id: None,
            global: true,
        });
    }
    out
}

/// Returns `true` if a Run-key command line points at `sunreactord` rather
/// than `sunreactor-tray.exe` (legacy entry from before the tray existed).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
#[must_use]
pub fn is_legacy_daemon_autostart(command: &str) -> bool {
    let lower = command.trim().trim_matches('"').to_ascii_lowercase();
    lower.ends_with("sunreactord.exe") || lower.ends_with("sunreactord")
}

/// Normalizes a persisted theme name to the supported panel choices
/// (`fluent`, `handheld`, or `follow`).
#[must_use]
pub fn normalize_theme(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "handheld" => String::from("handheld"),
        "follow" => String::from("follow"),
        _ => String::from("fluent"),
    }
}

/// Reads the persisted tray theme from a simple plain-text file (defaults to `fluent`).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
#[must_use]
pub fn load_theme_pref(path: &Path) -> String {
    std::fs::read_to_string(path).map_or_else(|_| String::from("fluent"), |s| normalize_theme(&s))
}

/// Saves the chosen tray theme (creates parent directories if needed).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn save_theme_pref(path: &Path, theme: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, format!("{}\n", normalize_theme(theme)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sibling_exe_stays_in_own_directory() {
        let (exe, expected) = if cfg!(windows) {
            (
                Path::new(r"C:\Users\ozan\AppData\Local\SunReactor\sunreactor-tray.exe"),
                PathBuf::from(r"C:\Users\ozan\AppData\Local\SunReactor\sunreactord.exe"),
            )
        } else {
            (
                Path::new("/opt/sunreactor/sunreactor-tray"),
                PathBuf::from("/opt/sunreactor/sunreactord.exe"),
            )
        };
        assert_eq!(
            sibling_exe_in_own_dir(exe, "sunreactord.exe"),
            Some(expected)
        );
        assert_eq!(
            sibling_exe_in_own_dir(Path::new("sunreactor-tray.exe"), "sunreactord.exe"),
            None
        );
    }

    #[test]
    fn normalize_theme_accepts_fluent_handheld_and_follow() {
        assert_eq!(normalize_theme("handheld\n"), "handheld");
        assert_eq!(normalize_theme("follow\n"), "follow");
        assert_eq!(normalize_theme("FOLLOW"), "follow");
        assert_eq!(normalize_theme("FLUENT"), "fluent");
        assert_eq!(normalize_theme("unknown"), "fluent");
    }

    #[test]
    fn detects_legacy_daemon_autostart_entries() {
        assert!(is_legacy_daemon_autostart(
            r#""C:\Users\me\AppData\Local\SunReactor\sunreactord.exe""#
        ));
        assert!(is_legacy_daemon_autostart(r"C:\SunReactor\sunreactord"));
        assert!(!is_legacy_daemon_autostart(
            r#""C:\Users\me\AppData\Local\SunReactor\sunreactor-tray.exe""#
        ));
    }

    #[test]
    fn automatic_requests_clear_active_modes() {
        let paused: StatusResponse = serde_json::from_value(serde_json::json!({
            "daemon_alive": true, "config_path": "", "tick_seconds": 60, "dry_run": false,
            "suspended": true, "desktop_idle_dimmed": false, "suspend_until_epoch_s": null,
            "manual_override_active": true, "per_monitor_override_until_epoch_s": null,
            "global_override_percent": null, "global_override_until_epoch_s": null,
            "configured_monitors": 0, "stateful_monitors": 0, "weather": null, "monitors": [],
            "solar_elevation": null, "now_epoch_s": 0, "sunrise_epoch_s": null, "sunset_epoch_s": null
        }))
        .unwrap();
        assert_eq!(
            automatic_requests(Some(&paused)),
            vec![
                Request::Resume,
                Request::ClearOverride {
                    monitor_id: None,
                    global: true,
                }
            ]
        );
    }
}
