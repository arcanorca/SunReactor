//! `sunreactorctl doctor --report`: a self-contained, privacy-redacted
//! Markdown bundle suitable for pasting into a GitHub issue.
//!
//! Everything here is read-only: it never writes hardware, config, or state.
//! Redaction is applied to every piece of collected text before it is placed
//! in the report, so no section can bypass it.

use std::fmt::Write as _;
use std::fs;

use crate::discovery::DiscoveryReport;
use crate::doctor::{CheckStatus, DoctorReport};
use crate::ipc::{ControlSocket, Request, RequestEnvelope, Response};
use crate::paths::PathError;

const REDACTED: &str = "<redacted>";

/// Substrings (lowercase) of keys whose values are always secret.
const SECRET_KEY_PARTS: &[&str] = &[
    "api_key",
    "apikey",
    "appid",
    "token",
    "secret",
    "password",
    "passwd",
    "credential",
    "authorization",
    "serial",
];
/// Keys holding a coordinate, with its largest magnitude.
const COORDINATE_KEYS: &[(&str, f64)] = &[
    ("latitude", 90.0),
    ("longitude", 180.0),
    ("lat", 90.0),
    ("lon", 180.0),
    ("lng", 180.0),
];
/// Keys whose value reveals where the user lives or who they are.
const IDENTIFYING_KEYS: &[&str] = &["city", "location_city", "user", "username", "edid"];
/// What stands for a value in the report; redacting it again changes nothing.
const PLACEHOLDERS: &[&str] = &[
    "set",
    "set, out of range",
    "set, not a number",
    "<string>",
    "<number>",
    "<bool>",
    "<array>",
    "<table>",
];
/// Keys naming a place: the report says whether they are set, and hides the
/// name wherever else it stands.
const PLACE_KEYS: &[&str] = &["city", "location_city", "timezone"];
/// What of the daemon's status goes into the report, as paths; a path takes
/// everything below it. A field is private until it is listed here: sun times,
/// elevation, brightness, timestamps and weather readings all say where or when.
const STATUS_FIELDS: &[&str] = &[
    "daemon_alive",
    "config_path",
    "tick_seconds",
    "dry_run",
    "suspended",
    "desktop_idle_dimmed",
    "manual_override_active",
    "configured_monitors",
    "stateful_monitors",
    "location_approximate",
    "theme.id",
    "theme_warning",
    "display_problem.code",
    "display_problem.fix",
    "blocking_problem.code",
    "blocking_problem.fix",
    "weather.enabled",
    "weather.cloud_dimming_percent",
    "weather.state",
    "weather.stale",
    "weather.provider",
    "weather.consecutive_failures",
    "monitors.logical_id",
    "monitors.backend",
    "monitors.enabled",
    "monitors.topology",
    "monitors.connected",
    "monitors.min_pct",
    "monitors.max_pct",
    "monitors.contested",
    "monitors.problem.code",
    "monitors.problem.fix",
    "monitors.control_path",
    "monitors.control_path_note",
    "monitors.state",
    "monitors.drivable",
    "monitors.writes.deferred",
    "monitors.writes.window_max",
];
/// URL query parameter names whose value is dropped.
const SECRET_QUERY_KEYS: &[&str] = &[
    "key",
    "apikey",
    "api_key",
    "appid",
    "token",
    "access_token",
    "secret",
    "password",
    "auth",
    "signature",
    "sig",
];

/// Who the report is being generated for, so their identity can be scrubbed.
#[derive(Debug, Clone, Default)]
pub struct RedactionContext {
    pub home: Option<String>,
    pub username: Option<String>,
    pub computer_name: Option<String>,
    /// Monitor serials; each becomes a `<serial-N>` label wherever it stands.
    pub serials: Vec<String>,
    /// City and timezone names; each becomes `<place>`.
    pub places: Vec<String>,
}

impl RedactionContext {
    #[must_use]
    pub fn from_environment() -> Self {
        let home = if cfg!(windows) {
            std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME"))
        } else {
            std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE"))
        }
        .ok();
        Self {
            home,
            username: std::env::var("USER")
                .or_else(|_| std::env::var("LOGNAME"))
                .or_else(|_| std::env::var("USERNAME"))
                .ok(),
            // Shells set HOSTNAME for themselves and mostly do not export it.
            computer_name: std::env::var("COMPUTERNAME")
                .or_else(|_| std::env::var("HOSTNAME"))
                .or_else(|_| fs::read_to_string("/proc/sys/kernel/hostname"))
                .ok()
                .and_then(|name| {
                    let os_release = fs::read_to_string("/etc/os-release").unwrap_or_default();
                    telling_computer_name(&name, &os_release)
                }),
            serials: Vec::new(),
            places: Vec::new(),
        }
    }
}

/// The computer's name, unless it is the distribution's default one ("fedora"):
/// that names nobody, and scrubbing it would hide the distribution.
fn telling_computer_name(name: &str, os_release: &str) -> Option<String> {
    let name = name.trim();
    let id = os_release
        .lines()
        .find_map(|line| line.strip_prefix("ID="))
        .map(|id| id.trim().trim_matches(['"', '\'']));
    (!name.is_empty() && !id.is_some_and(|id| id.eq_ignore_ascii_case(name)))
        .then(|| name.to_owned())
}

/// Redact free-form text: home paths, user name, computer name, URL
/// credentials and secret query parameters. Idempotent.
#[must_use]
pub fn redact_text(text: &str, ctx: &RedactionContext) -> String {
    let mut out = text.to_owned();
    if let Some(home) = &ctx.home {
        // A home of `/` trims to nothing, which replaces nothing.
        out = replace_path_prefix(&out, home.trim_end_matches(['/', '\\']), "~");
    }
    out = redact_home_dirs(&out);
    out = redact_url_credentials(&out);
    out = redact_secret_query_params(&out);
    out = redact_weather_keys(&out);
    if let Some(user) = ctx.username.as_deref().filter(|user| user.len() >= 3) {
        out = replace_word_ci(&out, user, "<user>");
    }
    if let Some(host) = ctx.computer_name.as_deref().filter(|host| host.len() >= 3) {
        out = replace_word_ci(&out, host, "<computer>");
    }
    for (index, serial) in ctx.serials.iter().enumerate() {
        // Monitor ids carry the serial as a slug. A very short one would eat
        // ordinary words and identifies nobody.
        for spelled in [serial.clone(), crate::discovery::model::slugify(serial)] {
            if spelled.len() >= 4 {
                out = replace_word_ci(&out, &spelled, &serial_label(index));
            }
        }
    }
    for place in &ctx.places {
        out = replace_word_ci(&out, place, "<place>");
    }
    out
}

fn serial_label(index: usize) -> String {
    format!("<serial-{}>", index + 1)
}

/// An OpenWeather key is 32 hex digits, wherever a config has put it.
fn redact_weather_keys(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut run = String::new();
    // The extra space closes a run that ends the text.
    for c in text.chars().chain([' ']) {
        if c.is_ascii_alphanumeric() {
            run.push(c);
            continue;
        }
        if run.len() == 32 && run.bytes().all(|b| b.is_ascii_hexdigit()) {
            out.push_str(REDACTED);
        } else {
            out.push_str(&run);
        }
        run.clear();
        out.push(c);
    }
    out.pop();
    out
}

/// Redact a config file (TOML) or JSON document by its parsed values, so every
/// spelling of a key is covered and comments are dropped. A config that does
/// not load keeps the values of the settings it has right and shows only the
/// type of everything else. [`redact_text`] is applied to the result.
#[must_use]
pub fn redact_config(text: &str, ctx: &RedactionContext) -> String {
    let ctx = with_names(ctx, &[text]);
    let redacted = parse_document(text)
        .and_then(|(json, mut value)| {
            if !json && crate::config::parse_text(text, std::path::Path::new("")).is_err() {
                hide_unknown(&mut value, &schema());
            }
            redact_value("", &mut value, &ctx.serials);
            if json {
                serde_json::to_string_pretty(&value).ok()
            } else {
                toml::to_string_pretty(&value).ok()
            }
        })
        .unwrap_or_else(|| keys_and_types(text));
    redact_text(redacted.trim_end(), &ctx)
}

/// The document as values, and whether it is JSON.
fn parse_document(text: &str) -> Option<(bool, serde_json::Value)> {
    if text.trim_start().starts_with('{') {
        serde_json::from_str(text).ok().map(|value| (true, value))
    } else {
        toml::from_str(text).ok().map(|value| (false, value))
    }
}

/// `ctx` knowing every serial and place the documents name, in the order they
/// appear.
fn with_names(ctx: &RedactionContext, documents: &[&str]) -> RedactionContext {
    fn collect(key: &str, value: &serde_json::Value, ctx: &mut RedactionContext) {
        match value {
            serde_json::Value::Object(map) => {
                for (k, v) in map {
                    collect(k, v, ctx);
                }
            }
            serde_json::Value::Array(items) => {
                for item in items {
                    collect(key, item, ctx);
                }
            }
            serde_json::Value::String(text) if !text.is_empty() => {
                let key = key.to_ascii_lowercase();
                if key.contains("serial") && !ctx.serials.contains(text) {
                    ctx.serials.push(text.clone());
                } else if PLACE_KEYS.contains(&key.as_str())
                    && text.len() >= 3
                    // The default zone names no place, and `<` marks a
                    // value that is already hidden.
                    && !text.eq_ignore_ascii_case("UTC")
                    && !text.starts_with('<')
                    && text != "set"
                    && !ctx.places.contains(text)
                {
                    ctx.places.push(text.clone());
                }
            }
            _ => {}
        }
    }
    let mut ctx = ctx.clone();
    for (_, value) in documents.iter().filter_map(|text| parse_document(text)) {
        collect("", &value, &mut ctx);
    }
    ctx
}

/// A config with every optional part present: what a setting may be called and
/// what type it has.
fn schema() -> serde_json::Value {
    let config = crate::config::Config {
        monitors: vec![crate::config::MonitorConfig {
            control_path: Some(crate::config::ControlPath::Sysfs),
            milestone_adjustments: vec![crate::config::MonitorMilestoneAdjustment::default()],
            ..crate::config::MonitorConfig::default()
        }],
        ..crate::config::Config::default()
    };
    serde_json::to_value(config).unwrap_or_default()
}

/// Replaces what `schema` has no such setting or type for with its type.
fn hide_unknown(value: &mut serde_json::Value, schema: &serde_json::Value) {
    use serde_json::Value;
    let nothing = Value::Null;
    match value {
        Value::Object(map) => {
            for (key, value) in map {
                match schema.get(key) {
                    // An unset option has no type to compare with.
                    Some(Value::Null) => {}
                    Some(known) => hide_unknown(value, known),
                    None => hide_unknown(value, &nothing),
                }
            }
        }
        Value::Array(items) => {
            let known = schema.get(0).unwrap_or(&nothing);
            for item in items {
                hide_unknown(item, known);
            }
        }
        Value::String(_) if schema.is_string() => {}
        Value::Number(_) if schema.is_number() => {}
        Value::Bool(_) if schema.is_boolean() => {}
        Value::String(_) => *value = Value::from("<string>"),
        Value::Number(_) => *value = Value::from("<number>"),
        Value::Bool(_) => *value = Value::from("<bool>"),
        Value::Null => {}
    }
}

fn is_secret_key(key: &str) -> bool {
    (SECRET_KEY_PARTS.iter().any(|part| key.contains(part)) && !key.ends_with("_env"))
        || IDENTIFYING_KEYS.contains(&key)
}

fn redact_value(key: &str, value: &mut serde_json::Value, serials: &[String]) {
    use serde_json::Value;
    let key = key.to_ascii_lowercase();
    let empty = value.is_null() || value.as_str() == Some("");
    if value
        .as_str()
        .is_some_and(|said| PLACEHOLDERS.contains(&said))
    {
        return;
    }
    if let Some((_, limit)) = COORDINATE_KEYS.iter().find(|(name, _)| *name == key) {
        let said = match value.as_f64() {
            Some(number) if number.abs() <= *limit => "set",
            Some(_) => "set, out of range",
            None => "set, not a number",
        };
        *value = Value::from(said);
    } else if key == "timezone" {
        if !empty {
            *value = Value::from("set");
        }
    } else if is_secret_key(&key) {
        if !empty {
            let label = key
                .contains("serial")
                .then(|| serials.iter().position(|s| value.as_str() == Some(s)))
                .flatten();
            *value = label.map_or_else(|| Value::from(REDACTED), |i| Value::from(serial_label(i)));
        }
    } else {
        match value {
            Value::Object(map) => map
                .iter_mut()
                .for_each(|(k, v)| redact_value(k, v, serials)),
            Value::Array(items) => items
                .iter_mut()
                .for_each(|v| redact_value(&key, v, serials)),
            _ => {}
        }
    }
}

/// The method for text that does not parse: section names, key names and the
/// type of each value. No value is shown.
fn keys_and_types(text: &str) -> String {
    let is_name = |name: &str| {
        name.starts_with(|c: char| c.is_ascii_alphabetic())
            && name.len() <= 64
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c))
    };
    let mut lines = Vec::new();
    // The delimiter of a multi-line string that is still open.
    let mut open = None;
    for line in text.lines() {
        let line = line.trim();
        if let Some(quote) = open {
            if line.contains(quote) {
                open = None;
            }
            continue;
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        open = ["\"\"\"", "'''"]
            .into_iter()
            .find(|quote| line.matches(quote).count() == 1);
        let section = line.trim_matches(['[', ']']);
        if line.starts_with('[') && line.ends_with(']') && is_name(section) {
            lines.push(line.to_owned());
            continue;
        }
        lines.push(match line.split_once('=') {
            Some((key, value)) if is_name(key.trim()) => {
                format!("{} = <{}>", key.trim(), type_of(value.trim()))
            }
            _ => String::from("<unreadable line>"),
        });
    }
    lines.join("\n")
}

fn type_of(value: &str) -> &str {
    match value.chars().next() {
        Some('"' | '\'') => "string",
        Some('[') => "array",
        Some('{') => "table",
        _ if matches!(value, "true" | "false") => "bool",
        _ if value.parse::<f64>().is_ok() => "number",
        _ if PLACEHOLDERS.contains(&value) => value.trim_matches(['<', '>']),
        _ => "unreadable",
    }
}

/// The parts of the status `STATUS_FIELDS` names; `path` is that of `value`.
fn keep_listed(path: &str, value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(map) => {
            map.retain(|key, value| {
                let path = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                if STATUS_FIELDS.contains(&path.as_str()) {
                    return true;
                }
                let below = format!("{path}.");
                let wanted = STATUS_FIELDS.iter().any(|field| field.starts_with(&below));
                if wanted {
                    keep_listed(&path, value);
                }
                wanted
            });
        }
        serde_json::Value::Array(items) => {
            for item in items {
                keep_listed(path, item);
            }
        }
        _ => {}
    }
}

/// The status as the report shows it.
fn status_view(json: &str) -> String {
    match serde_json::from_str::<serde_json::Value>(json) {
        Ok(mut status) => {
            keep_listed("", &mut status);
            serde_json::to_string_pretty(&status).unwrap_or_default()
        }
        Err(_) => String::new(),
    }
}

fn is_combining_mark(c: char) -> bool {
    matches!(
        c,
        '\u{0300}'..='\u{036f}'
            | '\u{1ab0}'..='\u{1aff}'
            | '\u{1dc0}'..='\u{1dff}'
            | '\u{20d0}'..='\u{20ff}'
            | '\u{fe20}'..='\u{fe2f}'
    )
}

/// Groups a string into `(byte_start, byte_end, folded_key)` clusters so case-
/// and NFC/NFD-insensitive matching keeps exact byte offsets in the original text.
fn folded_clusters(s: &str, fold_sep: bool) -> Vec<(usize, usize, String)> {
    use unicode_normalization::UnicodeNormalization;

    let mut out: Vec<(usize, usize, String)> = Vec::new();
    let mut indices = s.char_indices().peekable();
    while let Some((start, _)) = indices.next() {
        while let Some(&(_, next_c)) = indices.peek() {
            if is_combining_mark(next_c) {
                indices.next();
            } else {
                break;
            }
        }
        let end = indices.peek().map_or(s.len(), |&(i, _)| i);
        let mut folded = String::new();
        for c in s[start..end].nfc() {
            let c = if fold_sep && c == '\\' { '/' } else { c };
            // Rust/Unicode leave combining dot above after lowercase `i`
            // (e.g. from decomposed `I\u{0307}` or `i\u{0307}`); collapse all
            // Turkish i-forms (`i`, `I`, `ı`, `İ`, `i̇`) to plain `i`.
            if c == '\u{0307}' && folded.ends_with('i') {
                continue;
            }
            if matches!(c, 'i' | 'I' | 'ı' | 'İ') {
                folded.push('i');
            } else {
                folded.extend(c.to_lowercase());
            }
        }
        out.push((start, end, folded));
    }
    out
}

fn find_folded_range(
    haystack: &str,
    needle: &str,
    fold_sep: bool,
) -> Option<std::ops::Range<usize>> {
    if needle.is_empty() {
        return None;
    }
    let needle_key: Vec<String> = folded_clusters(needle, fold_sep)
        .into_iter()
        .map(|(_, _, key)| key)
        .collect();
    let hay = folded_clusters(haystack, fold_sep);
    if hay.len() < needle_key.len() {
        return None;
    }
    for i in 0..=hay.len() - needle_key.len() {
        if (0..needle_key.len()).all(|k| hay[i + k].2 == needle_key[k]) {
            return Some(hay[i].0..hay[i + needle_key.len() - 1].1);
        }
    }
    None
}

fn replace_path_prefix(text: &str, prefix: &str, with: &str) -> String {
    if prefix.is_empty() {
        return text.to_owned();
    }
    let is_windows_prefix = prefix.len() >= 2 && prefix.as_bytes()[1] == b':';
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(range) = if is_windows_prefix {
        find_folded_range(rest, prefix, true)
    } else {
        rest.find(prefix).map(|i| i..i + prefix.len())
    } {
        let after = &rest[range.end..];
        let boundary_ok = after.chars().next().is_none_or(|c| {
            !(c.is_alphanumeric() || is_combining_mark(c) || c == '_' || c == '-' || c == '.')
        });
        out.push_str(&rest[..range.start]);
        out.push_str(if boundary_ok {
            with
        } else {
            &rest[range.clone()]
        });
        rest = after;
    }
    out.push_str(rest);
    out
}

/// `/home/<name>`, `/Users/<name>`, `<drive>:\Users\<name>`, `<drive>:/Users/<name>`
/// and `/root` -> `~`.
fn redact_home_dirs(text: &str) -> String {
    let mut out = text.to_owned();
    for base in ["/home/", "/Users/"] {
        let mut result = String::with_capacity(out.len());
        let mut rest = out.as_str();
        while let Some(index) = rest.find(base) {
            result.push_str(&rest[..index]);
            let after = &rest[index + base.len()..];
            let name_len = after
                .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-' || c == '.'))
                .unwrap_or(after.len());
            if name_len == 0 {
                result.push_str(base);
            } else {
                result.push('~');
            }
            rest = &after[name_len..];
        }
        result.push_str(rest);
        out = result;
    }
    out = redact_windows_user_dirs(&out);
    replace_path_prefix(&out, "/root", "~")
}

fn redact_windows_user_dirs(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(idx) = find_windows_users_prefix(rest) {
        result.push_str(&rest[..idx]);
        // `<drive>:\Users\` or `<drive>:/Users/` is 9 ASCII bytes.
        let after = &rest[idx + 9..];
        let name_len = after
            .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-' || c == '.'))
            .unwrap_or(after.len());
        if name_len == 0 {
            result.push_str(&rest[idx..idx + 9]);
        } else {
            result.push('~');
        }
        rest = &after[name_len..];
    }
    result.push_str(rest);
    result
}

fn find_windows_users_prefix(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    if bytes.len() < 9 {
        return None;
    }
    for i in 0..=bytes.len() - 9 {
        if bytes[i].is_ascii_alphabetic()
            && bytes[i + 1] == b':'
            && matches!(bytes[i + 2], b'\\' | b'/')
            && bytes[i + 3..i + 8].eq_ignore_ascii_case(b"users")
            && matches!(bytes[i + 8], b'\\' | b'/')
            && s.is_char_boundary(i)
            && s.is_char_boundary(i + 9)
        {
            return Some(i);
        }
    }
    None
}

/// Replaces `word` where it stands alone, in any case, script, or NFC/NFD form.
fn replace_word_ci(text: &str, word: &str, with: &str) -> String {
    let is_word = |c: char| c.is_alphanumeric() || is_combining_mark(c) || c == '_';
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut prev: Option<char> = None;
    while let Some(found) = find_folded_range(rest, word, false) {
        let matched = &rest[found.clone()];
        let before = rest[..found.start].chars().next_back().or(prev);
        let after = rest[found.end..].chars().next();
        out.push_str(&rest[..found.start]);
        if before.is_none_or(|c| !is_word(c)) && after.is_none_or(|c| !is_word(c)) {
            out.push_str(with);
        } else {
            out.push_str(matched);
        }
        prev = matched.chars().next_back();
        rest = &rest[found.end..];
    }
    out.push_str(rest);
    out
}

fn url_authority_end(s: &str) -> usize {
    s.find(|c: char| matches!(c, '/' | '?' | '#') || c.is_whitespace() || c == '"' || c == '\'')
        .unwrap_or(s.len())
}

/// `scheme://user:pass@host/` -> `scheme://<redacted>@host/`.
fn redact_url_credentials(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(index) = rest.find("://") {
        let (head, tail) = rest.split_at(index + 3);
        out.push_str(head);
        let end = url_authority_end(tail);
        let authority = &tail[..end];
        match authority.rfind('@') {
            Some(at) => {
                out.push_str(REDACTED);
                out.push_str(&authority[at..]);
            }
            None => out.push_str(authority),
        }
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

fn redact_secret_query_params(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.char_indices().peekable();
    let mut copied = 0;
    while let Some((index, c)) = chars.next() {
        if !matches!(c, '?' | '&' | ';') {
            continue;
        }
        let name_start = index + 1;
        let name_len = text[name_start..]
            .find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '-'))
            .unwrap_or(text.len() - name_start);
        let name_end = name_start + name_len;
        if text[name_end..].starts_with('=')
            && SECRET_QUERY_KEYS.contains(&text[name_start..name_end].to_ascii_lowercase().as_str())
        {
            let value_start = name_end + 1;
            let value_len = text[value_start..]
                .find(|ch: char| matches!(ch, '&' | '#' | ';' | '"' | '\'') || ch.is_whitespace())
                .unwrap_or(text.len() - value_start);
            out.push_str(&text[copied..value_start]);
            out.push_str(REDACTED);
            copied = value_start + value_len;
            while chars.peek().is_some_and(|(next, _)| *next < copied) {
                chars.next();
            }
        }
    }
    out.push_str(&text[copied..]);
    out
}

/// Everything the report needs, gathered up front so rendering is pure.
#[derive(Debug, Clone)]
pub struct ReportInputs {
    pub version: String,
    pub git_hash: Option<String>,
    pub os_release: Option<String>,
    pub kernel: Option<String>,
    pub session_type: Option<String>,
    pub desktop: Option<String>,
    pub wayland_display: bool,
    pub doctor_lines: Vec<String>,
    pub doctor_healthy: Option<bool>,
    pub discovery_json: Option<String>,
    pub discovery_summary: Option<String>,
    pub daemon: DaemonProbe,
    pub config_path: Option<String>,
    pub config_text: Result<String, String>,
    pub daemon_log_tail: Option<String>,
    pub displays: DisplayEvidence,
}

/// What a maintainer needs when a monitor is not driven.
#[derive(Debug, Clone, Default)]
pub struct DisplayEvidence {
    pub ddcutil_version: Option<String>,
    /// Names of the connected DRM connectors.
    pub connectors: Vec<String>,
    pub valid: usize,
    /// Connectors of the displays that do not answer.
    pub invalid: Vec<Option<String>>,
    /// The first lines of the `ddcutil detect` reply.
    pub said: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub enum DaemonProbe {
    #[default]
    NotChecked,
    Unreachable(String),
    Status(String),
    Unexpected(String),
}

/// Extract `NAME` and `VERSION_ID` (falling back to `PRETTY_NAME`) from
/// `/etc/os-release` content.
#[must_use]
pub fn parse_os_release(content: &str) -> String {
    let field = |wanted: &str| {
        content.lines().find_map(|line| {
            let (key, value) = line.split_once('=')?;
            (key.trim() == wanted)
                .then(|| value.trim().trim_matches(['"', '\'']).to_owned())
                .filter(|value| !value.is_empty())
        })
    };
    let name = field("NAME").or_else(|| field("PRETTY_NAME"));
    match (name, field("VERSION_ID")) {
        (Some(name), Some(version)) => format!("{name} {version}"),
        (Some(name), None) => name,
        (None, _) => String::from("unknown"),
    }
}

fn fence(out: &mut String, lang: &str, body: &str) {
    let ticks = if body.contains("```") { "~~~~" } else { "```" };
    let _ = writeln!(out, "{ticks}{lang}");
    out.push_str(body.trim_end());
    let _ = writeln!(out, "\n{ticks}\n");
}

/// One numbering of the serials for the whole report.
fn with_report_names(inputs: &ReportInputs, ctx: &RedactionContext) -> RedactionContext {
    let daemon = match &inputs.daemon {
        DaemonProbe::Status(json) => json.as_str(),
        _ => "",
    };
    let documents = [
        inputs.discovery_json.as_deref().unwrap_or_default(),
        daemon,
        inputs.config_text.as_deref().unwrap_or_default(),
    ];
    with_names(ctx, &documents)
}

/// Render the Markdown report. Pure; redacts every collected string.
#[must_use]
pub fn render_report(inputs: &ReportInputs, ctx: &RedactionContext) -> String {
    let ctx = &with_report_names(inputs, ctx);
    let red = |text: &str| redact_text(text, ctx);
    let mut out = String::new();
    let _ = writeln!(out, "# SunReactor bug report\n");
    let _ = writeln!(
        out,
        "_Generated by `sunreactorctl doctor --report`. Home paths, user name, computer name, \
         location (coordinates, city, timezone, sun times), API keys/tokens, URL credentials \
         and device serials are left out; \
         please still skim before posting._\n"
    );

    let _ = writeln!(out, "## Environment\n");
    let _ = writeln!(out, "- SunReactor: {}", red(&inputs.version));
    let _ = writeln!(
        out,
        "- Git commit: {}",
        inputs.git_hash.as_deref().unwrap_or("unavailable")
    );
    let _ = writeln!(
        out,
        "- OS: {}",
        red(inputs.os_release.as_deref().unwrap_or("unknown"))
    );
    let _ = writeln!(
        out,
        "- Kernel: {}",
        red(inputs.kernel.as_deref().unwrap_or("unknown"))
    );
    let _ = writeln!(
        out,
        "- Session type: {}",
        red(inputs.session_type.as_deref().unwrap_or("unset"))
    );
    let _ = writeln!(
        out,
        "- Desktop: {}",
        red(inputs.desktop.as_deref().unwrap_or("unset"))
    );
    let _ = writeln!(
        out,
        "- WAYLAND_DISPLAY set: {}\n",
        if inputs.wayland_display { "yes" } else { "no" }
    );

    let _ = writeln!(out, "## Doctor diagnostics\n");
    match inputs.doctor_healthy {
        Some(true) => {
            let _ = writeln!(out, "Overall health: OK\n");
        }
        Some(false) => {
            let _ = writeln!(out, "Overall health: ISSUES FOUND\n");
        }
        None => {}
    }
    fence(&mut out, "text", &red(&inputs.doctor_lines.join("\n")));

    let _ = writeln!(out, "## Discovery\n");
    if let Some(summary) = &inputs.discovery_summary {
        let _ = writeln!(out, "{}\n", red(summary));
    }
    if let Some(json) = &inputs.discovery_json {
        fence(&mut out, "json", &redact_config(json, ctx));
    }

    render_displays(&mut out, &inputs.displays, ctx);

    let _ = writeln!(out, "## Daemon\n");
    match &inputs.daemon {
        DaemonProbe::NotChecked => {
            let _ = writeln!(out, "Not checked.\n");
        }
        DaemonProbe::Unreachable(reason) => {
            let _ = writeln!(
                out,
                "Not reachable (this is fine if it is not running): {}\n",
                red(reason)
            );
        }
        DaemonProbe::Unexpected(reason) => {
            let _ = writeln!(
                out,
                "Reachable but returned an unexpected reply: {}\n",
                red(reason)
            );
        }
        DaemonProbe::Status(json) => {
            let _ = writeln!(out, "Reachable. Status:\n");
            fence(&mut out, "json", &redact_config(&status_view(json), ctx));
        }
    }

    let _ = writeln!(out, "## Config\n");
    if let Some(path) = &inputs.config_path {
        let _ = writeln!(out, "Path: `{}`\n", red(path));
    }
    match &inputs.config_text {
        Ok(text) => fence(&mut out, "toml", &redact_config(text, ctx)),
        Err(reason) => {
            let _ = writeln!(out, "Could not read config: {}\n", red(reason));
        }
    }
    if let Some(tail) = &inputs.daemon_log_tail {
        render_daemon_log_tail(&mut out, tail, ctx);
    }
    out
}

/// Redacts a daemon log tail before embedding it in a shareable report:
/// hides `timezone=` and `solar_elevation_deg=` values (which reveal where
/// the user lives) in addition to standard path/user/host/secret scrubbing.
#[must_use]
pub fn redact_log_tail(tail: &str, ctx: &RedactionContext) -> String {
    let mut out = String::with_capacity(tail.len());
    for line in tail.lines() {
        let mut scrubbed = line.to_owned();
        for key in ["timezone=", "solar_elevation_deg="] {
            scrubbed = redact_log_field(&scrubbed, key);
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&redact_text(&scrubbed, ctx));
    }
    out
}

fn redact_log_field(line: &str, key: &str) -> String {
    let Some(pos) = line.find(key) else {
        return line.to_owned();
    };
    let val_start = pos + key.len();
    let tail = &line[val_start..];
    let val_end = if let Some(rest) = tail.strip_prefix('"') {
        rest.find('"').map_or(tail.len(), |i| i + 2)
    } else {
        tail.find(char::is_whitespace).unwrap_or(tail.len())
    };
    format!("{}{REDACTED}{}", &line[..val_start], &tail[val_end..])
}

fn render_daemon_log_tail(out: &mut String, tail: &str, ctx: &RedactionContext) {
    let _ = writeln!(out, "## Daemon log (tail)\n");
    fence(out, "text", &redact_log_tail(tail, ctx));
}

fn render_displays(out: &mut String, found: &DisplayEvidence, ctx: &RedactionContext) {
    let list = |names: &[String]| {
        if names.is_empty() {
            String::from("none")
        } else {
            names.join(", ")
        }
    };
    let invalid: Vec<String> = found
        .invalid
        .iter()
        .map(|name| {
            name.clone()
                .unwrap_or_else(|| String::from("unknown connector"))
        })
        .collect();
    let _ = writeln!(out, "## Displays\n");
    let _ = writeln!(
        out,
        "- ddcutil: {}",
        found.ddcutil_version.as_deref().unwrap_or("not found")
    );
    let _ = writeln!(out, "- Connected connectors: {}", list(&found.connectors));
    let _ = writeln!(
        out,
        "- Displays ddcutil reports: {} valid, {} invalid ({})\n",
        found.valid,
        invalid.len(),
        list(&invalid)
    );
    if !found.said.is_empty() {
        let said = redact_text(&found.said.join("\n"), ctx);
        let _ = writeln!(out, "What `ddcutil detect` said first:\n");
        fence(out, "text", &said);
    }
}

/// Gather inputs from the live system. Read-only; the daemon is optional.
#[must_use]
pub fn collect_inputs() -> ReportInputs {
    let doctor = crate::doctor::run_diagnostics();
    let (discovery, detect) = crate::discovery::discover_with_evidence();
    let displays = DisplayEvidence {
        ddcutil_version: ddcutil_version(&crate::process::RealProcessRunner),
        connectors: connected_connectors(),
        valid: discovery.summary.ddc_monitors,
        invalid: detect.invalid,
        said: detect.said,
    };
    let config_path = crate::paths::config_file().ok();
    let daemon_log_tail = collect_daemon_log_tail();
    let (os_release, kernel, session_type, desktop, wayland_display) = collect_platform_env();
    ReportInputs {
        version: crate::version().to_owned(),
        git_hash: git_hash(option_env!("SUNREACTOR_GIT_HASH")),
        os_release,
        kernel,
        session_type,
        desktop,
        wayland_display,
        doctor_lines: doctor_lines(&doctor),
        doctor_healthy: Some(doctor.overall_healthy),
        discovery_summary: Some(discovery_summary(&discovery)),
        discovery_json: serde_json::to_string_pretty(&discovery_view(&discovery)).ok(),
        daemon: probe_daemon(ControlSocket::from_runtime()),
        config_text: match &config_path {
            Some(path) => fs::read_to_string(path).map_err(|error| error.to_string()),
            None => Err(String::from("config path could not be determined")),
        },
        config_path: config_path.map(|path| path.display().to_string()),
        daemon_log_tail,
        displays,
    }
}

#[cfg(target_os = "windows")]
fn collect_daemon_log_tail() -> Option<String> {
    let dir = crate::paths::config_dir().ok()?;
    let log = dir.join(crate::runtime::logging::DAEMON_LOG_FILE_NAME);
    crate::runtime::logging::read_log_tail(&log, 25)
}

#[cfg(not(target_os = "windows"))]
fn collect_daemon_log_tail() -> Option<String> {
    None
}

fn ddcutil_version<R: crate::process::ProcessRunner>(runner: &R) -> Option<String> {
    let args = [String::from("--version")];
    let output = runner
        .run("ddcutil", &args, std::time::Duration::from_secs(3))
        .ok()?;
    output.stdout.lines().next().map(str::to_owned)
}

#[cfg(unix)]
fn connected_connectors() -> Vec<String> {
    crate::doctor::connected_connectors(std::path::Path::new("/sys/class/drm"))
}

#[cfg(not(unix))]
fn connected_connectors() -> Vec<String> {
    Vec::new()
}

#[cfg(not(target_os = "windows"))]
fn collect_platform_env() -> (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    bool,
) {
    (
        fs::read_to_string("/etc/os-release")
            .or_else(|_| fs::read_to_string("/usr/lib/os-release"))
            .ok()
            .map(|content| parse_os_release(&content)),
        fs::read_to_string("/proc/sys/kernel/osrelease")
            .ok()
            .map(|kernel| kernel.trim().to_owned()),
        std::env::var("XDG_SESSION_TYPE").ok(),
        std::env::var("XDG_CURRENT_DESKTOP")
            .or_else(|_| std::env::var("DESKTOP_SESSION"))
            .ok(),
        std::env::var_os("WAYLAND_DISPLAY").is_some(),
    )
}

#[cfg(target_os = "windows")]
fn collect_platform_env() -> (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    bool,
) {
    let product = read_hklm_string(
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        "ProductName",
    );
    let display_ver = read_hklm_string(
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        "DisplayVersion",
    );
    let build = read_hklm_string(
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        "CurrentBuildNumber",
    );
    let os_release = match (product, display_ver) {
        (Some(name), Some(ver)) => Some(format!("{name} {ver}")),
        (Some(name), None) => Some(name),
        (None, _) => Some(String::from("Windows")),
    };
    (
        os_release,
        build,
        Some(String::from("windows")),
        Some(String::from("Windows")),
        false,
    )
}

#[cfg(target_os = "windows")]
fn read_hklm_string(subkey: &str, value_name: &str) -> Option<String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE,
    };

    let wide_key: Vec<u16> = OsStr::new(subkey)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let wide_val: Vec<u16> = OsStr::new(value_name)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut hkey: HKEY = null_mut();
    // SAFETY: NUL-terminated UTF-16 key name and valid stack pointer.
    if unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            wide_key.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &raw mut hkey,
        )
    } != ERROR_SUCCESS
    {
        return None;
    }
    let mut bytes: u32 = 0;
    let mut kind: u32 = 0;
    let ok = unsafe {
        RegQueryValueExW(
            hkey,
            wide_val.as_ptr(),
            null_mut(),
            &raw mut kind,
            null_mut(),
            &raw mut bytes,
        )
    } == ERROR_SUCCESS
        && bytes > 0;
    let mut result = None;
    if ok {
        let mut buf = vec![0u16; (bytes as usize).div_ceil(2)];
        if unsafe {
            RegQueryValueExW(
                hkey,
                wide_val.as_ptr(),
                null_mut(),
                &raw mut kind,
                buf.as_mut_ptr().cast(),
                &raw mut bytes,
            )
        } == ERROR_SUCCESS
        {
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            let s = String::from_utf16_lossy(&buf[..len]);
            if !s.trim().is_empty() {
                result = Some(s);
            }
        }
    }
    unsafe {
        RegCloseKey(hkey);
    }
    result
}

/// An empty hash is what a build outside a checkout leaves.
fn git_hash(built: Option<&str>) -> Option<String> {
    built.filter(|hash| !hash.is_empty()).map(str::to_owned)
}

fn doctor_lines(report: &DoctorReport) -> Vec<String> {
    report
        .checks
        .iter()
        .map(|check| {
            let status = match check.status {
                CheckStatus::Pass => "[PASS]",
                CheckStatus::Warn => "[WARN]",
                CheckStatus::Error => "[FAIL]",
            };
            let detail = |label: &str, value: &Option<String>| {
                value
                    .as_ref()
                    .map_or_else(String::new, |value| format!("\n       {label}: {value}"))
            };
            let how = detail("how", &check.found_by);
            let fix = detail("fix", &check.fix);
            format!("{status} {}: {}{how}{fix}", check.code, check.message)
        })
        .collect()
}

fn discovery_summary(report: &DiscoveryReport) -> String {
    format!(
        "{} DDC/CI monitor(s), {} backlight device(s), {} viable target(s).",
        report.summary.ddc_monitors,
        report.summary.backlight_devices,
        report.summary.viable_targets
    )
}

/// Discovery data without stable ids / serials / PnP instance paths, which
/// can embed hardware serial numbers.
fn discovery_view(report: &DiscoveryReport) -> serde_json::Value {
    serde_json::json!({
        "summary": report.summary,
        "backends": report.backends,
        "ddc_observation_complete": report.ddc_observation_complete,
        "ddc_monitors": report.ddc_monitors.iter().map(|m| serde_json::json!({
            "manufacturer": m.manufacturer,
            "model": m.model,
            "display_number": m.display_number,
            "serial": m.serial,
            "connector": m.connector,
            "brightness_vcp_supported": m.brightness_vcp_supported,
            "backend_viable": m.backend_viable,
            "note": m.note,
        })).collect::<Vec<_>>(),
        "backlight_devices": report.backlight_devices.iter().map(|d| serde_json::json!({
            "class": d.class,
            "max_brightness": d.max_brightness,
            "backlight_type": d.backlight_type,
            "probe_source": d.probe_source,
            "ddcci_connector": d.ddcci_connector,
            "backend_viable": d.backend_viable,
            "note": d.note,
        })).collect::<Vec<_>>(),
        "windows_displays": report.windows_displays.iter().map(|w| serde_json::json!({
            "display_number": w.display_number,
            "name": w.name,
            "kind": w.kind,
            "active": w.active,
            "target_available": w.target_available,
            "is_primary": w.is_primary,
            "output_technology": w.output_technology,
            "identity_quality": w.identity_quality,
            "mutation_eligibility": w.mutation_eligibility,
            "edid_manufacturer": w.edid_manufacturer,
            "edid_product_code": w.edid_product_code,
            "physical_monitors_count": w.physical_monitors_count,
            "brightness_capable": w.brightness_capable,
            "native_min": w.native_min,
            "native_max": w.native_max,
            "capability_note": w.capability_note,
            "note": w.note,
        })).collect::<Vec<_>>(),
        "notes": report.notes,
    })
}

fn probe_daemon(socket: Result<ControlSocket, PathError>) -> DaemonProbe {
    let socket = match socket {
        Ok(socket) => socket,
        Err(error) => return DaemonProbe::Unreachable(error.to_string()),
    };
    match socket.send_request(&RequestEnvelope::new(Request::Status)) {
        Ok(envelope) => match envelope.response {
            Response::Status { status } => serde_json::to_string_pretty(&status).map_or_else(
                |e| DaemonProbe::Unexpected(e.to_string()),
                DaemonProbe::Status,
            ),
            Response::Error { message, .. } => DaemonProbe::Unexpected(message),
            _ => DaemonProbe::Unexpected(String::from("not a status")),
        },
        Err(error) => {
            #[cfg(target_os = "windows")]
            {
                let sibling_missing = std::env::current_exe()
                    .ok()
                    .and_then(|exe| exe.parent().map(|d| d.join("sunreactord.exe")))
                    .is_some_and(|p| !p.is_file());
                if sibling_missing {
                    return DaemonProbe::Unreachable(format!(
                        "sunreactord.exe is missing beside sunreactorctl.exe ({error})"
                    ));
                }
            }
            DaemonProbe::Unreachable(error.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> RedactionContext {
        RedactionContext {
            home: Some(String::from("/home/alice")),
            username: Some(String::from("alice")),
            computer_name: Some(String::from("DESK-ALICE")),
            serials: Vec::new(),
            places: Vec::new(),
        }
    }

    #[test]
    fn coordinates_say_only_whether_they_are_set_and_in_range() {
        let out = redact_config(
            "[location]\nlatitude = 41.0082\nlongitude = -228.9784\n",
            &ctx(),
        );
        assert_eq!(
            out,
            "[location]\nlatitude = \"set\"\nlongitude = \"set, out of range\""
        );
    }

    #[test]
    fn unparseable_text_shows_names_and_types_only() {
        let out = redact_config(
            "[location]\nlatitud = 41.0082\ncty = 'Kadikoy'\nlist = [\n  28.9784,\n]\nnote = \"\"\"\nx = 1\n\"\"\"\nbroken =",
            &ctx(),
        );
        assert_eq!(
            out,
            "[location]\nlatitud = <number>\ncty = <string>\nlist = <array>\n\
             <unreadable line>\n<unreadable line>\nnote = <string>\nbroken = <unreadable>"
        );
    }

    #[test]
    fn api_keys_and_tokens_are_redacted_but_env_names_kept() {
        let out = redact_config(
            r#"{"api_key": "sk-live-123", "api_key_env": "OWM_KEY", "auth_token": "abc",
                "client_secret": "x", "Password": "p"}"#,
            &ctx(),
        );
        assert!(!out.contains("sk-live-123"));
        assert!(!out.contains("abc"));
        assert!(!out.contains("\"x\""));
        assert!(out.contains("\"api_key_env\": \"OWM_KEY\""));
        assert_eq!(out.matches(REDACTED).count(), 4);
    }

    #[test]
    fn empty_secret_values_are_left_as_is() {
        assert_eq!(
            redact_config("{\"api_key\": \"\"}", &ctx()),
            "{\n  \"api_key\": \"\"\n}"
        );
    }

    #[test]
    fn city_and_serial_are_redacted() {
        let out = redact_config("city = \"Istanbul\"\nserial = \"ABC123\"\n", &ctx());
        assert!(!out.contains("Istanbul") && !out.contains("ABC123"));
    }

    #[test]
    fn a_config_that_loads_keeps_its_settings_and_drops_comments() {
        let out = redact_config(
            "# latitude = 12.5\n[daemon]\ntick_seconds = 30\n[location]\ntimezone = \"Europe/Istanbul\"",
            &ctx(),
        );
        assert!(out.contains("tick_seconds = 30"), "{out}");
        assert!(out.contains("timezone = \"set\""), "{out}");
        assert!(!out.contains("12.5") && !out.contains("Istanbul"), "{out}");
    }

    /// The config of a bug report is often the one that does not load.
    #[test]
    fn a_config_that_does_not_load_hides_unknown_settings_and_wrong_types() {
        let out = redact_config(
            "[daemon]\ntick_seconds = \"28.9784\"\ndry_run = true\n[location]\nlatitud = 41.0082\n\
             home = { lon = 28.9784, name = \"Kadikoy\" }\n[[monitors]]\nlogical_id = \"desk\"\n\
             control_path = \"sysfs\"\nstreet = [\"Moda\", 3.5, false]\n",
            &ctx(),
        );
        for hidden in ["28.9784", "41.0082", "Kadikoy", "Moda", "3.5"] {
            assert!(!out.contains(hidden), "{out}");
        }
        for kept in [
            "tick_seconds = \"<string>\"",
            "dry_run = true",
            "latitud = \"<number>\"",
            "logical_id = \"desk\"",
            "control_path = \"sysfs\"",
        ] {
            assert!(out.contains(kept), "{kept}: {out}");
        }
    }

    #[test]
    fn url_credentials_are_stripped() {
        let out = redact_text(
            "fetch https://bob:hunter2@api.example.com/v1?x=1 ok",
            &ctx(),
        );
        assert_eq!(out, "fetch https://<redacted>@api.example.com/v1?x=1 ok");
        let out = redact_text("http://token@host", &ctx());
        assert_eq!(out, "http://<redacted>@host");
        assert_eq!(
            redact_text("https://example.com/a@b", &ctx()),
            "https://example.com/a@b"
        );
    }

    #[test]
    fn secret_query_parameters_are_stripped() {
        let out = redact_text(
            "GET https://api.x.com/w?lat=1&appid=SECRET1&units=metric&API_KEY=S2#frag",
            &ctx(),
        );
        assert!(!out.contains("SECRET1") && !out.contains("S2"));
        assert!(out.contains("units=metric"));
        assert!(out.contains("appid=<redacted>&units"));
    }

    #[test]
    fn home_paths_and_usernames_become_tilde() {
        let out = redact_text(
            "/home/alice/.config/sunreactor/config.toml and /home/bob/x and /root/y user alice, alicea",
            &ctx(),
        );
        assert_eq!(
            out,
            "~/.config/sunreactor/config.toml and ~/x and ~/y user <user>, alicea"
        );
    }

    #[test]
    fn home_prefix_does_not_eat_longer_names() {
        let out = redact_text("/home/alice2/file", &ctx());
        assert!(
            !out.contains("alice2"),
            "generic /home/<name> rule applies: {out}"
        );
        assert_eq!(out, "~/file");
    }

    #[test]
    fn custom_home_outside_home_dir_is_redacted() {
        let ctx = RedactionContext {
            home: Some(String::from("/var/lib/carol")),
            username: Some(String::from("carol")),
            computer_name: None,
            serials: Vec::new(),
            places: Vec::new(),
        };
        assert_eq!(redact_text("/var/lib/carol/.cache", &ctx), "~/.cache");
    }

    #[test]
    fn short_usernames_are_not_replaced() {
        let ctx = RedactionContext {
            home: None,
            username: Some(String::from("al")),
            computer_name: None,
            serials: Vec::new(),
            places: Vec::new(),
        };
        assert_eq!(redact_text("al and also", &ctx), "al and also");
    }

    /// A report holds the config as written, and an OpenWeather key may be on
    /// any line of a broken one.
    #[test]
    fn a_weather_key_is_redacted_under_any_name() {
        let key = "0123456789abcdef0123456789ABCDEF";
        for line in [
            format!("weather = {{ api_key = \"{key}\" }}"),
            format!("appid = \"{key}\""),
            format!("api_key_env = \"{key}\""),
            format!("aip_key = '{key}'"),
            key.to_owned(),
        ] {
            let out = redact_config(&line, &ctx());
            assert!(!out.contains(key), "{out}");
        }
        // Longer and shorter runs of hex are other things.
        let commit = "commit 0123456789abcdef0123456789abcdef01234567";
        assert_eq!(redact_text(commit, &ctx()), commit);
        assert_eq!(redact_text("é 0123456789ab é", &ctx()), "é 0123456789ab é");
    }

    /// The doctor puts the config error into the report as it stands.
    #[test]
    fn the_report_of_a_broken_config_does_not_carry_the_key() {
        let error = crate::config::parse_text(
            "[weather]\napi_key = \"SECRET0123456789\n",
            std::path::Path::new("c.toml"),
        )
        .expect_err("unterminated string")
        .to_string();
        let json =
            serde_json::json!({"checks": [{"id": "SR-CONFIG-ERR", "message": error}]}).to_string();
        let out = redact_config(&json, &ctx());
        assert!(!out.contains("SECRET0123456789"), "{out}");
    }

    #[test]
    fn redaction_is_idempotent() {
        let input = "latitude = 41.5\napi_key = \"k\"\npath=/home/alice/x https://u:p@h/?token=t";
        let once = redact_config(input, &ctx());
        assert_eq!(redact_config(&once, &ctx()), once);
    }

    #[test]
    fn redaction_handles_hostile_input_without_panicking() {
        for input in [
            "=",
            ":",
            "==::",
            "key=",
            "?=&=;",
            "://",
            "://@",
            "@://",
            "?token=",
            "&key=\"",
            "日本語 = \"x\"",
            "latitude = ",
            "api_key = {",
            "/home/",
            "/home/\u{e9}",
        ] {
            let _ = redact_config(input, &ctx());
            let _ = redact_text(input, &ctx());
        }
    }

    #[test]
    fn os_release_is_parsed() {
        let content = "PRETTY_NAME=\"CachyOS\"\nNAME=\"CachyOS Linux\"\nVERSION_ID=\"rolling\"\n";
        assert_eq!(parse_os_release(content), "CachyOS Linux rolling");
        assert_eq!(parse_os_release("NAME=Arch\n"), "Arch");
        assert_eq!(parse_os_release("PRETTY_NAME=Foo\n"), "Foo");
        assert_eq!(parse_os_release(""), "unknown");
    }

    #[test]
    fn report_contains_sections_and_no_secrets() {
        let inputs = ReportInputs {
            version: String::from("0.13.0"),
            git_hash: None,
            os_release: Some(String::from("Arch Linux rolling")),
            kernel: Some(String::from("6.9.0")),
            session_type: Some(String::from("wayland")),
            desktop: Some(String::from("KDE")),
            wayland_display: true,
            doctor_lines: vec![String::from(
                "[PASS] SR-CONFIG-OK: valid at /home/alice/.config/x",
            )],
            doctor_healthy: Some(true),
            discovery_summary: Some(String::from("0 DDC/CI monitor(s)")),
            discovery_json: Some(String::from("{\"a\": 1}")),
            daemon: DaemonProbe::Unreachable(String::from("no socket at /run/user/1000/x")),
            config_path: Some(String::from("/home/alice/.config/sunreactor/config.toml")),
            config_text: Ok(String::from(
                "[location]\nlatitude = 41.9\nlongitude = 12.5\n[weather]\napi_key = \"hunter2\"\n",
            )),
            daemon_log_tail: None,
            displays: DisplayEvidence::default(),
        };
        let report = render_report(&inputs, &ctx());
        for heading in [
            "## Environment",
            "## Doctor diagnostics",
            "## Discovery",
            "## Daemon",
            "## Config",
        ] {
            assert!(report.contains(heading), "missing {heading}");
        }
        assert!(report.contains("Git commit: unavailable"));
        assert!(report.contains("Arch Linux rolling"));
        assert!(!report.contains("hunter2"));
        assert!(!report.contains("alice"));
        assert!(!report.contains("41.9") && !report.contains("12.5"));
        assert!(report.contains("latitude = \"set\""), "{report}");
    }

    #[test]
    fn report_renders_unreadable_config_and_status() {
        let inputs = ReportInputs {
            version: String::from("x"),
            git_hash: None,
            os_release: None,
            kernel: None,
            session_type: None,
            desktop: None,
            wayland_display: false,
            doctor_lines: Vec::new(),
            doctor_healthy: None,
            discovery_summary: None,
            discovery_json: None,
            daemon: DaemonProbe::Status(String::from("{\"config_path\": \"/home/alice/c\"}")),
            config_path: None,
            config_text: Err(String::from("No such file: /home/alice/c")),
            daemon_log_tail: None,
            displays: DisplayEvidence::default(),
        };
        let report = render_report(&inputs, &ctx());
        assert!(report.contains("Could not read config"));
        assert!(report.contains("Reachable. Status"));
        assert!(!report.contains("alice"));
    }

    #[test]
    fn daemon_status_location_city_is_left_out() {
        let inputs = ReportInputs {
            version: String::from("0.14.2"),
            git_hash: None,
            os_release: None,
            kernel: None,
            session_type: None,
            desktop: None,
            wayland_display: false,
            doctor_lines: Vec::new(),
            doctor_healthy: None,
            discovery_summary: None,
            discovery_json: None,
            daemon: DaemonProbe::Status(String::from(
                "{\"daemon_alive\": true, \"location_city\": \"Istanbul\"}",
            )),
            config_path: None,
            config_text: Err(String::from("none")),
            daemon_log_tail: None,
            displays: DisplayEvidence::default(),
        };
        let report = render_report(&inputs, &ctx());
        assert!(!report.contains("Istanbul"));
        assert!(report.contains("daemon_alive") && !report.contains("location_city"));
    }

    /// Discovery on a machine that has nothing.
    fn empty_discovery() -> DiscoveryReport {
        crate::discovery::discover_with_runner(
            &crate::backends::testutil::FakeRunner::default(),
            std::path::Path::new("/nonexistent/backlight"),
        )
    }

    #[test]
    fn the_environment_names_who_to_scrub() {
        let ctx = RedactionContext::from_environment();
        assert_eq!(
            ctx.home,
            std::env::var("HOME")
                .or_else(|_| std::env::var("USERPROFILE"))
                .ok()
        );
        assert_eq!(
            ctx.username,
            std::env::var("USER")
                .or_else(|_| std::env::var("LOGNAME"))
                .or_else(|_| std::env::var("USERNAME"))
                .ok()
        );
        assert_eq!(
            telling_computer_name("alice-desk\n", "NAME=Fedora\nID=fedora\n").as_deref(),
            Some("alice-desk")
        );
        assert_eq!(telling_computer_name("Fedora\n", "ID=\"fedora\"\n"), None);
        assert_eq!(telling_computer_name("\n", ""), None);
        for home in ["", "/"] {
            let ctx = RedactionContext {
                home: Some(String::from(home)),
                username: Some(String::new()),
                computer_name: None,
                serials: Vec::new(),
                places: Vec::new(),
            };
            assert_eq!(redact_text("/etc/x y", &ctx), "/etc/x y");
        }
    }

    #[test]
    fn a_path_is_shortened_only_at_a_whole_name() {
        let carol = RedactionContext {
            home: Some(String::from("/var/lib/carol")),
            username: None,
            computer_name: None,
            serials: Vec::new(),
            places: Vec::new(),
        };
        for other in ["/var/lib/carol_x", "/var/lib/carol-x", "/var/lib/carol.x"] {
            assert_eq!(redact_text(other, &carol), other);
        }
        assert_eq!(redact_text("/home/a_b-c.d/x", &ctx()), "~/x");
    }

    #[test]
    fn url_credentials_end_where_the_url_does() {
        for kept in [
            "\"http://host\"@x",
            "'http://host'@x",
            "http://host mail@example.com",
            "http://host/a@b",
            "http://host?a@b",
            "http://host#a@b",
        ] {
            assert_eq!(redact_text(kept, &ctx()), kept);
        }
    }

    #[test]
    fn separators_inside_and_after_a_secret_are_told_apart() {
        assert_eq!(
            redact_text("?token=a?key=b&key=c&x=1", &ctx()),
            "?token=<redacted>&key=<redacted>&x=1"
        );
    }

    #[test]
    fn doctor_and_discovery_are_carried_into_the_report() {
        assert_eq!(git_hash(Some("abc")).as_deref(), Some("abc"));
        assert_eq!(git_hash(Some("")), None);
        let check = |status, fix: Option<&str>| crate::doctor::CheckResult {
            code: String::from("SR-X"),
            status,
            message: String::from("m"),
            found_by: fix.map(|_| String::from("looking")),
            fix: fix.map(str::to_owned),
        };
        let report = DoctorReport {
            checks: vec![
                check(CheckStatus::Pass, None),
                check(CheckStatus::Warn, Some("do this")),
                check(CheckStatus::Error, None),
            ],
            overall_healthy: false,
            blocking_errors: 1,
            i2c_access: crate::doctor::I2cAccessState::I2cDevModuleMissing,
            backlight_access: crate::doctor::BacklightAccessState::NoInternalPanel,
        };
        assert_eq!(
            doctor_lines(&report),
            [
                "[PASS] SR-X: m",
                "[WARN] SR-X: m\n       how: looking\n       fix: do this",
                "[FAIL] SR-X: m",
            ]
        );

        let discovery = crate::discovery::DiscoveryReport {
            summary: crate::discovery::DiscoverySummary {
                ddc_monitors: 1,
                backlight_devices: 2,
                viable_targets: 3,
            },
            ..empty_discovery()
        };
        assert_eq!(
            discovery_summary(&discovery),
            "1 DDC/CI monitor(s), 2 backlight device(s), 3 viable target(s)."
        );
        assert_eq!(discovery_view(&discovery)["summary"]["viable_targets"], 3);
    }

    #[test]
    fn a_daemon_that_is_not_there_is_reported_as_such() {
        #[cfg(target_os = "windows")]
        let socket = ControlSocket {
            endpoint: crate::platform::IpcEndpoint::NamedPipe(String::from(
                r"\\.\pipe\sunreactor-nonexistent-test",
            )),
        };
        #[cfg(not(target_os = "windows"))]
        let socket = ControlSocket {
            path: std::path::PathBuf::from("/nonexistent/sunreactor.sock"),
        };
        let probe = probe_daemon(Ok(socket));
        assert!(matches!(probe, DaemonProbe::Unreachable(_)), "{probe:?}");
    }

    #[test]
    fn windows_paths_computer_name_inline_tables_and_serials_are_redacted() {
        let win_ctx = RedactionContext {
            home: Some(String::from(r"C:\Users\me")),
            username: Some(String::from("AliceUser")),
            computer_name: Some(String::from("PC-OFFICE")),
            serials: Vec::new(),
            places: Vec::new(),
        };
        assert_eq!(
            redact_text(
                r"cfg at C:\Users\me\AppData\Local\SunReactor\config.toml and c:/users/other/x on pc-office for aliceuser",
                &win_ctx
            ),
            r"cfg at ~\AppData\Local\SunReactor\config.toml and ~/x on <computer> for <user>"
        );
        let inline = redact_config(
            "weather = { enabled = true, api_key = \"sk-secret-999\" }",
            &win_ctx,
        );
        assert!(!inline.contains("sk-secret-999"), "{inline}");
        assert!(inline.contains(REDACTED), "{inline}");

        let mut discovery = empty_discovery();
        discovery
            .windows_displays
            .push(crate::discovery::model::WindowsDisplayDiscovery {
                display_number: 1,
                canonical_id: Some(String::from("win-del-SERIAL999")),
                display_label: Some(String::from("win-del-4198")),
                stable_id: Some(String::from("win-del-SERIAL999")),
                identity_quality: String::from("Strong"),
                mutation_eligibility: String::from("AutomaticEligible"),
                name: Some(String::from("Dell U2720Q")),
                kind: String::from("ExternalMonitor"),
                active: true,
                target_available: true,
                is_primary: true,
                output_technology: String::from("HDMI"),
                gdi_device_name: Some(String::from(r"\\.\DISPLAY1")),
                adapter_luid: String::from("1000_0"),
                source_id: 0,
                target_id: 1,
                connector_instance: 0,
                container_id: Some(String::from("{CONTAINER-SECRET}")),
                device_instance_id: Some(String::from(r"DISPLAY\DEL4198\SERIAL999")),
                hardware_ids: vec![String::from("MONITOR\\DEL4198")],
                edid_manufacturer: Some(String::from("DEL")),
                edid_product_code: Some(0x4198),
                physical_monitors_count: 1,
                physical_monitor_description: Some(String::from("Dell SN123456")),
                desktop_rect: None,
                note: None,
                brightness_capable: Some(true),
                native_min: Some(0),
                native_current: Some(50),
                native_max: Some(100),
                normalized_current_percent: Some(50),
                capability_note: None,
            });
        let view = discovery_view(&discovery).to_string();
        for forbidden in ["SERIAL999", "CONTAINER-SECRET", "SN123456", "DISPLAY1"] {
            assert!(!view.contains(forbidden), "leaked {forbidden} in {view}");
        }
        assert!(view.contains("Dell U2720Q"), "{view}");
    }

    #[test]
    fn names_in_any_script_are_redacted_whatever_their_case() {
        for (name, text) in [
            ("Çağrı", "by Çağrı, çağrı and ÇAĞRI."),
            ("İbrahim", "by İbrahim, İBRAHİM and İbrahim."),
            ("Алиса", "by Алиса, алиса and АЛИСА."),
        ] {
            let ctx = RedactionContext {
                home: None,
                username: Some(String::from(name)),
                computer_name: None,
                serials: Vec::new(),
                places: Vec::new(),
            };
            assert_eq!(redact_text(text, &ctx), "by <user>, <user> and <user>.");
        }
    }

    #[test]
    fn log_tail_redacts_timezone_and_solar_elevation() {
        let raw = "INFO location estimated timezone=Europe/Istanbul\nINFO tick solar_elevation_deg=\"5.28\" failures=0";
        let redacted = redact_log_tail(raw, &ctx());
        assert!(!redacted.contains("Istanbul"), "{redacted}");
        assert!(!redacted.contains("5.28"), "{redacted}");
        assert!(redacted.contains("timezone=<redacted>"), "{redacted}");
        assert!(
            redacted.contains("solar_elevation_deg=<redacted>"),
            "{redacted}"
        );
        assert!(redacted.contains("failures=0"), "{redacted}");
    }
}

#[cfg(test)]
#[path = "doctor_report/redaction_tests.rs"]
mod redaction_tests;
