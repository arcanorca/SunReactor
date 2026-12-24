//! What doctor says when nothing can be driven, and the fix commands it prints.

use super::*;
use crate::diagnosis::{Distro, System};
use crate::discovery::DdcDetect;
use crate::doctor::DoctorReport;

/// ddcutil finds one monitor and can do nothing with it.
struct DeadDdc(std::cell::RefCell<Vec<String>>);

impl ProcessRunner for DeadDdc {
    fn run(
        &self,
        program: &str,
        args: &[String],
        _timeout: Duration,
    ) -> Result<CommandOutput, CommandError> {
        let line = format!("{program} {}", args.join(" "));
        self.0.borrow_mut().push(line.clone());
        let (code, stdout) = if program != "ddcutil" {
            (1, String::new())
        } else if line.ends_with("detect") {
            (
                0,
                String::from(
                    "Display 1\n   I2C bus:  /dev/i2c-4\n   DRM connector:  card1-DP-1\n   \
                     Monitor:  DEL:U2720Q:SECRETSERIAL\n",
                ),
            )
        } else if line.ends_with("--help") {
            (0, String::from("--noconfig --terse"))
        } else {
            (1, String::from("DDC communication failed"))
        };
        Ok(CommandOutput {
            stdout,
            stderr: String::new(),
            exit_code: Some(code),
        })
    }
}

#[test]
fn a_monitor_that_cannot_be_driven_is_reported() {
    let machine = Machine::new();
    machine.bus("i2c-4");
    machine.connector("card1-DP-1", "connected", Some("i2c-4"));
    let runner = DeadDdc(std::cell::RefCell::default());
    let report = crate::discovery::discover_with_runner(&runner, &machine.path("none"));
    assert_eq!(report.summary.viable_targets, 0);
    let dev = machine.path("dev");
    let drm = machine.path("drm");
    let sysfs = machine.path("sys-i2c");
    let hardware = hardware_checks(
        &runner,
        &report,
        &DdcDetect::default(),
        &Roots {
            dev: &dev,
            i2c_sysfs: &sysfs,
            drm: &drm,
            etc_group: "",
            user: "me",
        },
        SYSTEM,
    );
    let check = hardware
        .checks
        .iter()
        .find(|c| c.code == "SR-NO-DISPLAY")
        .expect("no viable monitor, yet doctor does not say so");
    assert_eq!(check.status, CheckStatus::Error);
    assert!(
        check.message.contains("1 monitor(s) found"),
        "{}",
        check.message
    );
    assert!(check.fix.as_deref().is_some_and(|f| f.contains("DDC/CI")));
    // Read-only, proven for discovery and hardware checks.
    for call in runner.0.borrow().iter() {
        assert!(!call.contains("setvcp"), "{call}");
    }
}

#[test]
fn image_based_distributions_get_commands_that_work() {
    for (name, os_release, wrong) in [
        (
            "Kinoite",
            "ID=fedora\nVARIANT_ID=kinoite\nOSTREE_VERSION=43\n",
            "dnf install",
        ),
        ("Bazzite", "ID=bazzite\nID_LIKE=\"fedora\"\n", "dnf install"),
        (
            "Aeon",
            "ID=\"opensuse-aeon\"\nID_LIKE=\"suse opensuse opensuse-tumbleweed\"\n",
            "zypper install",
        ),
        ("SteamOS", "ID=steamos\nID_LIKE=arch\n", "pacman -S"),
    ] {
        let system = System {
            distro: Distro::from_os_release(os_release),
            ddcutil_installed: false,
            ddcutil_rules: false,
            ..SYSTEM
        };
        let fix = system
            .fix_command(crate::ipc::ProblemCode::DdcutilMissing)
            .unwrap_or_default();
        assert!(!fix.contains(wrong), "{name}: {fix}");
    }
}

/// Answers `ddcutil detect` with `reply`; `id` says `users`.
struct Says(&'static str);

impl ProcessRunner for Says {
    fn run(
        &self,
        program: &str,
        args: &[String],
        _timeout: Duration,
    ) -> Result<CommandOutput, CommandError> {
        let detect = program == "ddcutil" && args.last().is_some_and(|a| a == "detect");
        Ok(CommandOutput {
            stdout: String::from(match program {
                "id" => "users\n",
                "ddcutil" if detect => self.0,
                _ => "",
            }),
            stderr: String::new(),
            exit_code: Some(i32::from(program == "brightnessctl")),
        })
    }
}

fn doctor_of(machine: &Machine, reply: &'static str, etc_group: &str) -> (DoctorReport, DdcDetect) {
    let runner = Says(reply);
    let (report, detect) = crate::discovery::discover_detailed(&runner, &machine.path("none"));
    let (dev, drm, sysfs) = (
        machine.path("dev"),
        machine.path("drm"),
        machine.path("sys-i2c"),
    );
    let roots = Roots {
        dev: &dev,
        i2c_sysfs: &sysfs,
        drm: &drm,
        etc_group,
        user: "me",
    };
    let hardware = hardware_checks(&runner, &report, &detect, &roots, SYSTEM);
    (summarize(hardware), detect)
}

fn found<'a>(report: &'a DoctorReport, code: &str) -> &'a CheckResult {
    report
        .checks
        .iter()
        .find(|check| check.code == code)
        .unwrap_or_else(|| panic!("no {code} in {:#?}", report.checks))
}

#[test]
fn a_display_that_does_not_answer_is_named_and_not_called_missing() {
    let machine = Machine::new();
    machine.bus("i2c-7");
    machine.connector("card1-DP-1", "connected", Some("i2c-7"));
    let (report, detect) = doctor_of(
        &machine,
        "Invalid display\n   I2C bus:  /dev/i2c-7\n   DRM connector:           card1-DP-1\n   \
         EDID synopsis:\n      Mfg id:               AAA\n      Serial number:        SECRETSN123\n\
         \u{20}     EDID hex dump: 00 ff ff ff ff ff ff 00\n   Monitor:  AAA:Fake:SECRETSN456\n   \
         DDC communication failed\n",
        "",
    );
    let check = found(&report, "SR-DDC-NOT-ANSWERING");
    assert!(
        check
            .message
            .starts_with("card1-DP-1: found, but does not answer"),
        "{check:?}"
    );
    assert!(check
        .fix
        .as_deref()
        .is_some_and(|fix| fix.contains("Switch DDC/CI on")));
    for check in &report.checks {
        assert_ne!(check.code, "SR-DDCUTIL-OK", "{check:?}");
        assert!(!check.message.contains("No monitor"), "{check:?}");
    }
    assert_eq!(
        found(&report, "SR-NO-DISPLAY").fix.as_deref(),
        Some("See SR-DDC-NOT-ANSWERING")
    );
    assert_eq!(detect.invalid, [Some(String::from("card1-DP-1"))]);
    let said = detect.said.join("\n");
    assert!(said.contains("DDC communication failed"), "{said}");
    assert!(said.contains("Monitor: AAA:Fake:<redacted>"), "{said}");
    assert!(
        !said.contains("SECRETSN") && !said.contains("ff ff"),
        "{said}"
    );
}

#[test]
fn a_stale_session_is_the_only_fix_offered() {
    let machine = Machine::new();
    machine.read_only_bus("i2c-7");
    machine.connector("card1-DP-1", "connected", Some("i2c-7"));
    let (report, _) = doctor_of(
        &machine,
        "Device /dev/i2c-7 is not readable and writable.  Error = EACCES(13)\nNo displays found.\n",
        "i2c:x:999:me\n",
    );
    let fixes: Vec<_> = report
        .checks
        .iter()
        .filter_map(|check| Some((check.code.as_str(), check.fix.as_deref()?)))
        .collect();
    assert_eq!(
        fixes,
        [
            ("SR-I2C-SESSION-STALE", "Log out and back in (or reboot)"),
            ("SR-DDCUTIL-DENIED", "See SR-I2C-SESSION-STALE"),
            ("SR-NO-DISPLAY", "See SR-I2C-SESSION-STALE"),
        ]
    );
}

#[test]
fn a_video_group_joined_after_login_asks_for_a_new_session() {
    let denied = CheckResult::error("SR-BACKLIGHT-PERMISSION-DENIED", "m", "how", "usermod");
    let users = [String::from("users")];
    let stale = |etc_group: &str| {
        access::or_stale_video_session(denied.clone(), Some(&users), etc_group, "me").code
    };
    assert_eq!(stale("video:x:44:me\n"), "SR-BACKLIGHT-SESSION-STALE");
    assert_eq!(stale("video:x:44:you\n"), "SR-BACKLIGHT-PERMISSION-DENIED");
}

#[test]
fn a_repeated_fix_is_offered_once_and_follows_only_a_present_cause() {
    let mut checks = [
        CheckResult::error("SR-A", "m", "how", "same"),
        CheckResult::warn("SR-B", "m", "how", "same"),
        CheckResult::error("SR-NO-DISPLAY", "m", "how", "own"),
    ];
    crate::diagnosis::one_fix_per_cause(&mut checks);
    let fixes: Vec<_> = checks.iter().map(|check| check.fix.as_deref()).collect();
    assert_eq!(fixes, [Some("same"), Some("See SR-A"), Some("own")]);
}
