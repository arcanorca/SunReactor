use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::access::{self, BacklightAccessState, Connector, Connectors, I2cAccessState, I2cInputs};
use super::{
    as_seen_by, daemon_check, daemon_executable, ddcutil_check, hardware_checks, path_checks,
    ping_check, summarize, sysfs_check, theme_checks, CheckResult, CheckStatus, Roots,
};
use crate::backends::testutil::FakeRunner;
use crate::config::{ControlPath, MonitorConfig};
use crate::diagnosis::{Distro, System};
use crate::discovery::DdcDetect;
use crate::discovery::{BackendStatusKind, BacklightDeviceDiscovery, DiscoveryReport};
use crate::ipc::{Response, ResponseEnvelope};
use crate::process::{CommandError, CommandOutput, ProcessRunner};

const SYSTEM: System = System {
    distro: Distro::Arch,
    systemd: true,
    root: false,
    container: false,
    doas: false,
    ddcutil_installed: true,
    ddcutil_rules: true,
    udev: true,
};

/// A machine with no programs installed at all.
struct NothingInstalled;

impl ProcessRunner for NothingInstalled {
    fn run(
        &self,
        program: &str,
        _args: &[String],
        _timeout: Duration,
    ) -> Result<CommandOutput, CommandError> {
        Err(CommandError::Missing {
            program: program.to_owned(),
        })
    }
}

/// A report as discovery writes it on a machine with no ddcutil and no
/// backlight.
fn nothing_found(root: &Path) -> DiscoveryReport {
    crate::discovery::discover_with_runner(&NothingInstalled, &root.join("no-backlight"))
}

struct Machine {
    dir: tempfile::TempDir,
}

impl Machine {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::create_dir_all(dir.path().join("dev")).expect("dev");
        fs::create_dir_all(dir.path().join("sys-i2c")).expect("sysfs");
        Self { dir }
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.dir.path().join(relative)
    }

    /// A `/dev` bus this process can open.
    fn bus(&self, name: &str) {
        fs::write(self.path("dev").join(name), "").expect("bus");
    }

    /// A bus that opens for reading only, even for root: a directory.
    fn read_only_bus(&self, name: &str) {
        fs::create_dir(self.path("dev").join(name)).expect("bus");
    }

    fn connector(&self, name: &str, status: &str, bus: Option<&str>) {
        let directory = self.path("drm").join(name);
        fs::create_dir_all(&directory).expect("connector");
        fs::write(directory.join("status"), format!("{status}\n")).expect("status");
        if let Some(bus) = bus {
            fs::create_dir_all(directory.join(bus)).expect("aux");
        }
    }

    fn i2c(&self, groups: &[&str], configured_i2c: bool) -> (I2cAccessState, String) {
        let etc_group = if configured_i2c {
            "i2c:x:999:other,me\n"
        } else {
            "i2c:x:999:other\n"
        };
        self.i2c_with(groups, etc_group, &nothing_found(self.dir.path()))
    }

    fn i2c_with(
        &self,
        groups: &[&str],
        etc_group: &str,
        report: &DiscoveryReport,
    ) -> (I2cAccessState, String) {
        let groups: Vec<String> = groups.iter().map(|group| (*group).to_owned()).collect();
        access::classify_i2c(
            &I2cInputs {
                dev_root: &self.path("dev"),
                sysfs_root: &self.path("sys-i2c"),
                session_groups: Some(&groups),
                etc_group,
                user: "me",
            },
            &access::connectors(&self.path("drm")),
            report,
        )
    }
}

#[test]
fn connectors_name_the_external_displays_and_their_buses() {
    let machine = Machine::new();
    machine.connector("card1-DP-1", "connected", Some("i2c-7"));
    machine.connector("card1-DP-2", "disconnected", Some("i2c-8"));
    machine.connector("card1-eDP-1", "connected", Some("i2c-3"));
    fs::create_dir_all(machine.path("drm/version")).expect("not a connector");

    let found = access::connectors(&machine.path("drm"));
    assert_eq!(
        found.external,
        Some(vec![Connector {
            name: String::from("card1-DP-1"),
            buses: vec![String::from("i2c-7")],
        }])
    );
    assert!(found.internal_panel);
    let Connectors {
        external,
        internal_panel,
    } = access::connectors(&machine.path("nowhere"));
    assert_eq!((external, internal_panel), (None, false));
}

#[test]
fn a_bus_that_only_reads_is_refused_however_many_others_open() {
    let machine = Machine::new();
    machine.bus("i2c-0");
    machine.read_only_bus("i2c-7");
    machine.connector("card1-DP-1", "connected", Some("i2c-7"));

    let (state, how) = machine.i2c(&["users"], false);
    assert_eq!(state, I2cAccessState::DeviceExistsButPermissionDenied);
    assert!(how.starts_with("card1-DP-1: "), "{how}");
    assert!(
        how.contains("opens for reading but not for writing"),
        "{how}"
    );

    let (state, how) = machine.i2c(&["users"], true);
    assert_eq!(state, I2cAccessState::I2cGroupConfiguredButSessionStale);
    assert!(how.contains("this session is not in it"), "{how}");
}

#[test]
fn a_missing_module_and_a_missing_bus_are_told_apart() {
    let machine = Machine::new();
    machine.connector("card1-DP-1", "connected", Some("i2c-7"));
    assert_eq!(
        machine.i2c(&[], false).0,
        I2cAccessState::NoRelevantI2cDevice
    );
    fs::remove_dir(machine.path("sys-i2c")).expect("unload");
    assert_eq!(
        machine.i2c(&[], false).0,
        I2cAccessState::I2cDevModuleMissing
    );
    // Some bus exists, but none of the monitor's.
    machine.bus("i2c-0");
    let (state, how) = machine.i2c(&[], false);
    assert_eq!(state, I2cAccessState::I2cDevModuleMissing);
    assert!(how.contains("i2c-7"), "{how}");
}

#[test]
fn a_laptop_alone_needs_no_i2c_and_no_ddcutil() {
    let machine = Machine::new();
    machine.connector("card1-eDP-1", "connected", None);
    machine.connector("card1-DP-1", "disconnected", None);
    let report = nothing_found(machine.dir.path());
    assert_eq!(machine.i2c(&[], false).0, I2cAccessState::NotNeeded);

    let checks = [
        access::i2c_check(machine.i2c(&[], false), false, SYSTEM),
        access::backlight_check(
            access::classify_backlight(Some(&panel(&machine)), true, None, Some(Ok(()))),
            SYSTEM,
        ),
        ddcutil_check(&report, Some(false), SYSTEM),
    ];
    for check in checks.into_iter().chain(sysfs_check(&report)) {
        assert_eq!(check.status, CheckStatus::Pass, "{check:?}");
    }
    // With a monitor plugged in the same missing ddcutil blocks.
    assert_eq!(
        ddcutil_check(&report, Some(true), SYSTEM).status,
        CheckStatus::Error
    );
    assert_eq!(
        ddcutil_check(&report, None, SYSTEM).status,
        CheckStatus::Warn
    );
}

/// A panel whose `brightness` cannot be opened for writing, even by root.
fn panel(machine: &Machine) -> BacklightDeviceDiscovery {
    let directory = machine.path("backlight/intel_backlight");
    fs::create_dir_all(directory.join("brightness")).expect("panel");
    BacklightDeviceDiscovery {
        stable_id: String::from("backlight:intel_backlight"),
        device_name: String::from("intel_backlight"),
        class: String::from("backlight"),
        max_brightness: Some(100),
        backlight_type: None,
        probe_source: String::from("sysfs"),
        sysfs_path: directory.display().to_string(),
        ddcci_connector: None,
        backend_viable: true,
        note: None,
    }
}

#[test]
fn logind_counts_before_the_backlight_file_does() {
    let machine = Machine::new();
    let device = panel(&machine);
    let classify = |logind| access::classify_backlight(Some(&device), true, None, logind);

    assert_eq!(classify(Some(Ok(()))).0, BacklightAccessState::Logind);
    let (state, how) = classify(Some(Err(String::from("logind: no session"))));
    assert_eq!(state, BacklightAccessState::PermissionDenied);
    assert!(how.contains("logind: no session"), "{how}");
    assert_eq!(classify(None).0, BacklightAccessState::PermissionDenied);

    fs::remove_dir(Path::new(&device.sysfs_path).join("brightness")).expect("replace");
    fs::write(Path::new(&device.sysfs_path).join("brightness"), "1").expect("writable");
    let video = [String::from("video")];
    assert_eq!(
        access::classify_backlight(Some(&device), true, Some(&video), None).0,
        BacklightAccessState::VideoGroupAccess
    );
    assert_eq!(classify(None).0, BacklightAccessState::SysfsWritable);
    assert_eq!(
        access::classify_backlight(None, true, None, None).0,
        BacklightAccessState::NoBacklightDevice
    );
    assert_eq!(
        access::classify_backlight(None, false, None, None).0,
        BacklightAccessState::NoInternalPanel
    );
}

fn assert_complete(check: &CheckResult) {
    let filled = |text: &Option<String>| text.as_deref().is_some_and(|text| !text.is_empty());
    if check.status == CheckStatus::Pass {
        assert!(check.found_by.is_none() && check.fix.is_none(), "{check:?}");
    } else {
        assert!(filled(&check.found_by) && filled(&check.fix), "{check:?}");
    }
}

#[test]
fn every_problem_says_how_it_was_found_and_what_to_do() {
    let systems = [
        SYSTEM,
        System {
            root: true,
            ..SYSTEM
        },
        System {
            container: true,
            ..SYSTEM
        },
        System {
            distro: Distro::Other,
            systemd: false,
            ddcutil_installed: false,
            ddcutil_rules: false,
            ..SYSTEM
        },
    ];
    let report = nothing_found(Path::new("/nonexistent/sunreactor-doctor"));
    for system in systems {
        for state in [
            I2cAccessState::NotNeeded,
            I2cAccessState::AccessGrantedByUaccess,
            I2cAccessState::AccessGrantedByI2cGroup,
            I2cAccessState::I2cGroupConfiguredButSessionStale,
            I2cAccessState::DeviceExistsButPermissionDenied,
            I2cAccessState::I2cDevModuleMissing,
            I2cAccessState::NoRelevantI2cDevice,
            I2cAccessState::DdcCiDisabledOrUnavailable,
            I2cAccessState::Unknown,
        ] {
            for external in [false, true] {
                assert_complete(&access::i2c_check(
                    (state, String::from("how")),
                    external,
                    system,
                ));
            }
        }
        for state in [
            BacklightAccessState::NoInternalPanel,
            BacklightAccessState::SysfsWritable,
            BacklightAccessState::VideoGroupAccess,
            BacklightAccessState::Logind,
            BacklightAccessState::PermissionDenied,
            BacklightAccessState::NoBacklightDevice,
        ] {
            assert_complete(&access::backlight_check(
                (state, String::from("how")),
                system,
            ));
        }
        for external in [None, Some(false), Some(true)] {
            assert_complete(&ddcutil_check(&report, external, system));
        }
    }
    assert_complete(&daemon_check(&FakeRunner::new(), "sunreactord"));
}

#[test]
fn a_missing_module_blocks_only_when_a_monitor_waits_for_it() {
    let check = |external| {
        access::i2c_check(
            (I2cAccessState::I2cDevModuleMissing, String::from("how")),
            external,
            SYSTEM,
        )
    };
    assert_eq!(check(true).status, CheckStatus::Error);
    assert_eq!(check(false).status, CheckStatus::Warn);
}

#[test]
fn theme_checks_name_broken_files_and_fail_on_unusable_configured_theme() {
    use crate::config::ThemeId;
    use crate::theme::{Registry, UserThemeSource};

    let registry = Registry::with_user_sources(vec![UserThemeSource {
        stem: String::from("broken"),
        path: PathBuf::from("/virtual/broken.toml"),
        text: Ok(String::from("id = \"broken\"\n")),
    }]);

    let checks = theme_checks(&registry, Some(&ThemeId::new("broken")));
    assert_eq!(checks[0].code, "SR-THEME-UNRESOLVED");
    assert_eq!(checks[0].status, CheckStatus::Error);
    assert!(checks[0].message.contains("/virtual/broken.toml"));
    assert_eq!(checks[1].code, "SR-THEME-FILE-INVALID");
    assert_eq!(checks[1].status, CheckStatus::Warn);
    checks.iter().for_each(assert_complete);

    let checks = theme_checks(&registry, Some(&ThemeId::new("nord")));
    assert_eq!(checks[0].status, CheckStatus::Pass);
    assert_eq!(checks[1].status, CheckStatus::Warn);
}

#[test]
fn an_open_bus_is_credited_to_the_i2c_group_only_when_it_is_that_group() {
    use std::os::unix::fs::MetadataExt;

    let machine = Machine::new();
    machine.bus("i2c-7");
    machine.connector("card1-DP-1", "connected", Some("i2c-7"));
    let gid = fs::metadata(machine.path("dev/i2c-7")).expect("bus").gid();
    let mut report = nothing_found(machine.dir.path());
    let owned_by_i2c = format!("root:x:{}:\ni2c:x:{gid}:\n", gid + 1);
    let owned_by_users = format!("users:x:{gid}:me\ni2c:x:{}:\n", gid + 1);
    let state = |groups: &[&str], etc_group: &str, report: &DiscoveryReport| {
        machine.i2c_with(groups, etc_group, report).0
    };

    assert_eq!(
        state(&["i2c"], &owned_by_i2c, &report),
        I2cAccessState::AccessGrantedByI2cGroup
    );
    for (groups, etc_group) in [
        (&["users"][..], &owned_by_i2c),
        (&["i2c"][..], &owned_by_users),
    ] {
        assert_eq!(
            state(groups, etc_group, &report),
            I2cAccessState::AccessGrantedByUaccess
        );
    }

    // ddcutil looked and saw no monitor although the bus opens.
    report.backends.ddcutil.status = BackendStatusKind::Ok;
    assert_eq!(
        state(&["users"], "", &report),
        I2cAccessState::DdcCiDisabledOrUnavailable
    );
}

#[test]
fn a_connector_without_a_bus_and_a_bus_that_is_gone_are_not_refusals() {
    let machine = Machine::new();
    machine.bus("i2c-0");
    machine.connector("card1-DP-1", "connected", None);
    assert_eq!(
        machine.i2c(&[], false).0,
        I2cAccessState::AccessGrantedByUaccess
    );
    fs::remove_file(machine.path("dev/i2c-0")).expect("remove");
    // A node that cannot be opened at all says so, not "reads only".
    std::os::unix::fs::symlink("/nonexistent", machine.path("dev/i2c-0")).expect("link");
    let (state, how) = machine.i2c(&[], false);
    assert_eq!(state, I2cAccessState::DeviceExistsButPermissionDenied);
    assert!(
        how.starts_with("opening ") && how.contains("failed"),
        "{how}"
    );
}

/// Answers `id` and `--help`; `kscreen-doctor` is not installed.
struct Answers {
    groups: &'static str,
    exit: i32,
}

impl ProcessRunner for Answers {
    fn run(
        &self,
        _program: &str,
        _args: &[String],
        _timeout: Duration,
    ) -> Result<CommandOutput, CommandError> {
        Ok(CommandOutput {
            stdout: self.groups.to_owned(),
            stderr: String::new(),
            exit_code: Some(self.exit),
        })
    }
}

/// No bus to inspect and nothing configured: ddcutil's refusal is all there is.
#[test]
fn a_refused_bus_that_hid_every_monitor_is_not_healthy() {
    let machine = Machine::new();
    let mut report = nothing_found(machine.dir.path());
    report.backends.ddcutil.status = BackendStatusKind::Error;
    report.ddc_problem = Some(crate::ipc::ProblemCode::I2cPermissionDenied);
    let check = ddcutil_check(&report, None, SYSTEM);
    assert_eq!(check.status, CheckStatus::Error);
    assert_complete(&check);
}

#[test]
fn hardware_checks_read_the_session_groups_and_the_connectors() {
    let machine = Machine::new();
    machine.read_only_bus("i2c-7");
    machine.connector("card1-DP-1", "connected", Some("i2c-7"));
    let report = nothing_found(machine.dir.path());
    let dev = machine.path("dev");
    let sysfs = machine.path("sys-i2c");
    let drm = machine.path("drm");
    let roots = Roots {
        dev: &dev,
        i2c_sysfs: &sysfs,
        drm: &drm,
        etc_group: "i2c:x:999:me\n",
        user: "me",
    };
    let hardware = |exit, system| {
        summarize(hardware_checks(
            &Answers {
                groups: "users i2c\n",
                exit,
            },
            &report,
            &DdcDetect::default(),
            &roots,
            system,
        ))
    };

    // The session is in i2c, so this is a plain refusal; without `id` it looks
    // like a session older than the group.
    let found = hardware(0, SYSTEM);
    assert_eq!(
        found.i2c_access,
        I2cAccessState::DeviceExistsButPermissionDenied
    );
    assert!(!found.overall_healthy);
    // The bus, ddcutil missing with a monitor plugged in, and so no display.
    assert_eq!(found.blocking_errors, 3);
    assert_eq!(
        found.backlight_access,
        BacklightAccessState::NoInternalPanel
    );
    assert_eq!(
        hardware(1, SYSTEM).i2c_access,
        I2cAccessState::I2cGroupConfiguredButSessionStale
    );
    assert!(found.checks.iter().all(|check| check.code != "SR-ROOT"));
    let root = hardware(
        0,
        System {
            root: true,
            ..SYSTEM
        },
    );
    assert_eq!(root.checks[0].code, "SR-ROOT");
}

#[test]
fn root_sees_errors_about_the_users_own_files_as_warnings() {
    let error = || CheckResult::error("SR-X", "m", "how", "fix");
    let as_root = System {
        root: true,
        ..SYSTEM
    };
    assert_eq!(as_seen_by(SYSTEM, error()).status, CheckStatus::Error);
    assert_eq!(as_seen_by(as_root, error()).status, CheckStatus::Warn);
    let fine = as_seen_by(as_root, CheckResult::pass("SR-X", "m"));
    assert_eq!(fine.status, CheckStatus::Pass);
}

#[test]
fn the_daemon_checks_say_what_answered() {
    let launch = |exit| daemon_check(&Answers { groups: "", exit }, "sunreactord").code;
    assert_eq!(launch(0), "SR-DAEMON-EXEC-OK");
    assert_eq!(launch(1), "SR-DAEMON-EXEC-ERR");
    assert!(daemon_executable().ends_with("sunreactord"));

    let answered = |response| {
        ping_check(
            SYSTEM,
            Ok(ResponseEnvelope {
                version: crate::ipc::PROTOCOL_VERSION,
                response,
            }),
        )
        .code
    };
    let message = String::from("pong");
    assert_eq!(answered(Response::Pong { message }), "SR-IPC-OK");
    let message = String::from("ok");
    assert_eq!(answered(Response::Ack { message }), "SR-IPC-PROTOCOL-ERR");
    let dead = |system| ping_check(system, Err(String::from("refused")));
    assert!(dead(SYSTEM)
        .fix
        .expect("fix")
        .starts_with("systemctl --user"));
    let other_init = System {
        systemd: false,
        ..SYSTEM
    };
    assert!(dead(other_init).fix.expect("fix").contains("sunreactord &"));
}

#[test]
fn sysfs_results_are_reported_only_when_there_is_a_panel() {
    let machine = Machine::new();
    let mut report = nothing_found(machine.dir.path());
    report.backends.sysfs.status = BackendStatusKind::Ok;
    assert!(sysfs_check(&report).is_none());
    report.backlight_devices.push(panel(&machine));
    assert_eq!(sysfs_check(&report).expect("check").code, "SR-BACKLIGHT-OK");
    report.backends.sysfs.status = BackendStatusKind::Error;
    assert_eq!(
        sysfs_check(&report).expect("check").code,
        "SR-BACKLIGHT-WARN"
    );
}

#[test]
fn every_enabled_monitor_gets_its_path_and_an_unusable_pin_is_named() {
    let pinned = |id: &str, control_path, enabled| MonitorConfig {
        logical_id: id.to_owned(),
        control_path,
        enabled,
        ..MonitorConfig::default()
    };
    let checks = path_checks(
        &Answers {
            groups: "",
            exit: 0,
        },
        &[
            pinned("free", None, true),
            pinned("logind", Some(ControlPath::Logind), true),
            pinned("off", None, false),
        ],
    );
    let codes: Vec<_> = checks.iter().map(|check| check.code.as_str()).collect();
    assert_eq!(codes, ["SR-PATH", "SR-PATH-UNAVAILABLE"]);
    checks.iter().for_each(assert_complete);
}

#[test]
fn logind_and_kde_are_asked_through_the_desktop_link() {
    use crate::backends::desktop::testkit::{
        external, logind, output, Kde, Machine as Desk, PanelWrites, PrivateBus, Runner,
    };

    let Some(bus) = PrivateBus::start() else {
        return;
    };
    let desk = Desk::new();
    desk.connect("card1-DP-3", "Mi Monitor", 5);
    desk.panel("intel_backlight", 100);
    let _session = logind(&bus, false, &PanelWrites::default());
    let _kde = Kde::start(&bus, &[("display1", "Xiaomi Mi Monitor", false)]);
    let runner = Runner::new(desk.link(&bus.address, &bus.address), &output("DP-3", true));

    let checks = path_checks(&runner, &[external("Mi Monitor", "card1-DP-3")]);
    let codes: Vec<_> = checks.iter().map(|check| check.code.as_str()).collect();
    assert_eq!(codes, ["SR-PATH", "SR-KDE-IN-STEP"]);

    let machine = Machine::new();
    let mut report = nothing_found(machine.dir.path());
    let mut device = panel(&machine);
    let mut monitor = device.clone();
    monitor.device_name = String::from("ddcci4");
    // Only the panel is asked about; a ddcci entry is an external monitor.
    device.sysfs_path = String::from("/sys/class/backlight/intel_backlight");
    report.backlight_devices = vec![monitor, device];
    let (dev, sysfs, drm) = (machine.path("dev"), machine.path("sys-i2c"), desk.drm());
    let hardware = hardware_checks(
        &runner,
        &report,
        &DdcDetect::default(),
        &Roots {
            dev: &dev,
            i2c_sysfs: &sysfs,
            drm: &drm,
            etc_group: "",
            user: "",
        },
        SYSTEM,
    );
    assert_eq!(hardware.backlight_access, BacklightAccessState::Logind);
}

#[test]
fn windows_doctor_reports_mirrored_screens_and_wmi_panel() {
    let machine = Machine::new();
    let mut report = nothing_found(machine.dir.path());
    report
        .windows_displays
        .push(crate::discovery::model::WindowsDisplayDiscovery {
            display_number: 1,
            canonical_id: Some(String::from(
                "win-del-4198-00000000-0000-0000-0000-000000000001",
            )),
            display_label: Some(String::from("win-del-4198")),
            stable_id: Some(String::from(
                "win-del-4198-00000000-0000-0000-0000-000000000001",
            )),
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
            container_id: None,
            device_instance_id: None,
            hardware_ids: Vec::new(),
            edid_manufacturer: Some(String::from("DEL")),
            edid_product_code: Some(0x4198),
            physical_monitors_count: 2,
            physical_monitor_description: None,
            desktop_rect: None,
            note: None,
            brightness_capable: Some(false),
            native_min: None,
            native_current: None,
            native_max: None,
            normalized_current_percent: None,
            capability_note: None,
        });
    report.backlight_devices.push(panel(&machine));
    report.backends.brightnessctl.status = BackendStatusKind::Ok;
    report.backends.brightnessctl.message =
        String::from("WMI WmiMonitorBrightness active (1 panel(s))");

    let checks = crate::doctor::windows_display_checks(&report);
    let mirrored = checks
        .iter()
        .find(|c| c.code == "SR-WIN-MIRRORED")
        .expect("mirrored screen warning");
    assert_eq!(mirrored.status, CheckStatus::Warn);
    assert!(mirrored.message.contains("2 physical monitor handles"));
    assert!(checks.iter().any(|c| c.code == "SR-WMI-OK"));
}

#[path = "drivable_tests.rs"]
mod drivable;
