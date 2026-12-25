# Theme authoring

A theme is one TOML file. It defines the colours and presentation tokens used by
the terminal UI, by the daemon's IPC (`status.theme`, `get_theme`) and by the
KDE Plasma 6 widget. Built-in themes are compiled in; your own themes are plain
files you can copy, edit and validate without rebuilding anything.

The reference implementation is `src/theme/` (parser and validation in
`file.rs`, lookup in `registry.rs`). The widget-side design is in
`plasma/org.sunreactor.plasma/DESIGN.md`, sections 2 and 4.

## 1. Where themes live

| Source | Location | Notes |
|---|---|---|
| Built-in | embedded in the binaries from `src/theme/builtin/*.toml` | the themes listed in section 7 |
| User | `~/.config/sunreactor/themes/<id>.toml` | the file name must equal `id` |

A user file shadows a built-in with the same `id`. Remove the user file to get
the built-in back. Only a lower-case `.toml` extension is loaded; a file ending in
`.TOML` or `.Toml` is reported and ignored.

`tui.theme` in `config.toml` holds a theme id. Lookup accepts an id or any alias,
ignores case, treats `-` and spaces as `_`, and when that is unambiguous also
ignores `_` altogether, so `vfdhifi` finds `vfd_hifi`. Legacy names such as
`workbench` or `dmg` keep working through aliases.

## 2. File format

Every key below is shown with its default or allowed values. Only `id`, `name`,
`family` and the ten palette colours are required (after `extends`, see 2.6).

```toml
id      = "moss_console"        # required; [a-z0-9_]+, max 48 chars, == file stem
name    = "Moss Console"        # required; 1..=64 printable characters
aliases = ["moss"]              # optional; max 16, each [a-z0-9_]+, unique
family  = "terminal"            # required; pixel | instrument | terminal | desktop
group   = "editor"              # optional; desktop | editor | hardware | scifi | retro
extends = "gruvbox"             # optional; id or alias of another theme

[palette]                       # every key required, "#rrggbb"
bg               = "#1d2021"
fg               = "#ebdbb2"
accent           = "#b8bb26"
secondary_accent = "#8ec07c"
border_active    = "#d79921"
border_inactive  = "#504945"
text_muted       = "#a89984"
success          = "#b8bb26"
warning          = "#fabd2f"
error            = "#fb4934"

[palette_light]                 # optional; a second, light palette with the same ten keys

[tui]                           # optional
glyph_style = "rounded"         # rounded | pixel (default rounded)

[widget]                        # optional; every key optional
renderer    = "terminal"        # pixel | vector | terminal | native
font        = "mono"            # bitmap8 | bitmap_vga | mono | sans | display
pixel_scale = 0                 # 0..=6; 0 = automatic from the device pixel ratio
shades      = ["#1d2021", "#504945", "#a89984", "#ebdbb2"]   # 2..=16, dark to light
density     = "compact"         # compact | comfortable
border      = "line"            # none | line | bevel | inset | double
radius      = 0                 # 0..=24 logical px; ignored by the pixel renderer
dither      = "none"            # none | bayer2 | bayer4
glow        = 0.0               # 0.0..=1.0
modules     = ["telemetry", "curve", "displays", "automation", "weather", "forecast", "suntimes"]
```

### 2.1 Top-level keys

- **`id`** is the theme's identity. It must equal the file stem of a user theme,
  and it is never inherited through `extends`.
- **`name`** is the label shown in the picker and in `theme list`. It may be
  inherited from the `extends` base when omitted.
- **`aliases`** are alternative names. An alias may not equal the theme's own id
  and may not be used by any other theme's id or alias. Aliases are never
  inherited.
- **`family`** selects the widget defaults (2.5). It may be inherited from the
  base when omitted.
- **`group`** is the heading the theme is listed under in the widget's picker and
  settings, the terminal UI and `theme list`, in the order Desktop, Editor
  palettes, Hardware, Sci-Fi, Retro. When omitted it follows the family: `desktop` →
  `desktop`, `terminal` → `editor`, `instrument` → `hardware`, `pixel` → `retro`.

### 2.2 `[palette]`

Ten colours, all `#rrggbb` (either case is accepted, output is lowercase):

| Key | Used for |
|---|---|
| `bg` | background of the popup and the terminal UI |
| `fg` | primary text and the strongest shade |
| `accent` | the main highlight (active values, the current selection) |
| `secondary_accent` | second highlight and secondary series |
| `border_active` | focused borders and the active tab |
| `border_inactive` | idle borders, rules and grid lines |
| `text_muted` | labels, captions and units |
| `success`, `warning`, `error` | the status dot: the daemon state (live, paused or manual, offline) |

### 2.3 `[palette_light]`

`[palette]` is the theme's only palette, or its dark one. A theme that also has
a light look adds `[palette_light]` with all ten keys; the widget's **Light or
dark** setting (`colorMode`) then chooses between the two:

| `colorMode` | Palette |
|---|---|
| `auto` (default) | follows the Plasma colour scheme, live |
| `light`, `dark` | that palette |
| `sun` | light between local sunrise and sunset, dark otherwise |

The terminal UI always uses `[palette]`. Older widgets ignore the light palette.

### 2.4 `[tui]`

- **`glyph_style`**: the digit face of the large brightness numbers on the
  terminal UI's Automation tab: `rounded` (default) or `pixel`. Only the terminal
  UI reads it.

### 2.5 `[widget]` and the family defaults

Keys the file leaves out are filled from the family:

| family | renderer | font | border | radius | dither | glow | density |
|---|---|---|---|---|---|---|---|
| `pixel` | pixel | bitmap8 | line | 0 | bayer4 | 0.0 | compact |
| `instrument` | vector | sans | line | 4 | none | 0.0 | comfortable |
| `terminal` | terminal | mono | line (box drawing) | 0 | none | 0.0 | compact |
| `desktop` | native | sans | line | 5 | none | 0.0 | comfortable |

Defaults that do not depend on the family:

- `pixel_scale = 0` (automatic)
- `modules` = all seven, in the order shown above
- `shades` = the four colours `bg`, `border_inactive`, `text_muted`, `fg`, sorted
  by luminance (dark to light), when the file gives none

Every key in `[widget]` is validated: unknown keys anywhere in the file are errors.

What each key controls:

- **`renderer`**: how the widget draws the popup. `pixel` builds the art on a
  pixel grid (bitmap glyphs, dithering, `pixel_scale`), `vector` uses ordinary
  shapes and text, `terminal` lays out a character grid like a TUI, `native` is a
  normal desktop widget: Plasma controls and the system font (see section 6).
- **`font`**: the text face. `bitmap8` and `bitmap_vga` are pixel fonts and are only
  drawn at their native size; `mono`, `sans` and `display` are vector faces from
  the bundled fonts. The `native` renderer ignores it and uses the system font.
- **`pixel_scale`**: art-pixel size in logical px when the renderer is `pixel`
  (1 to 6). `0` picks a size from the display scale.
- **`shades`**: the dark-to-light tone ramp the widget draws with.
- **`density`**: spacing of the popup rows and modules.
- **`border`**: frame style around modules: `none`, `line`, `bevel`, `inset`, `double`.
- **`radius`**: corner radius of modules and cards (ignored by `pixel`).
- **`dither`**: `none`, `bayer2` or `bayer4`, used by the pixel renderer.
- **`glow`**: phosphor or tube bloom from `0.0` (none) to `1.0`.
- **`modules`**: the popup modules, in order, each at most once, at least one.
  `telemetry` is the status line, `curve` the light cycle, `displays` the
  per-display rows, `automation` the mode and next milestone, `weather`,
  `forecast` and `suntimes` the weather tab. A theme that lists modules for both
  tabs gets the tab bar; otherwise everything shows on one page.

### 2.6 `extends`

`extends = "<id or alias>"` starts from another theme and overrides only what the
file sets:

- the palettes, `[widget]` and `[tui]` merge key by key;
- `name`, `family` and `group` are inherited when omitted;
- `id` and `aliases` are never inherited;
- chains are followed up to 8 levels. A cycle, an unknown base, or a chain that
  is too deep is an error that names the chain;
- a base that is a user file which cannot be read or parsed is an error too: the
  built-in of the same name is not used in its place.

`sunreactorctl theme export <id>` writes a standalone file (no `extends`) that
you can use as the starting point instead.

### 2.7 Limits and errors

| Limit | Value |
|---|---|
| file size | 64 KiB |
| `name` | 1 to 64 printable characters; no control, bidirectional or other invisible characters (the joiners U+200C and U+200D are allowed) |
| user theme files | 256; a directory is read up to 4096 entries |
| `id` and each alias | `[a-z0-9_]+`, id at most 48 characters |
| `aliases` | at most 16 |
| `pixel_scale` | 0 to 6 |
| `radius` | 0 to 24 |
| `glow` | 0.0 to 1.0 |
| `shades` | 2 to 16 colours |
| `extends` depth | 8 |

Validation reports every problem in one pass, with the file name and the key.
For example:

```text
theme file .../themes/broken_moss.toml is invalid:
  - palette.bg: `#1d202g` is not a #rrggbb colour
```

## 3. Worked example: a custom theme

This theme starts from Gruvbox, changes three colours, switches the terminal UI
to pixel digits and leaves the status line out of the popup. Save it as
`~/.config/sunreactor/themes/moss_console.toml`:

```toml
id      = "moss_console"
name    = "Moss Console"
aliases = ["moss"]
extends = "gruvbox"      # inherit the palette and [widget] keys of gruvbox
family  = "terminal"     # family defaults fill any [widget] key neither file sets

[palette]
bg               = "#1d2021"
accent           = "#b8bb26"
secondary_accent = "#8ec07c"

[tui]
glyph_style = "pixel"

[widget]
glow    = 0.15
modules = ["curve", "displays", "automation", "weather", "forecast", "suntimes"]
```

Then check it and use it:

```bash
sunreactorctl theme validate ~/.config/sunreactor/themes/moss_console.toml
sunreactorctl theme show moss                # resolved palette and widget tokens
sunreactorctl theme set moss                 # writes tui.theme and reloads the daemon
```

`theme show` prints the colours after `extends` has been applied, so it is the
quickest way to see what a theme really resolves to.

## 4. Using themes

### 4.1 `sunreactorctl theme`

| Command | What it does |
|---|---|
| `theme list [--json]` | Every theme with id, family, source and name. The configured `tui.theme` is marked `*`. `--json` prints the daemon-shaped summaries. |
| `theme show <id> [--json]` | The resolved theme: source, `extends`, palette and every `widget` token, with family defaults applied. |
| `theme set <id>` | Writes the canonical id into `tui.theme` in `config.toml`, then asks a running daemon to reload. Works offline too; only the save happens. |
| `theme validate [file]` | With no argument, checks every user theme file and reports broken ones. With a file, checks that file against the built-ins and the user directory (so `extends` and alias clashes are caught). Exits non-zero on any error. |
| `theme export <id>` | Prints a complete standalone theme with comments on how to make it your own. |

Unknown ids fail with the nearest matches. For example,
`sunreactorctl theme show dracla` suggests `dracula`.

### 4.2 When a change takes effect

- **Daemon**: it reads the user theme directory when it starts and again on every
  `reload_config` (`sunreactorctl reload-config`, `theme set`, or a save from the
  terminal UI). A broken file is logged and skipped; the other themes still load.
- **Terminal UI**: it loads the registry when it starts. After adding or editing
  a user theme, restart `sunreactorctl tui`.
- **Plasma widget**: it reads the theme from the daemon's `status.theme` and
  refreshes it with the daemon. A pinned theme is fetched again when the popup
  opens, on config reload, and every 10 minutes.

A broken or unknown theme falls back to the built-in with the same id (or `breeze`); it never stops brightness automation. `sunreactorctl theme validate` and `config validate` tell you what is wrong.

Scripts can read themes and the day curve over the control socket (`list_themes`, `get_theme`, `day_curve`); the request shapes are in `src/ipc/protocol.rs`.

## 5. How the Plasma widget uses themes

The widget has a theme source and a set of overrides. It never reads the
config file itself; the daemon is the single source of truth.

### 5.1 Follow or pin

- **Follow** (`themeMode = "follow"`, the default): the widget shows the theme
  the terminal app saved, which is the daemon's `status.theme`. Changing the
  theme in the terminal changes the widget.
- **Pin** (`themeMode = "pinned"`, `pinnedTheme = "<id>"`): the widget shows that
  theme whatever the terminal uses, fetched with `get_theme`. A missing theme or
  an older daemon makes the widget fall back to following, and the settings page
  says why.

The theme button at the right end of the tab row shows a swatch of the active
theme, a dot while following, a lock while pinned, and a warning when the daemon
fell back.

### 5.2 Overrides

These settings change the look without changing the theme file:

| Setting | Values | Effect |
|---|---|---|
| `accentOverride` | `#rrggbb` or empty | replaces the theme's accent |
| `densityOverride` | `compact`, `comfortable` or empty | replaces `density` |
| `pixelScale` | 0 to 6 (0 = theme / automatic) | art-pixel size for the pixel renderer |
| `rendererOverride` | `pixel`, `vector`, `terminal`, `native` or empty | replaces `renderer`; `native` shows any palette (Nord, Dracula, Gruvbox...) as a normal desktop widget |
| `colorMode` | `auto`, `light`, `dark`, `sun` | picks the palette of a theme that has a light one (2.3) |
| `moduleOrder` | module ids in display order (empty = theme order) | reorders the popup |
| `hiddenModules` | module ids (default: `telemetry`) | hides modules whatever the order |

`telemetry` starts hidden because the status lamp in the tab row stands in for
it. Show it from the settings if you want the full status line.

### 5.3 Weather icon styles

The widget's `weatherIconStyle` chooses the weather icon set for both the panel
and the popup:

| Value | Look |
|---|---|
| `auto` (default) | the theme's own weather art, such as Wii channel art, DS cartoon art or Luna icons for XP |
| `modern` | full-colour icons that look the same in every theme |
| `line` | outline icons |
| `solid` | filled icons |
| `pixel` | 16 px pixel-art sprites |

## 6. Native themes

The `native` renderer has one shared skin (`contents/ui/skins/native/`). The
controls are always Plasma's, so keys, accessibility and metrics come with them.
A desktop theme is its TOML palettes plus, only where its toolkit looks
different, a small style file named in `modules/Modules.js`:

```js
var NATIVE_STYLES = { "adwaita": NATIVE_DIR + "AdwaitaStyle.qml" };
```

```qml
// skins/native/AdwaitaStyle.qml
import QtQuick

NativeStyle {
    id: style
    radius: 9
    card: Rectangle { radius: 12; color: style.controlColor; border.color: style.outline }
}
```

| Property | Replaces |
|---|---|
| `radius`, `buttonHeight`, `horizontalPadding`, `verticalPadding`, `grooveHeight`, `handleSize`, `cardPadding` | metrics (logical px) |
| `secondaryText`, `outline`, `separator`, `trackColor`, `controlColor` | colour roles derived from the palette |
| `checkedText`, `currentTabText` | the text of a pressed or checked button and of the current tab |
| `controlWeight` | the text weight of buttons and tabs |
| `modeSpacing` | the gap between the mode segments (0 joins them) |
| `rowSeparators` | lines between the rows of a card (a boxed list) |
| `sliderGroove`, `sliderHandle` | the slider |
| `modeBackground` | a segment of Automatic, Manual, Paused |
| `tabHighlight` | the tab indicator |
| `card` | the frame behind displays, weather, forecast and sun times (none by default) |
| `backdrop` | a gradient for the popup itself (none by default) |
| `buttonBackground` | every other button |
| `scrollHandle` | the page scrollbar |
| `symbolicWeather` | `true` for one-colour weather icons |

A part that draws a control reads it as `parent.host` (`hovered`, `down`,
`checked`, `visualFocus`, `position`, and for a mode segment `segment` of
`segments`). Keep a visible focus mark on `visualFocus`.

`breeze` draws nothing itself: in `colorMode = "auto"` it uses the live Plasma
colours and controls (`SYSTEM_COLOURS` in `Modules.js`); in the other modes it
uses the exact BreezeLight and BreezeDark values.

**Contrast.** In every theme styled after a toolkit other than Breeze, body,
muted and status text reach 4.5:1 on the background in both schemes. The accent
is the original's and stays below that in Adwaita and Yaru (3.5:1 to 4.2:1),
Arc (3.5:1 dark, 2.9:1 light) and Mint-Y (4.4:1 dark, 2.9:1 light), also where
the terminal UI writes a heading in it. Breeze keeps KDE's own colours. In light
Breeze the accent `#3daee9` on `#eff0f1` is 2.18:1 (slider fill, focus, checked
state), success and warning are about 2.5:1, and error and the secondary accent
are below 4.5:1 (3.7 and 4.1).

Where an original would not read, it is changed and nothing else is:

- Sweet draws its gradient (`#00f17d` to `#00f7d2`) on the slider fill and the
  tab line in both schemes; on the light track that is well below 3:1, so the
  knob and the percentage carry the value. Checked buttons take dark text, as
  near-white on `#00ba93` is about 2.5:1.
- Arc's checked buttons are filled a step deeper (`#3674c4`), so that its white
  text reaches 4.7:1.
- Oxygen sliders have no filled part, as in the original. Its light accent is
  darkened from KDE's `#43ace8`, which is 1.7:1 on the Oxygen window.

**Breeze Classic** is not a theme of its own: it differs from light Breeze in the
dark title bars and panel, which a popup does not have, and `breeze` follows it
live in `colorMode = "auto"`.

**Light and dark.** "Follow the desktop" follows the Plasma colour scheme, the
desktop the widget runs in. A GTK setting (`org.gnome.desktop.interface
color-scheme`) is not read, and the terminal UI always uses the dark palette: it
cannot tell whether a terminal is light.

### Sources

Only colours and measures are taken; no stylesheet, artwork or screenshot.

| Theme | Source and version | Licence of the source |
|---|---|---|
| `breeze` | KDE's BreezeLight and BreezeDark colour schemes, Plasma 6 | LGPL |
| `adwaita` | libadwaita 1.10.0, the stylesheet built into the library (GNOME 49+ look) | LGPL-2.1-or-later |
| `yaru` | Ubuntu's Yaru 26.10.3, `gtk/src/default/gtk-4.0` and the compiled package | GPL-3.0, LGPL, CC-BY-SA |
| `material` | Material Components for Android 1.14.0: baseline scheme, slider, button group, tab and card tokens | Apache-2.0 |
| `sweet` | EliverLara's Sweet, commit c405a6a (2026-08-13), `gtk-4.0/gtk.css` and `gtk-dark.css` | GPL-3.0 |
| `arc` | jnsh's Arc 20221218 (Debian `arc-theme` build), `Arc` and `Arc-Dark` gtk-4.0 | GPL-3.0 |
| `cosmic` | libcosmic, commit ea55b48 (2026-12-23): COSMIC Dark and Light palettes, their derivation rules, slider, tab, segmented control and list styles | MPL-2.0 |
| `fluent` | WinUI 3 (microsoft-ui-xaml commit b9cfd10, 2026-12-23): Windows 11 common theme resources, Slider and CornerRadius; system accent `#005fb8` / `#60cdff` | MIT |
| `oxygen` | KDE's plasma/oxygen, commit d7d3b6a (2026-12-17): `Oxygen` and `OxygenDark` colour schemes; measures from the Oxygen 6.8.4 widget style | GPL-2.0-or-later, LGPL |
| `elementary` | elementary/stylesheet, commit d46c5c6 (2026-12-11), and its 8.2.2 build: `gtk-4.0/gtk.css` and `gtk-dark.css`, Blueberry accent | GPL-3.0 |
| `mint` | linuxmint/mint-themes 2.4.9 (CachyOS `mint-themes` build), `Mint-Y` and `Mint-Y-Dark` gtk-4.0 | GPL-3.0 |

## 7. Built-in themes and flagship skins

The widget picks its layout by theme id first, then by renderer (the `native`
renderer always uses its shared skin). Three other cases exist:

- **Flagship skin**: the theme has its own folder under
  `plasma/org.sunreactor.plasma/package/contents/ui/skins/`, with its own
  telemetry, light cycle, displays, automation, weather, forecast and sun-times
  modules, and often its own tabs and weather icons. There are 11.
- **Instrument skin, own flavour**: the theme uses the shared instrument skin and
  picks its identity (VFD, Nixie, scope, ThinkPad, Braun) from the id and tokens.
- **Family default**: the theme uses the skin of its renderer (`skins/pixel`,
  `skins/terminal`, or the instrument skin for `vector`).

The registry contains the built-in themes below, in list order:

| id | name | group | family | renderer | widget skin |
|---|---|---|---|---|---|
| `adwaita` | Adwaita | Desktop | desktop | native | native skin, own style |
| `arc` | Arc | Desktop | desktop | native | native skin, own style |
| `breeze` | Breeze | Desktop | desktop | native | native skin |
| `cosmic` | COSMIC | Desktop | desktop | native | native skin, own style |
| `elementary` | elementary | Desktop | desktop | native | native skin, own style |
| `fluent` | Fluent | Desktop | desktop | native | native skin, own style |
| `macos` | macOS | Desktop | instrument | vector | flagship skin |
| `material` | Material 3 | Desktop | desktop | native | native skin, own style |
| `mint` | Mint-Y | Desktop | desktop | native | native skin, own style |
| `oxygen` | Oxygen | Desktop | desktop | native | native skin, own style |
| `sweet` | Sweet | Desktop | desktop | native | native skin, own style |
| `yaru` | Yaru | Desktop | desktop | native | native skin, own style |
| `ayudark` | Ayu Dark | Editor palettes | terminal | terminal | family default |
| `ayumirage` | Ayu Mirage | Editor palettes | terminal | terminal | family default |
| `catppuccinmocha` | Catppuccin Mocha | Editor palettes | terminal | terminal | family default |
| `dracula` | Dracula | Editor palettes | terminal | terminal | family default |
| `everforest` | Everforest | Editor palettes | terminal | terminal | family default |
| `grayscale` | Grayscale | Editor palettes | instrument | vector | family default |
| `gruvbox` | Gruvbox | Editor palettes | terminal | terminal | family default |
| `kanagawa` | Kanagawa | Editor palettes | terminal | terminal | family default |
| `materialocean` | Material Ocean | Editor palettes | terminal | terminal | family default |
| `monokai` | Monokai | Editor palettes | terminal | terminal | family default |
| `nightowl` | Night Owl | Editor palettes | terminal | terminal | family default |
| `nord` | Nord | Editor palettes | terminal | terminal | family default |
| `onedark` | One Dark | Editor palettes | terminal | terminal | family default |
| `rosepine` | Rosé Pine | Editor palettes | terminal | terminal | family default |
| `solarizeddark` | Solarized Dark | Editor palettes | terminal | terminal | family default |
| `terminal` | Terminal | Editor palettes | terminal | terminal | family default |
| `tokyonight` | Tokyo Night | Editor palettes | terminal | terminal | family default |
| `zenburn` | Zenburn | Editor palettes | terminal | terminal | family default |
| `braun` | Braun | Hardware | instrument | vector | instrument skin, own flavour |
| `casiodigital` | Casio Digital | Hardware | instrument | vector | flagship skin |
| `dreamcast` | Dreamcast | Hardware | instrument | vector | flagship skin |
| `nds` | Nintendo DS | Hardware | instrument | vector | flagship skin |
| `wii` | Nintendo Wii | Hardware | instrument | vector | flagship skin |
| `nixie` | Nixie | Hardware | instrument | vector | instrument skin, own flavour |
| `nothing` | Nothing | Hardware | instrument | vector | flagship skin |
| `oscilloscope` | Oscilloscope | Hardware | instrument | vector | instrument skin, own flavour |
| `ps3` | PlayStation 3 | Hardware | instrument | vector | flagship skin |
| `thinkpad` | ThinkPad | Hardware | instrument | vector | instrument skin, own flavour |
| `vfd_hifi` | VFD Hi-Fi | Hardware | instrument | vector | instrument skin, own flavour |
| `xbox360` | Xbox 360 | Hardware | instrument | vector | flagship skin |
| `cyberpunk` | Cyberpunk | Sci-Fi | instrument | vector | flagship skin |
| `hackergreen` | Hacker Green | Sci-Fi | terminal | terminal | flagship skin |
| `amber` | Amber | Retro | instrument | vector | family default |
| `amiga` | Amiga | Retro | pixel | pixel | family default, own weather icons |
| `classicmacintosh` | Classic Macintosh | Retro | pixel | pixel | family default |
| `commodore64` | Commodore 64 | Retro | pixel | pixel | family default, own frame and weather icons |
| `handheld` | Handheld | Retro | pixel | pixel | family default |
| `phosphorblue` | Phosphor Blue | Retro | instrument | vector | family default |
| `synthwave84` | Synthwave '84 | Retro | instrument | vector | flagship skin |
| `unixworkstation` | UNIX Workstation | Retro | instrument | vector | family default |
| `winxp` | Windows XP | Retro | instrument | vector | flagship skin |

Summary: 12 flagship skins (Casio Digital, Cyberpunk, Dreamcast, Hacker Green, macOS,
Nintendo DS, Nothing, PlayStation 3, Synthwave '84, Nintendo Wii, Windows XP,
Xbox 360), 5 instrument flavours (Braun, Nixie, Oscilloscope, ThinkPad, VFD
Hi-Fi), the native desktop themes and 25 family defaults.

Console, system and brand names belong to their owners. These themes are fan work, not made or endorsed by them.

## 8. Screenshots

The brightness page with the same demo data and the same moment in each theme, taken headless with the
fake daemon (`plasma/org.sunreactor.plasma/tools/shot.sh --scenario demo`), dark palette.

The Desktop group:

![The widget in Adwaita, Arc, Breeze, COSMIC, elementary, Fluent, macOS, Material 3, Mint-Y, Oxygen, Sweet and Yaru](images/themes-desktop.png)

Themes with their own layout, and Braun:

![The widget in Commodore 64, Windows XP, PlayStation 3, Dreamcast, Cyberpunk, Hacker Green, Synthwave '84, Xbox 360, Nintendo Wii, Casio Digital, Nintendo DS, Braun and Nothing](images/themes-own-layout.png)

Dreamcast, both pages:

![The widget in Dreamcast: the brightness page with an amber dot-matrix day curve and a slider per display, and the weather page with a sun behind a cloud](images/theme-dreamcast.png)

## 9. Troubleshooting

- **`unknown theme` with a suggestion**: check the spelling against
  `sunreactorctl theme list`. Ids are lowercase with underscores.
- **`theme file ... is invalid`**: run `sunreactorctl theme validate <file>`. The
  message names the key; `id` must match the file name exactly.
- **The widget says "not found" for a pinned theme**: the id does not exist in
  the daemon's registry. Fix the id or the user file, then reload.
- **The widget shows the wrong layout for a new theme**: the skin is chosen by id
  and then by renderer. A family default needs no code; a flagship skin needs the
  skin folder above.
- **A terminal-UI change does not appear**: restart `sunreactorctl tui`.
