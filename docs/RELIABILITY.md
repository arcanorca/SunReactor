## sunreactor Reliability Strategy

sunreactor keeps the control loop simple:

- policy and solar computation stay deterministic and separate from hardware failures
- backend writes fail per monitor, not per tick
- repeated device failures back off exponentially per monitor/backend
- healthy monitors continue applying even when one device is broken

### Failure Classification

Apply failures are classified as either:

- `transient`
  - timeouts
  - busy or temporarily unavailable DDC devices
  - temporarily missing monitor or backlight devices after resume or hotplug churn
- `persistent`
  - invalid selectors
  - missing helper programs such as `ddcutil` or `brightnessctl`
  - stable command failures that do not look recoverable

This classification is used for logs and persisted backoff state.

### Backoff

Every configured monitor keeps independent failure backoff in runtime state.

- base delay: 5 seconds
- exponential growth: `5s, 10s, 20s, ...`
- maximum delay: 300 seconds
- success clears the monitor backoff immediately
- changing backend or failure class resets the backoff sequence for that monitor

Backoff applies to both transient and persistent apply failures. This keeps broken devices from
spamming logs or wasting subprocess work every tick.

### Temporary Device Loss

sunreactor does not remove configured monitors when hardware disappears temporarily.

- if a device vanishes after suspend/resume, hotplug churn, or a flaky DDC transaction, the write
  fails and enters transient backoff
- the daemon keeps evaluating solar/policy state and keeps applying healthy monitors
- when the device returns, the next successful write clears backoff automatically
- a display that answers again (probe or write) is observed at once; a connected one that does not
  answer is looked at again after 10 s, 30 s, 1 min, 2 min and then every 5 minutes, and
  `sunreactorctl discover` asks for a look now. Nothing is sent to a disconnected connector
- a display that is off or unplugged is not a fault: no warning and no fix command. DDC/CI advice
  appears only when a connected one stayed silent for 10 minutes with the session in use

### Which Displays Are Saved

- a display the daemon has never seen is added by itself, through the `discover --apply`
  transaction with its defaults (15-50 %, a laptop panel 15-80 %)
- the state file remembers every display it has known: one that was seen and is not in the config
  was removed by you and stays out (`discover --apply` adds it back)
- after an update, what is connected at the first complete look counts as seen
- a display that moved to another connector (a dock) is the old one when its serial proves it; a
  twin without a serial is not guessed, `discover` says so
- nothing is forgotten by itself: `sunreactorctl forget <id>`, `f` in the TUI or the widget
  settings remove a display that is not connected (the config is backed up)

### Readback That Stays Old

A readback that stays at one value, far from the target, through three writes at least 60
seconds apart is no longer believed: ticks treat the monitor as write-only, probes leave it,
and `status` reports `readback_stale`. Any other value, or a power cycle, ends this.

### Stopping With a Hung Command

On `SIGTERM` or `SIGINT` the daemon kills the command it is running, starts no other one and
exits within two seconds.

While it runs, a hung display still delays the others: the daemon does its hardware work on
one thread. Until the hung command times out (`ddc_timeout_seconds`, default 4, and it may be
tried twice), no other monitor is written and ticks, lock, sleep and hotplug wait. `status`
keeps answering after 5 seconds, with what it last knew.

### Identical Monitors

A configured `connector` is part of a monitor's identity once the EDID behind it matches the
rest of the selector. Ticks, fades, manual values and wake probes then use that connector's bus
only; a failed command reports its own error and is never retried by ddcutil's identity search,
which would take the first match.

An entry without `connector` remembers, in the state file, where its only match was. When the
kernel shows a second connector with a matching EDID, answering or not, the entry stays on the
remembered one, and the memory is not moved while either is off or unplugged. With nothing
remembered the entry is ambiguous: no write, no probe. `config.toml` is never changed by this.

### Stale State Repair

Runtime state is pruned against the current configured monitor set on:

- daemon bootstrap
- successful config reload

This removes:

- monitor apply/backoff state for deleted monitors
- per-monitor manual overrides for deleted monitors

Global overrides, suspend state, and weather cache remain intact because they are not tied to a
single monitor identity.

### Config Reload Safety

Reload is fail-safe:

- new config is loaded and validated before replacing the active config
- if reload fails, the daemon keeps the previous in-memory config
- successful reload resets weather refresh scheduling and prunes stale monitor state
- state save failures during reload roll both config and state back to the previous values

### IPC Safety

The control socket stays local-only and intentionally small.

- stale socket cleanup only removes an existing path when it is a Unix socket and no listener is
  reachable
- non-socket files at the socket path are never removed
- each connection carries exactly one newline-framed JSON request and one newline-framed JSON
  response; EOF and half-close are not message delimiters
- the 64 KiB limit counts JSON payload bytes and excludes the terminating LF delimiter; readers and
  writers enforce the same limit
- frame reads and writes use absolute operation deadlines; incremental peer progress does not extend
  either deadline
- malformed, unterminated, oversized, or deadline-exceeded messages return protocol errors instead
  of crashing or blocking the daemon indefinitely
- synchronous IPC draining uses a bounded request-count and wall-clock yield quantum (`16` accepted
  connections or `8 ms`, whichever comes first); queued connections are resumed on later main-loop
  iterations
- the drain quantum is cooperative, not preemptive: one already-running request may take longer
  than the quantum and can include its own frame-read, handler, and frame-write deadlines
- IPC cannot monopolize the main loop between connections, but no hard real-time tick/fade latency
  guarantee is made for an individual request or an unbounded arrival stream
- a hardware command runs on the main loop. When one holds the loop for 5 seconds, a second thread
  takes over the socket: `status` is answered from the last snapshot (at most a second older than
  the stall) and `ping` answers. `idle-dim` and `idle-wake` are sent once by the idle watchers, so
  the last one is acknowledged, kept and handled as soon as the loop is back, before the socket.
  Every other request gets the `busy` error and is not queued (tested with a `setvcp` that never
  returns)

### Logging

Tick logs include:

- tick duration
- monitors evaluated
- writes attempted, skipped, succeeded, failed
- transient failure count
- persistent failure count
- backoff skip count
- degraded monitor count

Per-monitor failure logs are emitted on actual apply failures, but not on every backoff-skipped
tick. Repeated failures are only re-logged on early counts and power-of-two counts to keep logs
readable on flaky hardware.

### Who Changed the Brightness

The daemon reads monitors back and has to decide, for every value that differs from what it last
wrote, whether a person, the desktop or the monitor itself did it. Four rules settle that.

**1. A display that is off is neither read nor written.** That is: the machine is going to sleep,
another session (login screen, other user, other VT) owns the seat, the compositor has powered the
screens off, or the lid is closed and the monitor is the built-in panel. Not even explicit requests
reach it; the value is applied when it is back.

**2. The daemon stops writing on evidence, not on silence.** Someone reading or on a call touches
nothing for minutes, so missing input is never a reason to stop following the sun.

- **No input** (30 seconds): a scheduled write still happens, in the usual small steps, when a read
  just before it shows the value last written. If the monitor shows something else, the desktop
  dimmed it: nothing is written, held, or moved until input returns.
- **Lock screen or `IdleHint`:** the desktop has the display and nothing is written unasked.
  Plasma sets `LockedHint` and never `IdleHint`. GNOME sets `IdleHint` when `idle-delay` passes or
  the screensaver activates, which is as it blanks (its dim comes earlier, at half that delay), so
  it counts like a locked screen, not like mere absence of input.
- A monitor that was power cycled meanwhile has lost its value and is restored. Explicit requests,
  including SunReactor's own idle dim (which goes down to each monitor's `min_pct`), still write.
- The resync the daemon runs by itself, after start and after a time jump, is not an explicit
  request: behind a lock screen or without input it is an ordinary scheduled write. `resume` from
  the user still forces.

The idle dim ends on the watcher's `idle-wake`. If the watcher is dropped or dies (the dim turned
off in the configuration, a compositor restart), the daemon ends the dim itself. A value held by
the user is not dimmed.

A dim that lands between the read and the write is overwritten once; DDC has no atomic
compare-and-set. No hold results, and the value is right when the user returns.

**Coming back.** After following the sun there is nothing to jump to. A correction that brightens or
dims only slightly fades when `smooth_transition` is on; undoing a dim or a reset is written at once.

**Monitor buttons while idle.** Every monitor that can be read is read once when input returns.
A value only a person can have set is held, and kept if it still stands (or has moved further the
same way) 10 seconds later:

- brighter than left, on any monitor: nothing dims upwards;
- darker than left, on an external DDC monitor: KDE dims those in software only and GNOME has no
  DDC (sources in `DESKTOPS.md`, checked 2026-12-23). An idle script that dims one with `ddcutil`
  restores within the 10 seconds, and the hold is dropped.

Going back to what the monitor showed when the user left is a restore, not a choice: a desktop that
dimmed before SunReactor did saves that value and puts it back over SunReactor's dim. A value
nobody chose becomes the baseline, so a correction that has to wait (write budget) is not taken for
the user's change later.

Never after a lock, blank or sleep, never for the built-in panel after its lid was closed (other
monitors of a docked laptop count), never for a monitor that stopped answering meanwhile, and never
for 0, 50 or 100. Nothing is held either after an absence the daemon started into (it began within a
minute of start): a script may still put back a value it saved before the restart, so the return
opens a recovery window instead.

A DDC monitor whose connector has no readable EDID is not read on return. After a lock, blank or
sleep it loses its baseline, so that the next tick adopts or corrects what it finds instead of
holding it.

**3. Silence is not a choice.** A monitor that stops answering is not written for up to 15 minutes
(after that it is treated as a monitor that only takes writes). A disconnected connector that does
not answer is not written at all. A monitor that comes back with a factory value (0, 50, 100), or
reconnects, gets its own recovery window.

**4. Otherwise, a change is the user's.** A readback more than three percentage points from the last
write, confirmed by a second read, places the monitor in an **external hold** for
`daemon.external_change_hold_minutes` (30 by default, 0 through 1440; 0 means always correct). Up to
three points may be the monitor rounding to its own grid: that is written once more, and accepted
when it reads the same again. A held value counts as changed again beyond two points.
It is not a hold when:

- SunReactor wrote within the last five seconds (DDC readback lag);
- it is 0%, a readback that means the device lost its state;
- a recovery window is open (below), or the value is a factory value just after one;
- the monitor later shows exactly its previous value again: that releases the hold, because a dim
  was undone rather than a choice made.

While held, ticks and fade steps skip the monitor. A later change moves the hold to the new value,
except while a recovery window is open: then the hold stays as it is.
When it expires, SunReactor fades from the current value to the automatic target. `set`,
`override`, `clear-override`, `clear-external-hold`, `resume` and a configuration reload end holds;
`run-once` (the "Update Now" buttons) does not. Holds survive a daemon restart; status clients get an
optional `external_hold` object with the remaining seconds and observed percentage.

A **recovery window** lasts 120 seconds and corrects drift instead of holding it. It opens at daemon
start, on configuration reload, resume, lid opening, the session regaining the seat, the user
returning after at least 30 seconds away (or after the desktop changed a monitor), a DRM or
connector change, and a monitor reconnecting. For each monitor it closes early once the monitor has
shown the right value for 30 seconds, so that a change made after that is the user's.

Repeated corrections of the same monitor within minutes mark it as contested by another controller
and pause automatic correction; corrections inside a recovery window do not count.

### Where the Evidence Comes From

All of it is optional. With none of it, the user counts as present and the displays as lit.

| Evidence | Source |
|---|---|
| Sleep, lid | logind `PreparingForSleep`, `LidClosed` (also elogind): `PrepareForSleep` and `PropertiesChanged` signals, read once a minute anyway; `LidClosed` every 5 seconds on a machine with a lid |
| Lock, idle, seat | logind session `LockedHint`, `IdleHint` (graphical sessions), `Active` |
| No input | Wayland `ext-idle-notify-v1`, 30 seconds, honouring idle inhibitors |
| Screens off | KDE `org_kde_kwin_dpms`, all outputs off |
| Connector | DRM `status` under `/sys/class/drm`. The sysfs `dpms` file is **not** used: it reports wrong values on amdgpu with KWin |

No privileges are needed. GNOME has no `ext-idle-notify`: a dim there is first seen as a change by
the user, and rule 4's restore release undoes that hold when GNOME restores the value.

The daemon loop sleeps until a client, one of these sources, a shutdown signal, a jump of the
wall clock (set, or moved on over a suspend: a `CLOCK_REALTIME` timerfd with
`TFD_TIMER_CANCEL_ON_SET`, so a resume is seen without logind) or its next deadline (tick, probe,
hold, parked fade) wakes it. On a desktop at rest with two DDC monitors that is
about 170 thread wake-ups a minute, probes included; a lid adds about 170 for the `LidClosed` reads.

### Probe Schedule

Wake signals are not dependable: a DPMS transition need not produce any of them, and compositors
such as KWin write their own saved value when a display wakes. The hardware is therefore the source
of truth (`runtime/wake.rs`):

- Every `daemon.probe_seconds` (15 by default, `0` disables it) each enabled monitor that may be
  read is read back: DDC monitors over their EDID-verified connector bus, backlights through sysfs.
  A matching value produces no write.
- While a monitor is unreachable, probes pulse every two seconds for a minute and every 15 seconds
  after that. When it answers again, that is the wake, whatever the desktop is. Some monitors answer
  a read now and then in standby: for ten minutes after such a wake, another silence is not chased.
- A wake signal or a correction opens a one-minute fast window with two-second probes.

Monitors without a verifiable connector cannot be probed cheaply and are left to regular ticks and
the periodic integrity deadline (`apply_reassert_minutes`), which reads before it writes and follows
the rules above.

While a value cannot be told or set, status reports `display_off`, `display_not_answering` (silent for
less than 15 minutes) or `display_waking` with the last value read. These are not failures: no fix
command, no blocked or unavailable state. An access problem (permissions, missing module or tool)
is still reported as such.

### Known Limits

- A laptop panel darkened while there is no input is taken for the desktop's dim and restored.
- An idle script that dims a DDC monitor and takes more than 10 seconds after input returns to
  restore it leaves a hold at the dimmed value until the restore is seen (a restore of exactly the
  previous value releases it).
- Screen power is only reported by KDE. Elsewhere, a blanked monitor that keeps answering DDC can
  receive the sun's steps while nobody is there.
- A change made within about 30 seconds of a wake or a daemon start is corrected.
- A monitor that stores brightness per input looks like a user change when the input is switched.
- A monitor that rounds by more than three points (a grid of 8 or more steps of 100) can still be
  taken for a user change.
- A monitor whose connector has no readable EDID is only read by ticks: it can be held at a factory
  value (50 or 100) after a replug, and keeps a hold through a power cycle.
- A lid sensor stuck on "closed" stops control of the built-in panel.

### Scenario Table

`runtime/orchestrator/tests/scenarios.rs` runs these against virtual monitors with firmware quirks,
a virtual clock and the real decision code (`cargo test --lib scenario_table -- --nocapture`).
`scenarios/random.rs` runs the same simulator with events in random order from fixed seeds and
checks five rules: after calm the monitor shows the target or a value a person chose, no hold
without a person, no write to a dark or disconnected display, at most 90 writes per monitor per
hour (a fade counts as one), and nothing stays dimmed after a wake. The events include a hardware
call that hangs while the user leaves or returns, and SunReactor's own idle dim. A failure is shrunk
to the shortest event list; `SUNREACTOR_SIM_SEEDS=3000 cargo test --lib random_runs` runs longer
(`1000..2000` splits it over processes).
"Before" is the behaviour ahead of these rules.

| Scenario | Before | Now |
|---|---|---|
| Idle dim, then activity | held at the dim | ok |
| GNOME-style dim, only logind `IdleHint`, late | held at the dim | ok |
| Dim, display off, wake, desktop writes a stale value | ok | ok |
| Display off for hours across sunset | 100 writes to a dark display | ok |
| Same, monitor keeps answering DDC while off | 40 writes to a dark display | ok |
| Lock screen dims and blanks, unlock | held at the dim | ok |
| Lid close and open with an external display | panel held at the dim | ok |
| Lid close that suspends | ok | ok |
| Suspend, monitor unplugged while asleep, replug | wrote to the missing monitor | ok |
| Undock and dock, desktop restores its value | ok | ok |
| Monitor power button, 5 minutes | ok | ok |
| Monitor power button, 12 seconds, back at 50% | held at 50% | ok |
| Input switch and back | ok | ok |
| KVM away 10 minutes | wrote while away | ok |
| Resume with the wall clock jumped 8 hours | ok | ok |
| Two monitors, one never answers | ok | ok |
| User change 45 seconds after a wake | overwritten | held |
| User change just before going idle | overwritten | held |
| Full-screen video, user presses monitor buttons | held | held |
| User change, hold expires after 30 minutes | ok | ok |
| Daemon restart while dimmed | held at the dim | ok |
| Daemon restart while dimmed, no idle signal | held at the dim | ok |
| Switch to the login screen and back | held at the dim | ok |
| TTY without a compositor, monitor off and on | ok | ok |
| Waking monitor: 15%, then 0%, ignores a write, NULL responses | ok | ok |
| Coarse step grid (5%) across sunset | ok | ok |
| Four idle cycles in 8 minutes, desktop restores a stale value | marked contested | ok |
| Panel with 7 raw levels across sunset | 256 writes | 37 writes |
| Panel with 15 raw levels across sunset | 121 writes | 34 writes |
| SunReactor's own idle dim, then wake | dimmed to 0% | dims to `min_pct` |
| Desktop dims before SunReactor's dim and restores first | held at the restored value | ok |
| User change, then "Update Now" | overwritten | held |
| User change, then lock, dim, blank, unlock | not measured | held |
| Lid close and open, laptop alone | not measured | ok |
| Monitor stops answering reads but takes writes | not measured | follows the target |
| 40 minutes of reading at sunset, no input | not measured | follows the curve, no jump |
| The same, desktop dims half way | not measured | left dimmed, no jump on return |
| The same, dim lands between read and write | not measured | one write over the dim, no hold |
| Monitor buttons brighter while idle | not measured | held |
| Monitor buttons darker while idle | not measured | held |
| Idle script dims by `ddcutil` and restores | not measured | follows the target |
| Button press just before input returns | not measured | held |
| Two presses, the second after return | not measured | held |
| Panel darker while idle | not measured | restored |
| Docked, lid closed, external monitor's buttons | not measured | held |
| Held value changed again while idle | not measured | new value held |
| Held value dimmed by a script and restored | not measured | old hold kept |
| Button press, return, lock at once | not measured | held |
| Brighter while idle, undone on the first input | not measured | follows the target |
| User change just before locking | not measured | held |
| Resume to a lock screen | wrote to the lock screen | written after unlock |
| Resume with the screens still off | not measured | written when they are on |
| Daemon start behind a lock screen | wrote to the lock screen | written after unlock |
| Write-only monitor, resume to a lock screen | wrote to the lock screen | written after unlock |
| Own dim while a value is held | not measured | held value stays |
| Own dim across sunset | not measured | follows the target on wake |
| Lock during own dim | not measured | ok |
| Daemon restart during own dim | not measured | back to the target |
| Suspend during own dim | not measured | ok |
| Own dim turned off in the config while dimmed | stayed dimmed | back to the target |
| Monitor buttons during own dim | not measured | held |

DRM events are filtered to display connector events; unrelated uevents are ignored. Logind and DRM
listener failure is non-fatal, and periodic capability observation and integrity reconciliation
remain the final safety net.
