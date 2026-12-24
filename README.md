# SunReactor

<!-- Header: docs/images/header-light.png and header-dark.png go here, in a <picture>. -->

SunReactor sets the brightness of your monitors from the sun's elevation where you live.
It is a user service: no root, no account, and no network unless you turn on weather.

```console
$ sunreactorctl status
…
monitors:
  - logical_id=Desk … last_applied_percent=49 … state=following
  - logical_id=Laptop … last_applied_percent=78 … state=following
```

<sub>Demo data, printed by the real client; most fields are cut.</sub>

- **Works with** external monitors over DDC/CI and laptop backlights.
- **Needs** `ddcutil` 1.4.1 or newer and access to `/dev/i2c-*` for monitors. DDC/CI must be on in the monitor's menu.
- **Tested on** real monitors on one machine: CachyOS, KDE Plasma, two DDC monitors. Installation is checked
  [in containers](docs/DISTRIBUTION_COMPATIBILITY.md#2-evidence) on other distributions. Laptop panels, GNOME and
  Hyprland have not been tested on real hardware.

```bash
curl -sL https://raw.githubusercontent.com/arcanorca/SunReactor/main/install.sh | bash
```

The script checks the release's SHA-256, installs to `~/.local/bin` with a systemd user service
(`~/.config/systemd/user/sunreactord.service`, or an XDG autostart entry without systemd), adds the Plasma widget
when Plasma is there, and never runs `sudo`: it prints the commands that need it. It ends with the displays it found,
or with the reason and the fix. `./install.sh --help` in a clone lists the options.

<p>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/widget-breeze-dark.png">
    <img src="docs/images/widget-breeze-light.png" width="32%" align="top" alt="Plasma widget in the Breeze theme: today's brightness curve for the desk monitor, a slider each for Desk and Laptop, and the Automatic, Manual and Paused switch">
  </picture>&nbsp;&nbsp;
  <img src="docs/images/tui-breeze.png" width="65%" align="top" alt="Terminal interface, Monitors page: the desk monitor at 49 percent, its target, its 15 to 50 percent range and the next change at 15:22">
</p>

## How it decides

<img src="docs/images/day-curve.svg" alt="Brightness over 24 December in Lisbon for two displays: minimum at night, rising from 07:22 when the sun is at −6 degrees, full at solar noon, falling after the 17:19 sunset" width="100%">

Brightness starts to rise when the sun passes −6°, follows the sun's elevation up to the display's maximum at solar
noon and down again, and ramps to the minimum after sunset. On the way up:

```text
brightness = min + (max − min) · smoothstep(sun's elevation between −6° and noon) ^ gamma
```

The calculation is local and needs only your coordinates. On first run they are estimated from the timezone and marked
approximate until you set your city. Weather is optional (OpenWeather, your own key) and can only dim for clouds, by
25 % at most unless you change it. The full formula and the evening ramp are in
[docs/CONFIGURATION.md](docs/CONFIGURATION.md#the-brightness-curve).

## When things go wrong

- **Monitor asleep or switched off:** not an error. It is left alone and picked up when it answers again.
- **A monitor or bus hangs:** the command is killed after `ddc_timeout_seconds` (4) and that monitor backs off,
  up to 5 minutes. Until the command times out, [the other monitors wait](docs/RELIABILITY.md#stopping-with-a-hung-command).
- **You or your desktop change the brightness:** monitors are read back; a change that is not SunReactor's is kept for
  30 minutes ([rules](docs/RELIABILITY.md#who-changed-the-brightness)).
- **A monitor keeps reporting an old value:** after three writes it is no longer believed, and `status` says
  `readback_stale` ([details](docs/RELIABILITY.md#readback-that-stays-old)).
- **Broken config:** a reload keeps the previous one. At start, one bad monitor entry is left alone and the others
  work; a file that cannot be read at all touches no display. `status` gives the reason.

## Use it

A new monitor is added by itself, at 15 to 50 % (a laptop panel at 15 to 80 %).

```bash
sunreactorctl status                # displays, state, and what to fix
sunreactorctl tui                   # terminal interface
sunreactorctl set desk 75           # one display by hand
sunreactorctl set --global 60       # all displays
sunreactorctl suspend --minutes 90  # pause
sunreactorctl resume                # back to the sun
sunreactorctl forget desk           # drop a saved display that is not connected
sunreactorctl doctor                # check access and health
sunreactorctl doctor --report bug.md  # redacted bundle for an issue
```

Without Plasma there is a [Waybar module and keyboard shortcuts](contrib/waybar/README.md); other bars can read
`sunreactorctl status --json`.

**Plasma 6 widget.** Day curve, one slider per display, pause and manual mode, weather. Drag an edge or corner to
resize it. It is translated into 33 languages besides English, by machine so far; the terminal interface and command
line are English. The prebuilt widget needs x86_64 or aarch64, glibc and Qt 6.8 or newer; otherwise it is built from
source ([requirements and settings](docs/PLASMA.md)). After installing, restart Plasma's shell:

```bash
systemctl --user restart plasma-plasmashell.service
```

A Windows version exists as a test build on a separate branch; it is not released.

## Configure

The daemon writes `~/.config/sunreactor/config.toml` on first run. A short one:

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

All keys, and what to do with two identical monitors: [docs/CONFIGURATION.md](docs/CONFIGURATION.md).

## Themes

The default is Breeze, following your Plasma colours. 52 themes are built in, shared by the terminal interface and the
widget, and you can write your own as a TOML file. It can also look like this:

<img src="docs/images/themes-four.png" alt="The widget in four other themes: Adwaita, macOS, Braun and Nothing" width="100%">

All desktop and custom-layout themes are shown in [docs/THEMES.md](docs/THEMES.md).

## What it costs

Measured on the test machine (two DDC monitors, ddcutil 3.0.2, a 0.15 pre-release build) over two 10-minute windows
in the evening, with one monitor not answering part of the time:

| | |
|---|---|
| Daemon memory | 5 to 7 MB (PSS), about 10 MB resident |
| Daemon CPU | under 0.5 % of one core |
| CPU of the `ddcutil` commands it starts | about 4.5 % of one core |
| Brightness writes to the monitors | 3 in 90 minutes |

Most of the cost is `ddcutil` reading the monitors back. To measure yours, run this twice, some minutes apart; the two
figures on the last line are CPU time so far, in hundredths of a second, of the daemon and of its finished commands.
`sunreactorctl status` counts the writes.

```bash
P=$(systemctl --user show sunreactord -p MainPID --value)
grep -E '^(Rss|Pss):' /proc/$P/smaps_rollup
awk '{print $14+$15, $16+$17}' /proc/$P/stat
```

## Limits

- One thread does the hardware work, so a hung monitor delays the others until its command times out.
- Screens switched off are reported only by KDE; elsewhere a blanked monitor that still answers can be written.
- GNOME offers no idle signal SunReactor can use, so there is no idle dim there ([per desktop](docs/DESKTOPS.md)).
- [Further known limits](docs/RELIABILITY.md#known-limits).

## Uninstall

```bash
curl -sL https://raw.githubusercontent.com/arcanorca/SunReactor/main/uninstall.sh | bash
```

Configuration and state are kept; `... | bash -s -- --purge` removes them too.

## Build

```bash
git clone https://github.com/arcanorca/SunReactor.git
cd SunReactor
cargo build --release --locked
target/release/sunreactorctl setup --plasma-source plasma/org.sunreactor.plasma
```

The second command installs the binaries, the service and the widget built from this checkout. Arch packages are in
[packaging/aur](packaging/aur/README.md). More in [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md); every document is listed
in [docs/README.md](docs/README.md).

GPL-3.0-or-later.
