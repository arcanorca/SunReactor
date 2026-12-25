# Control socket protocol

One JSON request per line on the daemon's control socket, one JSON answer per
line back. The exact shapes are the types in `src/ipc/protocol.rs`. A line is at
most 64 KiB either way; an answer that would be longer is replaced by an
`error`. So that `day_curve` for all displays fits, its `step_minutes` grows
from 10 to 20, 30 and 60 past 6, 12 and 18 displays.

```json
{"version":1,"request":"status"}
```

## Compatibility

`version` stays 1: fields and codes are only added. A client treats a missing
field as "the daemon does not say" and an unknown code as `unknown`; the daemon
ignores request fields it does not know.

## What `status` decides

The newest manual command wins: `set_override` for all displays ends every
display's own value, and one set for a display afterwards applies to that
display, with its own end. `set_override` also ends the holds on outside changes
of the displays it names.

`rescan` asks for the displays to be looked at again now. `forget` (`monitor_id`)
removes a display that is not connected from the config and the state.

A `themes` answer that would not fit one frame leaves out user themes and says
how many in `omitted`.

The daemon judges each display once; clients pick the words and draw. No field
here is a sentence.

| Field | Meaning |
| --- | --- |
| `monitors[].connected` | `false` for a saved display that is not plugged in; absent when the daemon cannot tell |
| `monitors[].state` | The one thing to say about the display, see below |
| `monitors[].drivable` | A control for it may write; false for `unavailable`, `duplicate`, `ambiguous` and `retargeted` |
| `monitors[].target_percent` | Where the automatic curve wants it now |
| `monitors[].override_until_epoch_s` | When this display's own override ends; absent if it has no end (or from an older daemon). `per_monitor_override_until_epoch_s` is the latest of these, `null` if one has none |
| `monitors[].external_hold` | `since_epoch_s`, `until_epoch_s` (and `remaining_s`) of a hold on an outside change |
| `blocking_problem` | Present when every enabled display is blocked until the user acts |

`state`, in order of precedence: `off`, `waiting`, `unavailable`, `failing`,
`contested`, `deferred`, `duplicate`, `ambiguous`, `retargeted`, `manual`,
`held`, `following`. A display left alone because of a config error is
`failing`, though it is disabled. The rules are in `src/ipc/display.rs`;
`MonitorStatus::display_state` applies them to the answer of a daemon that
sends no `state`.

## Problem codes

`ProblemCode` values are serialized in `snake_case`:

| Code | Meaning |
| --- | --- |
| `display_ambiguous` | Two connected displays match the entry and none is remembered. `state` stays `ambiguous`. |
| `bus_selector_only` | The entry names only an I2C bus and `allow_topology_retargeting` is off. `state`: `retargeted`. |
| `duplicate_display` | The same panel as another entry. `state`: `duplicate`. |
| `contested` | Another program keeps changing the display; automatic writes pause. `state`: `contested`. |
| `readback_stale` | The display keeps reading an old value and is written unchecked. `state`: `failing`. |
| `physical_monitor_ambiguous` | Windows: more than one physical monitor handle shares one `HMONITOR` (mirrored/duplicated screens), so SunReactor stays fail-closed until the display is extended or separated. |
