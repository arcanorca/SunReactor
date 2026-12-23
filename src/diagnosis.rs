//! Why a display cannot be driven: one classification and one set of fix
//! commands shared by discovery, the daemon's status, doctor and the TUI.

use std::fmt::Write as _;
use std::fs;

use crate::apply::DisplayWait;
use crate::backends::{BackendError, BackendKind};
use crate::ipc::{DisplayProblem, ProblemCode};

/// The distro family, as far as package names and commands differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Distro {
    OpenSuse,
    Arch,
    Fedora,
    Debian,
    Other,
}

impl Distro {
    #[must_use]
    pub fn detect() -> Self {
        fs::read_to_string("/etc/os-release")
            .or_else(|_| fs::read_to_string("/usr/lib/os-release"))
            .map_or(Self::Other, |content| Self::from_os_release(&content))
    }

    /// `ID` first, then each `ID_LIKE` entry.
    #[must_use]
    pub fn from_os_release(content: &str) -> Self {
        let field = |wanted: &str| {
            content.lines().find_map(|line| {
                let (key, value) = line.split_once('=')?;
                (key.trim() == wanted).then(|| value.trim().trim_matches(['"', '\'']))
            })
        };
        field("ID")
            .into_iter()
            .chain(field("ID_LIKE").unwrap_or_default().split_whitespace())
            .find_map(|id| match id {
                "opensuse" | "suse" | "opensuse-tumbleweed" | "opensuse-leap" => {
                    Some(Self::OpenSuse)
                }
                "arch" => Some(Self::Arch),
                "fedora" | "rhel" => Some(Self::Fedora),
                "debian" | "ubuntu" => Some(Self::Debian),
                _ => None,
            })
            .unwrap_or(Self::Other)
    }

    /// Installs ddcutil together with its udev and modules-load files.
    fn install(self) -> Option<&'static str> {
        match self {
            Self::OpenSuse => Some("sudo zypper install ddcutil ddcutil-i2c-udev-rules"),
            Self::Arch => Some("sudo pacman -S ddcutil"),
            Self::Fedora => Some("sudo dnf install ddcutil"),
            Self::Debian => Some("sudo apt install ddcutil"),
            Self::Other => None,
        }
    }

    /// The command that fixes `code` without a reboot or re-login, if one does.
    #[must_use]
    pub fn fix_command(self, code: ProblemCode) -> Option<String> {
        // Loads the module for the running kernel (the packages load it at
        // boot) and re-runs udev so the session ACL lands on existing nodes.
        const ACTIVATE: &str =
            "sudo modprobe i2c-dev && sudo udevadm trigger --subsystem-match=i2c-dev";
        match code {
            ProblemCode::DdcutilMissing | ProblemCode::I2cPermissionDenied => {
                Some(match self.install() {
                    Some(install) => format!("{install} && {ACTIVATE}"),
                    None => String::from(ACTIVATE),
                })
            }
            ProblemCode::I2cDevMissing => Some(String::from(ACTIVATE)),
            ProblemCode::DisplayNotFound => Some(String::from("sunreactorctl discover")),
            ProblemCode::BacklightNotWritable | ProblemCode::WriteFailed => {
                Some(String::from("sunreactorctl doctor"))
            }
            ProblemCode::DdcNotResponding
            | ProblemCode::DdcTimeout
            | ProblemCode::DisplayOff
            | ProblemCode::DisplayNotAnswering
            | ProblemCode::DisplayWaking
            | ProblemCode::Unknown => None,
        }
    }
}

/// A problem with its sentence and this system's fix command.
#[must_use]
pub fn problem(code: ProblemCode) -> DisplayProblem {
    DisplayProblem {
        code,
        message: String::from(match code {
            ProblemCode::DdcutilMissing => "ddcutil is not installed.",
            ProblemCode::I2cDevMissing => "i2c-dev module not loaded.",
            ProblemCode::I2cPermissionDenied => "Permission denied: /dev/i2c bus.",
            ProblemCode::DisplayNotFound => "Display not found.",
            ProblemCode::DdcNotResponding => {
                "No DDC/CI answer. Enable DDC/CI in the monitor's menu."
            }
            ProblemCode::DdcTimeout => "Monitor timed out.",
            ProblemCode::BacklightNotWritable => "Permission denied: backlight.",
            ProblemCode::WriteFailed => "Brightness write failed.",
            ProblemCode::DisplayOff => "The display is off.",
            ProblemCode::DisplayNotAnswering => "Waiting for the display.",
            ProblemCode::DisplayWaking => "The display is waking.",
            ProblemCode::Unknown => "This display cannot be driven.",
        }),
        fix: Distro::detect().fix_command(code),
    }
}

/// A waiting reason, with the last brightness the display reported.
#[must_use]
pub fn waiting(wait: DisplayWait, last_known_percent: Option<u8>) -> DisplayProblem {
    let mut problem = problem(match wait {
        DisplayWait::DisplayOff => ProblemCode::DisplayOff,
        DisplayWait::NotAnswering => ProblemCode::DisplayNotAnswering,
        DisplayWait::Waking => ProblemCode::DisplayWaking,
    });
    if let Some(percent) = last_known_percent {
        let _ = write!(problem.message, " Last known brightness: {percent}%.");
    }
    problem
}

/// Reads the access failures `ddcutil` reports, including on exit status 0.
///
/// Matches errno names and device paths only, never translated prose.
/// `found_displays` suppresses the missing-module verdict: a display that
/// answered proves i2c-dev works.
#[must_use]
pub fn classify_ddcutil_output(output: &str, found_displays: bool) -> Option<ProblemCode> {
    let device_error = |errno: &str| {
        output
            .lines()
            .any(|line| line.contains("/dev/i2c-") && line.contains(errno))
    };
    if device_error("EACCES(13)") {
        return Some(ProblemCode::I2cPermissionDenied);
    }
    let names_module = output.contains("i2c-dev") || output.contains("i2c_dev");
    let no_nodes = output.contains("No /dev/i2c devices exist");
    (!found_displays && (no_nodes || (names_module && device_error("ENOENT(2)"))))
        .then_some(ProblemCode::I2cDevMissing)
}

/// The reason behind a failed brightness write.
#[must_use]
pub fn classify_write_error(backend: BackendKind, error: &BackendError) -> ProblemCode {
    let text = error.to_string().to_ascii_lowercase();
    let ddc = backend == BackendKind::Ddc;
    if matches!(error, BackendError::MissingProgram { .. }) && ddc {
        ProblemCode::DdcutilMissing
    } else if text.contains("permission denied") || text.contains("eacces") {
        if ddc {
            ProblemCode::I2cPermissionDenied
        } else {
            ProblemCode::BacklightNotWritable
        }
    } else if ddc && matches!(error, BackendError::CommandTimeout { .. }) {
        ProblemCode::DdcTimeout
    } else if ddc && (text.contains("display not found") || text.contains("monitor not found")) {
        ProblemCode::DisplayNotFound
    } else if ddc && text.contains("communication") {
        ProblemCode::DdcNotResponding
    } else {
        ProblemCode::WriteFailed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DENIED: &str = include_str!("../tests/fixtures/ddcutil/v3_0_2_denied.txt");
    const NO_NODES: &str = include_str!("../tests/fixtures/ddcutil/v3_0_2_no_nodes.txt");

    #[test]
    fn captured_outputs_are_classified_and_healthy_output_is_not() {
        assert_eq!(
            classify_ddcutil_output(DENIED, false),
            Some(ProblemCode::I2cPermissionDenied)
        );
        assert_eq!(
            classify_ddcutil_output(DENIED, true),
            Some(ProblemCode::I2cPermissionDenied)
        );
        assert_eq!(
            classify_ddcutil_output(NO_NODES, false),
            Some(ProblemCode::I2cDevMissing)
        );
        let missing_only: String = DENIED
            .lines()
            .filter(|line| !line.contains("EACCES"))
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(
            classify_ddcutil_output(&missing_only, false),
            Some(ProblemCode::I2cDevMissing)
        );
        assert_eq!(classify_ddcutil_output(&missing_only, true), None);
        assert_eq!(classify_ddcutil_output("No displays found.\n", false), None);
        assert_eq!(
            classify_ddcutil_output("Display 1\n   I2C bus:  /dev/i2c-4\n", true),
            None
        );
    }

    #[test]
    fn os_release_selects_the_distro_family() {
        for (content, distro) in [
            (
                "ID=\"opensuse-tumbleweed\"\nID_LIKE=\"opensuse suse\"\n",
                Distro::OpenSuse,
            ),
            ("ID=cachyos\nID_LIKE=arch\n", Distro::Arch),
            ("ID=nobara\nID_LIKE=\"fedora\"\n", Distro::Fedora),
            ("ID=linuxmint\nID_LIKE=\"ubuntu debian\"\n", Distro::Debian),
            ("ID=nixos\n", Distro::Other),
        ] {
            assert_eq!(Distro::from_os_release(content), distro, "{content}");
        }
        let fix = Distro::OpenSuse
            .fix_command(ProblemCode::I2cPermissionDenied)
            .expect("fix");
        assert!(fix.starts_with("sudo zypper install ddcutil ddcutil-i2c-udev-rules && "));
        assert!(fix.ends_with("sudo udevadm trigger --subsystem-match=i2c-dev"));
    }

    #[test]
    fn hostile_output_is_classified_without_panicking() {
        crate::fuzz::hostile_texts(
            &[DENIED, NO_NODES, "ID=cachyos\nID_LIKE=\"arch\"\n"],
            3000,
            |text| {
                let _ = Distro::from_os_release(text);
                assert_ne!(
                    classify_ddcutil_output(text, true),
                    Some(ProblemCode::I2cDevMissing),
                    "a found display proves i2c-dev works: {text:?}"
                );
            },
        );
    }
}
