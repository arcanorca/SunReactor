# Brightness on Linux desktops

Who owns brightness on each desktop, and which path SunReactor takes there.
Researched in December 2026.

Every statement carries its evidence:

- **[source]** read in the project's source or documentation
- **[tested]** observed by running it
- **[not verified]** inferred or reported, not checked

Versions read: Plasma 6.8.4 (PowerDevil, KWin, libkscreen), Mutter and
gnome-shell development branches (51.x/52), gnome-settings-daemon, systemd 262,
elogind, cosmic-settings-daemon, Hyprland, niri, wlroots. The only live desktop
was Plasma 6.8.4 with two external monitors and DDC/CI disallowed in KDE.

## What SunReactor does

The path is chosen per monitor at every write, so hotplug, a restarted desktop
service or a changed KDE setting is followed without a restart.

| Monitor | Order |
|---|---|
| Internal panel | KDE, logind, sysfs, brightnessctl |
| External monitor | KDE, ddcutil |

A path that cannot serve the monitor is skipped and the next one is used in the
same write. `sunreactorctl status` shows `path=` with the reason once the daemon
has written the monitor, and `sunreactorctl doctor` reports the path a write
would take (`SR-PATH`).

One path can be pinned per monitor. A pinned path has no fallback.

```toml
[[monitors]]
control_path = "ddcutil"  # desktop | logind | sysfs | brightnessctl | ddcutil
```

`ddcutil` applies to `ddc` monitors; `logind`, `sysfs` and `brightnessctl` to
`backlight` panels. `desktop` currently means KDE.

A brightness the user sets with the desktop's own controls opens the usual
external-change hold at once (KDE and GNOME). Without a session bus (TTY,
system service, daemon started before the desktop) the direct paths are used and
the desktop is tried again at the next write.

## KDE Plasma

**Owner.** KWin decides how each output's brightness is made; PowerDevil holds
the hardware access (backlight helper, DDC/CI) and publishes the public API.
KWin drives the hardware of an external monitor only when the monitor answers
DDC/CI, "DDC/CI" is allowed for it in Display settings, and HDR is off.
Otherwise it dims the picture in the compositor. [source]

**API.** `org.kde.ScreenBrightness` on the session bus, since Plasma 6.2.
One object per KWin output with `Label`, `IsInternal`, `Brightness`,
`MaxBrightness`, `SetBrightnessWithContext` and the signal
`BrightnessChanged(display, value, sender, context)`. [source]

- Outputs that are only dimmed in software are listed too, so the service
  alone does not say whether a write reaches the hardware. [tested]
- Object names (`displayN`) are counters and change when a monitor returns.
  `Label` is the EDID vendor and model, without a serial number. [source]
- `Brightness` is KWin's stored setting, not a reading of the monitor. [source]

**Idle dimming.** A KWin dimming ratio; `Brightness` keeps the undimmed value.
On DDC/CI monitors the dimming is applied in software only. [source]

**Wake.** KWin applies its stored value to a brightness device when it assigns
the device and when its own value changes. With DDC/CI allowed this is what
competes with a daemon that writes DDC behind its back. [source] for the
assignment, [not verified] for the timing on wake.

**Path.** KDE is used when all of these hold, otherwise the next path:

1. The configured monitor is proven by EDID to be on one connector, and exactly
   one KDE display carries its model name. Two connected monitors with the same
   model are never guessed. A panel needs exactly one internal connector and one
   internal KDE display. [tested against mocks]
2. `kscreen-doctor -j` shows that output enabled, with a brightness, not in HDR,
   and for external monitors with `ddcCiAllowed`. [source]

`kscreen-doctor` reports those two fields since Plasma 6.4, so external
monitors on 6.2 and 6.3 stay on ddcutil. [source] It needs a Wayland session;
on Plasma X11 the KDE path is not used. A daemon started before the desktop
takes `WAYLAND_DISPLAY` from the systemd user manager. [tested against mocks]

Writes carry the context `sunreactor` and suppress the on-screen indicator.
Counted as the user's choice: brightness keys and other clients such as the
Plasma applet. Not counted: our own writes, power-profile switches, and changes
without a sender (values KWin restores or observes, including the System
Settings slider, which the regular probe still notices). [source]

Limits on this path:

- Changes made with the monitor's own buttons are not seen: KDE answers reads
  with its stored value. [source]
- A sleeping monitor still "answers", so it is not detected as unreachable.
  [source]
- KWin ignores a write equal to its stored value, so it does not reach the
  hardware again. [source]

## GNOME

**Owner.** Mutter drives internal panels through the kernel backlight, writing
with logind. It has no DDC/CI, so external monitors are nobody's: ddcutil.
From GNOME 49 gnome-shell owns the brightness scale, saves it per monitor,
restores it when monitors change, and dims on idle. [source]

**API.**

| Interface | Versions | Notes |
|---|---|---|
| `org.gnome.SettingsDaemon.Power.Screen` | up to 48 | removed in 49 [source] |
| `org.gnome.Mutter.DisplayConfig.SetBacklight` | 47 to 51 | removed on the development branch for 52 [source] |
| `org.gnome.Shell.Brightness` | 49 and later | signal `BrightnessChanged`, sent for the slider and keys only; no value [source] |

**Wake and external writes.** Mutter watches backlight udev events. gnome-shell
adopts a brightness written by someone else as the current value, saves it, and
turns its own dimming off. [source] `SetBacklight` from another program is
treated the same way. [source]

**Path.** logind for panels, ddcutil for monitors. Mutter's `SetBacklight`
keeps no more desktop state than a logind write and is going away, so it is not
used. On `BrightnessChanged` SunReactor reads the panel and holds that value.
[tested against mocks only; no GNOME session was available]

GNOME's idle dimming lowers the panel itself. Whether a probe during dimming is
taken for a user change is [not verified].

## COSMIC

cosmic-settings-daemon drives the best internal backlight through logind and
follows udev events. Only without a backlight does it use DDC/CI, writing all
external monitors at once, and its D-Bus service has one brightness property for
everything, not one per display. [source] Idle dimming is [not verified].

**Path.** logind for panels, ddcutil for monitors.

## Hyprland, niri, Sway and other wlroots compositors

No compositor brightness API: Hyprland and niri contain no backlight or DDC
control, and wlroots has no brightness protocol (only gamma and output power).
[source] Brightness keys and idle dimming are the user's own commands, usually
`brightnessctl`; niri's default config binds it, and hypridle's example config
dims with `brightnessctl -s` and restores with `brightnessctl -r`. [source]

**Path.** logind for panels, ddcutil for monitors. An idle dimmer of this kind
writes the panel directly, so SunReactor may take a dimmed value for a user
change. [not verified]

## Xfce, Cinnamon, MATE, Budgie, LXQt

Not researched. SunReactor uses logind for panels and ddcutil for monitors.

## logind and the service sandbox

- `org.freedesktop.login1.Session.SetBrightness(subsystem, name, value)` exists
  since systemd 243 and in elogind. The caller must own the session (or be root)
  and the session must be active on its seat. [source]
- `/org/freedesktop/login1/session/auto` resolves to the user's graphical
  session from a user service. [tested]
- The shipped unit sets `ProtectKernelTunables`, which mounts `/sys` read-only.
  Direct sysfs writes therefore fail inside the unit; logind is the path that
  works there, and `control_path = "sysfs"` does not. [tested]
- Under the unit's hardening options the bus calls work: the mock-bus tests,
  writes included, run there; `doctor` read the live KDE service without
  `WAYLAND_DISPLAY` in its environment, and `busctl` the live logind session.
  [tested] No backlight panel was available, so a real logind write is
  [not verified].

`systemd-backlight` restores the panel level it saved at shutdown when the
machine boots. [source]
