# Windows Hardware Verification Checklist (10 minutes)

Run these checks on a real Windows 10/11 machine after building `sunreactord.exe` and `sunreactorctl.exe`.
Everything below requires real hardware or a real Windows session that Wine cannot prove.

## 1. Discovery and diagnostics
- [ ] Run `sunreactorctl.exe doctor` from a normal (non-admin) terminal.
  - Config path uses `%LOCALAPPDATA%\SunReactor\config.toml`.
  - No Linux paths (`/dev/i2c-*`, `/sys/class/backlight`, `ddcutil`, `systemctl`) appear.
  - External monitors report DXVA2 status; laptop internal panel reports WMI status.
- [ ] Run `sunreactorctl.exe discover`.
  - External monitors show `Strong` or `StableDevice` canonical IDs.
  - Internal panel (if laptop) shows `InternalPanel` with default candidate limits `15`..`80`.

## 2. External monitor brightness (DXVA2)
- [ ] Configure one `Strong` monitor (and one `StableDevice` monitor if available).
- [ ] Start `sunreactord.exe` and run `sunreactorctl.exe status`.
- [ ] Change brightness with `sunreactorctl.exe set <pct>` and verify the monitor responds once (no flicker/redundant writes).
- [ ] If the monitor has DDC/CI disabled, confirm status reports an actionable problem.

## 3. Mirrored / duplicate displays
- [ ] Switch Windows Display Settings to **Duplicate these displays** across two monitors sharing one `HMONITOR`.
- [ ] Run `sunreactorctl.exe doctor` and `sunreactorctl.exe status`.
  - Both report `physical_monitor_ambiguous` / mirrored screen warning.
  - Daemon refuses to write to the ambiguous `HMONITOR` (fail-closed).
- [ ] Switch back to **Extend these displays** and verify control resumes automatically.

## 4. Laptop internal panel (WMI)
- [ ] Confirm `sunreactorctl.exe set 0` does **not** turn the backlight off (clamped to minimum lit level).
- [ ] Confirm default curve stays inside `15%..=80%`.
- [ ] Move the Windows brightness slider by hand; confirm `sunreactorctl.exe status` notices the external change and opens a hold.

## 5. Power, session, lid, and hotplug events
- [ ] Lock (`Win+L`) and unlock the session: verify no stray fades while locked and resume probe runs on unlock.
- [ ] Let the display turn off (or power it off) and wake it: verify `display_off` transitions and fast probe runs on wake.
- [ ] Sleep and resume the machine: verify `sunreactord.exe` wakes immediately and reasserts brightness.
- [ ] On a laptop, close and reopen the lid: verify internal panel is ignored while closed and resynced on open.
- [ ] Unplug and replug an external monitor: verify `WM_DISPLAYCHANGE` triggers topology refresh and control resumes.

## 6. Outside brightness change & concurrency
- [ ] Change an external monitor's brightness via its physical OSD buttons; confirm the daemon notices within the probe interval and opens a hold.
- [ ] Run `sunreactorctl.exe status` repeatedly while another client is connected: no busy/timeout errors.
- [ ] While a client stalls, confirm a second client still gets answered promptly.

## 7. Idle CPU, memory, and autostart
- [ ] Let `sunreactord.exe` sit idle for 1 minute with no pending fades.
  - Private working set in Task Manager / Process Explorer stays **under 10 MB**.
  - CPU usage is ~0% (no 250 ms polling wakeups).
- [ ] Stop with `Ctrl+C`: daemon shuts down immediately.
- [ ] Check per-user Run key autostart (no UAC prompt needed): sign out and back in once enabled.
