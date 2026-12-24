//! G2 grading: reproductions. `cargo test g2_ -- --ignored`.

use super::*;
use crate::diagnosis::{Distro, System};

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
#[ignore = "g2: doctor is all PASS while no display can be driven"]
fn g2_a_monitor_that_cannot_be_driven_is_reported() {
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
        &Roots {
            dev: &dev,
            i2c_sysfs: &sysfs,
            drm: &drm,
            etc_group: "",
            user: "me",
        },
        SYSTEM,
    );
    for check in &hardware.checks {
        println!("{:?} {} {}", check.status, check.code, check.message);
    }
    assert!(
        hardware
            .checks
            .iter()
            .any(|c| c.status != CheckStatus::Pass),
        "no viable monitor, yet every check passes"
    );
    // Read-only, proven for discovery and hardware checks.
    for call in runner.0.borrow().iter() {
        assert!(!call.contains("setvcp"), "{call}");
    }
}

#[test]
#[ignore = "g2: fix commands for image-based distributions cannot work there"]
fn g2_image_based_distributions_get_commands_that_work() {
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
        println!("{name}: {fix}");
        assert!(!fix.contains(wrong), "{name}: {fix}");
    }
}
