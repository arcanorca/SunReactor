<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/header-dark.png">
    <img src="docs/images/header-light.png" width="520" alt="SunReactor">
  </picture>
</h1>

<p align="center">
  Sets the brightness of your monitors from the sun's elevation where you live.<br>
  A user service: no root, no account, and no network unless you turn on weather.
</p>

```bash
curl -fsSL https://raw.githubusercontent.com/arcanorca/SunReactor/main/install.sh | bash
```

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/hero-dark.png">
    <img src="docs/images/hero-light.png" width="100%" alt="SunReactor Breeze Plasma widget beside the terminal interface: today's brightness curve for the desk monitor, sliders for All displays, Desk at 49 percent and Laptop at 78 percent, the Automatic, Manual and Paused switch, and the Monitors page showing Desk's 15 to 50 percent range and next change at 15:22">
  </picture>
</p>

The installer verifies the release's SHA-256, installs to `~/.local/bin` with a systemd user service
(`~/.config/systemd/user/sunreactord.service`, or an XDG autostart entry without systemd), and adds the Plasma widget
when Plasma is present. It never runs `sudo`; commands that need it are printed instead. At the end it lists the
displays it found, or the reason and the fix. `./install.sh --help` in a clone lists the options.

- **Works with** external monitors over DDC/CI and laptop backlights.
- **Needs** `ddcutil` 1.4.1 or newer and access to `/dev/i2c-*` for monitors, with DDC/CI enabled in the monitor menu.
- **Tested on** one machine: CachyOS, KDE Plasma, two DDC monitors. Installation is checked
  [in containers](docs/DISTRIBUTION_COMPATIBILITY.md#2-evidence) on other distributions. Laptop panels, GNOME and
  Hyprland have not been tested on real hardware.

## How it decides

<img src="docs/images/day-curve.svg" alt="Brightness over 24 December in Lisbon for two displays: minimum at night, rising from 07:22 when the sun is at −6 degrees, full at solar noon, falling after the 17:19 sunset" width="100%">

Brightness rises once the sun passes −6°, peaks at solar noon, and ramps back to the minimum after sunset:

```text
brightness = min + (max − min) · smoothstep(sun's elevation between −6° and noon) ^ gamma
```

Everything runs locally from your coordinates. On first run they are estimated from your timezone and marked
approximate until you set a city. Weather is optional (OpenWeather, your own key) and can only dim for clouds, by
25 % at most unless changed. Full formula and evening ramp:
[docs/CONFIGURATION.md](docs/CONFIGURATION.md#the-brightness-curve).

## Use it

New monitors are added automatically at 15 to 50 % (laptop panels at 15 to 80 %).

```bash
sunreactorctl status                 # displays, state, and what to fix
sunreactorctl tui                    # terminal interface
sunreactorctl set desk 75            # one display by hand
sunreactorctl set --global 60        # all displays
sunreactorctl suspend --minutes 90   # pause
sunreactorctl resume                 # back to the sun
sunreactorctl forget desk            # drop a saved display that is not connected
sunreactorctl doctor                 # check access and health
sunreactorctl doctor --report bug.md # redacted bundle for an issue
```

Without Plasma, use the [Waybar module and keyboard shortcuts](contrib/waybar/README.md); other bars can read
`sunreactorctl status --json`.

**Plasma 6 widget.** Day curve, per-display sliders, pause and manual modes, and optional weather. Drag an edge or
corner to resize it. Translated into 33 languages besides English (by machine so far; the CLI and terminal interface
are English). The prebuilt widget needs x86_64 or aarch64, glibc and Qt 6.8 or newer; otherwise it builds from source
([requirements and settings](docs/PLASMA.md)). After installing, restart Plasma's shell:

```bash
systemctl --user restart plasma-plasmashell.service
```

A Windows version exists as a test build on a separate branch; it is not released.

## Themes

Breeze is the default and follows your Plasma colours. 53 built-in themes are shared by the terminal interface and the
widget, and custom themes are plain TOML files.

<img src="docs/images/themes-wall.png" alt="The Plasma widget in eight themes: Breeze, macOS, PlayStation 3, Dreamcast, Cyberpunk, Braun, Nintendo Wii and Nothing" width="100%">

All desktop and custom-layout themes, plus authoring notes: [docs/THEMES.md](docs/THEMES.md).

## Configure

The daemon writes `~/.config/sunreactor/config.toml` on first run:

```toml
[location]
city = "Lisbon, PT"
latitude = 38.7223
longitude = -9.1393
timezone = "Europe/Lisbon"

[[monitors]]
logical_id = "desk"
backend = "ddc"
serial = "ABC123"      # `sunreactorctl discover` shows yours
min_pct = 15
max_pct = 50
```

All keys, and handling two identical monitors: [docs/CONFIGURATION.md](docs/CONFIGURATION.md).

## When things go wrong

- **Monitor asleep or off:** not an error; skipped until it answers again.
- **Hung monitor or bus:** killed after `ddc_timeout_seconds` (4) and backed off up to 5 minutes. Until it times out,
  [the other monitors wait](docs/RELIABILITY.md#stopping-with-a-hung-command).
- **External brightness change:** read back and kept for 30 minutes
  ([rules](docs/RELIABILITY.md#who-changed-the-brightness)).
- **Stale readback:** after three writes reporting an old value, the reading is ignored and `status` reports
  `readback_stale` ([details](docs/RELIABILITY.md#readback-that-stays-old)).
- **Broken config:** reloads keep the previous config. At start, a bad monitor entry is skipped and an unreadable file
  touches no display; `status` gives the reason.

## What it costs

Measured on the test machine (two DDC monitors, ddcutil 3.0.2, 10 minutes at night, both answering):

| Metric | Measured |
|---|---|
| Daemon memory | 7.6 MB (PSS), 11 MB resident |
| Daemon CPU | 0.1 % of one core |
| `ddcutil` child CPU | 1.5 % of one core |

Most CPU time goes to `ddcutil` readbacks. Check yours by running this twice a few minutes apart (the last line prints
daemon and child CPU time in hundredths of a second); `sunreactorctl status` counts writes:

```bash
P=$(systemctl --user show sunreactord -p MainPID --value)
grep -E '^(Rss|Pss):' /proc/$P/smaps_rollup
awk '{print $14+$15, $16+$17}' /proc/$P/stat
```

## Limits

- One hardware thread: a hung monitor delays the others until timeout.
- Power-off state is reported only by KDE; elsewhere a blanked monitor that still answers can be written.
- No idle dim on GNOME: it exposes no usable idle signal ([per desktop](docs/DESKTOPS.md)).
- [Further known limits](docs/RELIABILITY.md#known-limits).

## Uninstall

```bash
curl -fsSL https://raw.githubusercontent.com/arcanorca/SunReactor/main/uninstall.sh | bash
```

Configuration and state are kept; `... | bash -s -- --purge` removes them too.

## Build

```bash
git clone https://github.com/arcanorca/SunReactor.git
cd SunReactor
cargo build --release --locked
target/release/sunreactorctl setup --plasma-source plasma/org.sunreactor.plasma
```

The second command installs the binaries, service and widget from this checkout. Arch packages:
[packaging/aur](packaging/aur/README.md). Developer notes: [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md). Full index:
[docs/README.md](docs/README.md).

GPL-3.0-or-later.
