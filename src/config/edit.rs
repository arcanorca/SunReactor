//! Writing a configuration change back into the user's file. Only the changed
//! keys are touched, so comments, order and every other value stay as the
//! file has them.

use std::path::Path;

use toml::{Table, Value};
use toml_edit::{ArrayOfTables, DocumentMut, Item, TableLike};

use super::io::{parse_str, read_config_text, save_raw_to_path, save_to_path};
use super::{config_exists, Config, ConfigError, ParseFault, ValidationError};

/// The fields that identify one entry of `monitors` or `milestone_adjustments`.
const ENTRY_ID_KEYS: [&str; 2] = ["logical_id", "milestone"];

/// Applies what differs between `before` and `after` to the file at `path` as
/// it is now, and returns the configuration the file then holds. A file that
/// cannot be read or loaded is left alone.
pub fn save_changes_to_path(
    before: &Config,
    after: &Config,
    path: &Path,
) -> Result<Config, ConfigError> {
    if !config_exists(path)? {
        save_to_path(after, path)?;
        return Ok(after.clone());
    }
    let raw = read_config_text(path)?;
    let has_bom = raw.starts_with('\u{feff}');
    let current = parse_str(&raw, path)?;
    let (before, after) = (to_table(before)?, to_table(after)?);
    if before == after {
        return Ok(current);
    }
    // Not `expect`: toml_edit's message quotes the line, which can hold the key.
    let mut document: DocumentMut =
        raw.parse()
            .map_err(|error: toml_edit::TomlError| ConfigError::Parse {
                path: path.to_path_buf(),
                fault: ParseFault::new(&raw, error.span(), error.message()),
            })?;

    apply_table(document.as_table_mut(), &before, &after)?;

    let mut edited = document.to_string();
    // toml_edit drops a leading UTF-8 BOM and writes bare line feeds.
    if has_bom && !edited.starts_with('\u{feff}') {
        edited.insert(0, '\u{feff}');
    }
    if raw.contains("\r\n") {
        edited = edited.replace("\r\n", "\n").replace('\n', "\r\n");
    }
    let config = parse_str(&edited, path)?;
    save_raw_to_path(&edited, path)?;
    Ok(config)
}

fn to_table(config: &Config) -> Result<Table, ConfigError> {
    Table::try_from(config).map_err(|source| ConfigError::Serialize { source })
}

fn apply_table(
    target: &mut dyn TableLike,
    before: &Table,
    after: &Table,
) -> Result<(), ConfigError> {
    for key in before.keys().filter(|key| !after.contains_key(*key)) {
        target.remove(key);
    }
    for (key, new) in after {
        let old = before.get(key);
        if old == Some(new) {
            continue;
        }
        match new {
            Value::Table(new) => {
                let child = target
                    .entry(key)
                    .or_insert_with(toml_edit::table)
                    .as_table_like_mut()
                    .ok_or_else(|| invalid(key, "is not a table in the file"))?;
                let empty = Table::new();
                let old = old.and_then(Value::as_table).unwrap_or(&empty);
                apply_table(child, old, new)?;
            }
            // The only lists in `Config` are lists of tables.
            Value::Array(new) => {
                let old = old.and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
                apply_entries(target, key, old, new)?;
            }
            _ => set_value(target, key, new),
        }
    }
    Ok(())
}

/// Edits an array of tables entry by entry, matching entries by their id.
fn apply_entries(
    target: &mut dyn TableLike,
    key: &str,
    before: &[Value],
    after: &[Value],
) -> Result<(), ConfigError> {
    if !target.get(key).is_some_and(Item::is_array_of_tables) {
        // Absent, `[]` or written inline: all become `[[...]]` tables.
        let tables = target
            .remove(key)
            .and_then(|item| item.into_array_of_tables().ok())
            .unwrap_or_default();
        target.insert(key, Item::ArrayOfTables(tables));
    }
    let entries = target
        .get_mut(key)
        .and_then(Item::as_array_of_tables_mut)
        .expect("invariant: the key holds an array of tables");

    for old in before {
        let id = entry_id(old);
        if !after.iter().any(|new| entry_id(new) == id) {
            if let Some(index) = position(entries, id) {
                entries.remove(index);
            }
        }
    }
    for new in after {
        let id = entry_id(new);
        let old = before.iter().find(|old| entry_id(old) == id);
        if old == Some(new) {
            continue;
        }
        let (Some(new), empty) = (new.as_table(), Table::new()) else {
            continue;
        };
        let previous = old.and_then(Value::as_table).unwrap_or(&empty);
        match position(entries, id).and_then(|index| entries.get_mut(index)) {
            Some(table) => apply_table(table, previous, new)?,
            // A monitor removed from the file is not brought back half-filled.
            None if old.is_some() && key == "monitors" => {
                return Err(invalid(
                    key,
                    &format!(
                        "`{}` is no longer in the file",
                        id.unwrap_or("an edited monitor")
                    ),
                ));
            }
            None => {
                let mut table = toml_edit::Table::new();
                apply_table(&mut table, &empty, new)?;
                entries.push(table);
            }
        }
    }
    Ok(())
}

/// Replaces one value, keeping the comment written next to it.
fn set_value(target: &mut dyn TableLike, key: &str, value: &Value) {
    let mut new: toml_edit::Value = value
        .to_string()
        .parse()
        .expect("invariant: a TOML value renders as TOML");
    if let Some(Item::Value(old)) = target.get_mut(key) {
        *new.decor_mut() = old.decor().clone();
        *old = new;
    } else {
        new.decor_mut().clear();
        target.insert(key, Item::Value(new));
    }
}

fn entry_id(entry: &Value) -> Option<&str> {
    ENTRY_ID_KEYS
        .iter()
        .find_map(|key| entry.get(key)?.as_str())
}

fn position(entries: &ArrayOfTables, id: Option<&str>) -> Option<usize> {
    entries.iter().position(|table| {
        ENTRY_ID_KEYS
            .iter()
            .find_map(|key| table.get(key)?.as_str())
            == id
    })
}

fn invalid(field: &str, message: &str) -> ConfigError {
    ConfigError::Validation(vec![ValidationError::new(field, message)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{MonitorMilestoneAdjustment, ThemeId, DEFAULT_CONFIG_TEMPLATE};
    use crate::policy::AutomationMilestone;
    use std::fs;

    const TWO_MONITORS: &str = r#"# my notes
[location]
latitude = 41.0 # Istanbul
longitude = 29.0
timezone = "Europe/Istanbul"

[[monitors]] # the big one
logical_id = "desk"
backend = "ddc"
ddc_bus = 6
max_pct = 50 # evenings are dim
min_pct = 5

# laptop panel
[[monitors]]
logical_id = "panel"
backend = "backlight"
sysfs_path = "/sys/class/backlight/x"
milestone_adjustments = [{ milestone = "rise_25", minutes_offset = -5 }]

[weather]
enabled = false
"#;

    fn edit(raw: &str, change: impl FnOnce(&mut Config)) -> (String, Config) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, raw).unwrap();
        let before = parse_str(raw, &path).unwrap();
        let mut after = before.clone();
        change(&mut after);
        let saved = save_changes_to_path(&before, &after, &path).unwrap();
        (fs::read_to_string(&path).unwrap(), saved)
    }

    fn adjustment(minutes_offset: i16) -> MonitorMilestoneAdjustment {
        MonitorMilestoneAdjustment {
            milestone: AutomationMilestone::Fall50,
            minutes_offset,
        }
    }

    #[test]
    fn no_change_leaves_the_file_byte_for_byte() {
        for raw in [TWO_MONITORS, DEFAULT_CONFIG_TEMPLATE] {
            assert_eq!(edit(raw, |_| {}).0, raw);
        }
    }

    #[test]
    fn windows_line_ends_survive_a_change() {
        let raw = TWO_MONITORS.replace("\r\n", "\n").replace('\n', "\r\n");
        assert_eq!(edit(&raw, |_| {}).0, raw);
        let (text, _) = edit(&raw, |config| config.monitors[0].max_pct = 70);
        assert_eq!(text, raw.replace("max_pct = 50 #", "max_pct = 70 #"));
    }

    #[test]
    fn a_changed_value_keeps_every_comment_and_the_order() {
        let (text, config) = edit(TWO_MONITORS, |config| config.monitors[0].max_pct = 70);
        assert_eq!(
            text,
            TWO_MONITORS.replace("max_pct = 50 #", "max_pct = 70 #")
        );
        assert_eq!(config.monitors[0].max_pct, 70);
    }

    #[test]
    fn a_new_adjustment_stays_with_its_own_monitor() {
        let (text, config) = edit(TWO_MONITORS, |config| {
            config.monitors[0].milestone_adjustments = vec![adjustment(15)];
        });
        assert_eq!(config.monitors[0].milestone_adjustments.len(), 1, "{text}");
        assert_eq!(config.monitors[1].milestone_adjustments.len(), 1, "{text}");
        assert_eq!(
            config.monitors[0].milestone_adjustments[0].minutes_offset,
            15
        );
        for comment in [
            "# my notes",
            "# the big one",
            "# evenings are dim",
            "# laptop panel",
        ] {
            assert!(text.contains(comment), "{comment}: {text}");
        }
    }

    #[test]
    fn inline_adjustments_can_be_extended_and_cleared() {
        let (text, config) = edit(TWO_MONITORS, |config| {
            config.monitors[1]
                .milestone_adjustments
                .push(adjustment(20));
        });
        assert_eq!(config.monitors[1].milestone_adjustments.len(), 2, "{text}");

        let (text, config) = edit(&text, |config| {
            config.monitors[1].milestone_adjustments.clear();
        });
        assert!(
            config.monitors[1].milestone_adjustments.is_empty(),
            "{text}"
        );
        assert_eq!(config.monitors.len(), 2);
    }

    #[test]
    fn the_shipped_template_keeps_its_comments_through_edits() {
        let (text, config) = edit(DEFAULT_CONFIG_TEMPLATE, |config| {
            config.weather.set_cloud_dimming_percent(10).unwrap();
            config.tui.theme = ThemeId::new("nord");
            config.weather.api_key = Some(String::from("abc \"quoted\""));
        });
        assert_eq!(config.weather.cloud_dimming_percent(), 10);
        assert_eq!(config.tui.theme.as_str(), "nord");
        assert_eq!(config.weather.api_key.as_deref(), Some("abc \"quoted\""));
        for line in DEFAULT_CONFIG_TEMPLATE
            .lines()
            .filter(|line| line.starts_with('#'))
        {
            assert!(text.contains(line), "lost `{line}`");
        }
    }

    #[test]
    fn added_monitors_load_back_and_keys_for_missing_tables_are_created() {
        let monitors = parse_str(TWO_MONITORS, Path::new("x")).unwrap().monitors;
        let (text, config) = edit("# empty\n", |config| {
            config.monitors = monitors.clone();
            config.tui.fps = 30;
        });
        assert!(text.contains("# empty"), "{text}");
        assert_eq!(config.tui.fps, 30);
        assert_eq!(config.monitors.len(), 2, "{text}");
        assert_eq!(config.monitors[1].milestone_adjustments.len(), 1, "{text}");
    }

    #[test]
    fn changes_made_on_disk_meanwhile_survive() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, TWO_MONITORS).unwrap();
        let loaded = parse_str(TWO_MONITORS, &path).unwrap();
        fs::write(&path, TWO_MONITORS.replace("max_pct = 50", "max_pct = 80")).unwrap();

        let mut edited = loaded.clone();
        edited.monitors[0].min_pct = 10;
        let saved = save_changes_to_path(&loaded, &edited, &path).unwrap();

        assert_eq!(saved.monitors[0].max_pct, 80, "the other writer's value");
        assert_eq!(saved.monitors[0].min_pct, 10);
    }

    #[test]
    fn an_unreadable_file_or_a_removed_monitor_is_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let loaded = parse_str(TWO_MONITORS, &path).unwrap();
        let mut edited = loaded.clone();
        edited.monitors[0].min_pct = 10;

        for raw in [
            "latitude = [oops\n",
            "[daemon]\ntick_secondz = 1\n",
            "# none left\n",
        ] {
            fs::write(&path, raw).unwrap();
            save_changes_to_path(&loaded, &edited, &path).unwrap_err();
            assert_eq!(fs::read_to_string(&path).unwrap(), raw);
        }
    }

    #[test]
    fn removing_every_entry_leaves_room_to_append_new_ones() {
        let (text, config) = edit(TWO_MONITORS, |config| config.monitors.clear());
        assert!(config.monitors.is_empty());
        // `monitors = []` would make a later `[[monitors]]` a duplicate key.
        let grown = format!(
            "{text}\n[[monitors]]\nlogical_id = \"new\"\nsysfs_path = \"/sys/class/backlight/y\"\n"
        );
        let reread = parse_str(&grown, Path::new("config.toml")).expect("appendable");
        assert_eq!(reread.monitors.len(), 1);
    }
}
