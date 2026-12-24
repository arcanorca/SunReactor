//! Tray icon tooltip formatting (capped to Windows `NOTIFYICONDATAW::szTip` 127 UTF-16 chars).

use sunreactor::ipc::StatusResponse;

use crate::i18n::tr;
use crate::icon::IconState;

/// Maximum characters (excluding NUL terminator) in `NOTIFYICONDATAW::szTip`.
pub const MAX_TOOLTIP_CHARS: usize = 127;

/// Computes the primary display brightness percentage to show in the tooltip,
/// ignoring displays proven disconnected (`connected == Some(false)`).
#[must_use]
pub fn summary_percent(status: &StatusResponse) -> Option<u8> {
    if !status.monitors.is_empty() && status.monitors.iter().all(|m| m.connected == Some(false)) {
        return None;
    }
    status
        .global_override_percent
        .or_else(|| {
            status
                .monitors
                .iter()
                .find(|m| m.enabled && m.connected != Some(false))
                .and_then(|m| m.last_applied_percent.or(m.target_percent))
        })
        .or_else(|| {
            status
                .monitors
                .iter()
                .find(|m| m.connected != Some(false))
                .and_then(|m| m.last_applied_percent.or(m.target_percent))
        })
}

/// Formats a concise tooltip containing the current brightness and mode,
/// translated with the widget's catalog messages.
#[must_use]
pub fn format_tooltip(status: Option<&StatusResponse>, language: &str) -> String {
    let state = IconState::from_status(status);
    let raw = match (state, status) {
        (IconState::Offline, _) => format!("SunReactor — {}", tr(language, "Daemon offline")),
        (IconState::Paused, Some(s)) => match summary_percent(s) {
            Some(pct) => format!("SunReactor — {pct}% ({})", tr(language, "Paused")),
            None => format!("SunReactor — {}", tr(language, "Paused")),
        },
        (IconState::Manual, Some(s)) => match summary_percent(s) {
            Some(pct) => format!("SunReactor — {pct}% ({})", tr(language, "Manual")),
            None => format!("SunReactor — {}", tr(language, "Manual")),
        },
        (IconState::Automatic, Some(s)) => match summary_percent(s) {
            Some(pct) => format!("SunReactor — {pct}% ({})", tr(language, "Automatic")),
            None => format!("SunReactor — {}", tr(language, "Automatic")),
        },
        (_, None) => format!("SunReactor — {}", tr(language, "Daemon offline")),
    };
    truncate_utf16(&raw, MAX_TOOLTIP_CHARS)
}

fn truncate_utf16(s: &str, max_units: usize) -> String {
    let mut units = 0usize;
    let mut out = String::new();
    for ch in s.chars() {
        let len = ch.len_utf16();
        if units + len > max_units {
            break;
        }
        out.push(ch);
        units += len;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status_with(pct: u8, suspended: bool, manual: bool) -> StatusResponse {
        serde_json::from_value(serde_json::json!({
            "daemon_alive": true,
            "config_path": "C:\\config.toml",
            "tick_seconds": 60,
            "dry_run": false,
            "suspended": suspended,
            "desktop_idle_dimmed": false,
            "suspend_until_epoch_s": null,
            "manual_override_active": manual,
            "per_monitor_override_until_epoch_s": null,
            "global_override_percent": null,
            "global_override_until_epoch_s": null,
            "configured_monitors": 1,
            "stateful_monitors": 1,
            "weather": null,
            "monitors": [{
                "logical_id": "m1",
                "backend": "ddc",
                "enabled": true,
                "last_applied_percent": pct,
                "last_applied_epoch_s": 999,
                "last_error": null,
                "consecutive_failures": 0
            }],
            "solar_elevation": 18.0,
            "now_epoch_s": 1000,
            "sunrise_epoch_s": null,
            "sunset_epoch_s": null
        }))
        .expect("status json")
    }

    #[test]
    fn tooltip_reflects_state_and_brightness() {
        assert_eq!(format_tooltip(None, "en"), "SunReactor — Daemon offline");
        assert_eq!(
            format_tooltip(Some(&status_with(62, false, false)), "en"),
            "SunReactor — 62% (Automatic)"
        );
        assert_eq!(
            format_tooltip(Some(&status_with(45, false, true)), "en"),
            "SunReactor — 45% (Manual)"
        );
        assert_eq!(
            format_tooltip(Some(&status_with(30, true, false)), "en"),
            "SunReactor — 30% (Paused)"
        );
        assert_ne!(
            format_tooltip(Some(&status_with(62, false, false)), "tr"),
            "SunReactor — 62% (Automatic)"
        );
    }

    #[test]
    fn tooltip_skips_disconnected_displays() {
        let mut status = status_with(62, false, false);
        status.monitors.push(
            serde_json::from_value(serde_json::json!({
                "logical_id": "m2",
                "backend": "ddc",
                "enabled": true,
                "last_applied_percent": 25,
                "connected": true
            }))
            .expect("monitor"),
        );
        status.monitors[0].connected = Some(false);
        assert_eq!(summary_percent(&status), Some(25));
        assert_eq!(
            format_tooltip(Some(&status), "en"),
            "SunReactor — 25% (Automatic)"
        );

        status.monitors[1].connected = Some(false);
        assert_eq!(summary_percent(&status), None);
        assert_eq!(
            format_tooltip(Some(&status), "en"),
            "SunReactor — Automatic"
        );
    }

    #[test]
    fn tooltip_truncates_to_utf16_limit() {
        let long = "a".repeat(200);
        assert_eq!(
            truncate_utf16(&long, MAX_TOOLTIP_CHARS)
                .encode_utf16()
                .count(),
            127
        );
    }
}
