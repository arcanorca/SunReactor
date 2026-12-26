# KDE Plasma widget

The widget is a Plasma 6 panel item with a popup. It is a QML package plus a small C++ plugin that talks to the daemon's control socket. It does no brightness logic and never touches hardware: it shows what `sunreactord` is doing and sends the same commands as `sunreactorctl`.

The popup has a Brightness page (day curve, one slider per display, automation mode with the next scheduled step) and a Weather page (conditions, forecast, sun times). The panel can show a weather icon, a brightness readout, a small curve or a ring gauge.

When another desktop control changes a display's brightness, its row shows an external-hold badge with the remaining time and a one-click cancel control. Cancelling clears that monitor's hold through the same bounded IPC queue used by the other popup commands; automatic brightness then resumes with the configured smooth transition.

The widget follows the terminal UI's theme by default, or you can pin another theme. Many themes have their own layout and weather icons; the rest use a layout chosen by theme family. The picture below is the default, Breeze. Everything is drawn with QML shapes and a few C++ items, no bitmap assets for the vector themes. Internals and the design notes are in [`DESIGN.md`](../plasma/org.sunreactor.plasma/DESIGN.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/widget-breeze-dark.png">
  <img src="images/widget-breeze-light.png" width="400" alt="Plasma widget in the Breeze theme, brightness page">
</picture>

Other themes are shown in [THEMES.md](THEMES.md#8-screenshots).

### Language

Open **Configure SunReactor → General → Language** or press **5** in the TUI, select **Language** and press
**Enter**. Use the arrow keys or Page Up and Page Down to browse, then Enter to apply or Esc to cancel.
The selection takes effect immediately in both interfaces, including other running instances. It is saved in
`$XDG_CONFIG_HOME/sunreactor/language` (normally `~/.config/sunreactor/language`) independently of the daemon.

**System default** lets Plasma use its language preferences and the TUI use the terminal session’s message
locale. The TUI checks the colon-separated `LANGUAGE` list, then `LC_ALL`, `LC_MESSAGES` and `LANG`.
An explicit C or POSIX locale uses English. Unsupported languages fall back to English. Terminal font support
and text direction depend on the terminal emulator.

### Requirements
- Plasma 6 with KF6 (Kirigami, KPackage, KI18n) and Qt 6 (Core, Gui, Qml, Quick, Network)
- No compiler or development packages when the release has a prebuilt widget for your system (x86_64 or aarch64, glibc, Qt 6.8 or newer)
- To build from source: CMake 3.22 or newer, `extra-cmake-modules` 6.0 or newer, a C++20 compiler, gettext and the Qt 6 and KF6 I18n development files
- `sunreactord` from this version for themes and the day curve (older daemons still work, see Troubleshooting)

### Install
Piped from GitHub (`curl ... | bash`), the installer downloads the prebuilt widget of the release, checks its SHA-256 and installs it. From a clone, it builds the widget from that source:

```bash
./install.sh                    # installs the widget when plasmashell and kpackagetool6 exist
./install.sh --with-plasma      # try even when those tools are not found
./install.sh --no-plasma        # skip the widget
./install.sh --dry-run          # print what the widget step would do; change nothing
systemctl --user restart plasma-plasmashell.service   # the installer never restarts plasmashell
```

The widget step is independent of daemon service supervision. On a desktop
without a usable systemd user manager, the daemon installer uses
`~/.config/autostart/sunreactord.desktop`; the Plasma QML environment file
above is still generated and the suggested plasmashell restart command is
printed for the user.

When it builds, it first prints the one package command for your distribution. The step stages the plugin in a temporary directory, copies the plugin and the QML module under `~/.local`, replaces the widget package in one piece, keeps the previous widget in `~/.local/share/sunreactor-backups/`, and clears `${XDG_CACHE_HOME:-~/.cache}/plasmashell/qmlcache` so stale QML/JS bytecode cannot break newly installed modules. When `plasmashell` is running, it warns you to restart it (`systemctl --user restart plasma-plasmashell.service` or `plasmashell --replace`). A failed widget step is reported and never fails the installation or rolls back the daemon; a failed build keeps its log in `~/.cache/sunreactor/plasma-widget-build.log`.

By hand, from the repository root:

```bash
cmake -S plasma/org.sunreactor.plasma -B build/plasma -DBUILD_TESTING=OFF -DCMAKE_INSTALL_PREFIX="$HOME/.local"
cmake --build build/plasma -j"$(nproc)"
cmake --install build/plasma
rm -rf "${XDG_CACHE_HOME:-$HOME/.cache}/plasmashell/qmlcache"
systemctl --user restart plasma-plasmashell.service
```

`cmake --install` places the files here:

| Part | Location |
|---|---|
| C++ plugin | installed only inside the QML module (found via `$ORIGIN` RUNPATH) |
| QML module | `~/.local/<Qt QML relative path>/org/sunreactor/plasma/` (`qmldir`, `libsunreactorpluginplugin.so`, `libsunreactorplugin.so`, `sunreactorplugin.qmltypes`) |
| Widget package | `~/.local/share/plasma/plasmoids/org.sunreactor.plasma/` |
| Application icon | `~/.local/share/icons/hicolor/scalable/apps/` |

The installer derives the system Qt 6 QML directory in this order: `qtpaths6 --query QT_INSTALL_QML`, `qmake6 -query QT_INSTALL_QML`, then a distro layout fallback (`/usr/lib64/qt6/qml`, `/usr/lib/qt6/qml`, or the matching `/lib*` path). It passes the relative part (for example `lib/qt6/qml` or `lib64/qt6/qml`) as `-DKDE_INSTALL_QMLDIR`, so the user plugin follows the host's `lib` versus `lib64` layout. The selected path is recorded in `~/.config/sunreactor/plasma-qml-dir` and in `~/.config/environment.d/10-qml-import-path.conf` when that file does not already exist.

The installer owns `~/.config/plasma-workspace/env/sunreactor.sh`. It exports both `QML_IMPORT_PATH` and `QML2_IMPORT_PATH`, prepending the selected directory only when it is not already present; rerunning the installer therefore does not add duplicates or overwrite other environment files. If a running systemd user manager rejects `systemctl --user set-environment`, the installer reports a warning and the session file remains the recovery path.

**KF6 partial-upgrade caveat.** If CMake prints `Plasma not found: the plasmoid package will not be installed`, it could not load Plasma's CMake package. That usually means a half-finished upgrade of the KDE Frameworks and Plasma set. The plugin still builds and installs. Finish the upgrade and run CMake again, or install the package with `kpackagetool6 --type Plasma/Applet --install plasma/org.sunreactor.plasma/package`. The installer does not depend on Plasma's CMake package: it copies the package itself and validates it with `kpackagetool6` when that is present.

### Settings
The configure dialog of the widget holds these settings:

| Section | Keys | Meaning |
|---|---|---|
| General | `showTemperature`, `showSolarElevation` | show the outside temperature and the sun's elevation |
| General | `defaultSuspendMinutes`, `overrideDurationMinutes` | default pause length and how long a manual override lasts (0 = until resumed or never) |
| General | `socketPath` | empty uses the daemon's default socket under `XDG_RUNTIME_DIR` |
| Weather | Maximum cloud dimming | 0..=50% daylight reduction under full cloud cover; applied to the daemon immediately and disabled while it is offline |
| Appearance | `themeMode`, `pinnedTheme` | follow the terminal UI's theme, or pin one (see [THEMES.md](THEMES.md#5-how-the-plasma-widget-uses-themes)) |
| Appearance | `accentOverride`, `densityOverride`, `pixelScale`, `rendererOverride` | override the theme's accent, density, art-pixel size and renderer |
| Appearance | `colorMode` | follow the system colours, always light, always dark, or by the sun |
| Appearance | `uiScale` | interface scale in percent (0 = automatic); also set by resizing the popup at an edge or corner: Plasma resizes the window, the content follows its width (its height for the top or bottom edge), between 60 % and what fits the screen, and the value is stored when the button is let go (let go over another program's window, when the pointer is back or the popup closes: Qt passes on no other sign) |
| Appearance | `xboxDarkMode`, `nothingLightMode`, `macosLightMode`, `braunLightMode` | old per-skin switches: read once into `colorMode`, then cleared |
| Appearance | `weatherIconStyle` | `auto`, `modern`, `line`, `solid` or `pixel` weather icons |
| Appearance | `moduleOrder`, `hiddenModules` | popup modules in order, and the ones to hide (`telemetry` starts hidden) |
| Panel | `panelMode`, `panelDisplay` | `sky`, `readout`, `sparkline` or `ring`, and the display it describes (empty = average of all) |

### Popup size
Plasma stores a popup size for each applet as `popupWidth` and `popupHeight` in the applet's `[Configuration]` section of `~/.config/plasma-org.kde.plasma.desktop-appletsrc`. The widget fits its popup window to the page on screen itself, so a stored height no longer keeps the window too tall or too short when the page changes. Plasma still records the size; after a resize the scale decides it.

### Troubleshooting
- **The popup does not fit, or keeps a wrong height.** Stop plasmashell (`systemctl --user stop plasma-plasmashell.service`). Delete the `popupHeight=` and `popupWidth=` lines in the `[Containments][N][Applets][M][Configuration]` section of the widget's applet (the one whose `plugin=org.sunreactor.plasma`). Start plasmashell again. Do not edit the file while plasmashell runs, because it rewrites the file.
- **Text or art looks wrong after a scale change.** Text and pixel art follow Plasma's display scale and font DPI. Pixel themes size their art to the device pixel ratio while `pixelScale` is 0; set it to 1 to 6 to choose a size. If text clips at a fractional scale, check Plasma's display scale and font settings first.
- **Plasma reports a QML import error for `org.sunreactor.plasma`.** Plasma cannot see the QML module directory. Check `~/.config/sunreactor/plasma-qml-dir`, `~/.config/plasma-workspace/env/sunreactor.sh`, and (when systemd is available) `systemctl --user show-environment | grep QML`. Log in again after changing the environment file.
- **The daemon is older than the widget.** The widget keeps running. It uses the theme in the daemon's flat fields, hides the light cycle because there is no day curve, and shows a pinned theme as followed, with a note in the settings. To get themes and the day curve, install `sunreactord` from this version and restart it with `systemctl --user restart sunreactord.service`.
- **The widget shows offline.** Check `systemctl --user status sunreactord.service` and `sunreactorctl status`.

Test and screenshot tooling is described in [`DESIGN.md`](../plasma/org.sunreactor.plasma/DESIGN.md) (section 7) and, when present, `plasma/org.sunreactor.plasma/tools/qa.sh`.
