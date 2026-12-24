# Configuration and brightness curve

## The file

`~/.config/sunreactor/config.toml`. The daemon writes it on first run; `sunreactorctl config init`
writes the template and `sunreactorctl config validate` checks it. When the widget, the TUI or the
CLI change a setting they rewrite only that key, so your comments and order stay. A file that does
not load is never overwritten. Apply a hand edit with `sunreactorctl reload-config`.

```toml
[daemon]
tick_seconds = 60
dry_run = false
desktop_idle_sync = false
apply_reassert_minutes = 2
ddc_timeout_seconds = 4
probe_seconds = 15

[location]
city = "Lisbon, PT"
latitude = 38.7223
longitude = -9.1393
timezone = "Europe/Lisbon"

[solar_policy]
twilight_elevation_start = -6.0
day_elevation_full = 20.0
use_adaptive_zenith = true
max_step_pct_per_tick = 6
min_write_delta_pct = 1

[[monitors]]
logical_id = "desk"
backend = "ddc"
enabled = true
min_pct = 5
max_pct = 60
gain = 1.0
transition_gamma = 0.65
serial = "ABC123"
connector = "card1-DP-1"

[[monitors]]
logical_id = "laptop"
backend = "backlight"
enabled = true
min_pct = 2
max_pct = 100
gain = 1.1
transition_gamma = 0.5
sysfs_path = "/sys/class/backlight/amdgpu_bl1"

[weather]
enabled = true
provider = "openweather"
api_key_env = "OPENWEATHER_API_KEY"
refresh_minutes = 30
min_multiplier = 0.75

[tui]
fps = 60
theme = "breeze"       # any id or alias from `sunreactorctl theme list`
effects = "instrument"
show_logo = true
```

A monitor is selected by `serial`, `model` or `ddc_bus`; `discover --apply` fills these in.

## Two identical monitors

Monitors of one model without a serial number differ only by the socket they are plugged into, so
`discover --apply` writes each with its `connector`. Settings belong to the socket: swapping the two
cables swaps them. An entry without `connector` keeps the socket its monitor was on when a second
identical one appears; if that is not known (both were there from the start), neither is written and
`status` says so. Add `connector` to the entry then.

## The brightness curve

With `θ` the sun's elevation at your location now:

```text
t          = clamp((θ − θ_night) / (θ_day − θ_night), 0, 1)
s(t)       = t² (3 − 2t)
curve(t)   = s(t) ^ transition_gamma
brightness = clamp((min + (max − min) · curve(t) · W) · gain, min, max)
```

`gain` scales the whole level, night included, and the result stays inside the display's range.
`W` is the cloud multiplier from the OpenWeather forecast: 1.0 under a clear sky, down to 0.75
under full cloud by default (`sunreactorctl weather cloud-dimming` allows up to 50 %, that is 0.5).
Without weather `W` is 1.

## The day

The curve is one continuous line through the whole year; it never jumps.

- **Morning:** brightness starts to rise when the sun climbs past
  `solar_policy.twilight_elevation_start` (default −6°, civil dawn). This is *Rise Start*.
- **Full daylight:** `θ_day` is the sun's elevation at solar noon (`use_adaptive_zenith = true`, the
  default; it glides from one day's noon to the next), or `solar_policy.day_elevation_full` when it
  is `false`. The adaptive value never goes below the horizon (−0.833°): where the noon sun stays
  under it, in polar winter, the day peaks below full brightness, and lower the further under it
  stays.
- **Evening:** after sunset the level falls linearly to the minimum, reached 90 minutes after sunset
  or 30 minutes after civil dusk, whichever is later (and no later than the next dawn). This is
  *Night Floor*.
- **Nights that do not get dark** (white nights, polar day: the sun stays above
  `twilight_elevation_start`, or there is no civil dusk) have no ramp; brightness follows the sun's
  elevation all night.
- Moving a milestone re-times the curve between its neighbours; it never changes its shape.

## Bug reports

`sunreactorctl doctor --report [PATH]` prints (or writes to `PATH`) one Markdown document with the
SunReactor version, distribution, kernel, session type and desktop, the doctor checks, discovery
results, daemon status if it is running, and your config. It is read-only and works without the
daemon. It holds nothing your location can be calculated from: no coordinates, city, timezone, sun
times or brightness readings. API keys and tokens, device serials, URL credentials, home paths and
your user name are replaced or removed. Read it before you paste it into an issue. The git commit
shows only when the binary was built with `SUNREACTOR_GIT_HASH` set.
