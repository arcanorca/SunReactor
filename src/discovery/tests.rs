use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use super::{
    discover_with_runner, BackendStatusKind, CommandError, CommandOutput, DiscoveryReport,
    ProcessRunner,
};

#[test]
fn duplicate_metadata_gets_unique_report_occurrences() {
    let mut first = super::model::RawDdcMonitor::new(1);
    first.manufacturer = Some(String::from("DEL"));
    first.model = Some(String::from("U2720Q"));
    first.serial = Some(String::from("ABC123"));
    first.bus_number = Some(7);
    first.connector = Some(String::from("card1-DP-1"));
    let mut second = super::model::RawDdcMonitor::new(2);
    second.manufacturer = first.manufacturer.clone();
    second.model = first.model.clone();
    second.serial = first.serial.clone();
    second.bus_number = Some(8);
    second.connector = Some(String::from("card1-DP-2"));
    let mut monitors = vec![first.into_discovery(), second.into_discovery()];
    super::assign_ddc_occurrence_ids(&mut monitors);
    assert_ne!(monitors[0].occurrence_id, monitors[1].occurrence_id);
    assert_eq!(monitors[0].stable_id, monitors[1].stable_id);
}

#[test]
fn discovers_ddc_monitors_and_marks_vcp_brightness_support() {
    let runner = FakeRunner::new()
        .with_success(
            "ddcutil",
            &["--noconfig", "--terse", "detect"],
            "Display 1\n   I2C bus:          /dev/i2c-7\n   DRM connector:    card1-DP-1\n   Monitor:          XMI:Mi Monitor:\n\nDisplay 2\n   I2C bus:          /dev/i2c-9\n   DRM connector:    card1-DP-3\n   Monitor:          LEN:LEN P24h-20:V305PTDA\n",
        )
        .with_success(
            "ddcutil",
            &["--noconfig", "--bus", "7", "capabilities"],
            "Feature: 10 (Brightness)\nFeature: 12 (Contrast)\n",
        )
        .with_success(
            "ddcutil",
            &["--noconfig", "--bus", "9", "capabilities"],
            "Feature: 12 (Contrast)\n",
        )
        .with_missing(
            "brightnessctl",
            &["--list", "--machine-readable", "--class", "backlight"],
        )
        .with_modern_ddcutil_profile();

    let sysfs_root = TempSysfs::new(true);
    let report = discover_with_runner(&runner, sysfs_root.path());

    assert_eq!(report.backends.ddcutil.status, BackendStatusKind::Ok);
    assert_eq!(report.summary.ddc_monitors, 2);
    assert_eq!(report.summary.viable_targets, 1);
    assert_eq!(report.ddc_monitors[0].manufacturer.as_deref(), Some("XMI"));
    assert_eq!(report.ddc_monitors[0].model.as_deref(), Some("Mi Monitor"));
    assert_eq!(report.ddc_monitors[0].serial, None);
    assert_eq!(report.ddc_monitors[0].bus_number, Some(7));
    assert_eq!(report.ddc_monitors[0].brightness_vcp_supported, Some(true));
    assert_eq!(report.ddc_monitors[1].brightness_vcp_supported, Some(false));
    assert!(report.config_snippet.contains("backend = \"ddc\""));
    assert!(report.config_snippet.contains("model = \"Mi Monitor\""));
    assert!(!report.config_snippet.contains("ddc_bus = 7"));
    assert!(!report.config_snippet.contains("V305PTDA"));
}

#[test]
fn importable_ddc_candidates_keep_stronger_identity_over_bus_selectors() {
    // This matches the live two-monitor topology that exposed the onboarding
    // regression. DDC uses a bus selector before model/serial selectors, so a
    // generated bus field would make these otherwise-disjoint candidates fail
    // config validation as a possible overlap.
    let runner = FakeRunner::new()
        .with_success(
            "ddcutil",
            &["--noconfig", "--terse", "detect"],
            "Display 1\n   I2C bus:          /dev/i2c-7\n   DRM connector:    card1-DP-1\n   Monitor:          XMI:Mi Monitor:\n\nDisplay 2\n   I2C bus:          /dev/i2c-9\n   DRM connector:    card1-DP-3\n   Monitor:          LEN:LEN P24h-20:V305PTDA\n",
        )
        .with_success(
            "ddcutil",
            &["--noconfig", "--bus", "7", "capabilities"],
            "Feature: 10 (Brightness)\n",
        )
        .with_success(
            "ddcutil",
            &["--noconfig", "--bus", "9", "capabilities"],
            "Feature: 10 (Brightness)\n",
        )
        .with_missing(
            "brightnessctl",
            &["--list", "--machine-readable", "--class", "backlight"],
        )
        .with_modern_ddcutil_profile();

    let sysfs_root = TempSysfs::new(true);
    let report = discover_with_runner(&runner, sysfs_root.path());
    let imports = report.importable_monitor_configs();

    assert_eq!(imports.len(), 2);
    assert!(imports.iter().all(|monitor| monitor.enabled));
    assert!(imports
        .iter()
        .all(|monitor| monitor.selector.ddc_bus.is_none()));
    assert!(report.config_snippet.contains("model = \"Mi Monitor\""));
    assert!(report.config_snippet.contains("serial = \"V305PTDA\""));
    assert!(!report.config_snippet.contains("ddc_bus ="));

    let config = crate::config::Config {
        monitors: imports,
        ..crate::config::Config::default()
    };
    config
        .validate()
        .expect("safe discovery candidates should be directly importable");
}

#[test]
fn ddcutil_122_uses_brief_without_noconfig_or_terse() {
    let fixture = include_str!("../../tests/fixtures/ddcutil/msi_then_invalid_boe.txt");
    let runner = FakeRunner::new()
        .with_success("ddcutil", &["--brief", "detect"], fixture)
        .with_success(
            "ddcutil",
            &["--bus", "4", "capabilities"],
            "Feature: 10 (Brightness)\n",
        )
        .with_missing(
            "brightnessctl",
            &["--list", "--machine-readable", "--class", "backlight"],
        )
        .with_ddcutil_help("--brief");

    let sysfs_root = TempSysfs::new(true);
    let report = discover_with_runner(&runner, sysfs_root.path());

    assert_eq!(report.backends.ddcutil.status, BackendStatusKind::Ok);
    assert_eq!(report.summary.ddc_monitors, 1);
    assert_eq!(report.summary.viable_targets, 1);
    assert_eq!(report.ddc_monitors[0].manufacturer.as_deref(), Some("MSI"));
    assert_eq!(report.ddc_monitors[0].bus_number, Some(4));
    assert_eq!(
        report.ddc_monitors[0].connector.as_deref(),
        Some("card1-DP-1")
    );
    assert_eq!(report.ddc_monitors[0].brightness_vcp_supported, Some(true));
    assert!(report.ddc_observation_complete);
    assert!(!report.has_incomplete_ddc_probe());
}

#[test]
fn bus_only_generated_candidate_is_disabled_by_default() {
    let runner = FakeRunner::new()
        .with_success(
            "ddcutil",
            &["--noconfig", "--terse", "detect"],
            "Display 1\n  I2C bus:          /dev/i2c-7\n  DRM connector:   card1-DP-1\n  Monitor:          XMI::\n",
        )
        .with_success(
            "ddcutil",
            &["--noconfig", "--bus", "7", "capabilities"],
            "Feature: 10 (Brightness)\\n",
        )
        .with_missing(
            "brightnessctl",
            &["--list", "--machine-readable", "--class", "backlight"],
        )
        .with_modern_ddcutil_profile();

    let sysfs_root = TempSysfs::new(true);
    let report = discover_with_runner(&runner, sysfs_root.path());

    assert!(report.config_snippet.contains("ddc_bus = 7"));
    assert!(report.config_snippet.contains("enabled = false"));
    assert!(report
        .config_snippet
        .contains("allow_topology_retargeting = false"));
    assert!(report
        .notes
        .iter()
        .any(|note| note.contains("topology slot")));
    assert!(report.importable_monitor_configs().is_empty());
}

#[test]
fn mixed_internal_and_external_monitors_in_single_discovery_run() {
    // One discovery run sees both an external DDC monitor and an internal
    // backlight device; both must appear in the snapshot and the generated
    // config must contain both backend blocks.
    let runner = FakeRunner::new()
        .with_success(
            "ddcutil",
            &["--noconfig", "--terse", "detect"],
            "Display 1\n  I2C bus:          /dev/i2c-7\n  DRM connector:   card1-DP-1\n  Monitor:          XMI:Mi Monitor:\n",
        )
        .with_success(
            "ddcutil",
            &["--noconfig", "--bus", "7", "capabilities"],
            "Feature: 10 (Brightness)\n",
        )
        .with_success(
            "brightnessctl",
            &["--list", "--machine-readable", "--class", "backlight"],
            "intel_backlight,backlight,4712,50%,9375\n",
        )
        .with_modern_ddcutil_profile();

    let sysfs_root = TempSysfs::new(true);
    write_backlight_device(sysfs_root.path(), "intel_backlight", Some(9375), true);

    let report = discover_with_runner(&runner, sysfs_root.path());

    assert_eq!(report.summary.ddc_monitors, 1);
    assert_eq!(report.summary.backlight_devices, 1);
    assert_eq!(report.summary.viable_targets, 2);
    assert_eq!(report.backends.ddcutil.status, BackendStatusKind::Ok);
    assert_eq!(report.backends.brightnessctl.status, BackendStatusKind::Ok);
    assert_eq!(report.backends.sysfs.status, BackendStatusKind::Ok);
    assert_eq!(report.ddc_monitors[0].manufacturer.as_deref(), Some("XMI"));
    assert_eq!(report.backlight_devices[0].device_name, "intel_backlight");
    assert_eq!(report.backlight_devices[0].probe_source, "brightnessctl");
    assert!(report.config_snippet.contains("backend = \"ddc\""));
    assert!(report.config_snippet.contains("backend = \"backlight\""));
    assert!(!report.config_snippet.contains("ddc_bus = 7"));
    assert!(report
        .config_snippet
        .contains("allow_topology_retargeting = false"));
    assert!(report.config_snippet.contains("enabled = true"));
    assert!(report.config_snippet.contains("model = \"Mi Monitor\""));
    assert!(report.config_snippet.contains("sysfs_path = \""));
    let limits = report
        .importable_monitor_configs()
        .iter()
        .map(|monitor| (monitor.backend, monitor.min_pct, monitor.max_pct))
        .collect::<Vec<_>>();
    assert_eq!(
        limits,
        [
            (crate::backends::BackendKind::Ddc, 15, 50),
            (crate::backends::BackendKind::Backlight, 15, 80),
        ]
    );
}

#[cfg(unix)]
#[test]
fn ddc_primary_suppresses_authoritative_ddcci_alias_from_generated_config() {
    // The same physical external panel is visible through ddcutil and the
    // ddcci-driver-linux backlight. Only the viable DDC target may be
    // auto-generated; the proven ddcci backlight is an alias, not a second
    // enabled target.
    let runner = FakeRunner::new()
        .with_success(
            "ddcutil",
            &["--noconfig", "--terse", "detect"],
            "Display 1\n  I2C bus:          /dev/i2c-7\n  DRM connector:   card1-DP-1\n  Monitor:          DEL:U2720Q:ABC123\n",
        )
        .with_success(
            "ddcutil",
            &["--noconfig", "--bus", "7", "capabilities"],
            "Feature: 10 (Brightness)\n",
        )
        .with_success(
            "brightnessctl",
            &["--list", "--machine-readable", "--class", "backlight"],
            "ddcci_backlight_0,backlight,4712,50%,100\n",
        )
        .with_modern_ddcutil_profile();

    let roots = tempfile::tempdir().expect("tempdir");
    let sysfs_root = roots.path().join("backlight");
    let drm_root = roots.path().join("drm");
    let connector = drm_root.join("card1-DP-1");
    fs::create_dir_all(&connector).expect("connector dir should exist");
    let hardware = roots.path().join("devices").join("panel0");
    fs::create_dir_all(&hardware).expect("hardware device should exist");
    write_backlight_device(&sysfs_root, "ddcci_backlight_0", Some(100), true);
    std::os::unix::fs::symlink(&hardware, connector.join("ddcci_backlight"))
        .expect("connector topology symlink should exist");
    std::os::unix::fs::symlink(
        &hardware,
        sysfs_root.join("ddcci_backlight_0").join("device"),
    )
    .expect("backlight topology symlink should exist");

    let report = super::discover_with_roots(&runner, &sysfs_root, &drm_root);

    assert_eq!(report.summary.ddc_monitors, 1);
    assert_eq!(report.summary.backlight_devices, 1);
    assert_eq!(report.summary.viable_targets, 1);
    assert_eq!(
        report.backlight_devices[0].ddcci_connector.as_deref(),
        Some("card1-DP-1")
    );
    let targets = report.viable_targets();
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].backend, crate::backends::BackendKind::Ddc);

    let generated: toml::Value =
        toml::from_str(&report.config_snippet).expect("generated config should be valid TOML");
    let monitors = generated["monitors"]
        .as_array()
        .expect("generated config should contain monitor blocks");
    assert_eq!(
        monitors.len(),
        1,
        "one physical monitor must yield one target"
    );
    assert_eq!(monitors[0]["backend"].as_str(), Some("ddc"));
    assert_eq!(monitors[0]["enabled"].as_bool(), Some(true));
    assert!(
        monitors[0].get("sysfs_path").is_none(),
        "the authoritative ddcci alias must not become a second backlight block"
    );
}

#[test]
fn duplicate_effective_ddc_selectors_are_withheld_from_generated_config() {
    let runner = FakeRunner::new()
        .with_success(
            "ddcutil",
            &["--noconfig", "--terse", "detect"],
            "Display 1\n I2C bus: /dev/i2c-7\n Monitor: DEL:U2720Q:ABC123\n\nDisplay 2\n I2C bus: /dev/i2c-8\n Monitor: DEL:U2720Q:ABC123\n",
        )
        .with_success(
            "ddcutil",
            &["--noconfig", "--bus", "7", "capabilities"],
            "Feature: 10 (Brightness)\n",
        )
        .with_success(
            "ddcutil",
            &["--noconfig", "--bus", "8", "capabilities"],
            "Feature: 10 (Brightness)\n",
        )
        .with_success("brightnessctl", &["--list", "--machine-readable"], "")
        .with_modern_ddcutil_profile();
    let report = discover_with_runner(&runner, Path::new("/nonexistent"));
    assert_eq!(report.ddc_monitors.len(), 2);
    assert!(
        report.config_snippet.starts_with("# No viable")
            || !report.config_snippet.contains("enabled = true")
    );
    assert!(report
        .notes
        .iter()
        .any(|note| note.contains("Withheld enabled DDC config")));
}

#[test]
fn look_alikes_are_offered_with_their_connectors() {
    let runner = FakeRunner::new()
        .with_success(
            "ddcutil",
            &["--noconfig", "--terse", "detect"],
            "Display 1\n I2C bus: /dev/i2c-7\n DRM connector: card1-DP-1\n Monitor: DEL:U2720Q:ABC123\n\nDisplay 2\n I2C bus: /dev/i2c-8\n DRM connector: card1-DP-2\n Monitor: DEL:U2720Q:ABC123\n",
        )
        .with_success(
            "ddcutil",
            &["--noconfig", "--bus", "7", "capabilities"],
            "Feature: 10 (Brightness)\n",
        )
        .with_success(
            "ddcutil",
            &["--noconfig", "--bus", "8", "capabilities"],
            "Feature: 10 (Brightness)\n",
        )
        .with_success("brightnessctl", &["--list", "--machine-readable"], "")
        .with_modern_ddcutil_profile();
    let report = discover_with_runner(&runner, Path::new("/nonexistent"));
    assert_eq!(report.ddc_monitors.len(), 2);
    assert_eq!(report.config_snippet.matches("enabled = true").count(), 2);
    assert!(report.config_snippet.contains("connector = \"card1-DP-1\""));
    assert!(report.config_snippet.contains("connector = \"card1-DP-2\""));
}

#[test]
fn backend_failure_isolation_keeps_sysfs_probe_when_brightnessctl_errors() {
    // Regression for backend isolation: when brightnessctl exists but exits
    // nonzero (malformed output, broken per-user access), the DDC/sysfs
    // probes must still run and produce usable viable counts — a failing
    // brightnessctl must not make every other discovery backend fail.
    let runner = FakeRunner::new().with_missing_ddcutil().with_error(
        "brightnessctl",
        &["--list", "--machine-readable", "--class", "backlight"],
        "brightnessctl: cannot determine backlight device\n",
    );

    let sysfs_root = TempSysfs::new(true);
    write_backlight_device(sysfs_root.path(), "intel_backlight", Some(9375), true);

    let report = discover_with_runner(&runner, sysfs_root.path());

    assert_eq!(
        report.backends.brightnessctl.status,
        BackendStatusKind::Error
    );
    assert_eq!(report.backends.sysfs.status, BackendStatusKind::Ok);
    assert_eq!(report.summary.backlight_devices, 1);
    assert_eq!(report.summary.viable_targets, 1);
    assert_eq!(report.backlight_devices[0].device_name, "intel_backlight");
    assert_eq!(report.backlight_devices[0].probe_source, "sysfs");
    assert!(report.config_snippet.contains("backend = \"backlight\""));
    assert!(report.config_snippet.contains("sysfs_path = \""));
}

#[test]
fn ddc_detect_timeout_keeps_backlight_and_marks_ddc_unavailable() {
    // A wedged ddcutil detect must not drop internal-backlight discovery.
    let runner = FakeRunner::new()
        .with_timeout("ddcutil", &["--noconfig", "--terse", "detect"])
        .with_missing(
            "brightnessctl",
            &["--list", "--machine-readable", "--class", "backlight"],
        )
        .with_modern_ddcutil_profile();

    let sysfs_root = TempSysfs::new(true);
    write_backlight_device(sysfs_root.path(), "intel_backlight", Some(9375), true);

    let report = discover_with_runner(&runner, sysfs_root.path());

    assert_eq!(report.backends.ddcutil.status, BackendStatusKind::Timeout);
    assert_eq!(report.summary.ddc_monitors, 0);
    assert_eq!(report.summary.backlight_devices, 1);
    assert_eq!(report.summary.viable_targets, 1);
    assert_eq!(report.backlight_devices[0].device_name, "intel_backlight");
}

#[test]
fn ddc_capabilities_timeout_keeps_other_ddc_monitor_viable() {
    // One display's capabilities probe times out; the other display with a
    // successful brightness VCP probe must remain independently viable and
    // present in the report. A single failed capability probe must not clear
    // the whole DDC observation.
    let runner = FakeRunner::new()
        .with_success(
            "ddcutil",
            &["--noconfig", "--terse", "detect"],
            "Display 1\n   I2C bus:          /dev/i2c-7\n   DRM connector:    card1-DP-1\n   Monitor:          XMI:Mi Monitor:\n\nDisplay 2\n   I2C bus:          /dev/i2c-9\n   DRM connector:    card1-DP-2\n   Monitor:          LEN:LEN P24h-20:V305PTDA\n",
        )
        .with_timeout("ddcutil", &["--noconfig", "--bus", "7", "capabilities"])
        .with_success(
            "ddcutil",
            &["--noconfig", "--bus", "9", "capabilities"],
            "Feature: 10 (Brightness)\n",
        )
        .with_missing(
            "brightnessctl",
            &["--list", "--machine-readable", "--class", "backlight"],
        )
        .with_modern_ddcutil_profile();

    let sysfs_root = TempSysfs::new(true);
    let report = discover_with_runner(&runner, sysfs_root.path());

    assert_eq!(report.summary.ddc_monitors, 2);
    let viable = report
        .ddc_monitors
        .iter()
        .filter(|monitor| monitor.backend_viable)
        .collect::<Vec<_>>();
    assert_eq!(viable.len(), 1);
    assert_eq!(viable[0].display_number, 2);
    assert!(!report.ddc_monitors[0].backend_viable);
    assert!(report.ddc_monitors[0]
        .note
        .as_deref()
        .unwrap_or("")
        .contains("timed out"));
    assert_eq!(report.summary.viable_targets, 1);
    assert!(report.has_incomplete_ddc_probe());
}

#[test]
fn invalid_ddc_display_record_marks_observation_incomplete() {
    let runner = FakeRunner::new()
        .with_success(
            "ddcutil",
            &["--noconfig", "--terse", "detect"],
            "Invalid display\n   I2C bus: /dev/i2c-7\n   DRM connector: card1-DP-1\n   Monitor: XMI:Mi Monitor:\n\nDisplay 1\n   I2C bus: /dev/i2c-9\n   DRM connector: card1-DP-3\n   Monitor: LEN:LEN P24h-20:V305PTDA\n",
        )
        .with_success(
            "ddcutil",
            &["--noconfig", "--bus", "9", "capabilities"],
            "Feature: 10 (Brightness)\n",
        )
        .with_missing(
            "brightnessctl",
            &["--list", "--machine-readable", "--class", "backlight"],
        )
        .with_modern_ddcutil_profile();

    let sysfs_root = TempSysfs::new(true);
    let report = discover_with_runner(&runner, sysfs_root.path());

    assert_eq!(report.summary.viable_targets, 1);
    assert!(!report.ddc_observation_complete);
    assert!(report.has_incomplete_ddc_probe());
    assert_eq!(report.importable_monitor_configs().len(), 1);
}

#[test]
fn laptop_edp_invalid_display_does_not_block_backlight_setup() {
    let runner = FakeRunner::new()
        .with_success(
            "ddcutil",
            &["--brief", "detect"],
            "Invalid display\n   I2C bus:          /dev/i2c-10\n   DRM connector:    card1-eDP-1\n   drm_connector_id: 513\n   Monitor:          AUO::\n",
        )
        .with_success(
            "brightnessctl",
            &["--list", "--machine-readable", "--class", "backlight"],
            "intel_backlight,backlight,4712,50%,9375\n",
        )
        .with_ddcutil_help("--brief");

    let sysfs_root = TempSysfs::new(true);
    write_backlight_device(sysfs_root.path(), "intel_backlight", Some(9375), true);
    let report = discover_with_runner(&runner, sysfs_root.path());

    assert!(report.ddc_observation_complete);
    assert!(!report.has_incomplete_ddc_probe());
    assert_eq!(report.summary.viable_targets, 1);
    assert_eq!(report.importable_monitor_configs().len(), 1);
}

#[test]
fn missing_ddcutil_does_not_block_backlight_setup() {
    let runner = FakeRunner::new().with_missing_ddcutil().with_success(
        "brightnessctl",
        &["--list", "--machine-readable", "--class", "backlight"],
        "intel_backlight,backlight,4712,50%,9375\n",
    );

    let sysfs_root = TempSysfs::new(true);
    write_backlight_device(sysfs_root.path(), "intel_backlight", Some(9375), true);
    let report = discover_with_runner(&runner, sysfs_root.path());

    assert_eq!(report.backends.ddcutil.status, BackendStatusKind::Missing);
    assert!(!report.has_incomplete_ddc_probe());
    assert_eq!(report.summary.viable_targets, 1);
    assert_eq!(report.importable_monitor_configs().len(), 1);
}

#[test]
fn mixed_internal_edp_and_external_invalid_display_remains_incomplete() {
    let runner = FakeRunner::new()
        .with_success(
            "ddcutil",
            &["--noconfig", "--terse", "detect"],
            "Invalid display\n   I2C bus: /dev/i2c-10\n   DRM connector: card1-eDP-1\n   Monitor: AUO::\n\nInvalid display\n   I2C bus: /dev/i2c-7\n   DRM connector: card1-DP-2\n   Monitor: DEL:Dell U2720Q:12345\n",
        )
        .with_missing(
            "brightnessctl",
            &["--list", "--machine-readable", "--class", "backlight"],
        )
        .with_modern_ddcutil_profile();

    let sysfs_root = TempSysfs::new(true);
    let report = discover_with_runner(&runner, sysfs_root.path());

    assert!(!report.ddc_observation_complete);
    assert!(report.has_incomplete_ddc_probe());
}

#[test]
fn falls_back_to_sysfs_when_brightnessctl_is_missing() {
    let runner = FakeRunner::new().with_missing_ddcutil().with_missing(
        "brightnessctl",
        &["--list", "--machine-readable", "--class", "backlight"],
    );

    let sysfs_root = TempSysfs::new(true);
    write_backlight_device(sysfs_root.path(), "intel_backlight", Some(9375), true);

    let report = discover_with_runner(&runner, sysfs_root.path());

    assert_eq!(
        report.backends.brightnessctl.status,
        BackendStatusKind::Missing
    );
    assert_eq!(
        report.backlight_devices[0].backlight_type.as_deref(),
        Some("raw")
    );
    assert_eq!(report.backends.sysfs.status, BackendStatusKind::Ok);
    assert_eq!(report.summary.backlight_devices, 1);
    assert_eq!(report.summary.viable_targets, 1);
    assert_eq!(report.backlight_devices[0].device_name, "intel_backlight");
    assert_eq!(report.backlight_devices[0].max_brightness, Some(9375));
    assert_eq!(
        report.backlight_devices[0].backlight_type.as_deref(),
        Some("raw")
    );
    assert_eq!(report.backlight_devices[0].probe_source, "sysfs");
    assert!(report
        .notes
        .iter()
        .any(|note| note.contains("sysfs fallback")));
    assert!(report.config_snippet.contains("backend = \"backlight\""));
    assert!(report.config_snippet.contains("intel_backlight"));
}

#[test]
fn parses_brightnessctl_machine_readable_output() {
    let runner = FakeRunner::new().with_missing_ddcutil().with_success(
        "brightnessctl",
        &["--list", "--machine-readable", "--class", "backlight"],
        "intel_backlight,backlight,4712,50%,9375\namdgpu_bl1,backlight,42,10%,255\n",
    );

    let sysfs_root = TempSysfs::new(true);
    write_backlight_device(sysfs_root.path(), "intel_backlight", Some(9375), true);

    let report = discover_with_runner(&runner, sysfs_root.path());

    assert_eq!(report.backends.brightnessctl.status, BackendStatusKind::Ok);
    assert_eq!(report.summary.backlight_devices, 2);
    assert_eq!(report.summary.viable_targets, 2);
    assert_eq!(report.backlight_devices[0].device_name, "amdgpu_bl1");
    assert_eq!(report.backlight_devices[0].probe_source, "brightnessctl");
    assert_eq!(report.backlight_devices[0].max_brightness, Some(255));
    assert_eq!(report.backlight_devices[1].device_name, "intel_backlight");
    assert_eq!(report.backlight_devices[1].probe_source, "brightnessctl");
    assert!(report
        .config_snippet
        .contains("logical_id = \"amdgpu-bl1\""));
    assert!(report.config_snippet.contains("sysfs_path = \""));
}

#[test]
fn reports_clear_guidance_when_no_backends_are_available() {
    let runner = FakeRunner::new().with_missing_ddcutil().with_missing(
        "brightnessctl",
        &["--list", "--machine-readable", "--class", "backlight"],
    );

    let sysfs_root = TempSysfs::new(false);
    let report = discover_with_runner(&runner, sysfs_root.path());

    assert_eq!(report.summary.viable_targets, 0);
    assert_eq!(report.backends.sysfs.status, BackendStatusKind::Unavailable);
    assert!(report
        .render_human()
        .contains("No brightness-capable devices were discovered."));

    let json = parse_json(&report);
    assert_eq!(json["backends"]["ddcutil"]["status"], "missing");
    assert_eq!(json["backends"]["brightnessctl"]["status"], "missing");
    assert_eq!(json["backends"]["sysfs"]["status"], "unavailable");
    assert_eq!(
        json["config_snippet"],
        "# No viable brightness-capable devices were discovered."
    );
}

fn parse_json(report: &DiscoveryReport) -> Value {
    serde_json::from_str(&report.render_json()).expect("report JSON should parse")
}

/// `detect` output for monitors given as `(bus, model, serial)`.
fn detected(monitors: &[(u32, &str, &str)]) -> String {
    let mut text = String::new();
    for ((bus, model, serial), number) in monitors.iter().zip(1..) {
        let _ = writeln!(
            text,
            "Display {number}\n   I2C bus:  /dev/i2c-{bus}\n   Monitor:  AAA:{model}:{serial}\n"
        );
    }
    text
}

/// Discovery with a current ddcutil whose `detect` prints `detect`, on a
/// machine without a panel.
fn discover_ddc(runner: FakeRunner, detect: &str) -> super::DiscoveryReport {
    let runner = runner.with_modern_ddcutil_profile().with_success(
        "ddcutil",
        &["--noconfig", "--terse", "detect"],
        detect,
    );
    let sysfs_root = TempSysfs::new(false);
    discover_with_runner(&runner, sysfs_root.path())
}

fn capabilities_key(bus: &str) -> [&str; 4] {
    ["--noconfig", "--bus", bus, "capabilities"]
}

fn getvcp_key(bus: &str) -> [&str; 6] {
    ["--noconfig", "--terse", "--bus", bus, "getvcp", "10"]
}

#[test]
fn every_failed_probe_is_counted_and_a_getvcp_reading_still_proves_support() {
    // Monitor 4 fails both probes, monitor 5 answers only getvcp.
    let runner = FakeRunner::new()
        .with_error("ddcutil", &capabilities_key("4"), "no")
        .with_error("ddcutil", &getvcp_key("4"), "no")
        .with_error("ddcutil", &capabilities_key("5"), "no")
        .with_success("ddcutil", &getvcp_key("5"), "VCP 10 C 5 100");
    let report = discover_ddc(runner, &detected(&[(4, "One", "S1"), (5, "Two", "S2")]));

    assert_eq!(
        report.backends.ddcutil.message,
        "Detected 2 external monitor(s); 3 capability probe(s) failed."
    );
    assert_eq!(report.summary.viable_targets, 1);
    assert_eq!(report.ddc_monitors[0].brightness_vcp_supported, None);
    assert_eq!(report.ddc_monitors[1].brightness_vcp_supported, Some(true));

    let runner = FakeRunner::new().with_success(
        "ddcutil",
        &capabilities_key("4"),
        "   Feature: 10 (Brightness)\n",
    );
    let report = discover_ddc(runner, &detected(&[(4, "One", "S1")]));
    assert_eq!(
        report.backends.ddcutil.message,
        "Detected 1 external monitor(s)."
    );
}

#[test]
fn a_failed_detect_is_never_read_as_a_list_of_monitors() {
    let runner = FakeRunner::new().with_modern_ddcutil_profile().with_error(
        "ddcutil",
        &["--noconfig", "--terse", "detect"],
        "broken",
    );
    let sysfs_root = TempSysfs::new(false);
    let report = discover_with_runner(&runner, sysfs_root.path());
    assert_eq!(report.backends.ddcutil.status, BackendStatusKind::Error);
    assert!(!report.ddc_observation_complete);
}

#[test]
fn a_missing_module_is_only_reported_when_no_monitor_answered() {
    let complaint = "Device /dev/i2c-2 does not exist. Error = ENOENT(2)\n\
                     Driver i2c_dev must be loaded or builtin\n";
    let report = discover_ddc(FakeRunner::new(), complaint);
    assert_eq!(report.backends.ddcutil.status, BackendStatusKind::Error);

    let with_monitor = format!("{complaint}{}", detected(&[(4, "One", "S1")]));
    let runner = FakeRunner::new().with_success(
        "ddcutil",
        &capabilities_key("4"),
        "   Feature: 10 (Brightness)\n",
    );
    let report = discover_ddc(runner, &with_monitor);
    assert_eq!(report.backends.ddcutil.status, BackendStatusKind::Ok);
}

#[test]
fn a_panel_is_usable_only_with_a_brightness_file_and_a_range() {
    let sysfs_root = TempSysfs::new(true);
    write_backlight_device(sysfs_root.path(), "no_file", Some(100), false);
    write_backlight_device(sysfs_root.path(), "no_range", Some(0), true);
    write_backlight_device(sysfs_root.path(), "usable", Some(100), true);
    // brightnessctl reports no range for a panel sysfs can drive.
    let runner = FakeRunner::new().with_missing_ddcutil().with_success(
        "brightnessctl",
        &["--list", "--machine-readable", "--class", "backlight"],
        "usable,backlight,0,0%,0\n",
    );
    let report = discover_with_runner(&runner, sysfs_root.path());
    let viable: Vec<_> = report
        .backlight_devices
        .iter()
        .map(|device| (device.device_name.as_str(), device.backend_viable))
        .collect();
    assert_eq!(
        viable,
        [("no_file", false), ("no_range", false), ("usable", true)]
    );
}

#[test]
fn drm_names_are_internal_only_as_a_whole_word() {
    for internal in ["eDP-1", "card1-eDP-1", "LVDS", "card0-DSI-1"] {
        assert!(super::is_internal_panel_connector(internal), "{internal}");
    }
    for external in ["DP-1", "card-eDP-1", "cardx-eDP-1", "eDPx-1", "card1-eDPx"] {
        assert!(!super::is_internal_panel_connector(external), "{external}");
    }
}

#[test]
fn identity_status_says_how_a_monitor_can_be_told_apart() {
    use super::PhysicalIdentityStatus::{Ambiguous, Insufficient, TopologyBound, Unique};

    let status = |detect: &str| {
        let mut monitors: Vec<_> = crate::ddcutil::parser::parse_ddc_detect(detect)
            .into_iter()
            .map(super::model::RawDdcMonitor::into_discovery)
            .collect();
        super::assign_ddc_occurrence_ids(&mut monitors);
        monitors
            .iter()
            .map(|monitor| monitor.identity_status)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        status(&detected(&[(4, "One", "S1"), (5, "One", "S2")])),
        [Unique, Unique]
    );
    assert_eq!(
        status(&detected(&[(4, "One", ""), (5, "One", ""), (6, "Two", "")])),
        [Ambiguous, Ambiguous, Unique]
    );
    assert_eq!(status(&detected(&[(4, "", "S1")])), [Unique]);
    assert_eq!(status(&detected(&[(4, "", "")])), [TopologyBound]);
    assert_eq!(
        status("Display 1\n   DRM connector:    card1-DP-1\n"),
        [TopologyBound]
    );
    assert_eq!(status("Display 1\n"), [Insufficient]);
    // Two that are only known by their bus are not confused with each other.
    assert_eq!(
        status(&detected(&[(4, "", ""), (5, "", "")])),
        [TopologyBound, TopologyBound]
    );
}

#[test]
fn stable_ids_use_every_part_that_has_one() {
    let id = |detect: &str| {
        crate::ddcutil::parser::parse_ddc_detect(detect)
            .into_iter()
            .map(super::model::RawDdcMonitor::into_discovery)
            .next()
            .expect("monitor")
            .stable_id
    };
    assert_eq!(
        id(&detected(&[(4, "LG Ultra", "S-1")])),
        "ddc:aaa:lg-ultra:s-1"
    );
    assert_eq!(id(&detected(&[(4, "!!!", "")])), "ddc:aaa:bus-4");
    assert_eq!(id(&detected(&[(4, "M", "???")])), "ddc:aaa:m");
    assert_eq!(id("Display 7\n"), "ddc:display-7");
    assert_eq!(
        super::model::build_backlight_stable_id("-Intel__Backlight-"),
        "backlight:intel-backlight"
    );
    assert_eq!(
        super::model::build_backlight_stable_id("***"),
        "backlight:device"
    );
}

#[derive(Default)]
struct FakeRunner {
    responses: BTreeMap<String, Result<CommandOutput, CommandError>>,
}

impl FakeRunner {
    fn new() -> Self {
        Self::default()
    }

    fn with_ddcutil_help(self, help: &str) -> Self {
        self.with_success("ddcutil", &["--help"], help)
    }

    fn with_modern_ddcutil_profile(self) -> Self {
        self.with_ddcutil_help("--noconfig --noverify --terse --brief")
    }

    fn with_missing_ddcutil(self) -> Self {
        self.with_missing("ddcutil", &["--help"])
            .with_missing("ddcutil", &["--noconfig", "--terse", "detect"])
    }

    fn with_success(mut self, program: &str, args: &[&str], stdout: &str) -> Self {
        self.responses.insert(
            command_key(program, args),
            Ok(CommandOutput {
                stdout: stdout.to_owned(),
                stderr: String::new(),
                exit_code: Some(0),
            }),
        );
        self
    }

    fn with_missing(mut self, program: &str, args: &[&str]) -> Self {
        self.responses.insert(
            command_key(program, args),
            Err(CommandError::Missing {
                program: program.to_owned(),
            }),
        );
        self
    }

    fn with_error(mut self, program: &str, args: &[&str], stderr: &str) -> Self {
        self.responses.insert(
            command_key(program, args),
            Ok(CommandOutput {
                stdout: String::new(),
                stderr: stderr.to_owned(),
                exit_code: Some(1),
            }),
        );
        self
    }

    fn with_timeout(mut self, program: &str, args: &[&str]) -> Self {
        self.responses.insert(
            command_key(program, args),
            Err(CommandError::Timeout {
                program: program.to_owned(),
                after: Duration::from_secs(4),
                stdout: String::new(),
                stderr: String::new(),
            }),
        );
        self
    }
}

impl ProcessRunner for FakeRunner {
    fn run(
        &self,
        program: &str,
        args: &[String],
        _timeout: Duration,
    ) -> Result<CommandOutput, CommandError> {
        self.responses
            .get(&command_key_owned(program, args))
            .cloned()
            .unwrap_or_else(|| {
                Err(CommandError::Io {
                    program: program.to_owned(),
                    message: format!("unexpected command: {}", command_key_owned(program, args)),
                })
            })
    }
}

fn command_key(program: &str, args: &[&str]) -> String {
    let mut key = String::from(program);
    for arg in args {
        key.push('|');
        key.push_str(arg);
    }
    key
}

fn command_key_owned(program: &str, args: &[String]) -> String {
    let borrowed = args.iter().map(String::as_str).collect::<Vec<_>>();
    command_key(program, &borrowed)
}

struct TempSysfs {
    path: PathBuf,
}

impl TempSysfs {
    fn new(create_dir: bool) -> Self {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("time should work")
            .as_nanos();
        let path = std::env::temp_dir().join(format!("sunreactor-discovery-test-{unique}"));
        if create_dir {
            fs::create_dir_all(&path).expect("temp sysfs dir should be created");
        }
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempSysfs {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.path).ok();
    }
}

fn write_backlight_device(root: &Path, name: &str, max_brightness: Option<u32>, brightness: bool) {
    let device_dir = root.join(name);
    fs::create_dir_all(&device_dir).expect("device dir should exist");
    if let Some(value) = max_brightness {
        fs::write(device_dir.join("max_brightness"), format!("{value}\n"))
            .expect("max_brightness should be writable");
    }
    fs::write(device_dir.join("type"), "raw\n").expect("type should be writable");
    if brightness {
        fs::write(device_dir.join("brightness"), "1\n").expect("brightness should be writable");
    }
}

#[test]
fn zero_exit_access_failure_keeps_found_displays_and_reports_the_denied_bus() {
    const DENIED: &str = include_str!("../../tests/fixtures/ddcutil/v3_0_2_denied.txt");
    let detect = |stdout: &str| {
        let runner = FakeRunner::new()
            .with_success("ddcutil", &["--noconfig", "--terse", "detect"], stdout)
            .with_success(
                "ddcutil",
                &["--noconfig", "--bus", "6", "capabilities"],
                "   Feature: 10 (Brightness)\n",
            )
            .with_modern_ddcutil_profile();
        discover_with_runner(&runner, Path::new("/nonexistent"))
    };

    let denied = detect(DENIED);
    assert_eq!(denied.backends.ddcutil.status, BackendStatusKind::Error);
    assert!(!denied.ddc_observation_complete);
    // The fix is worded for the machine the test runs on (container, root).
    let fix = crate::diagnosis::System::detect()
        .fix_command(crate::ipc::ProblemCode::I2cPermissionDenied)
        .expect("a fix for a denied bus");
    assert!(denied
        .backends
        .ddcutil
        .guidance
        .as_deref()
        .is_some_and(|guidance| guidance.contains(&fix)));

    let mixed = detect(&format!(
        "{}Display 1\n   I2C bus:  /dev/i2c-6\n   Monitor:  DEL:U2720Q:SN1\n",
        DENIED.replace("No displays found.\n", "")
    ));
    assert_eq!(mixed.ddc_monitors.len(), 1);
    assert_eq!(mixed.backends.ddcutil.status, BackendStatusKind::Error);
    assert_eq!(
        mixed.ddc_problem,
        Some(crate::ipc::ProblemCode::I2cPermissionDenied)
    );
}

#[test]
fn a_phantom_display_block_does_not_overwrite_the_previous_bus() {
    let monitors = crate::ddcutil::parser::parse_ddc_detect(
        "Display 1\n   I2C bus:  /dev/i2c-4\n   DRM connector:  card1-DP-1\n\n\
         Phantom display\n   I2C bus:  /dev/i2c-9\n   DRM connector:  card1-DP-9\n",
    );
    assert_eq!(monitors.len(), 1);
    assert_eq!(monitors[0].bus_number, Some(4));
    assert_eq!(monitors[0].connector.as_deref(), Some("card1-DP-1"));
}
