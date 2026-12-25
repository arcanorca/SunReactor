<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/header-dark.png">
    <img src="docs/images/header-light.png" width="520" alt="SunReactor">
  </picture>
</h1>

<p align="center">
  Sets the brightness of your monitors from the height of the sun where you live.<br>
  A small Rust daemon with a KDE Plasma 6 widget and a terminal interface.
</p>

<p align="center">
  <a href="https://github.com/arcanorca/SunReactor/releases/download/v0.15.0/sunreactor-film.mp4"><img src="docs/images/film.webp" width="100%" alt="Short film: at 23:41 a monitor still shines at 100 percent; SunReactor follows the sun through a day, sets a laptop, a desktop, a portrait monitor and a TV each in its own range, and the daemon turns into a crab"></a><br>
  <sub><a href="https://github.com/arcanorca/SunReactor/releases/download/v0.15.0/sunreactor-film.mp4">The whole film with sound (40 s, 7 MB)</a></sub>
</p>

```bash
curl -fsSL https://raw.githubusercontent.com/arcanorca/SunReactor/main/install.sh | bash
```

- **Real backlight:** external monitors over DDC/CI, laptop panels through the kernel. Each display has its own range.
- **Your hand wins:** change the brightness yourself and that display is left alone for 30 minutes.
- **Weather, if you want it:** clouds can dim it a little, with your own OpenWeather key.
- **Light:** 7.6 MB of memory and 0.1 % of one CPU core.

## How it decides

<img src="docs/images/day-curve.svg" alt="Brightness over 24 December in Lisbon for two displays: minimum at night, rising from 07:22 when the sun is at −6 degrees, full at solar noon, falling after the 17:19 sunset" width="100%">

Brightness rises once the sun passes −6°, peaks at solar noon and returns to the minimum after sunset. It is worked out
on your machine from your coordinates; until you set a city they are estimated from your timezone.
[The formula](docs/CONFIGURATION.md#the-brightness-curve)

## In the terminal

<img src="docs/images/tui.webp" width="100%" alt="The terminal interface going through its pages: Monitors with each display's level and range, Automation with today's curve and schedule, Location with sunrise, sunset and a turning globe, and Weather with a 24 hour forecast">

`sunreactorctl tui` needs no Plasma. It shows every display with its level and range, today's curve and schedule, sunrise
and sunset where you are, the forecast and the settings. Keys `1` to `5` change the page, `?` lists the rest.

## Themes

Breeze is the default and follows your Plasma colours. There are 53 themes, shared by the widget and the terminal
interface, and your own are plain TOML files. [All themes](docs/THEMES.md)

<img src="docs/images/themes-wall.png" alt="The Plasma widget in eight themes: Breeze, macOS, PlayStation 3, Dreamcast, Cyberpunk, Braun, Nintendo Wii and Nothing" width="100%">

## Details

<details>
<summary><b>Requirements and what was tested</b></summary>

- `ddcutil` 1.4.1 or newer, access to `/dev/i2c-*`, and DDC/CI enabled in the monitor's menu. Laptop panels need none of
  this.
- The prebuilt widget needs x86_64 or aarch64, glibc and Qt 6.8 or newer; otherwise it is
  [built from source](docs/PLASMA.md).
- **Tested on** one machine: CachyOS, KDE Plasma, two DDC monitors. Installation is checked
  [in containers](docs/DISTRIBUTION_COMPATIBILITY.md#2-evidence) on other distributions. Laptop panels, GNOME and
  Hyprland have not been tested on real hardware.
- The widget is translated into 33 languages, by machine so far; corrections are welcome.
- Windows support is coming; a test build is on the `windows-preview` branch.

</details>

<details>
<summary><b>What the installer does</b></summary>

It verifies the release's SHA-256, installs to `~/.local/bin` with a systemd user service (or an XDG autostart entry
without systemd), and adds the widget when Plasma is present. It never runs `sudo`; commands that need it are printed.
At the end it lists the displays it found, or the reason and the fix.

Restart Plasma's shell afterwards to load the widget: `systemctl --user restart plasma-plasmashell.service`

</details>

<details>
<summary><b>Commands</b></summary>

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

</details>

<details>
<summary><b>Configuration</b></summary>

New monitors start at 15 to 50 %, laptop panels at 15 to 80 %. The daemon writes `~/.config/sunreactor/config.toml` on first run:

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

</details>

<details>
<summary><b>When things go wrong</b></summary>

- **Monitor asleep or off:** not an error; skipped until it answers again.
- **Hung monitor or bus:** killed after `ddc_timeout_seconds` (4) and backed off up to 5 minutes. Until it times out,
  [the other monitors wait](docs/RELIABILITY.md#stopping-with-a-hung-command).
- **External brightness change:** read back and kept for 30 minutes
  ([rules](docs/RELIABILITY.md#who-changed-the-brightness)).
- **Stale readback:** after three writes reporting an old value, the reading is ignored and `status` reports
  `readback_stale` ([details](docs/RELIABILITY.md#readback-that-stays-old)).
- **Broken config:** reloads keep the previous config. At start, a bad monitor entry is skipped and an unreadable file
  touches no display; `status` gives the reason.

</details>

<details>
<summary><b>Limits</b></summary>

- One hardware thread: a hung monitor delays the others until timeout.
- Power-off state is reported only by KDE; elsewhere a blanked monitor that still answers can be written.
- No idle dim on GNOME: it exposes no usable idle signal ([per desktop](docs/DESKTOPS.md)).
- [Further known limits](docs/RELIABILITY.md#known-limits).

</details>

<details>
<summary><b>Build from source</b></summary>

```bash
git clone https://github.com/arcanorca/SunReactor.git
cd SunReactor
cargo build --release --locked
target/release/sunreactorctl setup --plasma-source plasma/org.sunreactor.plasma
```

The second command installs the binaries, service and widget from this checkout. Arch packages:
[packaging/aur](packaging/aur/README.md). Developer notes: [docs/dev/DEVELOPMENT.md](docs/dev/DEVELOPMENT.md).

</details>

<details>
<summary><b>Uninstall</b></summary>

```bash
curl -fsSL https://raw.githubusercontent.com/arcanorca/SunReactor/main/uninstall.sh | bash
```

Configuration and state are kept; `... | bash -s -- --purge` removes them too.

</details>

[Documentation](docs/README.md) · [Changelog](CHANGELOG.md) · [Contributing](.github/CONTRIBUTING.md) · GPL-3.0-or-later
