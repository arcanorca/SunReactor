use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::backends::ddc::{selector_relation, DdcSelectorRelation};
use crate::backends::BackendKind;
use crate::discovery::DiscoveryReport;

use super::{
    config_exists, parse_text, save_changes_to_path, save_raw_to_path, ConfigError, MonitorConfig,
    DEFAULT_CONFIG_TEMPLATE,
};

/// Backups kept beside the config: `.bak` is the newest, then `.bak.1`, `.bak.2`.
const KEPT_BACKUPS: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiscoveredApplyResult {
    pub path: PathBuf,
    pub backup_path: Option<PathBuf>,
    pub added_monitor_ids: Vec<String>,
    /// Discovered displays that were not added, each with the configured
    /// monitor it may be.
    pub covered: BTreeMap<String, String>,
    pub unchanged: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum DiscoveredApplyError {
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error("failed to access {}: {source}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("configuration health verification failed; the previous config was restored: {0}")]
    Verification(String),
}

/// Adds viable discovery candidates and verifies the daemon before committing
/// the transaction. Read-only discovery remains a separate operation.
pub fn apply_discovered_transaction<F>(
    path: &Path,
    report: &DiscoveryReport,
    verify: F,
) -> Result<DiscoveredApplyResult, DiscoveredApplyError>
where
    F: FnMut() -> Result<(), String>,
{
    apply_selected_transaction(path, report, |_| true, verify)
}

/// [`apply_discovered_transaction`] for the candidates `wanted` picks, by
/// their position in the report's list.
pub(crate) fn apply_selected_transaction<F>(
    path: &Path,
    report: &DiscoveryReport,
    wanted: impl Fn(usize) -> bool,
    mut verify: F,
) -> Result<DiscoveredApplyResult, DiscoveredApplyError>
where
    F: FnMut() -> Result<(), String>,
{
    let existed = config_exists(path)?;
    let original = if existed {
        fs::read_to_string(path).map_err(|source| DiscoveredApplyError::Io {
            path: path.to_path_buf(),
            source,
        })?
    } else {
        DEFAULT_CONFIG_TEMPLATE.to_owned()
    };
    let current = parse_text(&original, path)?;
    let candidates = parse_text(&report.config_snippet, Path::new("<discovery>"))?.monitors;

    let mut used_logical_ids = current
        .monitors
        .iter()
        .map(|monitor| monitor.logical_id.clone())
        .collect::<HashSet<_>>();
    let mut selected: Vec<MonitorConfig> = Vec::new();
    let mut covered = BTreeMap::new();

    for (_, mut candidate) in candidates
        .into_iter()
        .enumerate()
        .filter(|(index, _)| wanted(*index))
    {
        let same = |other: &&MonitorConfig| may_be_the_same(other, &candidate);
        if let Some(monitor) = current.monitors.iter().find(same) {
            covered.insert(candidate.logical_id.clone(), monitor.logical_id.clone());
            continue;
        }
        if selected.iter().any(|other| same(&other)) {
            continue;
        }
        candidate.logical_id = allocate_logical_id(&candidate.logical_id, &mut used_logical_ids);
        selected.push(candidate);
    }

    if selected.is_empty() {
        return Ok(DiscoveredApplyResult {
            path: path.to_path_buf(),
            backup_path: None,
            added_monitor_ids: Vec::new(),
            covered,
            unchanged: true,
        });
    }

    let appended = render_monitor_blocks(&selected)?;
    let updated = format!(
        "{}\n\n# Added by `sunreactorctl discover --apply`.\n{}",
        original.trim_end(),
        appended.trim()
    );
    parse_text(&updated, path)?;

    let backup_path = existed.then(|| backup_path(path));
    if let Some(backup) = &backup_path {
        rotate_backups(backup)?;
        save_raw_to_path(&original, backup)?;
    }
    save_raw_to_path(&updated, path)?;

    if let Err(message) = verify() {
        if existed {
            save_raw_to_path(&original, path)?;
        } else {
            fs::remove_file(path).map_err(|source| DiscoveredApplyError::Io {
                path: path.to_path_buf(),
                source,
            })?;
        }
        let rollback_message = verify().err();
        let detail = rollback_message.map_or(message.clone(), |rollback_error| {
            format!("{message}; restoring the daemon state also failed: {rollback_error}")
        });
        return Err(DiscoveredApplyError::Verification(detail));
    }

    Ok(DiscoveredApplyResult {
        path: path.to_path_buf(),
        backup_path,
        added_monitor_ids: selected
            .into_iter()
            .map(|monitor| monitor.logical_id)
            .collect(),
        covered,
        unchanged: false,
    })
}

/// Takes one monitor out of the file, keeping everything else as written,
/// with the same backup and check as [`apply_discovered_transaction`].
pub(crate) fn remove_monitor_transaction<F>(
    path: &Path,
    logical_id: &str,
    mut verify: F,
) -> Result<(), DiscoveredApplyError>
where
    F: FnMut() -> Result<(), String>,
{
    let original = fs::read_to_string(path).map_err(|source| DiscoveredApplyError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let before = parse_text(&original, path)?;
    let mut after = before.clone();
    after
        .monitors
        .retain(|monitor| monitor.logical_id != logical_id);
    let backup = backup_path(path);
    rotate_backups(&backup)?;
    save_raw_to_path(&original, &backup)?;
    save_changes_to_path(&before, &after, path)?;
    if let Err(message) = verify() {
        save_raw_to_path(&original, path)?;
        let _ = verify();
        return Err(DiscoveredApplyError::Verification(message));
    }
    Ok(())
}

#[derive(Serialize)]
struct MonitorBlocks<'a> {
    monitors: &'a [MonitorConfig],
}

fn render_monitor_blocks(monitors: &[MonitorConfig]) -> Result<String, ConfigError> {
    toml::to_string_pretty(&MonitorBlocks { monitors })
        .map_err(|source| ConfigError::Serialize { source })
}

/// Whether a config may not hold both: for DDC the rule the validation applies.
fn may_be_the_same(left: &MonitorConfig, right: &MonitorConfig) -> bool {
    if left.backend != right.backend {
        return false;
    }
    match left.backend {
        BackendKind::Backlight => {
            let path = |monitor: &MonitorConfig| {
                normalize(monitor.selector.sysfs_path.as_deref())
                    .unwrap_or(&monitor.logical_id)
                    .to_owned()
            };
            path(left) == path(right)
        }
        // A selector ddcutil cannot use (a disabled entry) matches by name only.
        BackendKind::Ddc => selector_relation(&left.selector, &right.selector).map_or_else(
            |_| left.logical_id == right.logical_id,
            |relation| relation != DdcSelectorRelation::ProvablyDisjoint,
        ),
    }
}

fn normalize(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

fn allocate_logical_id(base: &str, used: &mut HashSet<String>) -> String {
    if used.insert(base.to_owned()) {
        return base.to_owned();
    }
    for suffix in 2.. {
        let candidate = format!("{base}-{suffix}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
    unreachable!("unbounded suffix search must find an unused logical id")
}

fn backup_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".bak");
    PathBuf::from(name)
}

/// Makes room for a new `backup`: `.bak.1` becomes `.bak.2`, and `.bak`, which
/// stays for now, is copied to `.bak.1`.
fn rotate_backups(backup: &Path) -> Result<(), DiscoveredApplyError> {
    let numbered = |n: usize| {
        let mut name = backup.as_os_str().to_owned();
        name.push(format!(".{n}"));
        PathBuf::from(name)
    };
    let failed = |source| DiscoveredApplyError::Io {
        path: backup.to_path_buf(),
        source,
    };
    for n in (1..KEPT_BACKUPS - 1).rev() {
        if numbered(n).exists() {
            fs::rename(numbered(n), numbered(n + 1)).map_err(failed)?;
        }
    }
    if backup.exists() {
        fs::copy(backup, numbered(1)).map_err(failed)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::apply_discovered_transaction;
    use crate::config::{load_from_path, DEFAULT_CONFIG_TEMPLATE};
    use crate::discovery::{
        BackendStatus, BackendStatusKind, DiscoveryBackends, DiscoveryReport, DiscoverySummary,
    };
    use std::fs;

    #[test]
    fn apply_is_idempotent_and_preserves_manual_text() {
        let temp = tempfile::tempdir().expect("tempdir");
        let path = temp.path().join("config.toml");
        let original = DEFAULT_CONFIG_TEMPLATE
            .replace("[weather]", "# user's comment must survive\n[weather]");
        fs::write(&path, original).expect("seed config");
        let report = report_with_snippet(backlight_snippet());

        let first = apply_discovered_transaction(&path, &report, || Ok(())).expect("first apply");
        let second = apply_discovered_transaction(&path, &report, || Ok(())).expect("second apply");

        assert_eq!(first.added_monitor_ids, vec!["internal"]);
        assert!(first
            .backup_path
            .as_ref()
            .is_some_and(|backup| backup.exists()));
        assert!(second.unchanged);
        assert_eq!(
            load_from_path(&path)
                .expect("valid config")
                .config
                .monitors
                .len(),
            1
        );
        assert!(fs::read_to_string(path)
            .expect("read")
            .contains("user's comment must survive"));
    }

    #[test]
    fn verification_failure_restores_original_config() {
        use std::cell::Cell;

        let temp = tempfile::tempdir().expect("tempdir");
        let path = temp.path().join("config.toml");
        fs::write(&path, DEFAULT_CONFIG_TEMPLATE).expect("seed config");
        let original = fs::read_to_string(&path).expect("read original");

        let verification_attempts = Cell::new(0);
        let error =
            apply_discovered_transaction(&path, &report_with_snippet(backlight_snippet()), || {
                verification_attempts.set(verification_attempts.get() + 1);
                Err(String::from("daemon rejected reload"))
            })
            .expect_err("verification should fail");

        assert!(error.to_string().contains("previous config was restored"));
        assert_eq!(fs::read_to_string(path).expect("read restored"), original);
        assert_eq!(verification_attempts.get(), 2);
    }

    fn ddc(id: &str, selector: &str) -> String {
        format!("[[monitors]]\nlogical_id = \"{id}\"\nbackend = \"ddc\"\n{selector}\n")
    }

    /// A hand-written entry may name a panel differently than discovery does.
    #[test]
    fn a_display_the_config_may_already_name_is_reported_and_the_others_added() {
        let temp = tempfile::tempdir().expect("tempdir");
        let path = temp.path().join("config.toml");
        let by_hand = ddc("desk", "model = \"Mi Monitor\"\nmax_pct = 70");
        fs::write(&path, &by_hand).expect("seed config");
        let found = ddc("mi", "model = \"Mi Monitor\"\nserial = \"123\"")
            + &ddc("dell", "model = \"DELL\"\nserial = \"9\"");

        let result = apply_discovered_transaction(&path, &report_with_snippet(&found), || Ok(()))
            .expect("apply");

        assert_eq!(result.added_monitor_ids, ["dell"]);
        assert_eq!(result.covered, [("mi".into(), "desk".into())].into());
        assert!(fs::read_to_string(path)
            .expect("read")
            .starts_with(&by_hand));
    }

    /// A bus number cannot be told apart from any serial or model, so nothing
    /// is added that the validation would then refuse.
    #[test]
    fn a_bus_entry_keeps_discovery_from_adding_what_it_may_be() {
        let temp = tempfile::tempdir().expect("tempdir");
        let path = temp.path().join("config.toml");
        fs::write(&path, ddc("desk", "ddc_bus = 6")).expect("seed config");
        let found = ddc("mi", "model = \"Mi Monitor\"\nserial = \"123\"");

        let result = apply_discovered_transaction(&path, &report_with_snippet(&found), || Ok(()))
            .expect("apply");

        assert!(result.unchanged);
        assert_eq!(result.covered, [("mi".into(), "desk".into())].into());
    }

    /// A panel is the same panel by its `sysfs_path`, whatever it is called.
    #[test]
    fn a_panel_named_by_hand_is_recognised_by_its_sysfs_path() {
        let temp = tempfile::tempdir().expect("tempdir");
        let path = temp.path().join("config.toml");
        let panel = |id: &str| {
            format!(
                "[[monitors]]\nlogical_id = \"{id}\"\nbackend = \"backlight\"\n\
                 sysfs_path = \"/sys/class/backlight/intel_backlight\"\n"
            )
        };
        fs::write(&path, panel("laptop")).expect("seed config");

        let result =
            apply_discovered_transaction(&path, &report_with_snippet(&panel("intel")), || Ok(()))
                .expect("apply");

        assert!(result.unchanged);
        assert_eq!(result.covered, [("intel".into(), "laptop".into())].into());
    }

    #[test]
    fn three_backups_are_kept_newest_first() {
        let temp = tempfile::tempdir().expect("tempdir");
        let path = temp.path().join("config.toml");
        fs::write(&path, "# v0\n").expect("seed config");
        for n in 1..=5 {
            let found = ddc("d", &format!("serial = \"{n}\""));
            apply_discovered_transaction(&path, &report_with_snippet(&found), || Ok(()))
                .expect("apply");
        }
        let entries = |name: &str| {
            fs::read_to_string(temp.path().join(name))
                .expect(name)
                .matches("[[monitors]]")
                .count()
        };
        assert_eq!(entries("config.toml.bak"), 4);
        assert_eq!(entries("config.toml.bak.1"), 3);
        assert_eq!(entries("config.toml.bak.2"), 2);
        assert!(!temp.path().join("config.toml.bak.3").exists());
    }

    #[test]
    fn invalid_discovery_snippet_is_never_installed() {
        let temp = tempfile::tempdir().expect("tempdir");
        let path = temp.path().join("config.toml");
        fs::write(&path, DEFAULT_CONFIG_TEMPLATE).expect("seed config");
        let original = fs::read_to_string(&path).expect("read original");
        let invalid = "[[monitors]]\nlogical_id = \"bad\"\nbackend = \"backlight\"\nenabled = true\nmin_pct = 90\nmax_pct = 10\nsysfs_path = \"/sys/class/backlight/test\"\n";

        let result = apply_discovered_transaction(&path, &report_with_snippet(invalid), || Ok(()));

        assert!(result.is_err());
        assert_eq!(fs::read_to_string(path).expect("read unchanged"), original);
    }

    fn backlight_snippet() -> &'static str {
        "[[monitors]]\nlogical_id = \"internal\"\nbackend = \"backlight\"\nenabled = true\nmin_pct = 15\nmax_pct = 60\ngain = 1.0\nsysfs_path = \"/sys/class/backlight/intel_backlight\"\n"
    }

    fn report_with_snippet(snippet: &str) -> DiscoveryReport {
        let status = BackendStatus {
            backend: String::from("test"),
            status: BackendStatusKind::Ok,
            available: true,
            message: String::new(),
            guidance: None,
        };
        DiscoveryReport {
            ddc_problem: None,
            summary: DiscoverySummary {
                ddc_monitors: 0,
                backlight_devices: 1,
                viable_targets: 1,
            },
            backends: DiscoveryBackends {
                ddcutil: status.clone(),
                brightnessctl: status.clone(),
                sysfs: status,
            },
            ddc_observation_complete: true,
            ddc_monitors: Vec::new(),
            backlight_devices: Vec::new(),
            windows_displays: Vec::new(),
            notes: Vec::new(),
            config_snippet: snippet.to_owned(),
        }
    }
}
