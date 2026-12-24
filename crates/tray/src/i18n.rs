//! Language mapping and widget-catalog lookup for the tray menu and tooltip.

include!(concat!(env!("OUT_DIR"), "/tray_catalogs.rs"));

/// Maps a BCP-47 Windows UI language tag (e.g. `zh-Hans-CN`, `pt-BR`, `tr-TR`)
/// to a catalog name from `plasma/org.sunreactor.plasma/po/`. Falls back to `"en"`.
#[must_use]
pub fn map_windows_locale(tag: &str) -> &'static str {
    let available = |name: &str| -> Option<&'static str> {
        TRAY_CATALOGS
            .iter()
            .find(|(k, _)| *k == name)
            .map(|(k, _)| *k)
    };
    let clean = tag.trim().trim_end_matches('\0');
    if clean.is_empty() {
        return "en";
    }
    let normalized = clean.replace('-', "_");
    if let Some(exact) = available(&normalized) {
        return exact;
    }

    let parts: Vec<&str> = normalized.split('_').collect();
    let lang = parts[0].to_ascii_lowercase();
    let rest: Vec<String> = parts[1..].iter().map(|p| p.to_ascii_lowercase()).collect();

    if lang == "zh" {
        if rest
            .iter()
            .any(|p| p == "hant" || p == "tw" || p == "hk" || p == "mo")
        {
            return available("zh_TW").unwrap_or("en");
        }
        return available("zh_CN").unwrap_or("en");
    }
    if lang == "no" || lang == "nb" {
        return available("nb").unwrap_or("en");
    }
    if !rest.is_empty() {
        let region = rest.last().map(String::as_str).unwrap_or("");
        let candidate = format!("{lang}_{}", region.to_ascii_uppercase());
        if let Some(found) = available(&candidate) {
            return found;
        }
    }
    if let Some(found) = available(&lang) {
        return found;
    }
    "en"
}

/// Looks up one msgid in the widget's generated catalog for `language`.
#[must_use]
pub fn tr<'a>(language: &str, msgid: &'a str) -> &'a str {
    if let Some((_, entries)) = TRAY_CATALOGS.iter().find(|(k, _)| *k == language) {
        if let Some((_, text)) = entries.iter().find(|(k, _)| *k == msgid) {
            return text;
        }
    }
    msgid
}

/// Returns the translated pause-for-1-hour menu label from the tray catalog,
/// falling back to composing the widget's `"Pause"` and `"For 1 Hour"` strings.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
#[must_use]
pub fn pause_one_hour_label(language: &str) -> String {
    let direct = tr(language, "Pause for 1 hour");
    if direct != "Pause for 1 hour" || language == "en" {
        return direct.to_owned();
    }
    format!("{} · {}", tr(language, "Pause"), tr(language, "For 1 Hour"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_windows_ui_language_tags_to_catalogs() {
        assert_eq!(map_windows_locale("zh-Hans"), "zh_CN");
        assert_eq!(map_windows_locale("zh-Hans-CN"), "zh_CN");
        assert_eq!(map_windows_locale("zh-SG"), "zh_CN");
        assert_eq!(map_windows_locale("zh-Hant"), "zh_TW");
        assert_eq!(map_windows_locale("zh-TW"), "zh_TW");
        assert_eq!(map_windows_locale("zh-HK"), "zh_TW");
        assert_eq!(map_windows_locale("pt-BR"), "pt_BR");
        assert_eq!(map_windows_locale("pt-PT"), "pt");
        assert_eq!(map_windows_locale("tr-TR"), "tr");
        assert_eq!(map_windows_locale("de-AT"), "de");
        assert_eq!(map_windows_locale("nb-NO"), "nb");
        assert_eq!(map_windows_locale("en-US"), "en");
        assert_eq!(map_windows_locale(""), "en");
    }

    #[test]
    fn translates_known_widget_messages_and_falls_back_to_english() {
        assert_eq!(tr("en", "Automatic"), "Automatic");
        assert_ne!(tr("tr", "Automatic"), "Automatic");
        assert_ne!(tr("zh_CN", "Paused"), "Paused");
        assert_eq!(tr("en", "Start at login"), "Start at login");
    }

    #[test]
    fn every_widget_language_has_tray_menu_strings() {
        assert!(TRAY_CATALOGS.len() >= 33);
        for (lang, entries) in TRAY_CATALOGS {
            for key in ["Start at login", "Quit", "Pause for 1 hour", "Copy report"] {
                let value = entries
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map(|(_, v)| *v)
                    .unwrap_or("");
                assert!(!value.trim().is_empty(), "missing `{key}` in `{lang}`");
            }
        }
        assert_eq!(pause_one_hour_label("en"), "Pause for 1 hour");
        assert_ne!(pause_one_hour_label("tr"), "Pause for 1 hour");
    }
}
