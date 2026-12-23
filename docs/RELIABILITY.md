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
another session (login screen, other user, other VT) owns the seat, or the lid is closed and the
monitor is the built-in panel. Not even explicit requests reach it; the value is applied when it is
back.

**2. While the user is away, the desktop owns the display.** Away means no input for 30 seconds, a
locked screen, or logind's idle hint. Nothing is written on the daemon's own initiative, nothing is
held, and no existing hold is moved or ended. The one exception is a monitor that was power cycled
in the meantime, which is restored. Explicit requests, including SunReactor's own idle dim (which
goes down to each monitor's `min_pct`), still write.

Consequence: brightness does not follow the sun while nobody touches the computer and no
application inhibits idling. It catches up on the first input.

**3. Silence is not a choice.** A monitor that stops answering is not written for up to 15 minutes
(after that it is treated as a monitor that only takes writes). A disconnected connector that does
not answer is not written at all. A monitor that comes back with a factory value (0, 50, 100), or
reconnects, gets its own recovery window.

**4. Otherwise, a change is the user's.** A readback more than two percentage points from the last
write, confirmed by a second read, places the monitor in an in-memory **external hold** for
`daemon.external_change_hold_minutes` (30 by default, 0 through 1440; 0 means always correct).
It is not a hold when:

- SunReactor wrote within the last five seconds (DDC readback lag);
- it is 0%, a readback that means the device lost its state;
- a recovery window is open (below), or the value is a factory value just after one;
- the monitor later shows exactly its previous value again: that releases the hold, because a dim
  was undone rather than a choice made.

While held, ticks and fade steps skip the monitor. A later change moves the hold to the new value.
When it expires, SunReactor fades from the current value to the automatic target. `set`,
`override`, `clear-override`, `clear-external-hold`, `resume` and a configuration reload end holds;
`run-once` (the "Update Now" buttons) does not. Holds are memory-only; status clients get an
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
| Sleep, lid | logind `PreparingForSleep`, `LidClosed` (also elogind), polled every second |
| Lock, idle, seat | logind session `LockedHint`, `IdleHint` (graphical sessions), `Active` |
| No input | Wayland `ext-idle-notify-v1`, 30 seconds, honouring idle inhibitors |
| Connector | DRM `status` under `/sys/class/drm`. `dpms` is **not** used: it reports wrong values on amdgpu with KWin |

No privileges are needed. A desktop without `ext-idle-notify` (GNOME) reports idleness through
`IdleHint`, usually after the dim; rule 4's restore release covers that gap.

### Probe Schedule

Wake signals are not dependable: a DPMS transition need not produce any of them, and compositors
such as KWin write their own saved value when a display wakes. The hardware is therefore the source
of truth (`runtime/wake.rs`):

- Every `daemon.probe_seconds` (15 by default, `0` disables it) each enabled monitor that may be
  read is read back: DDC monitors over their EDID-verified connector bus, backlights through sysfs.
  A matching value produces no write.
- While a monitor is unreachable, probes pulse every two seconds. When it answers again, that is
  the wake, whatever the desktop is.
- A wake signal or a correction opens a one-minute fast window with two-second probes.

Monitors without a verifiable connector cannot be probed cheaply and are left to regular ticks and
the periodic integrity deadline (`apply_reassert_minutes`), which reads before it writes and follows
the rules above.

While a value cannot be told or set, the runtime reports why (display off, not answering, waking)
together with the last value read, so clients need not show "unknown".

### Known Limits

- A change made with the monitor's own buttons after 30 seconds without keyboard or pointer input,
  with nothing inhibiting idle, is taken for the desktop's doing and corrected on the next input.
- A change made within about 30 seconds of a wake is corrected.
- A monitor that stores brightness per input looks like a user change when the input is switched.
- A lid sensor stuck on "closed" stops control of the built-in panel.

### Scenario Table

`runtime/orchestrator/tests/scenarios.rs` runs these against virtual monitors with firmware quirks,
a virtual clock and the real decision code (`cargo test --lib scenario_table -- --nocapture`).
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
| User change, then "Update Now" | overwritten | held |
| User change, then lock, dim, blank, unlock | not measured | held |
| Lid close and open, laptop alone | not measured | ok |
| Monitor stops answering reads but takes writes | not measured | follows the target |

DRM events are filtered to display connector events; unrelated uevents are ignored. Logind and DRM
listener failure is non-fatal, and periodic capability observation and integrity reconciliation
remain the final safety net.
