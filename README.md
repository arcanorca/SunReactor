<div align="center">
  <img src="docs/images/banner.svg" alt="SunReactor Logo" width="95%">
  <br/>
  <a href="https://ratatui.rs"><img src="https://img.shields.io/badge/Built_with-Ratatui-000?logo=ratatui&logoColor=fff&labelColor=201a16&color=ffd970" alt="Built with Ratatui" /></a>
  <img src="https://img.shields.io/badge/Language-Rust_1.80+-orange?logo=rust&logoColor=white" alt="Rust" />
  <img src="https://img.shields.io/badge/Platform-Linux-blue" alt="Platform" />
  <img src="https://img.shields.io/badge/License-GPL--3.0--or--later-blue.svg" alt="License" />
</div>

<br/>

**SunReactor** is a background daemon that sets display brightness from the sun's elevation at your location. It runs as an unprivileged user service, written in Rust. Weather is an optional, bounded correction on top of the solar curve. It drives external monitors over DDC/CI and laptop panels through backlight devices, and it ships with a terminal UI, a CLI and a KDE Plasma 6 widget.

---

## // PREVIEW (TUI WORKSPACES & THEMES)

SunReactor features an immediate-style, terminal UI built with `ratatui` with built-in themes (and your own TOML themes), a daylight globe and live device status:

<div align="center">
  <img src="docs/images/SunReactor_1.png" alt="Monitors Workspace (Amber Theme)" width="48%" style="margin: 0.5%; border-radius: 8px;" />
  <img src="docs/images/SunReactor_2.png" alt="Automation & Light Cycle (Terminal Theme)" width="48%" style="margin: 0.5%; border-radius: 8px;" />
  <br/>
  <img src="docs/images/SunReactor_3.png" alt="Solar Location & Globe (Commodore 64 Theme)" width="31%" style="margin: 0.5%; border-radius: 8px;" />
  <img src="docs/images/SunReactor_4.png" alt="Weather Forecast & Temperature (Cyberpunk Theme)" width="31%" style="margin: 0.5%; border-radius: 8px;" />
  <img src="docs/images/SunReactor_5.png" alt="Theme Selector Modal (Synthwave '84 Theme)" width="31%" style="margin: 0.5%; border-radius: 8px;" />
</div>
<br/>

---

<a id="-kde-plasma-widget"></a>
## <img src="plasma/org.sunreactor.plasma/package/contents/icons/org.sunreactor.plasma.svg" alt="SunReactor Plasma Icon" width="28" height="28" align="absmiddle" /> // KDE PLASMA WIDGET (OPTIONAL)

A KDE Plasma 6 panel and desktop widget (both as a panel popup and a freely resizable live desktop widget): day curve, a slider per display, automation mode, in-skin Light/Dark toggles (Xbox 360, Nothing, macOS, Braun), an animated PlayStation 3 XMB Silk & Glitter background, and weather with location city display. It follows the terminal UI's theme or a pinned one, and ships both as a built plugin package and as a standalone KDE Store `.plasmoid` archive with an embedded 1-click Copy onboarding card (`SetupGuide`) when the background daemon or native plugin is not yet installed. It does no brightness logic of its own.

<div align="center">
  <img src="docs/images/widget-themes.png" alt="KDE Plasma widget, brightness page: Cyberpunk, PS3, Nothing, Synthwave 84, Hacker Green, Windows XP" width="95%" />
  <br/>
  <img src="docs/images/widget-weather.png" alt="KDE Plasma widget, weather page: Cyberpunk, Wii, Casio Digital" width="95%" />
</div>

Top: brightness page in Cyberpunk, PS3, Nothing, Synthwave 84, Hacker Green and Windows XP. Bottom: weather page in Cyberpunk, Wii and Casio Digital. The full theme list is in [THEMES.md](docs/THEMES.md).

### Requirements
- Plasma 6 with KF6 and Qt 6 (the prebuilt widget needs Qt 6.8 or newer)
- A compiler only when building from source: CMake 3.22+, `extra-cmake-modules`, a C++20 compiler, Qt 6 development files
- `sunreactord` from this version (older daemons work, but without themes and the day curve)

### Install
The installer uses the release's prebuilt widget when one fits (x86_64 or aarch64); from a clone, `./install.sh` builds it from source. `--no-plasma` skips it. The installer clears `~/.cache/plasmashell/qmlcache` so stale QML bytecode does not shadow the update. If `plasmashell` is already running, restart it to load the new plugin and QML files:

```bash
systemctl --user restart plasma-plasmashell.service
# or: plasmashell --replace
```

Manual install and file locations are in [docs/PLASMA.md](docs/PLASMA.md).

### Settings
Theme (follow or pin), panel mode (sky, readout, sparkline, ring), weather icon style, and which popup sections to show. Defaults work without changes.

### Troubleshooting
Wrong popup size, QML import errors and an old daemon are covered in [docs/PLASMA.md](docs/PLASMA.md).

---

## // RECENT CHANGES

Details are in [CHANGELOG.md](CHANGELOG.md). The main points:

**0.14.3**
- Upgraded PlayStation 3 (`ps3`) skin with a live 3D Fresnel-caustic silk & gliding glitter XMB shader (`FrameAnimation` + Wayland visibility fix).
- Added in-skin Light/Dark toggles and light palettes for `nothing`, `macos`, and `braun`; added city names (`location_city`) across all Plasma weather views, Weather bottom spacing, and compact `nothing` panel sizing.
- Safe first-run brightness bounds (`15%`–`50%`), KDE Store `.plasmoid` packager with embedded 1-click Copy `SetupGuide`, `QtSvg`-compatible widget icons, and `doctor --report` privacy hardening.

**0.14.2**
- Scalable live KDE Plasma desktop widget mode and auto-closing theme picker when the panel popup collapses.
- Skin upgrades: Nothing circular 36-LED OLED dial, Nintendo DS solar-curve 4-cell battery and balanced status bar, Nintendo Wii rebuilt from upstream assets, and Xbox 360 icon-only light/dark orb toggle.
- Redesigned angled-split SunReactor Plasma widget icon.

**0.14.1**
- Updated `nds`, `xbox360`, and `nothing` Plasma skins; fixed laptop `eDP`/`LVDS`/`DSI` backlight setup and remote `curl | bash` Plasma widget installation.

**0.14.0**
- Added the `xbox360` flagship skin, external-hold clear controls, configurable cloud dimming, `sunreactorctl doctor --report`, AUR packaging, and readback-trust/DDC hardening.

**0.13.0**
- Shared TOML theme registry (40+ themes and user TOMLs), `sunreactorctl theme` commands, and redesigned Plasma widget skins.

**0.12.0**
- Per-monitor backoff and DRM power gating, bounded IPC frames, validated config reloads, modular TUI workspaces, and initial Plasma 6 widget.

---

## // ARCHITECTURE

The runtime is built around failure isolation, with few dependencies.

```text
 ┌────────────────────────────────────────────────────────────────────────┐
 │                         SunReactor Core Daemon                         │
 │                                                                        │
 │  ┌───────────────────────┐              ┌───────────────────────────┐  │
 │  │ Solar Ephemeris Math  │              │ Weather Client (Forecast) │  │
 │  │ Deterministic Curves  │              │ Bounded Attenuation Coeff │  │
 │  └───────────┬───────────┘              └─────────────┬─────────────┘  │
 │              │                                        │                │
 │              └───────────────────┬────────────────────┘                │
 │                                  ▼                                     │
 │                     ┌─────────────────────────┐                        │
 │                     │ Target Policy Evaluator │                        │
 │                     └────────────┬────────────┘                        │
 │                                  │                                     │
 │  ┌───────────────────────────────┴───────────────────────────────┐     │
 │  │         Hardware Truth Reconciliation & Probe Engine          │     │
 │  │  - DRM Sysfs Connector Gate (/sys/class/drm/*/status)         │     │
 │  │  - Connector Direct Bus Addressing (Zero DDC scan bus locks)  │     │
 │  │  - Readback Verification (Prevents compositor/KWin thrashing) │     │
 │  │  - Per-Device Exponential Backoff (5s -> 300s)                │     │
 │  └───────────────┬───────────────────────────────┬───────────────┘     │
 │                  │                               │                     │
 └──────────────────┼───────────────────────────────┼─────────────────────┘
                    ▼                               ▼
       ┌────────────────────────┐      ┌─────────────────────────┐
       │ External Monitors (DDC)│      │ Internal Laptop Panels  │
       │  I2C / ddcutil bus     │      │   Linux sysfs backlight │
       └────────────────────────┘      └─────────────────────────┘
```

### 1. Hardware state and monitor wake
- Before sending DDC commands, the daemon reads `/sys/class/drm/*/status` and skips displays that are disconnected. The `dpms` file is ignored, because Wayland compositors do not update it; a sleeping monitor is detected from failed DDC reads.
- Wake notifications can be lost, so a probe runs every `probe_seconds` (default 15 s). After a monitor comes back, a 60 s window of faster probes re-applies the target if the compositor reset it.

### 2. Failures and backoff
- Errors are tracked per monitor and DDC traffic is serialized per bus. A hung monitor still holds the control loop until its command times out ([docs/RELIABILITY.md](docs/RELIABILITY.md)).
- A failing monitor backs off exponentially (5 s, 10 s, 20 s, up to 300 s) and recovers on its first successful write.

### 3. IPC limits
- Each daemon tick serves at most 16 requests or 8 ms of IPC, so clients cannot disturb fades.
- Messages are newline-delimited JSON, up to 64 KiB, with read and write deadlines.
- Stale sockets are only removed after checking that nothing is listening.

### 4. Fail-Safe Configuration & State Pruning
- A config reload is validated first; if it fails, the previous configuration stays active.
- At daemon start, a monitor entry with an invalid value is left alone while the other displays run. If the file cannot be used at all (a syntax error, a wrong value outside the monitor entries, duplicate ids), no display is touched and stored state is kept.
- In both cases status shows the reason; fix the file and run `sunreactorctl reload-config`.
- State left over from displays removed from `config.toml` is cleared on reload.

---

## // MATHEMATICAL FORMULATION

SunReactor computes target brightness deterministically without requiring constant network connectivity:

```text
        ☀ (Solar Noon) --> Max Brightness (DayPeak)
       /  \
     /      \ (Smooth transition via parametric gamma curve)
    /        \
- 0° (Horizon) -----------------------------------------------
                \
                  \ ☾ (Astronomical Night) --> Min Brightness (NightFloor)
```

1. **Normalized Solar Position ($t$):**
   $$t = \text{clamp}\left(\frac{\theta - \theta_{\text{night}}}{\theta_{\text{day}} - \theta_{\text{night}}}, 0, 1\right)$$
   Where $\theta$ represents the instantaneous solar elevation angle calculated from the local latitude, longitude, and UTC timestamp.

2. **Smoothstep Hermite Interpolation ($s(t)$):**
   $$s(t) = t^2 (3 - 2t)$$

3. **Per-Monitor Curvature Easing:**
   $$\text{Curve}(t) = [s(t)]^\gamma$$
   Where $\gamma$ is a user-tunable easing exponent configured independently per display (`transition_gamma`).

4. **Multi-Factor Clamped Projection:**
   $$\text{Brightness}_{\text{target}} = \text{clamp}\Big(\big(\text{MinPct} + (\text{MaxPct} - \text{MinPct}) \cdot \text{Curve}(t) \cdot W_{\text{mult}}\big) \cdot \text{Gain}, \;\text{MinPct}, \;\text{MaxPct}\Big)$$
   Gain scales the whole level, night included, and the result stays inside the display's range. $W_{\text{mult}}$ is the cloud-cover multiplier from OpenWeather forecast intervals: $1.0$ under a clear sky, down to $0.75$ under full cloud by default (the maximum dimming is configurable up to 50 %, that is $0.5$).

### The day schedule
The brightness curve is one continuous line through the whole year; it never jumps.

- **Morning:** brightness starts to rise at dawn, when the sun climbs past `solar_policy.twilight_elevation_start` (default -6°, civil dawn). This is the *Rise Start* milestone.
- **Full daylight:** $\theta_{\text{day}}$ is the sun's elevation at solar noon (`use_adaptive_zenith = true`, the default; it glides from one day's noon to the next), or `solar_policy.day_elevation_full` when it is `false`. The adaptive value never goes below the horizon (-0.833°): where the noon sun stays under it, in polar winter, the day peaks below full brightness, and lower the further under it stays.
- **Evening:** after sunset the level falls linearly to the minimum, reached 90 minutes after sunset or 30 minutes after civil dusk, whichever is later (and no later than the next dawn). This is the *Night Floor* milestone.
- **Nights that do not get dark** (white nights, polar day: the sun stays above `twilight_elevation_start`, or there is no civil dusk) have no ramp; brightness follows the sun's elevation all night.
- Moving a milestone re-times the curve between its neighbours; it never changes its shape.

---

## // ECOSYSTEM & INTEGRATIONS

### 1. Interactive Terminal UI (`sunreactorctl tui`)
- Full keyboard-driven navigation with browser-style shortcuts (`1`-`5` tabs, `Tab`/`Shift+Tab`).
- Real-time ASCII light cycle and 24-hour solar trajectory visualizer.
- Interactive orthographic globe with real-time solar terminator rendering.
- Built-in themes including Breeze (the default), Amber, Terminal, Commodore 64, Cyberpunk, Synthwave '84, Xbox 360, Gruvbox, Nord, Tokyo Night, and Catppuccin Mocha; themes are shared with the Plasma widget and can be extended with user TOML files (see [Themes](#themes)).

### 2. Native KDE Plasma 6 Desktop Integration
A KDE Plasma 6 panel widget lives in [`plasma/`](plasma/). It shows the current brightness, the day curve and the weather, and lets you pause automation or set a manual brightness per display.
- Installation, settings and troubleshooting are in [KDE Plasma widget](#-kde-plasma-widget).

### 3. Scriptable Control CLI (`sunreactorctl`)

Without Plasma, a [Waybar module and keyboard shortcuts](contrib/waybar/README.md) use the same commands; other bars can read `sunreactorctl status --json`.
```bash
sunreactorctl status               # Inspect live daemon state, solar angles, and device topology
sunreactorctl discover             # Probe and identify all connected DDC and sysfs monitors
sunreactorctl set desk 75          # Apply a manual brightness override to a single monitor
sunreactorctl set --global 60      # All displays to 60%, replacing each one's own value
sunreactorctl suspend --minutes 90 # Pause brightness updates for 90 minutes
sunreactorctl resume               # Clear overrides and return to the active solar curve
sunreactorctl reload-config        # Atomically validate and reload config.toml
sunreactorctl theme list           # Built-in and user themes (* marks the configured one)
sunreactorctl theme set nord       # Set tui.theme and reload the daemon
sunreactorctl doctor               # Diagnose brightness access and runtime health
sunreactorctl doctor --report bug.md  # Redacted Markdown bundle to attach to a GitHub issue
```

#### Reporting a bug

`sunreactorctl doctor --report [PATH]` prints (or writes to `PATH`) one Markdown document with the SunReactor version, distro, kernel, session type and desktop, the doctor checks, discovery results, daemon status if it is running, and your config. It is read-only and works without the daemon. Latitude and longitude are rounded to whole degrees; city, API keys and tokens, device serials, URL credentials, home paths and your user name are replaced or removed. Skim it before pasting it into an issue. The git commit shows only when the binary was built with `SUNREACTOR_GIT_HASH` set.

---

## // INSTALLATION & COMPATIBILITY

### System Requirements
- **OS:** Linux (Kernel $\ge 5.15$, glibc $\ge 2.34$ or musl).
- Tested with real monitors on CachyOS only. Arch, Fedora, Debian, Ubuntu and openSUSE are checked in containers without displays; see [the evidence](docs/DISTRIBUTION_COMPATIBILITY.md#2-evidence).
- **Hardware Backends:**
  - External Displays: `ddcutil` ($\ge 1.4.1$) with user access to `/dev/i2c-*` (`uaccess` or `i2c` group). On openSUSE also install `ddcutil-i2c-udev-rules`. Enable DDC/CI in the monitor's menu.
  - Laptop Panels: logind (systemd or elogind), `sysfs`, or `brightnessctl`.

### Quick Automated Installation
```bash
curl -sL https://raw.githubusercontent.com/arcanorca/SunReactor/main/install.sh | bash
```

### Quick Uninstall
```bash
curl -sL https://raw.githubusercontent.com/arcanorca/SunReactor/main/uninstall.sh | bash
```
*Pass `--purge` (`... | bash -s -- --purge`) to also remove configuration (`~/.config/sunreactor`), state, and cache.*

*The installer verifies the release SHA-256 manifest and installs unprivileged binaries to `~/.local/bin`. When `systemctl --user show-environment` succeeds, it installs, enables, and starts `sunreactord.service`, then verifies that the daemon answers on IPC. On desktops without a usable systemd user manager it writes `~/.config/autostart/sunreactord.desktop` and prints the command to start the daemon now. Use `--no-service` to install without starting brightness automation; `--uninstall` removes both service integration paths.*

*`install.sh` is a POSIX shell script: it downloads the release, checks its SHA-256 and hands over to `sunreactorctl setup` from the archive, which does the installation and can be run again by itself (`sunreactorctl setup --help`). `uninstall.sh` is `sunreactorctl setup --remove --widget`. Nothing runs `sudo`: dependency hints use `sudo` or `doas` and are printed for you to run. The install ends with the displays it found, or with the reason and the command that fixes it. OpenRC and runit examples are in [`contrib/openrc/`](contrib/openrc/) and [`contrib/runit/`](contrib/runit/).*

*When `plasmashell` and `kpackagetool6` are installed, the installer also installs or updates the Plasma widget: built from the local checkout inside a clone; when piped via `curl | bash`, the checksummed prebuilt archive, or a build of the release tag if none fits. `--no-plasma` skips it, `--with-plasma` tries anyway, and `--dry-run` prints the widget plan and changes nothing. See [KDE Plasma widget](#-kde-plasma-widget).*

Run `./install.sh --help` (or `-h`) to list every installer option without
downloading or changing files. Unknown options fail with a usage message before
any network or installation work begins.

### Building from Source (Optimized Native Profile)
```bash
git clone https://github.com/arcanorca/SunReactor.git
cd SunReactor

# Build with maximum CPU vectorization and locked dependencies
RUSTFLAGS="-C target-cpu=native" cargo build --release --locked

# Install: binaries in ~/.local/bin, the systemd user service (or XDG autostart),
# and the Plasma widget built from this checkout
target/release/sunreactorctl setup --plasma-source plasma/org.sunreactor.plasma
```

---

## // CONFIGURATION SPECIFICATION

The daemon configuration is stored in standard TOML format at `~/.config/sunreactor/config.toml`. When the widget, the TUI or the CLI change a setting they rewrite only that key, so your comments and ordering stay; a file that does not load is never overwritten.

```toml
[daemon]
tick_seconds = 60
dry_run = false
desktop_idle_sync = false
apply_reassert_minutes = 2
ddc_timeout_seconds = 4
probe_seconds = 15

[location]
city = "Istanbul, TR"
latitude = 41.01384
longitude = 28.94966
timezone = "Europe/Istanbul"

[solar_policy]
twilight_elevation_start = -6.0
day_elevation_full = 20.0
use_adaptive_zenith = true
max_step_pct_per_tick = 6
min_write_delta_pct = 1

[[monitors]]
logical_id = "desk-primary"
backend = "ddc"
enabled = true
min_pct = 5
max_pct = 60
gain = 1.0
transition_gamma = 0.65
connector = "card1-DP-1"

[[monitors]]
logical_id = "laptop-internal"
backend = "backlight"
enabled = true
min_pct = 2
max_pct = 100
gain = 1.1
transition_gamma = 0.5
sysfs_path = "/sys/class/backlight/amdgpu_bl1"

[weather]
enabled = true
provider = "openweather"
api_key_env = "OPENWEATHER_API_KEY"
refresh_minutes = 30
min_multiplier = 0.75

[tui]
fps = 60
theme = "breeze"       # any id or alias from `sunreactorctl theme list`
effects = "instrument"
show_logo = true
```

### Two identical monitors

Monitors of one model without a serial number differ only by the socket they are plugged into, so `discover --apply` writes each with its `connector`. Settings belong to the socket: swapping the two cables swaps them. An entry without `connector` keeps the socket its monitor was on when a second identical one appears; if that is not known (both were there from the start), neither is written and `status` says so. Add `connector` to the entry then.

### Themes

Themes are TOML files shared by the TUI and the Plasma widget. 40+ are built in, Breeze by default. To add your own, put a file in `~/.config/sunreactor/themes/` (the file name must match `id`) and set `tui.theme`. The format is explained in [docs/THEMES.md](docs/THEMES.md).

```toml
# ~/.config/sunreactor/themes/pocket_night.toml
id = "pocket_night"
name = "Pocket Night"
aliases = ["gbp_night"]
extends = "handheld"      # inherit everything, override only what changes
family = "pixel"          # pixel | instrument | terminal (widget defaults)

[palette]                 # bg fg accent secondary_accent border_active border_inactive
bg = "#0b120a"            # text_muted success warning error, all "#rrggbb"
accent = "#c23b5f"

[tui]
glyph_style = "pixel"     # rounded | pixel

[widget]                  # optional; family defaults fill every missing key
glow = 0.25
modules = ["telemetry", "curve", "displays", "automation"]
```

```bash
sunreactorctl theme show handheld            # resolved palette and widget tokens
sunreactorctl theme export dracula > ~/.config/sunreactor/themes/mine.toml
sunreactorctl theme validate                 # check every user theme file
sunreactorctl theme validate ./mine.toml     # check one file (extends / aliases included)
```

---

## // DETAILS & LICENSING

- **Documentation:** [docs/README.md](docs/README.md) indexes every document in the repository, including [THEMES.md](docs/THEMES.md).
- **Author:** [arcanorca](https://github.com/arcanorca)
- **License:** GPL-3.0-or-later
- **Built with:** Rust, Ratatui, DRM sysfs, DDC/CI (`ddcutil`), Qt 6 QML and C++ for the Plasma widget
