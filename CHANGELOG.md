# Changelog

All notable changes to **SunReactor** are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

---

## [Unreleased]

## [0.15.0] - 2026-12-25

The Plasma widget and terminal interface now cover all 67 language options in Plasma 6.8.4, plus Croatian.
Both follow the system language by default. Choose **Language** in the widget settings or press **5** in the
TUI and select **Language**. Changing it in either place updates both immediately.

Breeze is the new default and follows your Plasma colours. SunReactor now finds your monitors automatically,
distinguishes sleeping or disconnected displays from faults, and suggests a fix when it cannot control a display.

This is an updated build of **v0.15.0**. If you installed it before the language update, run the install
command again and restart Plasma’s shell. Your settings are kept.

### Security
- A config file that did not parse was quoted in the error message, so `sunreactorctl doctor --report` (and `status`, the TUI and the daemon's journal) could hold your OpenWeather API key. **If you posted a report or a log made while your config was broken, replace the key** at openweathermap.org. Config errors now give the file, line, column and setting name and never the line itself; the bug report also removes anything shaped like a weather key. This affects 0.14.3 and earlier.

### Added
- Desktop themes: Breeze (the new default, following your Plasma colours), Adwaita, Arc, COSMIC, elementary, Fluent, Material 3, Mint-Y, Oxygen, Sweet and Yaru, drawn with native-looking controls.
- Full catalog coverage for 68 language options, including regional variants. The widget has 687 messages and
  the TUI has 575. Translations are machine-assisted. Native-speaker corrections are welcome.
- Dreamcast theme: the console menu's bands, water and lettering, with its own clock, sliders and weather objects, in day and night.
- A new monitor is added by itself. `sunreactorctl forget <id>` (also in the TUI and the widget settings) drops a saved one that is not connected; a removed one stays out.
- A first run sets itself up: with no monitor configured, the daemon adds the displays it can safely drive, and estimates the location from the timezone (marked approximate) until you set your city.
- When a display cannot be driven, the widget, the TUI and `sunreactorctl status` say why and give the command that fixes it for your distribution. `sunreactorctl doctor` does the same per check.
- The widget installs without a compiler on x86_64 and aarch64 when your Qt is new enough; the installer ends by showing the displays it found, or why there are none.
- The manual change hold can be edited in the TUI's Settings.
- `sunreactorctl status --json`, and a Waybar module with keyboard-shortcut recipes for desktops without Plasma ([contrib/waybar](contrib/waybar/README.md)).
- Container checks for nine distributions, seven desktops, the Plasma widget and both AUR packages (`tests/distros/run.sh`).
- The widget popup can be made larger or smaller by its edges and corners, like a window: the content scales with it, and the size is kept as Interface scale (set it back to automatic in the widget's settings).

### Changed
- New logo and icon: a dancer with the sun for a head, spinning a hoop with an electron at each end. The one-colour panel symbol matches it.
- Widget: the weather icons of the Handheld, Classic Macintosh, Amiga and Commodore 64 themes and the "Pixel" icon style are redrawn as pixel art at 16 and 24 px, after [Pixelarticons](https://github.com/halfmage/pixelarticons) (MIT).
- Widget: the panel shows the popup's own weather icon in every theme, on light, dark and grey panels; it no longer swaps in a generic line icon.
- Themes: Cyberpunk and Hacker Green are listed under a new Sci-Fi group instead of Retro.
- Hacker Green: the weather icons are clear line drawings in its phosphor, in the popup and the panel, instead of ASCII art.
- Widget: the terminal themes draw the weather with the Weather Icons glyphs a terminal shows with a Nerd Font, sharp at every size, instead of pixel art; a readings row that does not fit drops its last reading instead of squeezing the separators.
- The installer finds the latest release without GitHub's hourly API limit, retries a dropped download and accepts HTTPS only.
- Installing and removing is done by `sunreactorctl setup`; `install.sh` downloads, verifies and unpacks the release and hands over to it, and `uninstall.sh` calls `setup --remove --widget`. `install.sh` is POSIX shell and no longer needs Bash. After a package install, `sunreactorctl setup` does the per-user part and names an older per-user installation that would take precedence.
- Updates keep only the two newest widget backups, and `--purge` removes them.
- **Mornings:** brightness now starts to rise at dawn (`twilight_elevation_start`, -6° by default) instead of jumping part of the way up at sunrise. Milestone times and the day curve show the same.
- Saving a setting rewrites only the changed key; your comments and order in `config.toml` stay.
- A wrong value in `config.toml` no longer stops the daemon: a bad monitor is left alone while the others work, and the reason is shown in status until you fix the file and reload.
- Weather errors say what to do (missing key, rejected key, used-up quota, no network). Weather is no longer fetched on every slider move or settings change.
- `use_adaptive_zenith = false` now uses `day_elevation_full`.

### Brightness defaults
- A built-in panel starts with 15% to 80%; desk monitors keep 15% to 50%. Displays already in the config are not changed.
- 0% no longer switches a built-in panel off: it is the lowest level that is lit.

### Plasma widget
- Fixed: the widget did not load at all with Qt 6.8 (Debian 13, Plasma 6.3).
- Fixed with Qt 6.8: the day curve in a freshly opened popup was squeezed into part of its width.
- Fixed with Plasma 6.3: a QML error in the notice for a blocked display (skins other than the default).

### Terminal interface
- The terminal is restored after a crash, `kill` and `Ctrl+Z`.
- Adapts to `NO_COLOR`, 256 and 16 colour terminals, and terminals without UTF-8; theme text reaches 4.5:1.
- Shows the daemon's reason and fix for every display, setup and connection problem.
- While a display hangs, changes are sent again for a minute instead of being dropped.
- Fixed: tomorrow's next milestone showed today's time; an absurd temperature could hang the forecast; theme fallbacks went unsaid; the list's detail glyph was a box in common fonts.
- Fixed: a monitor missing from the config could get another monitor's range edited; `Enter` on the empty API key field removed the key; a delayed save could overwrite a value being typed; changes made by the widget or CLI stayed invisible until restart.

### Fixed
- A display switched back on no longer stays "unavailable" for up to half an hour, and one that is off or unplugged is no longer reported as a fault; an unplugged one leaves the widget. A monitor left in standby is asked less and less often instead of every two seconds.
- Two identical monitors (same model, no serial number) are two displays when their entries name their connectors: both follow ticks, fades and manual values, and `discover --apply` writes such pairs instead of leaving them out. An entry without a connector stays on its monitor when a twin is plugged in. A failed write to one of them reports its real error.
- A display that is left alone (two that cannot be told apart, a bus-only entry, a duplicate entry, another program fighting over it) now says why and what to do, in `status`, the widget and the TUI; its slider is disabled instead of looking normal.
- `edid` in a monitor entry never selected anything; it is now refused with the keys to use instead. A `model` beside `ddc_bus` is checked, so a bus that moved to another monitor is not written.
- The bug report hides the computer's name also where the shell does not export `HOSTNAME`, which is most of them.
- A `model` in a monitor entry that differs only in case from the monitor's own is the same monitor everywhere.
- A monitor that takes writes but keeps reading back an old value is, after three tries, written without reading, at most as often as a write-only one, and `status` says so.
- A monitor that did not answer when its brightness range was first asked for is asked again, so a 0..255 monitor asleep at start is not stuck on the 0..100 scale.
- A slow monitor no longer makes the commands for the others wait: DDC traffic is serialized per bus, and only `detect` runs alone.
- Stopping the daemon no longer waits for a hung `ddcutil`: it is killed, no other command is started, and the daemon exits within two seconds.
- Setting all displays by hand now moves every display: a value set earlier for one display no longer stays in force. A display set afterwards still keeps its own value.
- The widget no longer sends an older slider value after a newer one when the daemon was busy.
- A theme list too large for the daemon's answer no longer makes the widget look offline; the settings say how many themes are not shown.
- A broken theme file is named in the error, not the theme that extends it, and a theme with unreadable text colours is warned about.
- Theme names and warnings are shown as plain text in the widget settings.
- Widget: a display whose brightness is not known says so in every theme instead of showing -1.
- Widget: the terminal themes no longer show 13,6°C as 136°C in languages with a decimal comma, and draw the F of °F.
- Widget: times follow the locale's digits and day periods (they are no longer read back out of formatted text), and long day periods such as the Greek ones no longer overlap.
- Widget: the panel form reads on light, dark and mid-grey panels with every theme, and faint popup text in several themes is darker.
- Widget: a command retried because the daemon was busy no longer overtakes a newer one, and clearing the value for all displays keeps the values set per display.
- Widget: long display names are cut in the middle, with the whole name on hover, and two displays of one maker are no longer named alike.
- Widget: icon-only buttons have an icon when the icon theme lacks it, the Oxygen slider shows its filled part, and the terminal theme no longer logs errors while the daemon is away.
- The bug report (`doctor --report`) no longer holds anything your location can be calculated from: no coordinates, city, timezone, sun times or brightness readings. A config that does not load shows unknown settings by name and type only.
- A monitor with DDC/CI switched off is named by its connector with what to do, instead of "no monitor was found"; the report says what `ddcutil` saw.
- `doctor` offers one fix per cause: after joining the `i2c` or `video` group, it only asks you to log in again.
- Piping a command into `head` no longer crashes it. A backslash in the home folder's name no longer breaks the service. A damaged release manifest now says that the programs are installed and the widget is not.
- The TUI shows why the daemon is offline now, not why it was offline first, and says plainly when the daemon's answer cannot be read.
- The widget builds from a read-only source tree.
- Closing the terminal window ends the TUI (it used to keep running at full CPU) and saves the last adjustment. A lost daemon is no longer shown as connected after Ctrl+Z, changing cloud dimming no longer forgets another unsaved edit, and the brightness value shows on the smallest screen.
- `doctor` says so when no display can be driven, with the next step. On Fedora Atomic, Bazzite, SteamOS, Aeon and MicroOS it no longer suggests package commands that cannot work there.
- The bug report hides the location however `config.toml` spells it, and shows monitor serials as `<serial-1>`, `<serial-2>`.
- `ddcutil` output that is not its own report is named as an error instead of "no monitors".
- Empty or relative XDG directories are ignored, so `--purge` cannot delete a folder below the current directory; `--purge` alone is refused. Installing keeps the widget it just installed and works with a quote in the home folder's name; removing a packaged installation keeps a service unit you wrote.
- "Building from Source" in the README now installs a service that starts.
- From this release, a client reads replies with error codes or weather, display and unit values it does not know, and a request from a newer protocol version is answered with `unsupported_version`.
- The day curve no longer fails with more than nine displays: it is sampled more coarsely past six, and any reply over the socket's 64 KiB limit answers with an error instead of closing the connection.
- A weather server that answers very slowly can no longer hold the weather worker for good: each request has one deadline from connect to the last byte, and a reply over 256 KiB is refused.
- Asking for a second weather refresh while one is waiting no longer reports an internal error.
- Where the noon sun stays below the horizon (polar winter), the day's peak now fades toward the night level. It was full brightness up to one date and the minimum the next.
- The status no longer says clouds are not dimming while a display with moved milestones is still lit and dimmed.
- Only the three newest set-aside copies of a broken state file (`runtime-state.json.corrupt-*`) are kept.
- Each display's manual override now ends at its own time. They shared one end, so setting a second display could end, or make permanent, the first one's.
- A per-display override no longer disappears when the automatic curve passes its value: it lasts as long as you said, like a global one.
- A save replaced a symlinked `config.toml` (stow, chezmoi, hand-linked dotfiles) with a regular file. The file the link points to is now rewritten, keeping its permissions; a link that leads nowhere is reported as such.
- `discover --apply` added nothing when one display was already described by hand with another selector. It now adds the new displays and names the ones your entries may already cover, and keeps three backups.
- A `[[monitors]]` entry with `ddc_bus` but no `backend` was silently treated as a laptop backlight; it is now refused with the line to add.
- The sun schedule no longer fails or misbehaves where midnight is skipped by daylight saving, at high latitudes, or when the sun sets after midnight.
- A TUI save no longer turns idle dimming off or rounds a monitor's gamma.
- A permission problem on `/dev/i2c-*` is no longer reported as "no displays" with ddcutil 3, and the installer no longer warns about group membership when access already works.
- The daemon no longer crashes on a POSIX timezone with a 24-hour offset, or stalls on weather after the clock is set back.
- The moon shows as first quarter around its first quarter, not only after it.
- Updated dependencies with published security advisories.
- `daemon.log_level` now works: the daemon logged at `info` whatever it said. A reload applies it.
- Uninstalling without a systemd user manager stops the running daemon, and upgrading restarts it on the new version.
- Fix commands for Alpine, Void and eudev systems run as printed.
- Without Wayland `swayidle` is no longer started, and on GNOME the idle watcher stays parked instead of restarting.
- `sunreactorctl doctor` reports an error, not OK, when refused I2C access left no monitor.

## [0.14.3] - 2026-11-28

### Added
- **In-skin Light / Dark mode toggles**: Added Ceramic Light / OLED Dark switch + 48 light-surface weather/solar sprites to `nothing`, Sonoma/Sequoia Light Control Center switch to `macos`, and Warm Cream / Matte Black micro-switch to `braun`.
- **Weather city display (`location_city`)**: Exposed configured city over IPC (`StatusResponse.location_city`, `SunReactorClient.locationCity`) and rendered it across all 17 KDE Plasma Weather views in each skin's native typography.
- **KDE Store `.plasmoid` packager & embedded onboarding**: Added [scripts/package-kdestore.sh](scripts/package-kdestore.sh) (`dist/org.sunreactor.plasma-v*.plasmoid` + `KDE_STORE_DESCRIPTION.md`), `SetupGuide.qml` 1-click Copy installation cards inside the widget, and `DaemonBridge.qml` dynamic plugin loading so installs without `libsunreactorplugin.so` degrade gracefully instead of erroring.

### Changed & Fixed
- **PlayStation 3 XMB (`ps3`)**: Rewrote `xmb.frag` with a 2-layer 3D Fresnel-caustic silk curtain and smoothly wrapping glitter/bokeh particles (`PERIOD = 24.0`), fixed Wayland `PopupPlasmaWindow` visibility gating with Qt 6 `FrameAnimation` at native DPR, and added soft category glows + raised text legibility shadows.
- **KDE widget icons**: Rewrote `org.sunreactor.plasma.svg` and `-symbolic.svg` with pure SVG Tiny 1.2 contours (no `<clipPath>`, `<mask>`, or `<use>`) so `QtSvg` (`KIconLoader` / `Kirigami.Icon`) renders the sun yellow and night indigo halves identically to `librsvg`.
- **Layout & defaults**: Added bottom breathing spacing on the Plasma Weather tab, aligned the `nothing` panel preview size with other themes, and raised safe first-run monitor brightness defaults to `min_pct = 15`, `max_pct = 50`.
- **Security & installer hardening**: Redacted `location_city` and minified JSON objects in `sunreactorctl doctor --report`, rejected tar symlinks/hardlinks when `install.sh` fetches Plasma source archives, refreshed KDE icon caches on install, and cleaned up repository docs (`docs/archive/`).

## [0.14.2] - 2026-11-27

### Added
- **Plasma desktop widget mode**: scalable live `DesktopRepresentation` (`0.55×`–`2.5×`) with zoom-aware theme picker anchoring.

### Changed
- **Nothing (`nothing`)**: replaced dot-grid dial with a polar 36-LED circular OLED dial (`NothingDial.qml`), refined `Doto` + `JetBrains Mono` `%` typography, and expanded the curve to 12 rows.
- **Nintendo DS (`nds`)**: solar-cycle 9-step 4-cell battery gauge (`NdsStatusRules.js`) and compact right-aligned status bar (`[Signal] [Battery] [Clock]`).
- **Nintendo Wii (`wii`)**: rebuilt textures, dock, buttons, and weather icons from authentic upstream Wii assets (`tools/vendor/wii/`).
- **Xbox 360 (`xbox360`)**: replaced text `Dark`/`Light` switcher with an icon-only metallic orb toggle.
- **Widget icon**: redesigned angled-split `org.sunreactor.plasma.svg` and monochrome `-symbolic.svg` with night stars.

### Fixed
- Auto-closes an open `ThemePicker` popover when the Plasma panel popup collapses.

## [0.14.1] - 2026-11-27

### Changed
- **Plasma skins**: removed the `NDS` top-bar badge from `nds`; rebuilt `xbox360` and `nothing` skins from authentic upstream assets (`tools/vendor/`).

### Fixed
- **Laptop eDP discovery**: ignored expected `Invalid display` DDC records for internal panels (`eDP`, `LVDS`, `DSI`) and missing `ddcutil` in TUI setup.
- **Installer (`install.sh`)**: fixed piped `curl | bash` runs to fetch and build the Plasma widget from the matching release tag archive.

## [0.14.0] - 2026-11-27

### Added
- **Xbox 360 skin & bundled fonts**: `xbox360` theme/skin, `Chakra Petch` & `Doto` fonts, `sunreactorctl hold clear`, configurable cloud dimming (`0..=50%`), `sunreactorctl doctor --report`, XDG autostart / OpenRC / runit / AUR packaging, `CommitThrottle.qml`, `admit_write`, and `CLOCK_BOOTTIME` step compensation.

### Changed & Fixed
- Hardened DDC readback trust (`±1%` tolerance, VCP max scaling, 15m probe cadence, `flock` queueing), `flock` control socket locking, headless Xvfb/QML QA tooling, and per-display range controls across all 15 skins.

## [0.13.0] - 2026-10-16

### Added & Changed
- **Shared TOML theme registry & Plasma redesign**: 40 built-in themes + user overrides (`~/.config/sunreactor/themes/`), `sunreactorctl theme` CLI/IPC commands, modular Plasma skin/pixel architecture, and automated Xvfb layout QA suite.

## [0.12.2] - 2026-09-28

### Added & Changed
- Added per-monitor `min_pct`/`max_pct` sliders in the Plasma popup, glare-free retro dark substrates, and offline first-poll status reporting.

## [0.12.1] - 2026-09-27

### Fixed
- Aligned release archive naming, binary version validation, `sunreactord.service` bundling, static musl builds, and atomic installer rollback.

## [0.12.0] - 2026-09-25

### Added & Changed
- **Runtime hardening & Plasma integration**: DRM sysfs power gating, 15 s wake probes, per-device exponential backoff (`5s`–`300s`), bounded IPC framing (`64 KiB`), atomic config reloads, orthographic globe projection, modular TUI workspaces, and the initial Plasma 6 widget.

## [0.1.0] - 2026-07-11

### Added
- Initial release of SunReactor daemon, CLI, `ratatui` TUI, OpenWeather cloud dimming, DDC/CI & sysfs/brightnessctl backends, and systemd user service installer.
