# Brightness on Linux desktops

Who owns brightness on each desktop, and which path SunReactor takes there.
Researched in December 2026.

Every statement carries its evidence:

- **[source]** read in the project's source or documentation
- **[tested]** observed by running it
- **[not verified]** inferred or reported, not checked

Versions read: Plasma 6.8.4 (PowerDevil, KWin, libkscreen), Mutter and
gnome-shell development branches (51.x/52), gnome-settings-daemon, systemd 262,
elogind, cosmic-settings-daemon, Hyprland, niri, wlroots, and the default
branches of xfce4-power-manager, cinnamon-settings-daemon, Cinnamon,
mate-power-manager, budgie-desktop, lxqt-powermanagement, lxqt-config and
liblxqt as of December 2026. The only live desktop was Plasma 6.8.4 with two
external monitors and DDC/CI disallowed in KDE.

## Tested in containers

December 24, 2026, x86_64, `tests/distros/run.sh desktop` and `widget`. Each
desktop runs headless against the real daemon with a fake ddcutil, a fake panel
and a mock logind, so this shows which signals a compositor delivers, not what a
monitor does. All rows are [tested]; nothing here involved a real display.

| Desktop | Idle dim and return (ext-idle-notify) | Its locker reaches logind | Screens off reaches SunReactor | Result | Known limit |
|---|---|---|---|---|---|
| KWin 6.8.4 | yes | yes | yes (`org_kde_kwin_dpms`) | pass | |
| sway 1.12 | yes | no (swaylock) | no | pass | |
| labwc 0.20.3 | yes | no (swaylock) | no | pass | |
| river 0.5.2 | yes | no (swaylock) | no | pass | |
| GNOME Shell 51.2 | no: not offered | not verified | no | pass | no idle dim or away detection by SunReactor |
| X11 (Xvfb 26.1) | no | not run | not verified (no DPMS in Xvfb) | pass | `xprintidle` idle dim not verified |
| no desktop | no | not run | no | pass | |
| Hyprland 0.57.2 | not verified | not verified | not verified | cannot run | opens no socket headless |

"pass" means: after lock and unlock, screens off and on, and a connector leaving
and returning, every display held the scheduled brightness again (within 2 s
here), none was unknown and none was held as a user's choice. Where a compositor
reports nothing, a sleeping display shows `display_not_answering` until it
answers. Lock was also set directly in the mock logind, which every desktop
obeyed. Connector hotplug is faked through `status`; kernel uevents were not
tested.

A DDC monitor whose connector exposes no readable EDID is only read at the slow
reassert. A value changed while locked can then be taken for the user's choice
and held for 30 minutes.

Status bar: the [Waybar module](../contrib/waybar/README.md) was run in Waybar
0.16.0 on sway; its actions were run as commands, not clicked.

| Plasma widget | Result |
|---|---|
| Plasma 6.8.4, Qt 6.12.1 | released widget on the desktop and the panel popup open, Breeze light and dark, no QML errors |
| Plasma 6.3.6, Qt 6.8.2 (Debian 13) | the same passes; Plasma's own TabButton prints binding loop warnings |

## What SunReactor does

SunReactor reads and writes the hardware itself. No desktop service is ever
asked what a display's brightness is.

| Monitor | Written through, in order | Read from |
|---|---|---|
| Internal panel | logind, sysfs, brightnessctl (optional) | sysfs, then brightnessctl |
| External monitor | ddcutil (DDC/CI) | ddcutil, on the bus proven by EDID |

A path that cannot serve the monitor is skipped and the next one is used in the
same write. The choice is made at every write, so hotplug or a restarted service
is followed without a restart. `sunreactorctl status` shows `path=` with the
reason once the daemon has written the monitor, and `sunreactorctl doctor`
reports the path a write would take (`SR-PATH`).

One path can be pinned per monitor. A pinned path has no fallback, and the
desktop is not told of its writes.

```toml
[[monitors]]
control_path = "ddcutil"  # logind | sysfs | brightnessctl | ddcutil
```

`ddcutil` applies to `ddc` monitors; `logind`, `sysfs` and `brightnessctl` to
`backlight` panels.

On KDE the value is also reported to KWin after the hardware write (below). On
KDE and GNOME a brightness the user sets with the desktop's own controls opens
the usual external-change hold at once. Without a session bus (TTY, system
service, daemon started before the desktop) only the hardware is written, and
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

**Idle dimming.** A KWin dimming ratio; `Brightness` keeps the undimmed value.
On DDC/CI monitors the dimming is applied in software only. [source]

**Wake.** KWin applies its stored value to a brightness device when it assigns
the device. [source] Timing on wake is [not verified].

### Why KDE is not the way SunReactor writes

It was the obvious design, and it is worse than plain ddcutil:

- `Brightness` is KWin's stored setting, not a reading. A monitor that woke at
  0 or 15 % looks correct, a sleeping one looks awake, and the monitor's own
  buttons are invisible. [source]
- KWin ignores a write equal to its stored value, so it cannot repair such a
  monitor either. [source]
- A write is asynchronous (next frame, Wayland, PowerDevil, which starts after
  50 ms and then waits 500 ms) and reports no error to the caller. [source]
- A ddcutil write is finished when it returns, its errors are seen and it is
  read back.

Its one advantage, that KDE knows the value, is had by telling KDE afterwards.

### Keeping KDE in step

After a successful hardware write, and only once a fade has ended, the same
value (or the value being held) is sent with `SetBrightnessWithContext`. PowerDevil reads the monitor
first and does not write a value it already shows [source], so the monitor is
not written twice, KWin's stored value is ours, and what KWin restores after a
wake is what SunReactor wants anyway.

KDE is told only when all of these hold:

1. The configured monitor is proven by EDID to be on one connector, and exactly
   one KDE display carries its model name. Two connected monitors with the same
   model are never guessed. A panel needs exactly one internal connector and one
   internal KDE display. [tested against mocks]
2. `kscreen-doctor -j` shows that output enabled, with a brightness, not in HDR,
   and for external monitors with `ddcCiAllowed`. [source] Where KWin only dims
   the picture, telling it would dim a second time.

`kscreen-doctor` reports those two fields since Plasma 6.4, so external
monitors on 6.2 and 6.3 are not told. [source] It needs a Wayland session; on
Plasma X11 nothing is told. A daemon started before the desktop takes
`WAYLAND_DISPLAY` from the systemd user manager. [tested against mocks]

The write carries the context `sunreactor` and suppresses the on-screen
indicator. Counted as the user's choice, on monitors that are in step: brightness
keys and other clients such as the Plasma applet. Not counted: our own reports,
power-profile switches, and changes without a sender (values KWin restores or
observes, including the System Settings slider, which the regular probe still
notices). [source]

`doctor` reports this per monitor (`SR-KDE-IN-STEP`, `SR-KDE-PICTURE-ONLY`,
`SR-KDE-NOT-IN-STEP`). The `path=` of `status` and the TUI's monitor detail says
when KDE's slider only dims the picture. Only when the display cannot be matched
does the widget say anything: it tags the display "Not synced" and gives the
reason.

Limits:

- While a change made outside KDE is held, KDE is told the held value, so what it
  restores after a wake is the user's choice. A change that arrives while a
  display is off, silent or waking is never taken as the user's. [tested against
  mocks]
- A monitor that rounds (reads 44 after 43 was written) is written once more by
  PowerDevil when told 43. [source]
- KWin and SunReactor share the I2C bus. SunReactor writes first and tells KDE
  afterwards, so PowerDevil's read follows our write; a collision with a later
  probe costs one unanswered read, and one is not treated as a disconnection.
  [not verified] on hardware.
- HDR content shown in SDR mode can make KWin raise the backlight by itself.
  SunReactor reads that as a change. [not verified]
- No live test with DDC/CI allowed in KDE: the behaviour with KWin driving a
  monitor comes from source and mocks. [not verified]

**Cost.** Ten fade steps on two monitors ask KDE nothing; afterwards one
`kscreen-doctor` call (mocked at 130 ms) and the D-Bus calls took 145 ms in
total. A hung KDE service costs one 2 s deadline and is then left alone for a
minute. The IPC client waits 15 s. [tested against mocks]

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

None of them has DDC/CI: external monitors are nobody's. [source] All of them
manage an internal panel only.

| Desktop | Owner and how it writes | Idle dimming | Change notification |
|---|---|---|---|
| Xfce | xfce4-power-manager: the XRandR `Backlight` property on X11, else a `pkexec` helper writing sysfs | yes, lowers the panel | none (`org.xfce.Power.Manager` has get and set only) |
| Cinnamon | cinnamon-settings-daemon: logind `SetBrightness`, else RandR through muffin (X11 only) | yes | `org.cinnamon.SettingsDaemon.Power.Screen` `Changed`, no value |
| MATE | mate-power-manager: XRandR `Backlight`, else a `pkexec` helper writing sysfs | yes | `org.mate.PowerManager.Backlight` `BrightnessChanged(percent)` |
| Budgie | budgie-desktop's own daemon (labwc session): logind `SetBrightness`; it also still starts gsd-power | yes | watches the sysfs file itself |
| LXQt | lxqt-powermanagement through liblxqt: `pkexec lxqt-backlight_backend`; `lxqt-config-brightness` is an X11 tool that can also change gamma | yes | liblxqt watches the sysfs file; no D-Bus interface found |

All rows [source], none [tested] or run.

**Path.** logind for panels, ddcutil for monitors, on all five. Every panel write
above ends in the same sysfs value, which SunReactor reads. Their signals are not
subscribed to: Cinnamon's and MATE's are also sent for idle dimming, which would
be taken for the user's choice. A change made there is noticed by the ordinary
readback. How a probe during idle dimming is judged is [not verified].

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
