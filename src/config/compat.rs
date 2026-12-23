use toml::Value;

use super::{ConfigError, ValidationError};

/// Keys that earlier versions or their config template suggested. Unknown keys
/// stop the config from loading, so name the way out.
const REMOVED_SOLAR_POLICY_FIELDS: [(&str, &str); 5] = [
    ("minimum_brightness_start_local", EVENING_HINT),
    ("sleep_start_local", EVENING_HINT),
    ("sleep_end_local", EVENING_HINT),
    ("night_min_pct", "use per-monitor min_pct"),
    ("day_max_pct", "use per-monitor max_pct"),
];
const EVENING_HINT: &str = "the evening reaches minimum brightness by itself after sunset";

pub(super) fn reject_removed_legacy_fields(raw: &str) -> Result<(), ConfigError> {
    let Some(solar_policy) = solar_policy_table(raw) else {
        return Ok(());
    };

    let errors: Vec<_> = REMOVED_SOLAR_POLICY_FIELDS
        .iter()
        .filter(|(field, _)| solar_policy.contains_key(*field))
        .map(|(field, hint)| {
            ValidationError::new(
                format!("solar_policy.{field}"),
                format!("is not a setting; delete this line ({hint})"),
            )
        })
        .collect();

    if errors.is_empty() {
        Ok(())
    } else {
        Err(ConfigError::Validation(errors))
    }
}

fn solar_policy_table(raw: &str) -> Option<toml::map::Map<String, Value>> {
    toml::from_str::<Value>(raw)
        .ok()?
        .get("solar_policy")?
        .as_table()
        .cloned()
}
