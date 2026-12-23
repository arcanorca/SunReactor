//! Why a display cannot be driven: one classification and one set of fix
//! commands shared by discovery, the daemon's status, doctor and the TUI.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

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
    Void,
    Alpine,
    Gentoo,
    NixOs,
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
                "void" => Some(Self::Void),
                "alpine" => Some(Self::Alpine),
                "gentoo" => Some(Self::Gentoo),
                "nixos" => Some(Self::NixOs),
                _ => None,
            })
            .unwrap_or(Self::Other)
    }

    /// The package command that installs ddcutil, without the root helper.
    fn install_ddcutil(self) -> Option<&'static str> {
        match self {
            Self::OpenSuse => Some("zypper install ddcutil ddcutil-i2c-udev-rules"),
            Self::Arch => Some("pacman -S --needed ddcutil"),
            Self::Fedora => Some("dnf install ddcutil"),
            Self::Debian => Some("apt install ddcutil"),
            Self::Void => Some("xbps-install -S ddcutil"),
            Self::Alpine => Some("apk add ddcutil"),
            Self::Gentoo => Some("emerge app-misc/ddcutil"),
            Self::NixOs | Self::Other => None,
        }
    }
}

/// What a fix command depends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct System {
    pub distro: Distro,
    /// systemd runs the machine.
    pub systemd: bool,
    pub root: bool,
    pub container: bool,
    /// `doas` is the only way to root.
    pub doas: bool,
    pub ddcutil_installed: bool,
    /// A udev rule for ddcutil is installed.
    pub ddcutil_rules: bool,
}

fn any_exists(paths: &[&str]) -> bool {
    paths.iter().any(|path| Path::new(path).exists())
}

/// Gives an i2c group to every bus, for sessions no `uaccess` rule reaches.
const I2C_RULE: &str =
    r#"echo 'SUBSYSTEM=="i2c-dev", KERNEL=="i2c-[0-9]*", GROUP="i2c", MODE="0660"'"#;
const BACKLIGHT_RULE: &str = r#"echo 'ACTION=="add", SUBSYSTEM=="backlight", RUN+="/bin/chgrp video /sys/class/backlight/%k/brightness", RUN+="/bin/chmod g+w /sys/class/backlight/%k/brightness"'"#;

impl System {
    #[must_use]
    pub fn detect() -> Self {
        #[cfg(target_os = "linux")]
        let root = rustix::process::geteuid().is_root();
        #[cfg(not(target_os = "linux"))]
        let root = false;
        let in_path = |program: &str| {
            std::env::var_os("PATH").is_some_and(|path| {
                std::env::split_paths(&path).any(|dir| dir.join(program).is_file())
            })
        };
        let ddcutil_rules = [
            "/usr/lib/udev/rules.d",
            "/lib/udev/rules.d",
            "/etc/udev/rules.d",
        ]
        .iter()
        .filter_map(|dir| fs::read_dir(dir).ok())
        .flatten()
        .flatten()
        .any(|entry| entry.file_name().to_string_lossy().contains("ddcutil-i2c"));
        Self {
            distro: Distro::detect(),
            systemd: Path::new("/run/systemd/system").exists(),
            root,
            container: any_exists(&["/.dockerenv", "/run/.containerenv"])
                || std::env::var_os("container").is_some(),
            doas: any_exists(&["/usr/bin/doas", "/bin/doas"])
                && !any_exists(&["/usr/bin/sudo", "/bin/sudo"]),
            ddcutil_installed: in_path("ddcutil"),
            ddcutil_rules,
        }
    }

    /// What goes before a command that needs root.
    fn sudo(self) -> &'static str {
        match (self.root, self.doas) {
            (true, _) => "",
            (false, true) => "doas ",
            (false, false) => "sudo ",
        }
    }

    fn install_ddcutil(self) -> String {
        let sudo = self.sudo();
        if let Some(install) = self.distro.install_ddcutil() {
            format!("{sudo}{install}")
        } else if self.distro == Distro::NixOs {
            format!(
                "Add ddcutil to environment.systemPackages and set hardware.i2c.enable = true; \
                 in /etc/nixos/configuration.nix, then run {sudo}nixos-rebuild switch"
            )
        } else {
            String::from("Install ddcutil with your package manager")
        }
    }

    fn reload_udev(self) -> String {
        let sudo = self.sudo();
        format!("{sudo}udevadm control --reload && {sudo}udevadm trigger --subsystem-match=i2c-dev")
    }

    fn load_i2c_dev(self) -> String {
        let sudo = self.sudo();
        if self.container {
            return format!(
                "On the host, run {sudo}modprobe i2c-dev and give the container the /dev/i2c-* \
                 devices (--device /dev/i2c-N)"
            );
        }
        match self.distro {
            Distro::NixOs => format!(
                "Set hardware.i2c.enable = true; in /etc/nixos/configuration.nix, then run \
                 {sudo}nixos-rebuild switch"
            ),
            Distro::Alpine => {
                format!("{sudo}modprobe i2c-dev && echo i2c-dev | {sudo}tee -a /etc/modules")
            }
            _ => format!(
                "{sudo}modprobe i2c-dev && echo i2c-dev | {sudo}tee /etc/modules-load.d/i2c-dev.conf"
            ),
        }
    }

    fn grant_i2c(self) -> String {
        let sudo = self.sudo();
        if self.container {
            return String::from(
                "Start the container with the bus and its group: --device /dev/i2c-N \
                 --group-add $(stat -c %g /dev/i2c-N)",
            );
        }
        if self.root {
            return String::from(
                "root was refused: look for an SELinux or AppArmor denial with dmesg",
            );
        }
        let members = match self.distro {
            Distro::NixOs => {
                return format!(
                    "Set hardware.i2c.enable = true; and add \"i2c\" to \
                     users.users.<you>.extraGroups, run {sudo}nixos-rebuild switch and log in again"
                )
            }
            // busybox has neither groupadd nor usermod.
            Distro::Alpine => {
                format!("{{ {sudo}addgroup -S i2c 2>/dev/null; {sudo}addgroup \"$USER\" i2c; }}")
            }
            _ => format!("{sudo}groupadd -f --system i2c && {sudo}usermod -aG i2c \"$USER\""),
        };
        format!(
            "{members} && {I2C_RULE} | {sudo}tee /etc/udev/rules.d/45-sunreactor-i2c.rules && \
             {}  # then log out and back in",
            self.reload_udev()
        )
    }

    fn grant_backlight(self) -> String {
        let sudo = self.sudo();
        if self.container {
            return String::from(
                "Run SunReactor on the host: a container cannot be given the panel's backlight",
            );
        }
        let member = match self.distro {
            Distro::NixOs => {
                return format!(
                    "Add \"video\" to users.users.<you>.extraGroups and set \
                     services.udev.packages = [ pkgs.brightnessctl ];, run \
                     {sudo}nixos-rebuild switch and log in again"
                )
            }
            Distro::Alpine => format!("{sudo}addgroup \"$USER\" video"),
            _ => format!("{sudo}usermod -aG video \"$USER\""),
        };
        format!(
            "{member} && {BACKLIGHT_RULE} | {sudo}tee /etc/udev/rules.d/45-sunreactor-backlight.rules \
             && {sudo}udevadm trigger --subsystem-match=backlight --action=add  # then log out and back in"
        )
    }

    /// The command or step that fixes `code` here, if there is one.
    #[must_use]
    pub fn fix_command(self, code: ProblemCode) -> Option<String> {
        // Whether the package manager can bring ddcutil and its udev rule.
        let installable = self.distro.install_ddcutil().is_some() && !self.container;
        match code {
            ProblemCode::DdcutilMissing => Some(if installable && !self.ddcutil_rules {
                format!("{} && {}", self.install_ddcutil(), self.reload_udev())
            } else {
                self.install_ddcutil()
            }),
            // Once ddcutil is there, installing it again changes nothing.
            ProblemCode::I2cPermissionDenied => Some(
                if installable && !self.root && !self.ddcutil_installed && !self.ddcutil_rules {
                    format!("{} && {}", self.install_ddcutil(), self.reload_udev())
                } else {
                    self.grant_i2c()
                },
            ),
            ProblemCode::I2cDevMissing => Some(self.load_i2c_dev()),
            ProblemCode::BacklightNotWritable => Some(self.grant_backlight()),
            ProblemCode::DisplayNotFound => Some(String::from("sunreactorctl discover")),
            ProblemCode::WriteFailed => Some(String::from("sunreactorctl doctor")),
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
        fix: System::detect().fix_command(code),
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
            ("ID=void\n", Distro::Void),
            ("ID=alpine\n", Distro::Alpine),
            ("ID=gentoo\n", Distro::Gentoo),
            ("ID=nixos\n", Distro::NixOs),
            ("ID=slackware\n", Distro::Other),
        ] {
            assert_eq!(Distro::from_os_release(content), distro, "{content}");
        }
    }

    const PLAIN: System = System {
        distro: Distro::Arch,
        systemd: true,
        root: false,
        container: false,
        doas: false,
        ddcutil_installed: false,
        ddcutil_rules: false,
    };

    const DISTROS: [Distro; 9] = [
        Distro::OpenSuse,
        Distro::Arch,
        Distro::Fedora,
        Distro::Debian,
        Distro::Void,
        Distro::Alpine,
        Distro::Gentoo,
        Distro::NixOs,
        Distro::Other,
    ];

    #[test]
    fn every_distro_installs_with_its_own_package_manager() {
        for (distro, word) in [
            (
                Distro::OpenSuse,
                "zypper install ddcutil ddcutil-i2c-udev-rules",
            ),
            (Distro::Arch, "pacman -S --needed ddcutil"),
            (Distro::Fedora, "dnf install ddcutil"),
            (Distro::Debian, "apt install ddcutil"),
            (Distro::Void, "xbps-install -S ddcutil"),
            (Distro::Alpine, "apk add ddcutil"),
            (Distro::Gentoo, "emerge app-misc/ddcutil"),
            (Distro::NixOs, "environment.systemPackages"),
            (Distro::Other, "your package manager"),
        ] {
            let fix = System { distro, ..PLAIN }
                .fix_command(ProblemCode::DdcutilMissing)
                .expect("fix");
            assert!(fix.contains(word), "{distro:?}: {fix}");
        }
    }

    #[test]
    fn fixes_fit_who_runs_them_and_where() {
        for distro in DISTROS {
            for code in [
                ProblemCode::DdcutilMissing,
                ProblemCode::I2cPermissionDenied,
                ProblemCode::I2cDevMissing,
                ProblemCode::BacklightNotWritable,
            ] {
                let base = System { distro, ..PLAIN };
                let fix = |system: System| system.fix_command(code).expect("a fix");
                let as_root = fix(System { root: true, ..base });
                assert!(!as_root.contains("sudo "), "{distro:?} {code:?}: {as_root}");
                assert!(!as_root.contains("usermod -aG i2c"), "{as_root}");
                let doas = fix(System { doas: true, ..base });
                assert!(!doas.contains("sudo "), "{distro:?} {code:?}: {doas}");
                let inside = fix(System {
                    container: true,
                    ..base
                });
                if code != ProblemCode::DdcutilMissing {
                    assert!(
                        inside.contains("container"),
                        "{distro:?} {code:?}: {inside}"
                    );
                    assert!(!inside.contains("usermod"), "{inside}");
                }
            }
        }
    }

    #[test]
    fn a_refused_bus_is_fixed_by_the_group_once_ddcutil_is_there() {
        let denied = |system: System| {
            system
                .fix_command(ProblemCode::I2cPermissionDenied)
                .expect("fix")
        };
        assert!(denied(PLAIN).starts_with("sudo pacman -S --needed ddcutil && "));
        for system in [
            System {
                ddcutil_installed: true,
                ..PLAIN
            },
            System {
                ddcutil_rules: true,
                ..PLAIN
            },
        ] {
            let fix = denied(system);
            assert!(
                fix.starts_with("sudo groupadd -f --system i2c && sudo usermod -aG i2c"),
                "{fix}"
            );
            assert!(
                fix.contains("45-sunreactor-i2c.rules") && fix.contains("log out"),
                "{fix}"
            );
        }
        let alpine = denied(System {
            distro: Distro::Alpine,
            ddcutil_installed: true,
            ..PLAIN
        });
        assert!(
            alpine.contains("addgroup \"$USER\" i2c") && !alpine.contains("usermod"),
            "{alpine}"
        );
    }

    #[test]
    fn a_missing_module_is_loaded_and_kept_for_the_next_boot() {
        let load = |distro| {
            System { distro, ..PLAIN }
                .fix_command(ProblemCode::I2cDevMissing)
                .expect("fix")
        };
        assert!(load(Distro::Void).contains("/etc/modules-load.d/"));
        assert!(load(Distro::Alpine).ends_with("tee -a /etc/modules"));
        assert!(load(Distro::NixOs).contains("hardware.i2c.enable"));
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
