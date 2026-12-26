//! Why a display cannot be driven: one classification and one set of fix
//! commands shared by discovery, the daemon's status, doctor and the TUI.

use std::ffi::OsStr;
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
    // Image-based systems: the package managers above do not work there.
    FedoraAtomic,
    Bazzite,
    Aeon,
    MicroOs,
    SteamOs,
    Other,
}

impl Distro {
    /// `ID` first, then each `ID_LIKE` entry.
    #[must_use]
    pub fn from_os_release(content: &str) -> Self {
        let field = |wanted: &str| {
            content.lines().find_map(|line| {
                let (key, value) = line.split_once('=')?;
                (key.trim() == wanted).then(|| value.trim().trim_matches(['"', '\'']))
            })
        };
        // Derivatives name their parent in `ID_LIKE`, whose commands cannot
        // work on an image.
        let variant = field("VARIANT_ID").unwrap_or_default();
        match field("ID") {
            Some("bazzite") => return Self::Bazzite,
            Some("steamos") => return Self::SteamOs,
            Some("opensuse-aeon") => return Self::Aeon,
            Some("opensuse-microos" | "opensuse-kalpa") => return Self::MicroOs,
            _ => {}
        }
        let atomic = field("OSTREE_VERSION").is_some()
            || matches!(
                variant,
                "silverblue" | "kinoite" | "sway-atomic" | "cosmic-atomic"
            );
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
            .map_or(Self::Other, |family| match family {
                Self::Fedora if atomic => Self::FedoraAtomic,
                family => family,
            })
    }

    /// Whether packages are layered with rpm-ostree.
    fn is_ostree(self) -> bool {
        matches!(self, Self::FedoraAtomic | Self::Bazzite)
    }

    /// The page of an image-based system for which no install command is known.
    fn image_page(self) -> Option<&'static str> {
        match self {
            Self::Aeon => Some("https://aeondesktop.github.io/"),
            Self::MicroOs => Some("https://microos.opensuse.org/"),
            Self::SteamOs => Some("https://store.steampowered.com/steamos"),
            _ => None,
        }
    }

    /// The family whose package manager `path` holds.
    fn from_programs(path: &OsStr) -> Self {
        [
            ("pacman", Self::Arch),
            ("apt-get", Self::Debian),
            ("dnf", Self::Fedora),
            ("zypper", Self::OpenSuse),
            ("xbps-install", Self::Void),
            ("apk", Self::Alpine),
            ("emerge", Self::Gentoo),
            ("nix", Self::NixOs),
        ]
        .into_iter()
        .find(|(program, _)| std::env::split_paths(path).any(|dir| dir.join(program).is_file()))
        .map_or(Self::Other, |(_, distro)| distro)
    }

    #[cfg(target_os = "linux")]
    /// The package command that installs what the Plasma widget is built with,
    /// without the root helper.
    fn install_widget_build(self) -> Option<&'static str> {
        match self {
            Self::Arch => Some(
                "pacman -S --needed base-devel cmake extra-cmake-modules gettext qt6-base \
                 qt6-declarative ki18n",
            ),
            Self::Debian => Some(
                "apt install cmake extra-cmake-modules g++ gettext make qt6-base-dev \
                 qt6-declarative-dev libkf6i18n-dev",
            ),
            Self::Fedora => Some(
                "dnf install cmake extra-cmake-modules gcc-c++ gettext make qt6-qtbase-devel \
                 qt6-qtdeclarative-devel kf6-ki18n-devel",
            ),
            Self::OpenSuse => Some(
                "zypper install cmake kf6-extra-cmake-modules gcc-c++ gettext-tools make \
                 qt6-core-devel qt6-gui-devel qt6-network-devel qt6-qml-devel qt6-quick-devel kf6-ki18n-devel",
            ),
            _ => None,
        }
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
            // Not chained with other commands: see `System::install_ddcutil`.
            Self::NixOs
            | Self::FedoraAtomic
            | Self::Bazzite
            | Self::Aeon
            | Self::MicroOs
            | Self::SteamOs
            | Self::Other => None,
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
    /// `udevadm` is there; Alpine starts out with mdev instead.
    pub udev: bool,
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
        Self::detect_in(
            Path::new("/"),
            &std::env::var_os("PATH").unwrap_or_default(),
            std::env::var_os("container").is_some(),
            root,
        )
    }

    /// What the filesystem under `top` says.
    pub(crate) fn detect_in(top: &Path, path: &OsStr, container_env: bool, root: bool) -> Self {
        let exists = |names: &[&str]| names.iter().any(|name| top.join(name).exists());
        let ddcutil_rules = [
            "usr/lib/udev/rules.d",
            "lib/udev/rules.d",
            "etc/udev/rules.d",
        ]
        .iter()
        .filter_map(|dir| fs::read_dir(top.join(dir)).ok())
        .flatten()
        .flatten()
        .any(|entry| entry.file_name().to_string_lossy().contains("ddcutil-i2c"));
        let mut distro = fs::read_to_string(top.join("etc/os-release"))
            .or_else(|_| fs::read_to_string(top.join("usr/lib/os-release")))
            .map_or(Distro::Other, |content| Distro::from_os_release(&content));
        if distro == Distro::Fedora && exists(&["run/ostree-booted"]) {
            distro = Distro::FedoraAtomic;
        }
        // A derivative nobody listed still says what its package manager is.
        if distro == Distro::Other {
            distro = Distro::from_programs(path);
        }
        Self {
            distro,
            systemd: exists(&["run/systemd/system"]),
            root,
            container: container_env || exists(&[".dockerenv", "run/.containerenv"]),
            doas: exists(&["usr/bin/doas", "bin/doas"]) && !exists(&["usr/bin/sudo", "bin/sudo"]),
            ddcutil_installed: std::env::split_paths(path).any(|dir| dir.join("ddcutil").is_file()),
            ddcutil_rules,
            udev: exists(&[
                "usr/bin/udevadm",
                "usr/sbin/udevadm",
                "bin/udevadm",
                "sbin/udevadm",
            ]),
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
        } else if self.distro.is_ostree() {
            // Fedora Atomic Desktops docs (content of 2026-01-14) and
            // docs.bazzite.gg "rpm-ostree" (2026-12-08).
            format!("{sudo}rpm-ostree install ddcutil  # then reboot")
        } else if let Some(page) = self.distro.image_page() {
            format!("ddcutil has to come with the system image here; see {page}")
        } else if self.distro == Distro::NixOs {
            format!(
                "Add ddcutil to environment.systemPackages and set hardware.i2c.enable = true; \
                 in /etc/nixos/configuration.nix, then run {sudo}nixos-rebuild switch"
            )
        } else {
            String::from("Install ddcutil with your package manager")
        }
    }

    #[cfg(target_os = "linux")]
    /// The command that installs what building the widget needs, where known.
    pub(crate) fn widget_build_command(self) -> Option<String> {
        let install = self.distro.install_widget_build()?;
        Some(format!("{}{install}", self.sudo()))
    }

    /// What has to come before anything that writes or reloads udev rules.
    pub(crate) fn udev_first(self) -> String {
        if self.distro == Distro::Alpine && !self.udev {
            format!("{}setup-devd udev && ", self.sudo())
        } else {
            String::new()
        }
    }

    pub(crate) fn reload_udev(self) -> String {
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

    /// On rpm-ostree a system group may live only in `/usr/lib/group`, where
    /// `usermod` cannot add to it (Fedora Atomic Desktops troubleshooting,
    /// content of 2025-10-02).
    fn copy_group(self, group: &str) -> String {
        if self.distro.is_ostree() {
            format!(
                "{{ grep -q '^{group}:' /etc/group || grep '^{group}:' /usr/lib/group | {}tee -a /etc/group; }} && ",
                self.sudo()
            )
        } else {
            String::new()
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
            _ => format!(
                "{sudo}groupadd -f --system i2c && {}{sudo}usermod -aG i2c \"$USER\"",
                self.copy_group("i2c")
            ),
        };
        format!(
            "{}{members} && {sudo}mkdir -p /etc/udev/rules.d && {I2C_RULE} | {sudo}tee /etc/udev/rules.d/45-sunreactor-i2c.rules && \
             {}  # then log out and back in",
            self.udev_first(),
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
            _ => format!(
                "{}{sudo}usermod -aG video \"$USER\"",
                self.copy_group("video")
            ),
        };
        format!(
            "{}{member} && {sudo}mkdir -p /etc/udev/rules.d && {BACKLIGHT_RULE} | {sudo}tee /etc/udev/rules.d/45-sunreactor-backlight.rules \
             && {sudo}udevadm trigger --subsystem-match=backlight --action=add  # then log out and back in",
            self.udev_first()
        )
    }

    /// The command or step that starts a daemon that is not answering.
    #[must_use]
    pub fn start_daemon_command(self) -> &'static str {
        if self.systemd {
            "systemctl --user enable --now sunreactord.service"
        } else {
            "Run `sunreactord &` (the installer also adds a login autostart entry)"
        }
    }

    /// The command or step that fixes `code` here, if there is one.
    #[must_use]
    pub fn fix_command(self, code: ProblemCode) -> Option<String> {
        // Whether the package manager can bring ddcutil and its udev rule.
        let installable = self.distro.install_ddcutil().is_some() && !self.container;
        match code {
            ProblemCode::DdcutilMissing => Some(if installable && !self.ddcutil_rules {
                format!(
                    "{} && {}{}",
                    self.install_ddcutil(),
                    self.udev_first(),
                    self.reload_udev()
                )
            } else {
                self.install_ddcutil()
            }),
            // Once ddcutil is there, installing it again changes nothing.
            ProblemCode::I2cPermissionDenied => Some(
                if installable && !self.root && !self.ddcutil_installed && !self.ddcutil_rules {
                    format!(
                        "{} && {}{}",
                        self.install_ddcutil(),
                        self.udev_first(),
                        self.reload_udev()
                    )
                } else {
                    self.grant_i2c()
                },
            ),
            ProblemCode::I2cDevMissing => Some(self.load_i2c_dev()),
            ProblemCode::BacklightNotWritable => Some(self.grant_backlight()),
            ProblemCode::DisplayNotFound | ProblemCode::DisplayAmbiguous => {
                Some(String::from("sunreactorctl discover"))
            }
            ProblemCode::ConfigInvalid => Some(String::from("sunreactorctl reload-config")),
            ProblemCode::WriteFailed => Some(String::from("sunreactorctl doctor")),
            ProblemCode::DdcNotResponding
            | ProblemCode::DdcTimeout
            | ProblemCode::DisplayOff
            | ProblemCode::DisplayNotAnswering
            | ProblemCode::DisplayWaking
            | ProblemCode::BusSelectorOnly
            | ProblemCode::DuplicateDisplay
            | ProblemCode::Contested
            | ProblemCode::ReadbackStale
            | ProblemCode::Unknown => None,
            ProblemCode::PhysicalMonitorAmbiguous => Some(String::from(
                "Switch Windows Display Settings from Duplicate to Extend these displays",
            )),
        }
    }
}

/// Doctor findings that only follow from another one: the cause, then what
/// follows from it. Where several causes are present, the first one counts.
const FOLLOWS_FROM: &[(&str, &[&str])] = &[
    (
        "SR-I2C-SESSION-STALE",
        &["SR-DDCUTIL-DENIED", "SR-DDCUTIL-WARN", "SR-NO-DISPLAY"],
    ),
    (
        "SR-I2C-PERMISSION-DENIED",
        &["SR-DDCUTIL-DENIED", "SR-DDCUTIL-WARN", "SR-NO-DISPLAY"],
    ),
    ("SR-BACKLIGHT-SESSION-STALE", &["SR-NO-DISPLAY"]),
    ("SR-BACKLIGHT-PERMISSION-DENIED", &["SR-NO-DISPLAY"]),
    ("SR-I2C-DEV-MISSING", &["SR-DDCUTIL-WARN", "SR-NO-DISPLAY"]),
    ("SR-DDCUTIL-UNAVAILABLE", &["SR-NO-DISPLAY"]),
    (
        "SR-DDC-NOT-ANSWERING",
        &["SR-DDC-CI-UNAVAILABLE", "SR-NO-DISPLAY"],
    ),
    ("SR-DAEMON-EXEC-MISSING", &["SR-IPC-ERR"]),
    ("SR-DAEMON-EXEC-ERR", &["SR-IPC-ERR"]),
];

/// One cause, one fix: a finding that follows from another one, or repeats its
/// fix, points at it instead.
pub(crate) fn one_fix_per_cause(checks: &mut [crate::doctor::CheckResult]) {
    let present: Vec<String> = checks.iter().map(|check| check.code.clone()).collect();
    let mut offered: Vec<(String, String)> = Vec::new();
    for check in checks {
        let Some(fix) = &check.fix else { continue };
        let cause = FOLLOWS_FROM
            .iter()
            .find(|(cause, follows)| {
                follows.contains(&check.code.as_str()) && present.iter().any(|code| code == cause)
            })
            .map(|(cause, _)| String::from(*cause))
            .or_else(|| {
                offered
                    .iter()
                    .find(|(_, earlier)| earlier == fix)
                    .map(|(code, _)| code.clone())
            });
        match cause {
            Some(cause) => check.fix = Some(format!("See {cause}")),
            None => offered.push((check.code.clone(), fix.clone())),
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
            ProblemCode::ConfigInvalid => "config.toml is invalid.",
            ProblemCode::DisplayOff => "The display is off.",
            ProblemCode::DisplayNotAnswering => "Waiting for the display.",
            ProblemCode::DisplayWaking => "The display is waking.",
            ProblemCode::PhysicalMonitorAmbiguous => {
                "Mirrored displays share one desktop output; brightness control stays off to avoid writing the wrong screen."
            }
            ProblemCode::DisplayAmbiguous => {
                "Two displays match this entry. Name its connector in config.toml, then reload."
            }
            ProblemCode::BusSelectorOnly => {
                "This entry names only an I2C bus, which another monitor can take over. Name its model or serial in config.toml, then reload."
            }
            ProblemCode::DuplicateDisplay => {
                "Same panel as another entry, which drives it. Disable this entry in config.toml."
            }
            ProblemCode::Contested => {
                "Another program keeps changing this display. Stop it, or set a value here."
            }
            ProblemCode::ReadbackStale => {
                "This display reports an old brightness, so it is written unchecked. Switch it off and on again."
            }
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

/// A display that is switched off or unplugged. That is ordinary life: no
/// fault, nothing to run.
#[must_use]
pub fn absent() -> DisplayProblem {
    DisplayProblem {
        code: ProblemCode::DisplayOff,
        message: String::from(
            "Off or not connected. Settings are kept; it continues when it is back.",
        ),
        fix: None,
    }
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
    } else if ddc
        && (text.contains("ambiguous physical mapping") || text.contains("physical monitors (>1)"))
    {
        ProblemCode::PhysicalMonitorAmbiguous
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

    #[test]
    fn the_daemon_is_started_the_way_this_system_starts_things() {
        assert!(PLAIN.start_daemon_command().starts_with("systemctl --user"));
        let other = System {
            systemd: false,
            ..PLAIN
        };
        assert!(other.start_daemon_command().contains("sunreactord &"));
    }

    const PLAIN: System = System {
        distro: Distro::Arch,
        systemd: true,
        root: false,
        container: false,
        doas: false,
        ddcutil_installed: false,
        ddcutil_rules: false,
        udev: true,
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
        assert!(!alpine.contains("setup-devd"), "{alpine}");
        // An mdev system has neither udevadm nor a rules directory yet.
        for code in [
            ProblemCode::I2cPermissionDenied,
            ProblemCode::DdcutilMissing,
            ProblemCode::BacklightNotWritable,
        ] {
            let fix = System {
                distro: Distro::Alpine,
                udev: false,
                ..PLAIN
            }
            .fix_command(code)
            .expect("fix");
            let setup = fix.find("sudo setup-devd udev && ").expect("udev first");
            assert!(setup < fix.find("udevadm").expect("reload"), "{fix}");
        }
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
    fn the_system_is_read_from_what_is_on_disk() {
        let top = tempfile::tempdir().expect("tempdir");
        let detect = |container, root| {
            let path = top.path().join("bin");
            System::detect_in(top.path(), path.as_os_str(), container, root)
        };
        let bare = detect(false, false);
        assert_eq!(
            bare,
            System {
                distro: Distro::Other,
                systemd: false,
                root: false,
                container: false,
                doas: false,
                ddcutil_installed: false,
                ddcutil_rules: false,
                udev: false,
            }
        );
        assert!(detect(true, true).container && detect(true, true).root);

        for dir in [
            "usr/lib/udev/rules.d",
            "usr/bin",
            "bin",
            "run/systemd/system",
        ] {
            fs::create_dir_all(top.path().join(dir)).expect("dir");
        }
        for (file, content) in [
            ("usr/lib/os-release", "ID=void\n"),
            ("usr/lib/udev/rules.d/60-ddcutil-i2c.rules", ""),
            ("usr/bin/doas", ""),
            ("bin/ddcutil", ""),
            (".dockerenv", ""),
        ] {
            fs::write(top.path().join(file), content).expect("file");
        }
        let full = detect(false, false);
        assert_eq!(full.distro, Distro::Void);
        assert!(full.systemd && full.container && full.doas);
        assert!(full.ddcutil_installed && full.ddcutil_rules);
        fs::write(top.path().join("usr/bin/sudo"), "").expect("sudo");
        assert!(
            !detect(false, false).doas,
            "sudo is preferred where both are"
        );
        fs::remove_file(top.path().join(".dockerenv")).expect("leave");
        fs::write(top.path().join("run/.containerenv"), "").expect("podman");
        assert!(detect(false, false).container);
    }

    #[test]
    fn nixos_and_alpine_are_told_their_own_way() {
        let fix = |distro, code| System { distro, ..PLAIN }.fix_command(code).expect("fix");
        let installed = System {
            distro: Distro::NixOs,
            ddcutil_installed: true,
            ..PLAIN
        };
        let denied = installed
            .fix_command(ProblemCode::I2cPermissionDenied)
            .expect("fix");
        assert!(denied.contains("hardware.i2c.enable"), "{denied}");
        assert!(!denied.contains("groupadd"), "{denied}");
        let panel = fix(Distro::NixOs, ProblemCode::BacklightNotWritable);
        assert!(
            panel.contains("extraGroups") && !panel.contains("usermod"),
            "{panel}"
        );
        let panel = fix(Distro::Alpine, ProblemCode::BacklightNotWritable);
        assert!(
            panel.starts_with("sudo addgroup \"$USER\" video &&"),
            "{panel}"
        );
    }

    #[test]
    fn root_and_containers_are_never_told_to_install_for_a_refused_bus() {
        for system in [
            System {
                root: true,
                ..PLAIN
            },
            System {
                container: true,
                ..PLAIN
            },
            System {
                distro: Distro::Other,
                ..PLAIN
            },
        ] {
            let fix = system
                .fix_command(ProblemCode::I2cPermissionDenied)
                .expect("fix");
            assert!(!fix.contains("ddcutil"), "{system:?}: {fix}");
        }
    }

    #[test]
    fn only_a_line_about_a_bus_names_a_bus_problem() {
        let unrelated = "Error = EACCES(13): /var/log/ddcutil.log\n";
        assert_eq!(classify_ddcutil_output(unrelated, false), None);
    }

    #[test]
    fn a_failed_write_is_named_after_its_cause() {
        let io = |message: &str| BackendError::Io {
            backend: BackendKind::Ddc,
            program: String::from("ddcutil"),
            message: message.to_owned(),
            attempts: 1,
        };
        let missing = BackendError::MissingProgram {
            backend: BackendKind::Ddc,
            program: String::from("ddcutil"),
            attempts: 1,
        };
        let timeout = BackendError::CommandTimeout {
            backend: BackendKind::Ddc,
            program: String::from("ddcutil"),
            after: std::time::Duration::from_secs(8),
            detail: String::new(),
            attempts: 1,
        };
        for (error, on_ddc, on_panel) in [
            (
                missing,
                ProblemCode::DdcutilMissing,
                ProblemCode::WriteFailed,
            ),
            (
                io("Permission denied"),
                ProblemCode::I2cPermissionDenied,
                ProblemCode::BacklightNotWritable,
            ),
            (
                io("Error = EACCES(13)"),
                ProblemCode::I2cPermissionDenied,
                ProblemCode::BacklightNotWritable,
            ),
            (timeout, ProblemCode::DdcTimeout, ProblemCode::WriteFailed),
            (
                io("Display not found"),
                ProblemCode::DisplayNotFound,
                ProblemCode::WriteFailed,
            ),
            (
                io("monitor not found"),
                ProblemCode::DisplayNotFound,
                ProblemCode::WriteFailed,
            ),
            (
                io("DDC communication failed"),
                ProblemCode::DdcNotResponding,
                ProblemCode::WriteFailed,
            ),
            (
                io("something else"),
                ProblemCode::WriteFailed,
                ProblemCode::WriteFailed,
            ),
        ] {
            assert_eq!(
                classify_write_error(BackendKind::Ddc, &error),
                on_ddc,
                "{error}"
            );
            assert_eq!(
                classify_write_error(BackendKind::Backlight, &error),
                on_panel,
                "{error}"
            );
        }
    }

    #[test]
    fn the_module_is_blamed_only_for_a_bus_that_is_not_there() {
        for half in [
            "i2c_dev is loaded\n",
            "/dev/i2c-3 does not exist. Error = ENOENT(2)\n",
        ] {
            assert_eq!(classify_ddcutil_output(half, false), None, "{half}");
        }
    }

    #[test]
    fn a_missing_ddcutil_brings_its_udev_rule_into_effect() {
        let fix = |system: System| {
            system
                .fix_command(ProblemCode::DdcutilMissing)
                .expect("fix")
        };
        assert!(fix(PLAIN).contains("udevadm"), "{}", fix(PLAIN));
        for system in [
            System {
                ddcutil_rules: true,
                ..PLAIN
            },
            System {
                container: true,
                ..PLAIN
            },
        ] {
            assert!(!fix(system).contains("udevadm"), "{}", fix(system));
        }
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
