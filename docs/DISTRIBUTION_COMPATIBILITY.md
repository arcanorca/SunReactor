# SunReactor Linux Distribution & Compatibility Specification

**Last updated:** December 24, 2026
**Status:** Linux build and installer contract, with the evidence for each claim

---

## 1. Support Envelope & Architecture

SunReactor targets modern Linux operating environments adhering to the XDG Base Directory Standard, Linux kernel DRM/KMS uevents, and standard hardware control backends. Service integration selects systemd when its user manager is usable and otherwise follows the fallback paths documented below:

```text
Target Environment:
  Architecture:         x86_64 and aarch64 (release build and smoke-test targets)
  C Library:            GNU C Library (per-artifact GLIBC baseline) or static musl
  Init / Supervisor:    systemd user session (`systemd --user`, no linger required),
                        XDG autostart fallback, or a documented OpenRC/runit example
  Runtime Directory:    XDG_RUNTIME_DIR (/run/user/$UID)
  Display Recovery:     Linux DRM / KMS uevents via AF_NETLINK (unprivileged)
  Session Power:        systemd-logind via D-Bus (`org.freedesktop.login1`)
  External Monitors:    DDC/CI via ddcutil (1.2.2 legacy profile; 2.2.x exercised most)
  Internal Backlights:  logind `SetBrightness` (systemd >= 243 or elogind), else sysfs;
                        brightnessctl (>= 0.5.1) is optional, the last fallback
```

## 2. Evidence

Containers have no monitors, no logind seat and usually no user systemd. A container result says that files install and code loads, nothing about brightness control.

### Real hardware

| Date | System | What was checked |
| :--- | :--- | :--- |
| September 2026 | CachyOS, KDE Plasma 6 Wayland, two external monitors, ddcutil 2.2.7 | DDC/CI brightness, DRM hotplug recovery, systemd user service, TUI |
| December 23, 2026 | Same machine, ddcutil 3.0.2 | `sunreactorctl discover` only (read-only): both monitors found |
| December 2026 | Arch with KDE Plasma, a laptop panel, GNOME | Used by the maintainer; versions and individual checks were not recorded |

Distributions not listed here have not been tested with a real display. ddcutil 3.0.2 has not been tested for brightness writes.

### Prebuilt Plasma widget (containers, December 23, 2026, x86_64)

No compiler installed, unprivileged user, the archive installed by `sunreactorctl setup`, then `org.sunreactor.plasma` imported offscreen and `SunReactorClient` created.

| Distribution | Qt | glibc | ddcutil in the distribution | Result |
| :--- | :---: | :---: | :---: | :--- |
| Debian 13 | 6.8.2 | 2.41 | 2.2.0 | loads |
| Ubuntu 26.04 | 6.10.2 | 2.43 | 2.2.5 | loads |
| Fedora 43 | 6.10.3 | 2.42 | 2.2.1 | loads |
| openSUSE Tumbleweed | 6.12.1 | 2.44 | 3.0.2 | loads |
| Arch Linux | 6.12.1 | 2.44 | 3.0.2 | loads |

"Loads" is the plugin only; the plasmoid in a real `plasmashell` is covered in [DESKTOPS.md](DESKTOPS.md#tested-in-containers). The aarch64 archive is built and load-tested only by the release workflow, which has not run yet.

### Install, update and uninstall (containers, December 24, 2026, x86_64)

`tests/distros/run.sh install` as a clean user, without systemd (XDG autostart path): `install.sh` with the release download served locally, daemon and `status`, `doctor`, every fix command they print, uninstall, update from v0.14.3 with the daemon running, uninstall. No compiler or Qt development package is needed.

| Distribution | ddcutil installed by the printed command | Result |
| :--- | :---: | :---: |
| openSUSE Tumbleweed | 3.0.2 | pass |
| Fedora 43 | 2.2.1 | pass |
| Debian 13 | 2.2.0 | pass |
| Ubuntu 24.04 | 1.4.1 | pass |
| Ubuntu 26.04 | 2.2.5 | pass |
| Arch Linux | 3.0.2 | pass |
| Alpine 3.25 (musl) | 3.0.2 | pass |
| Void (glibc) | 3.0.2 | pass |
| Devuan 6 | 2.2.0 | pass |

`modprobe` and `udevadm` steps cannot run in a container and are not verified. The systemd user unit path is not covered by this matrix.

### Daemon, CLI and installer (CI containers)

CI runs the installer test suite and a dry run on Ubuntu 22.04 and 24.04, Fedora (latest), openSUSE Tumbleweed, Alpine and Arch, and runs the release binaries' `--help` on Ubuntu 22.04, 24.04 and 26.04, Debian 13, Fedora 43 and 44, Tumbleweed and Arch.

### Not covered

* **Non-systemd Linux (Alpine, Void, Devuan, Gentoo/OpenRC):** XDG autostart, or the examples in `contrib/openrc/` and `contrib/runit/`. The examples are untested; nothing here is tested on hardware.
* **musl:** static daemon and CLI. No prebuilt widget.
* **Derivatives (Mint, Pop!_OS, Nobara) and immutable desktops:** not tested. DDC access still needs `i2c-dev` and a `uaccess` rule or the `i2c` group on the host.
* **WSL:** unsupported, it exposes no display I2C buses.

---

## 3. Installer Service Fallbacks

The installer probes `systemctl --user show-environment`. A successful probe selects the systemd user unit, enables it, starts (or restarts) it, and verifies IPC readiness. When the probe fails or `systemctl` is absent, the binaries and unit template are still installed and the installer writes `~/.config/autostart/sunreactord.desktop` with `Exec=<home>/.local/bin/sunreactord`, `X-GNOME-Autostart-enabled=true`, and `NoDisplay=true`; it prints the command to start the daemon immediately. `--uninstall` removes this entry as well as the systemd unit.

For sessions managed by another supervisor, `contrib/openrc/sunreactord` and `contrib/runit/sunreactord/run` are user-level examples. They are deliberately examples rather than claims of distro-specific service integration; copy them into the host's user service directory and adjust paths or environment as needed.

## 4. Desktop & Session Matrix

SunReactor's core display lifecycle engine and daemon loop are desktop-environment agnostic. They do not depend on KDE, GNOME, or any specific display manager.

Which idle, lock and display-power signals reach SunReactor on each desktop was measured in containers: [DESKTOPS.md](DESKTOPS.md#tested-in-containers). Only KDE Plasma on Wayland has been used with real displays.

**Desktop Independence Invariant:**
- The daemon does NOT require `WAYLAND_DISPLAY` or `DISPLAY` to start, listen on IPC, or automate display brightness.
- If Wayland idle protocols (`ext-idle-notify-v1`) are absent or rejected by the compositor, SunReactor logs a diagnostic note and continues operating normal scheduled solar policy and DRM event recovery.

---

## 5. Release Artifact & ABI Contract

### Selected GNU/Linux Release Artifact

Release CI builds four Linux targets: x86_64 and aarch64 with GNU libc, plus x86_64 and aarch64 with musl. GNU artifacts are built on Ubuntu 22.04 runners; each package records the highest required GLIBC version in `ABI-METADATA`. Musl artifacts must have no ELF interpreter and no dynamic shared-library dependencies.

```text
Asset names:                sunreactor-<version>-linux-<x86_64|aarch64>-<gnu|musl>.tar.gz
Archive members:            sunreactord, sunreactorctl, sunreactord.service, LICENSE, README.md
Archive checksum:           SHA256SUMS entry named exactly as the archive
ABI metadata checksum:      SHA256SUMS entry named ABI-METADATA
Version gate:               both binaries must report the Cargo/tag version
GNU gate:                    dynamic ELF with recorded GLIBC requirements
Musl gate:                   static ELF with no interpreter or NEEDED entries
```

`scripts/release.sh` creates the archive only after checking the Cargo version, both executable version strings, ELF ABI, and archive contents. The installer uses the tag for the GitHub download URL, removes its optional `v` prefix for the asset filename, verifies the matching checksum entries, and checks both binary versions before installation.

### Prebuilt Plasma Widget

```text
Asset names:     sunreactor-widget-<version>-linux-<x86_64|aarch64>.tar.gz
Archive members: package/ (the plasmoid), qml/org/sunreactor/plasma/ (the plugin)
ABI metadata:    <asset> <minimum glibc> <minimum Qt>
Build:           scripts/build-widget.sh in a Debian 13 container (Qt 6.8)
```

The plugin links only public Qt modules, so one build loads on every Qt from 6.8 up. The build fails if a `Qt_6_PRIVATE_API` symbol appears. The x86_64 build of December 23, 2026 needs Qt 6.8, glibc 2.14 and GLIBCXX 3.4. `scripts/test-prebuilt-widget.sh` loads it on a clean distribution. The archive is listed in `SHA256SUMS` and covered by the build attestation.

`sunreactorctl setup` uses it when the architecture matches, the installed Qt (read from `libQt6Core.so.6.*`, else `qtpaths6`) is new enough and every library resolves. Otherwise it builds from source. A checksum mismatch installs nothing.

### Release Runtime Matrix

The release workflow smoke-tests each target's exact packaged binaries with `--version` and `--help`. GNU release archives are also tested against the following distributions:
- **Ubuntu 22.04 LTS** (glibc 2.35)
- **Ubuntu 24.04 LTS** (glibc 2.39)
- **Ubuntu 26.04 LTS** (glibc 2.43)
- **Debian 13 (Trixie)** (glibc 2.41)
- **Fedora 43** (glibc 2.42)
- **Fedora 44** (glibc 2.43)
- **openSUSE Tumbleweed** (glibc 2.44)
- **Arch Linux / CachyOS** (glibc 2.44)

---

## 6. ddcutil Compatibility & Fallback Semantics

SunReactor executes `ddcutil` with explicit, bounded argument forms:

1. **Display Discovery:** `ddcutil [--noconfig] [--terse | --brief] detect`
2. **Capability Probe:** `ddcutil [--noconfig] --display <N> capabilities`
3. **Brightness Readback:** `ddcutil [--noconfig] [--terse | --brief] [--bus <B> | --sn <S> | --model <M>] getvcp 10`
4. **Brightness Apply:** `ddcutil [--noconfig] [--noverify] [--bus <B> | --sn <S> | --model <M>] setvcp 10 <val>`

### Access to `/dev/i2c-*`

ddcutil ships a udev `uaccess` rule and an `i2c-dev` autoload file. openSUSE splits them into `ddcutil-i2c-udev-rules`, which `ddcutil` only recommends. With the rule the logged-in user has access without joining the `i2c` group; the installer tests real access, not the group.

### Version Landscape & Policy

| Distribution | Default Package | `--noconfig` Support | Invocation Mode |
| :--- | :---: | :---: | :--- |
| **Ubuntu 22.04 LTS** | 1.2.2 | No | `--brief`; unsupported flags are omitted |
| **Ubuntu 24.04 LTS** | 1.4.1 | No (unrecognized option) | Auto-detected legacy fallback (without `--noconfig`) |
| **Ubuntu 26.04 LTS** | 2.2.5 | Yes | Preferred invocation (with `--noconfig`) |
| **Debian 13** | 2.2.0 | Yes | Preferred invocation (with `--noconfig`) |
| **Fedora 43 / 44** | 2.2.1 | Yes | Preferred invocation (with `--noconfig`) |
| **openSUSE Tumbleweed**| 3.0.2 | not verified | see section 2 |
| **Arch Linux** | 3.0.2 | not verified | see section 2 |

### Strict Fallback Invariant

Argument adaptation runs only after ddcutil explicitly reports an unsupported option; the client probes its version/help profile and retries with advertised flags. Real hardware/system errors (such as `Permission denied`, `No /dev/i2c devices exist`, `Device or resource busy`, or `Unsupported VCP code`) **never** trigger compatibility retries and are returned immediately to the caller.

---

## 7. systemd Version Baseline

All directives in `contrib/systemd/sunreactord.service` are supported by **systemd >= 244** (released November 2019):
- Sandboxing (`NoNewPrivileges`, `PrivateTmp`, `ProtectKernelLogs`, `MemoryDenyWriteExecute`, `RestrictNamespaces`, `SystemCallArchitectures=native`)
- Process isolation (`UMask=0077`, `WorkingDirectory=%h`)
- Lifecycle (`Restart=on-failure`, `TimeoutStopSec=20s`, `StartLimitIntervalSec=300`)

The distributions above, from Ubuntu 22.04 (systemd 249) on, are within this baseline.
