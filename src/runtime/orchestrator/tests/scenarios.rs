//! Deterministic scenario simulator: idle dim, display sleep, lid, suspend,
//! docking and the other ways a monitor changes without anybody asking.
//!
//! The daemon's own tick, probe, fade and hold code runs against virtual
//! displays (`apply::bench`) on a virtual clock. Scripted actors play the
//! desktop, logind and the user. `cargo test scenario_table -- --nocapture`
//! prints the table that `docs/RELIABILITY.md` summarizes.

use super::*;
use crate::apply::bench::{self, Display, Handle};
use crate::discovery::{BacklightDeviceDiscovery, DdcMonitorDiscovery};
use crate::runtime::clock::{ClockWatch, TEST_INSTANT};
use crate::runtime::presence::Session;
use crate::state::TEST_EPOCH_S;
use std::fmt::Write as _;
use std::sync::atomic::AtomicU64;
use std::time::Instant;

mod displays;
mod random;
mod seat;
mod second_opinion;

const STEP_MS: u64 = 1_000;
/// Coarser step for the hours a display spends asleep or a sunset takes.
const LONG_STEP_MS: u64 = 10_000;
/// 2026-12-23 12:00 in Istanbul: full daylight, target = the configured maximum.
const NOON_EPOCH_S: u64 = 1_798_016_400;
const DAY: u8 = 60;
const NIGHT: u8 = 20;
const DESK: &str = "desk";
const PANEL: &str = "panel";

#[derive(Debug, Clone, Copy)]
enum Change {
    Sleeping(bool),
    Lid(bool),
    Locked(bool),
    IdleHint(bool),
    Active(bool),
    /// The compositor powers the screens off or on.
    Screens(bool),
}

struct Sim {
    temp: TempDir,
    report: ConfigReport,
    runtime: DaemonRuntime,
    displays: Vec<(&'static str, String, Handle)>,
    t_ms: u64,
    epoch0: u64,
    instant0: Instant,
    next_tick_ms: u64,
    /// What the scripted logind and compositor currently report.
    seat: Session,
    user_idle: bool,
    asleep: bool,
    runner: RecordingRunner,
    // measurements
    mark_ms: Option<(u64, u8)>,
    last_wrong_ms: u64,
    guard_from: Vec<(&'static str, usize)>,
    guarded_writes: usize,
    writes_at_mark: usize,
    ever_held: bool,
}

impl Sim {
    fn new(monitors: &[&'static str]) -> Self {
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        let run = SERIAL.fetch_add(1, Ordering::Relaxed);

        let mut report = test_config_report();
        report.config.daemon.smooth_transition = true;
        report.config.solar_policy.min_write_delta_pct = 1;
        report.config.solar_policy.max_step_pct_per_tick = 100;
        let mut displays = Vec::new();
        report.config.monitors = monitors
            .iter()
            .map(|&id| {
                let internal = id == PANEL;
                let key = if internal {
                    format!("/sys/class/backlight/sim{run}_{id}")
                } else {
                    format!("SIM{run}_{id}")
                };
                displays.push((
                    id,
                    key.clone(),
                    bench::attach(key.clone(), Display::new(DAY)),
                ));
                MonitorConfig {
                    logical_id: id.to_owned(),
                    backend: if internal {
                        BackendKind::Backlight
                    } else {
                        BackendKind::Ddc
                    },
                    enabled: true,
                    allow_topology_retargeting: false,
                    min_pct: NIGHT,
                    max_pct: DAY,
                    gain: 1.0,
                    transition_gamma: 1.0,
                    milestone_adjustments: Vec::new(),
                    control_path: None,
                    selector: MonitorSelector {
                        connector: None,
                        serial: (!internal).then(|| key.clone()),
                        model: None,
                        edid: None,
                        sysfs_path: internal.then(|| key.clone()),
                        ddc_bus: None,
                        ddc_address: None,
                    },
                }
            })
            .collect();

        let temp = TempDir::new();
        let instant0 = Instant::now();
        TEST_EPOCH_S.with(|c| c.set(Some(NOON_EPOCH_S)));
        TEST_INSTANT.with(|c| c.set(Some(instant0)));
        let runtime = Self::boot(&temp, &report);
        let mut sim = Self {
            temp,
            report,
            runtime,
            displays,
            t_ms: 0,
            epoch0: NOON_EPOCH_S,
            instant0,
            next_tick_ms: 0,
            seat: Session::default(),
            user_idle: false,
            asleep: false,
            runner: RecordingRunner::new(),
            mark_ms: None,
            last_wrong_ms: 0,
            guard_from: Vec::new(),
            guarded_writes: 0,
            writes_at_mark: 0,
            ever_held: false,
        };
        sim.after_boot();
        // Past startup and its recovery window.
        sim.run(400);
        sim
    }

    fn boot(temp: &TempDir, report: &ConfigReport) -> DaemonRuntime {
        static BOOTS: AtomicU64 = AtomicU64::new(0);
        let boot = BOOTS.fetch_add(1, Ordering::Relaxed);
        DaemonRuntime::bootstrap_with_paths(
            report.clone(),
            temp.path().join("state/runtime-state.json"),
            temp.path().join(format!("run/control{boot}.sock")),
        )
        .expect("runtime should bootstrap")
    }

    fn after_boot(&mut self) {
        self.runtime.clock_watch = ClockWatch::new(self.wall_ms(), self.t_ms as i64);
        self.publish_topology();
        self.next_tick_ms = self.t_ms;
    }

    fn wall_ms(&self) -> i64 {
        (self.epoch0 * 1000 + self.t_ms) as i64
    }

    fn now_utc(&self) -> chrono::DateTime<Utc> {
        Utc.timestamp_millis_opt(self.wall_ms())
            .single()
            .expect("valid time")
    }

    fn set_clocks(&self) {
        TEST_EPOCH_S.with(|c| c.set(Some(self.epoch0 + self.t_ms / 1000)));
        TEST_INSTANT.with(|c| c.set(Some(self.instant0 + Duration::from_millis(self.t_ms))));
        for (_, _, display) in &self.displays {
            display.lock().expect("display").now_ms = self.t_ms;
        }
    }

    /// Runs the daemon for `seconds` of virtual time.
    fn run(&mut self, seconds: u64) {
        let end = self.t_ms + seconds * 1000;
        while self.t_ms < end {
            self.t_ms += if seconds >= 3600 {
                LONG_STEP_MS
            } else {
                STEP_MS
            };
            self.set_clocks();
            if !self.asleep {
                self.service();
            }
            self.measure();
        }
    }

    /// One pass of the daemon loop.
    fn service(&mut self) {
        let wall = self.wall_ms();
        self.runtime.observe_clock_at(wall, self.t_ms as i64);
        let now = self.now_utc();
        let mut cadence = LoopCadence::new(60);
        let mut idle = DesktopIdleSync::inert();
        if self.runtime.has_pending_apply() {
            self.runtime
                .execute_pending_apply(now, &self.runner, &mut cadence, &mut idle);
            self.next_tick_ms = self.t_ms + 60_000;
        }
        self.observe();
        let _ = self.runtime.run_due_probe(now, &self.runner);
        if self.t_ms >= self.next_tick_ms {
            self.next_tick_ms = self.t_ms + 60_000;
            self.runtime
                .execute_scheduled_tick(now, &self.runner, &mut cadence, &mut idle);
        }
        while self
            .runtime
            .fade_engine
            .is_stepping(self.epoch0 + self.t_ms / 1000)
        {
            let capabilities = self.runtime.last_capabilities.clone().expect("topology");
            let actions =
                crate::runtime::topology::reconcile(&self.runtime.config.monitors, &capabilities);
            self.runtime
                .apply_due_fade_steps(now, &self.runner, &actions);
        }
    }

    fn measure(&mut self) {
        self.ever_held |= !self.runtime.external_holds.is_empty();
        if let Some((_, expected)) = self.mark_ms {
            if self
                .displays
                .iter()
                .any(|(_, _, d)| d.lock().expect("display").value != expected)
            {
                self.last_wrong_ms = self.t_ms;
            }
        }
    }

    // ---- displays -------------------------------------------------------

    fn each(&self, f: impl Fn(&mut Display)) {
        for (_, _, display) in &self.displays {
            f(&mut display.lock().expect("display"));
        }
    }

    fn on(&self, id: &str, f: impl FnOnce(&mut Display)) {
        let (_, _, display) = self
            .displays
            .iter()
            .find(|(name, _, _)| *name == id)
            .expect("display");
        f(&mut display.lock().expect("display"));
    }

    fn value(&self, id: &str) -> u8 {
        let mut value = 0;
        self.on(id, |d| value = d.value);
        value
    }

    /// Writes from now until `unguard` go against a dimmed or sleeping display.
    fn guard(&mut self) {
        let ids: Vec<_> = self.displays.iter().map(|(id, _, _)| *id).collect();
        for id in ids {
            self.guard_one(id);
        }
    }

    fn guard_one(&mut self, id: &'static str) {
        let writes = self.writes_of(id);
        self.guard_from.push((id, writes));
    }

    fn unguard(&mut self) {
        for (id, from) in std::mem::take(&mut self.guard_from) {
            self.guarded_writes += self.writes_of(id) - from;
        }
    }

    fn writes_of(&self, id: &str) -> usize {
        let mut writes = 0;
        self.on(id, |d| writes = d.writes.len());
        writes
    }

    fn write_count(&self) -> usize {
        self.displays
            .iter()
            .map(|(_, _, d)| d.lock().expect("display").writes.len())
            .sum()
    }

    /// The display answers reliably from now on and should reach `expected`.
    fn mark(&mut self, expected: u8) {
        self.mark_ms = Some((self.t_ms, expected));
        self.last_wrong_ms = self.t_ms;
        self.writes_at_mark = self.write_count();
    }

    // ---- actors: user, compositor, logind, kernel ----------------------

    /// Keyboard and mouse go quiet (and nothing inhibits idle).
    fn idle(&mut self) {
        self.run(30);
        self.user_idle = true;
        self.observe();
    }

    fn active(&mut self) {
        self.user_idle = false;
        self.observe();
    }

    fn ipc(&mut self, request: Request) {
        let now = self.now_utc();
        let _ = self
            .runtime
            .handle_ipc_request_with_runner(request, &self.runner, now);
    }

    fn session(&mut self, change: Change) {
        match change {
            Change::Sleeping(on) => self.seat.sleeping = on,
            Change::Lid(closed) => self.seat.lid_closed = closed,
            Change::Locked(on) => self.seat.locked = on,
            Change::IdleHint(on) => self.seat.idle = on,
            Change::Active(on) => self.seat.inactive = !on,
            Change::Screens(on) => self.seat.screens_off = !on,
        }
        self.observe();
    }

    fn observe(&mut self) {
        let now = self.now_utc();
        self.runtime
            .observe_presence(self.seat, self.user_idle, now, &self.runner);
    }

    fn suspend(&mut self) {
        self.session(Change::Sleeping(true));
        self.run(1);
        self.asleep = true;
    }

    /// Wakes the machine after `seconds`, with the wall clock off by `jump_s`.
    fn resume(&mut self, seconds: u64) {
        self.run(seconds);
        self.asleep = false;
        self.session(Change::Sleeping(false));
        self.runtime
            .handle_display_event(crate::platform::DisplayRecoveryReason::Resume);
        // What the time-jump detector does in the daemon loop.
        self.resync();
        let _ = self
            .runtime
            .request_wake_reassert(crate::runtime::wake::WakeReason::SystemResume);
        self.publish_topology();
    }

    /// The resync the daemon runs by itself: after start and after a time jump.
    fn resync(&mut self) {
        let now = self.now_utc();
        let _ = self
            .runtime
            .run_unasked_resync_at_with_runner(now, &self.runner, true);
    }

    fn publish_topology(&mut self) {
        let mut snapshot = CapabilitySnapshot::default();
        for (id, key, display) in &self.displays {
            if !display.lock().expect("display").plugged {
                continue;
            }
            if *id == PANEL {
                snapshot.backlights_present.push(BacklightDeviceDiscovery {
                    stable_id: format!("sim:{id}"),
                    device_name: (*id).to_owned(),
                    class: String::from("backlight"),
                    max_brightness: Some(100),
                    backlight_type: Some(String::from("raw")),
                    probe_source: String::from("sim"),
                    sysfs_path: key.clone(),
                    ddcci_connector: None,
                    backend_viable: true,
                    note: None,
                });
            } else {
                snapshot.ddc_present.push(DdcMonitorDiscovery {
                    occurrence_id: (*id).to_owned(),
                    stable_id: format!("sim:{id}"),
                    identity_status: crate::discovery::PhysicalIdentityStatus::default(),
                    manufacturer: None,
                    model: None,
                    serial: Some(key.clone()),
                    display_number: 1,
                    bus_number: Some(1),
                    connector: None,
                    brightness_vcp_supported: Some(true),
                    backend_viable: true,
                    problem: None,
                    note: None,
                });
            }
        }
        self.runtime.apply_published_snapshot(snapshot);
    }

    fn hotplug(&mut self) {
        self.runtime
            .handle_display_event(crate::platform::DisplayRecoveryReason::DrmHotplug);
        self.publish_topology();
    }

    fn restart(&mut self) {
        self.runtime = Self::boot(&self.temp, &self.report);
        self.after_boot();
    }

    fn jump_clock(&mut self, seconds: u64) {
        self.epoch0 += seconds;
    }

    fn target(&mut self) -> u8 {
        self.target_before(0)
    }

    /// The target `seconds` ago.
    fn target_before(&mut self, seconds: i64) -> u8 {
        let now = self.now_utc() - chrono::Duration::seconds(seconds);
        let inputs = self.runtime.collect_tick_inputs(now).expect("inputs");
        self.runtime
            .compute_tick_policy(inputs)
            .expect("policy")
            .policy
            .targets[0]
            .percent
    }

    // ---- result ----------------------------------------------------------

    fn finish(mut self, name: &'static str, want: Want) -> Row {
        let values: Vec<String> = self
            .displays
            .iter()
            .map(|(id, _, _)| format!("{}", self.value(id)))
            .collect();
        let mut problems = Vec::new();
        for (id, expected) in want.values {
            let got = self.value(id);
            if got != *expected {
                problems.push(format!("{id}={got}, want {expected}"));
            }
        }
        let reach = self
            .mark_ms
            .map(|(at, _)| (self.last_wrong_ms - at) as f32 / 1000.0);
        if let Some(reach) = reach {
            if reach > 5.0 {
                problems.push(format!("took {reach}s"));
            }
        }
        let held: Vec<String> = self
            .runtime
            .external_holds
            .iter()
            .map(|(id, hold)| format!("{id}@{}", hold.observed_percent))
            .collect();
        match want.hold {
            None if !held.is_empty() => problems.push(format!("hold {}", held.join(","))),
            Some(percent)
                if !self
                    .runtime
                    .external_holds
                    .values()
                    .any(|hold| hold.observed_percent == percent) =>
            {
                problems.push(format!("no hold at {percent}"));
            }
            _ => {}
        }
        if self.guarded_writes > 0 {
            problems.push(format!("{} writes while dimmed/dark", self.guarded_writes));
        }
        let writes = self
            .mark_ms
            .map(|_| self.write_count() - self.writes_at_mark);
        if let (Some(writes), Some(max)) = (writes, want.max_writes) {
            if writes > max {
                problems.push(format!("{writes} writes after mark"));
            }
        }
        let now = self.epoch0 + self.t_ms / 1000;
        for (id, _, _) in &self.displays {
            if self.runtime.state.health.contested_until(id, now).is_some() {
                problems.push(format!("{id} contested"));
            }
        }
        for (_, key, _) in &self.displays {
            bench::detach(key);
        }
        TEST_EPOCH_S.with(|c| c.set(None));
        TEST_INSTANT.with(|c| c.set(None));
        self.displays.clear();
        Row {
            name,
            values: values.join("/"),
            reach: reach.map_or_else(|| String::from("-"), |r| format!("{r:.1}s")),
            writes: writes.map_or_else(|| String::from("-"), |w| w.to_string()),
            guarded: self.guarded_writes,
            hold: if held.is_empty() {
                String::from("-")
            } else {
                held.join(",")
            },
            problems,
        }
    }
}

#[derive(Clone, Copy)]
struct Want {
    values: &'static [(&'static str, u8)],
    /// `None`: no hold may remain. `Some(p)`: the user's value `p` is held.
    hold: Option<u8>,
    max_writes: Option<usize>,
}

fn auto(values: &'static [(&'static str, u8)]) -> Want {
    Want {
        values,
        hold: None,
        max_writes: Some(8),
    }
}

fn kept(values: &'static [(&'static str, u8)], percent: u8) -> Want {
    Want {
        values,
        hold: Some(percent),
        max_writes: None,
    }
}

struct Row {
    name: &'static str,
    values: String,
    reach: String,
    writes: String,
    guarded: usize,
    hold: String,
    problems: Vec<String>,
}

const BOTH_DAY: &[(&str, u8)] = &[(DESK, DAY), (PANEL, DAY)];
const DESK_DAY: &[(&str, u8)] = &[(DESK, DAY)];
const PANEL_DAY: &[(&str, u8)] = &[(PANEL, DAY)];
const DESK_NIGHT: &[(&str, u8)] = &[(DESK, NIGHT)];

/// A desktop dim: every display goes to 30 % of what it shows.
fn dim(sim: &Sim) {
    sim.each(|d| d.set((u16::from(d.value) * 30 / 100) as u8));
}

fn show(sim: &Sim, percent: u8) {
    sim.each(|d| d.set(percent));
}

fn blank(sim: &Sim, silent: bool) {
    sim.each(|d| {
        d.dark = true;
        d.silent = silent;
    });
}

fn unblank(sim: &Sim) {
    sim.each(|d| {
        d.dark = false;
        d.silent = false;
    });
}

/// The desktop powers the screens off; KWin reports it.
fn desktop_blank(sim: &mut Sim, silent: bool) {
    blank(sim, silent);
    sim.session(Change::Screens(false));
}

fn desktop_unblank(sim: &mut Sim) {
    unblank(sim);
    sim.session(Change::Screens(true));
}

// ---- the table -----------------------------------------------------------

fn idle_dim_then_activity() -> Row {
    let mut sim = Sim::new(&[DESK, PANEL]);
    sim.idle();
    sim.run(270);
    sim.guard();
    dim(&sim);
    sim.run(120);
    sim.unguard();
    sim.active();
    sim.run(1);
    show(&sim, DAY);
    sim.mark(DAY);
    sim.run(90);
    sim.finish("idle dim, then activity", auto(BOTH_DAY))
}

fn gnome_dim_without_idle_protocol() -> Row {
    let mut sim = Sim::new(&[PANEL]);
    sim.guard();
    dim(&sim);
    sim.run(40);
    sim.session(Change::IdleHint(true));
    sim.run(200);
    sim.unguard();
    sim.session(Change::IdleHint(false));
    show(&sim, DAY);
    sim.mark(DAY);
    sim.run(90);
    sim.finish("GNOME dim, only logind IdleHint (late)", auto(PANEL_DAY))
}

fn idle_dim_off_wake_stale_restore() -> Row {
    let mut sim = Sim::new(&[DESK]);
    sim.idle();
    sim.run(270);
    sim.guard();
    dim(&sim);
    sim.run(60);
    desktop_blank(&mut sim, true);
    sim.run(600);
    sim.unguard();
    sim.active();
    desktop_unblank(&mut sim);
    sim.on(DESK, |d| d.glitches = vec![(d.now_ms + 2_000, 15)]);
    sim.run(4);
    show(&sim, 45); // the desktop writes its own saved value
    sim.mark(DAY);
    sim.run(90);
    sim.finish(
        "dim, display off, wake, desktop writes stale value",
        auto(DESK_DAY),
    )
}

fn off_across_sunset(name: &'static str, silent: bool) -> Row {
    let mut sim = Sim::new(&[DESK]);
    sim.idle();
    sim.run(270);
    sim.guard();
    desktop_blank(&mut sim, silent);
    sim.run(8 * 3600);
    sim.unguard();
    sim.active();
    desktop_unblank(&mut sim);
    sim.run(2);
    show(&sim, 50); // factory value after standby
    sim.mark(NIGHT);
    sim.run(90);
    sim.finish(name, auto(DESK_NIGHT))
}

fn off_across_sunset_silent() -> Row {
    off_across_sunset("display off for hours across sunset", true)
}

fn off_across_sunset_answering() -> Row {
    off_across_sunset("same, monitor keeps answering DDC while off", false)
}

fn lock_screen() -> Row {
    let mut sim = Sim::new(&[DESK]);
    sim.session(Change::Locked(true));
    sim.run(5);
    sim.guard();
    dim(&sim);
    sim.run(20);
    blank(&sim, false);
    sim.run(600);
    sim.unguard();
    sim.session(Change::Locked(false));
    unblank(&sim);
    show(&sim, DAY);
    sim.mark(DAY);
    sim.run(90);
    sim.finish("lock screen dims and blanks, unlock", auto(DESK_DAY))
}

/// The monitor cannot be read on return (no EDID proves its bus), so only a
/// later tick sees what changed behind the lock screen.
fn changed_while_locked(name: &'static str, locked_s: u64) -> Row {
    let mut sim = Sim::new(&[DESK]);
    sim.on(DESK, |d| d.unverified = true);
    sim.session(Change::Locked(true));
    sim.run(5);
    dim(&sim);
    sim.run(locked_s);
    sim.session(Change::Locked(false));
    sim.run(1800);
    sim.finish(name, auto(DESK_DAY))
}

fn changed_while_locked_long() -> Row {
    changed_while_locked("unread monitor, changed while locked", 600)
}

fn changed_while_locked_briefly() -> Row {
    changed_while_locked("unread monitor, changed in a short lock", 10)
}

fn lid_with_external() -> Row {
    let mut sim = Sim::new(&[DESK, PANEL]);
    sim.session(Change::Lid(true));
    sim.guard_one(PANEL);
    sim.on(PANEL, |d| {
        d.dark = true;
        d.set(30);
    });
    sim.run(300);
    sim.unguard();
    sim.session(Change::Lid(false));
    sim.on(PANEL, |d| d.dark = false);
    sim.run(2);
    sim.on(PANEL, |d| d.set(45));
    sim.mark(DAY);
    sim.run(90);
    sim.finish("lid close/open with external display", auto(BOTH_DAY))
}

fn lid_close_suspends() -> Row {
    let mut sim = Sim::new(&[PANEL]);
    sim.session(Change::Lid(true));
    show(&sim, 30);
    sim.run(6);
    sim.suspend();
    sim.resume(3600);
    sim.session(Change::Lid(false));
    sim.run(2);
    show(&sim, 45);
    sim.mark(DAY);
    sim.run(90);
    sim.finish("lid close suspends, open resumes", auto(PANEL_DAY))
}

fn unplugged_while_asleep() -> Row {
    let mut sim = Sim::new(&[DESK, PANEL]);
    sim.suspend();
    sim.on(DESK, |d| {
        d.plugged = false;
        d.dark = true;
    });
    sim.guard_one(DESK);
    sim.resume(3600);
    sim.run(600);
    sim.unguard();
    sim.on(DESK, |d| {
        d.plugged = true;
        d.dark = false;
        d.set(50);
    });
    sim.mark(DAY);
    sim.hotplug();
    sim.run(90);
    sim.finish(
        "suspend, monitor unplugged while asleep, replug",
        auto(BOTH_DAY),
    )
}

fn dock_undock() -> Row {
    let mut sim = Sim::new(&[DESK, PANEL]);
    sim.on(DESK, |d| {
        d.plugged = false;
        d.dark = true;
    });
    sim.hotplug();
    sim.guard_one(DESK);
    sim.run(300);
    sim.unguard();
    sim.on(DESK, |d| {
        d.plugged = true;
        d.dark = false;
        d.set(100);
    });
    sim.mark(DAY);
    sim.hotplug();
    sim.run(3);
    sim.on(DESK, |d| d.set(40));
    sim.run(90);
    sim.finish("undock, dock (desktop restores its value)", auto(BOTH_DAY))
}

fn power_button(name: &'static str, off_s: u64, back: u8) -> Row {
    let mut sim = Sim::new(&[DESK]);
    sim.guard();
    blank(&sim, true);
    sim.run(off_s);
    sim.unguard();
    unblank(&sim);
    show(&sim, back);
    sim.mark(DAY);
    sim.run(90);
    sim.finish(name, auto(DESK_DAY))
}

fn power_button_long() -> Row {
    power_button("monitor power button, 5 min, returns at 100", 300, 100)
}

fn power_button_short() -> Row {
    power_button("monitor power button, 12 s, returns at 50", 12, 50)
}

fn input_switch() -> Row {
    let mut sim = Sim::new(&[DESK]);
    sim.on(DESK, |d| d.silent = true);
    sim.run(120);
    sim.on(DESK, |d| d.silent = false);
    sim.mark(DAY);
    sim.run(90);
    sim.finish("input switch on the monitor and back", auto(DESK_DAY))
}

fn kvm() -> Row {
    let mut sim = Sim::new(&[DESK]);
    sim.on(DESK, |d| {
        d.silent = true;
        d.dark = true;
    });
    sim.guard();
    sim.run(600);
    sim.unguard();
    unblank(&sim);
    show(&sim, 30);
    sim.mark(DAY);
    sim.run(90);
    sim.finish("KVM away 10 min, returns at 30", auto(DESK_DAY))
}

fn resume_clock_jumped() -> Row {
    let mut sim = Sim::new(&[DESK]);
    sim.suspend();
    sim.jump_clock(8 * 3600);
    sim.resume(60);
    show(&sim, 80);
    sim.mark(NIGHT);
    sim.run(90);
    sim.finish("resume with the wall clock jumped 8 h", auto(DESK_NIGHT))
}

fn one_never_answers() -> Row {
    let mut sim = Sim::new(&[DESK, PANEL]);
    sim.on(DESK, |d| d.silent = true);
    sim.restart();
    sim.run(3600);
    let writes = sim.writes_of(DESK);
    let mut row = sim.finish(
        "two monitors, one never answers (1 h)",
        Want {
            values: PANEL_DAY,
            hold: None,
            max_writes: None,
        },
    );
    if writes > 20 {
        row.problems
            .push(format!("{writes} writes to the dead one"));
    }
    row.writes = format!("{writes} to dead");
    row.reach = String::from("-");
    row
}

fn user_change_in_recovery() -> Row {
    let mut sim = Sim::new(&[DESK]);
    sim.on(DESK, |d| d.silent = true);
    sim.run(120);
    sim.on(DESK, |d| d.silent = false);
    sim.hotplug();
    sim.run(45);
    show(&sim, 35);
    sim.run(90);
    sim.finish("user change 45 s after a wake", kept(&[(DESK, 35)], 35))
}

fn user_change_just_before_idle() -> Row {
    let mut sim = Sim::new(&[DESK]);
    sim.run(20);
    show(&sim, 80);
    sim.run(2);
    sim.idle();
    sim.run(270);
    sim.guard();
    dim(&sim);
    sim.run(60);
    blank(&sim, true);
    sim.run(300);
    sim.unguard();
    sim.active();
    unblank(&sim);
    show(&sim, 80); // the desktop restores what it dimmed
    sim.run(90);
    sim.finish("user change just before idle", kept(&[(DESK, 80)], 80))
}

fn video_inhibits_idle() -> Row {
    let mut sim = Sim::new(&[DESK]);
    sim.run(600);
    show(&sim, 35);
    sim.run(120);
    sim.finish(
        "full-screen video, user presses monitor buttons",
        kept(&[(DESK, 35)], 35),
    )
}

fn user_change_held_then_expires() -> Row {
    let mut sim = Sim::new(&[DESK]);
    show(&sim, 90);
    sim.run(31 * 60);
    sim.finish("user change, hold expires after 30 min", auto(DESK_DAY))
}

fn restart_while_dimmed() -> Row {
    let mut sim = Sim::new(&[DESK]);
    sim.idle();
    sim.run(270);
    dim(&sim);
    sim.run(30);
    sim.restart();
    sim.idle();
    sim.run(120);
    sim.active();
    sim.run(1);
    show(&sim, DAY);
    sim.mark(DAY);
    sim.run(90);
    sim.finish("daemon restart while dimmed", auto(DESK_DAY))
}

fn restart_while_dimmed_without_idle_signal() -> Row {
    let mut sim = Sim::new(&[PANEL]);
    dim(&sim);
    sim.run(40);
    sim.restart();
    sim.run(200);
    show(&sim, DAY);
    sim.mark(DAY);
    sim.run(90);
    sim.finish(
        "daemon restart while dimmed, no idle signal",
        auto(PANEL_DAY),
    )
}

fn session_switch() -> Row {
    let mut sim = Sim::new(&[DESK]);
    sim.session(Change::Active(false));
    sim.guard();
    show(&sim, 100); // the login screen's own brightness
    sim.run(300);
    sim.unguard();
    sim.session(Change::Active(true));
    show(&sim, 45);
    sim.mark(DAY);
    sim.run(90);
    sim.finish("switch to login screen and back", auto(DESK_DAY))
}

fn tty_without_compositor() -> Row {
    let mut sim = Sim::new(&[DESK]);
    sim.guard();
    blank(&sim, true);
    sim.run(180);
    sim.unguard();
    unblank(&sim);
    show(&sim, 0);
    sim.mark(DAY);
    sim.run(90);
    sim.finish("TTY, no compositor: monitor off and on", auto(DESK_DAY))
}

fn morning_wake_quirks() -> Row {
    let mut sim = Sim::new(&[DESK]);
    sim.on(DESK, |d| {
        d.silent = true;
        d.dark = true;
    });
    sim.run(3600);
    unblank(&sim);
    sim.on(DESK, |d| {
        d.value = 0;
        d.glitches = vec![(d.now_ms + 4_000, 15), (d.now_ms + 8_000, 0)];
        d.ignore_writes = 1;
        d.null_every = 5;
    });
    sim.hotplug();
    sim.run(8);
    sim.mark(DAY);
    sim.run(90);
    sim.finish(
        "waking monitor: 15, then 0, ignores a write, NULLs",
        auto(DESK_DAY),
    )
}

/// A monitor whose own grid is coarser than 100 steps rounds what it is given.
/// That is never a person's change, at any point of a sunset.
fn coarse_grid(name: &'static str, step: u8) -> Row {
    let mut sim = Sim::new(&[DESK]);
    sim.on(DESK, |d| d.step = step);
    let mut held_minutes = 0;
    for _ in 0..7 * 60 {
        sim.run(60);
        held_minutes += usize::from(!sim.runtime.external_holds.is_empty());
    }
    let target = sim.target();
    let value = sim.value(DESK);
    let mut row = sim.finish(
        name,
        Want {
            values: &[],
            hold: None,
            max_writes: None,
        },
    );
    if value.abs_diff(target) > step / 2 {
        row.problems.push(format!("{value}, target {target}"));
    }
    if held_minutes > 0 {
        row.problems
            .push(format!("held for {held_minutes} minutes"));
    }
    row
}

fn coarse_grid_of_five() -> Row {
    coarse_grid("coarse step grid (5 %) across sunset", 5)
}

fn coarse_grid_of_seven() -> Row {
    coarse_grid("coarse step grid (7 %) across sunset", 7)
}

/// Back right after a write that no probe has seen yet.
fn coarse_grid_back_after_a_write() -> Row {
    let mut sim = Sim::new(&[DESK]);
    sim.on(DESK, |d| d.step = 7);
    sim.run(7200);
    sim.idle();
    let mut rounded_far = false;
    for _ in 0..3600 {
        let writes = sim.write_count();
        sim.run(1);
        sim.on(DESK, |d| {
            rounded_far = d.writes.last().is_some_and(|w| w.1.abs_diff(d.value) > 2);
        });
        rounded_far &= sim.write_count() > writes;
        if rounded_far {
            break;
        }
    }
    sim.active();
    let held = !sim.runtime.external_holds.is_empty();
    sim.run(60);
    let mut row = sim.finish(
        "coarse step grid, back right after a write",
        Want {
            values: &[],
            hold: None,
            max_writes: None,
        },
    );
    if !rounded_far {
        row.problems.push(String::from("no write was rounded away"));
    }
    if held {
        row.problems
            .push(String::from("held its own rounding on return"));
    }
    row
}

/// A laptop panel with very few raw levels, followed through a sunset.
fn coarse_panel(name: &'static str, max: u16) -> Row {
    let mut sim = Sim::new(&[PANEL]);
    sim.on(PANEL, |d| d.levels = Some(max));
    let before = sim.write_count();
    sim.run(7 * 3600);
    let writes = sim.write_count() - before;
    let target = sim.target();
    let value = sim.value(PANEL);
    let mut row = sim.finish(
        name,
        Want {
            values: &[],
            hold: None,
            max_writes: None,
        },
    );
    if value.abs_diff(target) > (100 / max) as u8 {
        row.problems.push(format!("{value}, target {target}"));
    }
    // One write per target point at the very most.
    if writes > usize::from(DAY - NIGHT) {
        row.problems.push(format!("{writes} writes"));
    }
    row.writes = writes.to_string();
    row
}

fn coarse_panel_7() -> Row {
    coarse_panel("laptop panel with 7 raw levels, sunset", 7)
}

fn coarse_panel_15() -> Row {
    coarse_panel("laptop panel with 15 raw levels, sunset", 15)
}

fn own_idle_dim() -> Row {
    let mut sim = Sim::new(&[DESK, PANEL]);
    sim.idle();
    sim.ipc(Request::IdleDim);
    sim.run(200);
    let dimmed = (sim.value(DESK), sim.value(PANEL));
    sim.ipc(Request::IdleWake);
    sim.active();
    sim.mark(DAY);
    sim.run(90);
    // Two fades back up, at most 12 steps each.
    let mut row = sim.finish(
        "SunReactor's own idle dim, then wake",
        Want {
            max_writes: Some(24),
            ..auto(BOTH_DAY)
        },
    );
    if dimmed != (NIGHT, NIGHT) {
        row.problems
            .push(format!("dimmed to {dimmed:?}, not min_pct"));
    }
    row
}

fn refresh_keeps_the_hold() -> Row {
    let mut sim = Sim::new(&[DESK]);
    show(&sim, 35);
    sim.run(60);
    sim.ipc(Request::RunOnce { force: true });
    sim.run(60);
    sim.finish("user change, then \"Update Now\"", kept(&[(DESK, 35)], 35))
}

fn hold_survives_dim_and_lock() -> Row {
    let mut sim = Sim::new(&[DESK]);
    sim.idle();
    sim.active();
    show(&sim, 35); // the user's choice
    sim.run(60);
    sim.session(Change::Locked(true));
    sim.idle();
    dim(&sim);
    sim.run(120);
    desktop_blank(&mut sim, true);
    sim.run(600);
    sim.active();
    sim.session(Change::Locked(false));
    desktop_unblank(&mut sim);
    show(&sim, 35); // the desktop restores it
    sim.run(90);
    sim.finish(
        "user change, then lock, dim, blank, unlock",
        kept(&[(DESK, 35)], 35),
    )
}

fn lid_without_external() -> Row {
    let mut sim = Sim::new(&[PANEL]);
    sim.guard();
    sim.session(Change::Lid(true));
    dim(&sim);
    sim.run(600);
    sim.unguard();
    show(&sim, DAY);
    sim.mark(DAY);
    sim.session(Change::Lid(false));
    sim.run(90);
    sim.finish("lid close/open, laptop alone, no suspend", auto(PANEL_DAY))
}

fn mute_after_start() -> Row {
    let mut sim = Sim::new(&[DESK]);
    sim.on(DESK, |d| d.mute = true);
    sim.run(7 * 3600);
    sim.mark(NIGHT);
    sim.run(90);
    sim.finish(
        "monitor stops answering reads, still takes writes, sunset",
        Want {
            values: DESK_NIGHT,
            hold: None,
            max_writes: None,
        },
    )
}

/// Resume to a lock screen: nothing is written until it is unlocked.
fn resume_to_lock_screen() -> Row {
    let mut sim = Sim::new(&[DESK, PANEL]);
    sim.session(Change::Locked(true));
    sim.suspend();
    show(&sim, 100);
    sim.guard();
    sim.resume(3600);
    sim.run(120);
    sim.unguard();
    sim.session(Change::Locked(false));
    sim.mark(DAY);
    sim.run(90);
    sim.finish("resume to the lock screen, unlock", auto(BOTH_DAY))
}

fn resume_with_screens_off() -> Row {
    let mut sim = Sim::new(&[DESK]);
    sim.session(Change::Screens(false));
    blank(&sim, false);
    sim.suspend();
    sim.guard();
    sim.resume(3600);
    sim.run(120);
    sim.unguard();
    desktop_unblank(&mut sim);
    show(&sim, 100);
    sim.mark(DAY);
    sim.run(90);
    sim.finish("resume with the screens still off", auto(DESK_DAY))
}

fn daemon_start_on_lock_screen() -> Row {
    let mut sim = Sim::new(&[DESK]);
    sim.restart();
    sim.session(Change::Locked(true));
    show(&sim, 15);
    sim.guard();
    sim.run(8);
    sim.resync();
    sim.run(120);
    sim.unguard();
    sim.session(Change::Locked(false));
    sim.mark(DAY);
    sim.run(90);
    sim.finish("daemon (re)starts behind the lock screen", auto(DESK_DAY))
}

/// A monitor that takes writes but no reads is still rewritten after a resume
/// behind the lock screen.
fn mute_resume_to_lock_screen() -> Row {
    let mut sim = Sim::new(&[DESK]);
    sim.on(DESK, |d| d.mute = true);
    sim.session(Change::Locked(true));
    sim.suspend();
    show(&sim, 100);
    sim.guard();
    sim.resume(3600);
    sim.run(120);
    sim.unguard();
    sim.session(Change::Locked(false));
    sim.run(90);
    sim.finish(
        "write-only monitor, resume to the lock screen",
        Want {
            values: DESK_DAY,
            hold: None,
            max_writes: None,
        },
    )
}

/// Starts SunReactor's own idle dim the way the watcher does.
fn own_dim(sim: &mut Sim) {
    sim.idle();
    sim.run(270);
    sim.ipc(Request::IdleDim);
    sim.run(60);
}

/// Input returns: the watcher's two timers resume.
fn own_wake(sim: &mut Sim) {
    sim.active();
    sim.ipc(Request::IdleWake);
}

/// Fails the row when the monitors did not show `want` at this point.
fn expect_values(sim: &Sim, problems: &mut Vec<String>, when: &str, want: &[(&str, u8)]) {
    for (id, percent) in want {
        let shows = sim.value(id);
        if shows != *percent {
            problems.push(format!("{when}: {id}={shows}, want {percent}"));
        }
    }
}

fn finish_after(sim: Sim, name: &'static str, problems: Vec<String>, want: Want) -> Row {
    let mut row = sim.finish(name, want);
    row.problems.extend(problems);
    row
}

fn unhurried(values: &'static [(&'static str, u8)]) -> Want {
    Want {
        max_writes: None,
        ..auto(values)
    }
}

fn own_dim_with_a_hold() -> Row {
    let mut problems = Vec::new();
    let mut sim = Sim::new(&[DESK, PANEL]);
    sim.on(DESK, |d| d.set(80));
    sim.run(60);
    own_dim(&mut sim);
    expect_values(&sim, &mut problems, "dimmed", &[(DESK, 80), (PANEL, NIGHT)]);
    own_wake(&mut sim);
    sim.run(90);
    finish_after(
        sim,
        "own dim while a value is held: it stays",
        problems,
        kept(&[(DESK, 80), (PANEL, DAY)], 80),
    )
}

fn own_dim_across_sunset() -> Row {
    let mut problems = Vec::new();
    let mut sim = Sim::new(&[DESK]);
    own_dim(&mut sim);
    sim.guard();
    sim.run(8 * 3600);
    sim.unguard();
    expect_values(&sim, &mut problems, "dimmed", DESK_NIGHT);
    own_wake(&mut sim);
    sim.run(90);
    finish_after(
        sim,
        "own dim, the sun sets, wake",
        problems,
        unhurried(DESK_NIGHT),
    )
}

fn lock_during_own_dim() -> Row {
    let mut problems = Vec::new();
    let mut sim = Sim::new(&[DESK]);
    own_dim(&mut sim);
    sim.session(Change::Locked(true));
    sim.guard();
    sim.run(600);
    sim.unguard();
    expect_values(&sim, &mut problems, "locked", DESK_NIGHT);
    // A key on the lock screen: the dim ends before the password is typed.
    own_wake(&mut sim);
    sim.run(30);
    expect_values(&sim, &mut problems, "typing", DESK_DAY);
    sim.session(Change::Locked(false));
    sim.run(60);
    finish_after(sim, "lock during own dim", problems, unhurried(DESK_DAY))
}

/// The restarted daemon's watcher knows nothing of the dim and will send no
/// wake for it.
fn restart_during_own_dim() -> Row {
    let mut problems = Vec::new();
    let mut sim = Sim::new(&[DESK]);
    own_dim(&mut sim);
    sim.restart();
    sim.user_idle = false; // a new watcher counts from its own start
    sim.run(20);
    expect_values(&sim, &mut problems, "restarted", DESK_DAY);
    sim.run(90);
    finish_after(
        sim,
        "daemon restart during own dim",
        problems,
        unhurried(DESK_DAY),
    )
}

/// The same when the seat already says the user is away at start.
fn restart_during_own_dim_behind_a_lock() -> Row {
    let mut sim = Sim::new(&[DESK]);
    own_dim(&mut sim);
    sim.session(Change::Locked(true));
    sim.restart();
    sim.guard();
    sim.run(120);
    sim.unguard();
    sim.active();
    sim.session(Change::Locked(false));
    sim.run(90);
    sim.finish(
        "daemon restart during own dim, screen locked",
        unhurried(DESK_DAY),
    )
}

fn suspend_during_own_dim() -> Row {
    let mut sim = Sim::new(&[DESK]);
    own_dim(&mut sim);
    sim.suspend();
    sim.resume(3600);
    own_wake(&mut sim);
    sim.run(2);
    show(&sim, 100); // factory value after standby
    sim.mark(DAY);
    sim.run(90);
    sim.finish("suspend during own dim", unhurried(DESK_DAY))
}

/// The reload drops the watcher, which would have sent the wake.
fn own_dim_turned_off() -> Row {
    let mut sim = Sim::new(&[DESK]);
    own_dim(&mut sim);
    sim.runtime.end_idle_dim();
    sim.run(30);
    let mut problems = Vec::new();
    expect_values(&sim, &mut problems, "turned off", DESK_DAY);
    sim.active();
    sim.run(90);
    finish_after(
        sim,
        "own dim turned off in the config while dimmed",
        problems,
        unhurried(DESK_DAY),
    )
}

fn buttons_during_own_dim() -> Row {
    let mut sim = Sim::new(&[DESK]);
    own_dim(&mut sim);
    sim.on(DESK, |d| d.set(75));
    sim.run(60);
    own_wake(&mut sim);
    sim.run(90);
    sim.finish("monitor buttons during own dim", kept(&[(DESK, 75)], 75))
}

/// The desktop dims first and saves what it saw, our dim comes second, and the
/// desktop puts its value back before the daemon hears of the input.
fn desktop_dimmed_before_own_dim() -> Row {
    let mut sim = Sim::new(&[DESK]);
    sim.run(60);
    let found = sim.value(DESK);
    sim.idle();
    sim.run(270);
    show(&sim, 25);
    sim.ipc(Request::IdleDim);
    sim.run(60);
    show(&sim, found);
    own_wake(&mut sim);
    sim.run(90);
    sim.finish(
        "desktop dimmed before our idle dim",
        unhurried(&[(DESK, DAY)]),
    )
}

/// The daemon restarts before the value found on return has proved itself.
fn restart_right_after_return() -> Row {
    let mut sim = Sim::new(&[DESK]);
    show(&sim, 80);
    sim.run(60);
    sim.idle();
    sim.run(120);
    show(&sim, 25);
    sim.active();
    sim.run(1);
    show(&sim, 80); // the script restores
    sim.restart();
    sim.run(90);
    sim.finish("restart right after return", kept(&[(DESK, 80)], 80))
}

/// The restarted daemon writes over the dim, then the script puts back what it
/// had saved before the restart. Nobody chose that value.
fn stale_restore_after_restart(name: &'static str, restored_first: bool) -> Row {
    let mut sim = Sim::new(&[DESK]);
    sim.run(60);
    sim.idle();
    sim.run(120);
    show(&sim, 5);
    sim.run(8 * 3600);
    sim.restart();
    // The new watcher reports idle 30 seconds after its own start.
    sim.user_idle = false;
    sim.idle();
    sim.run(10);
    if restored_first {
        show(&sim, DAY);
    }
    sim.active();
    sim.run(1);
    if !restored_first {
        show(&sim, DAY);
    }
    sim.run(90);
    sim.finish(name, unhurried(DESK_NIGHT))
}

fn script_restores_after_restart() -> Row {
    stale_restore_after_restart("restart while dimmed, stale restore on return", false)
}

fn script_restores_before_the_return() -> Row {
    stale_restore_after_restart("restart while dimmed, stale restore before return", true)
}

/// What the status text is built from while a brightness cannot be told.
#[test]
fn display_wait_names_the_reason_and_keeps_the_last_value() {
    use crate::apply::DisplayWait;

    let mut sim = Sim::new(&[DESK, PANEL]);
    sim.run(60);
    let wait = |sim: &Sim, id| sim.runtime.display_wait(id);
    assert_eq!(wait(&sim, DESK), (None, Some(DAY)));

    sim.session(Change::Lid(true));
    assert_eq!(
        wait(&sim, PANEL),
        (Some(DisplayWait::DisplayOff), Some(DAY))
    );
    assert_eq!(wait(&sim, DESK).0, None);
    sim.session(Change::Lid(false));

    sim.on(DESK, |d| d.silent = true);
    sim.run(60);
    assert_eq!(
        wait(&sim, DESK),
        (Some(DisplayWait::NotAnswering), Some(DAY))
    );

    sim.on(DESK, |d| {
        d.silent = false;
        d.ignore_writes = 1;
        d.set(15);
    });
    sim.hotplug();
    let mut waking = false;
    for _ in 0..30 {
        sim.run(1);
        waking |= wait(&sim, DESK).0 == Some(DisplayWait::Waking);
    }
    assert!(waking, "an ignored write reads as waking");
    assert_eq!(wait(&sim, DESK), (None, Some(DAY)));
}

/// What happens to the desktop's dim during a long read at sunset.
#[derive(Clone, Copy, PartialEq)]
enum Dim {
    None,
    /// The desktop dims half way through and restores on the first input.
    HalfWay,
    /// The same, landing between the daemon's read and its write.
    BeforeAWrite,
}

/// Forty minutes without input while the sun goes down.
fn reading_at_sunset(name: &'static str, dim: Dim) -> Row {
    let mut sim = Sim::new(&[DESK]);
    // Into the steep part of the evening.
    while sim.target() > DAY - 8 {
        sim.run(300);
    }
    sim.idle();
    let start = sim.value(DESK);
    let mut before_dim = None;
    let mut behind = 0;
    for minute in 0..40 {
        if minute == 20 && dim != Dim::None {
            let shown = sim.value(DESK);
            before_dim = Some(shown);
            let dimmed = (u16::from(shown) * 30 / 100) as u8;
            if dim == Dim::HalfWay {
                sim.guard();
                sim.on(DESK, |d| d.set(dimmed));
            } else {
                sim.on(DESK, |d| d.dim_before_write = Some(dimmed));
            }
        }
        sim.run(60);
        if before_dim.is_none() || dim == Dim::BeforeAWrite {
            let target = sim.target();
            behind = behind.max(sim.value(DESK).abs_diff(target));
        }
    }
    sim.unguard();
    let fallen = start.saturating_sub(sim.target());
    let writes_before_return = sim.writes_of(DESK);
    sim.active();
    sim.run(1);
    if let Some(saved) = before_dim {
        show(&sim, saved); // the desktop restores what it saved
    }
    sim.run(90);

    let mut jump = 0;
    sim.on(DESK, |d| {
        for (_, percent, _, from) in &d.writes[writes_before_return..] {
            // Undoing a dim goes up at once; only going down may not jump.
            jump = jump.max(from.saturating_sub(*percent));
        }
    });
    let (value, target) = (sim.value(DESK), sim.target());
    let mut row = sim.finish(
        name,
        Want {
            values: &[],
            hold: None,
            max_writes: None,
        },
    );
    row.writes = writes_before_return.to_string();
    if fallen < 8 {
        row.problems.push(format!("the sun only fell {fallen}"));
    }
    if behind > 2 {
        row.problems.push(format!("fell {behind} behind the curve"));
    }
    if value.abs_diff(target) > 2 {
        row.problems.push(format!("{value}, target {target}"));
    }
    if jump > 9 {
        row.problems.push(format!("jumped {jump} on return"));
    }
    row
}

fn reading() -> Row {
    reading_at_sunset("40 min of reading at sunset, no input", Dim::None)
}

fn reading_with_a_dim() -> Row {
    reading_at_sunset("the same, desktop dims half way", Dim::HalfWay)
}

fn reading_with_a_racing_dim() -> Row {
    reading_at_sunset(
        "the same, dim lands between read and write",
        Dim::BeforeAWrite,
    )
}

/// The monitor's own buttons, pressed while the computer sees no input.
fn buttons_while_idle(name: &'static str, percent: u8, stays: bool, want: Want) -> Row {
    let mut sim = Sim::new(&[DESK]);
    sim.idle();
    sim.run(300);
    sim.on(DESK, |d| d.set(percent));
    sim.run(60);
    sim.active();
    sim.run(1);
    if !stays {
        show(&sim, DAY); // it was the desktop's doing after all
    }
    sim.run(90);
    sim.finish(name, want)
}

fn brighter_by_buttons_while_idle() -> Row {
    buttons_while_idle(
        "monitor buttons brighter while idle",
        80,
        true,
        kept(&[(DESK, 80)], 80),
    )
}

fn darker_by_buttons_while_idle() -> Row {
    buttons_while_idle(
        "monitor buttons darker while idle",
        35,
        true,
        kept(&[(DESK, 35)], 35),
    )
}

/// An idle script dims the external monitor with `ddcutil` and restores it a
/// few seconds after input returns.
fn idle_script_dim_restored() -> Row {
    let mut sim = Sim::new(&[DESK]);
    sim.idle();
    sim.run(300);
    show(&sim, 15);
    sim.run(60);
    sim.active();
    sim.run(5);
    show(&sim, DAY);
    sim.mark(DAY);
    sim.run(90);
    sim.finish("idle script dims by ddcutil, restores", auto(DESK_DAY))
}

/// The button is pressed and the mouse touched before any probe could see it.
fn button_press_just_before_return() -> Row {
    let mut sim = Sim::new(&[DESK]);
    sim.idle();
    sim.run(300);
    show(&sim, 35);
    sim.active();
    sim.run(90);
    sim.finish(
        "button press just before input returns",
        kept(&[(DESK, 35)], 35),
    )
}

fn second_press_after_return() -> Row {
    let mut sim = Sim::new(&[DESK]);
    sim.idle();
    sim.run(300);
    show(&sim, 45);
    sim.active();
    sim.run(4);
    show(&sim, 35);
    sim.run(90);
    sim.finish(
        "two presses, the second after return",
        kept(&[(DESK, 35)], 35),
    )
}

/// A panel has no buttons; darker there is the desktop's dim.
fn panel_darker_while_idle() -> Row {
    let mut sim = Sim::new(&[PANEL]);
    sim.idle();
    sim.run(300);
    show(&sim, 35);
    sim.run(60);
    sim.active();
    sim.run(90);
    sim.finish("panel darker while idle is restored", auto(PANEL_DAY))
}

fn docked_lid_closed_buttons(name: &'static str, percent: u8) -> Row {
    let mut sim = Sim::new(&[DESK, PANEL]);
    sim.session(Change::Lid(true));
    sim.on(PANEL, |d| d.dark = true);
    sim.guard_one(PANEL);
    sim.idle();
    sim.run(300);
    sim.on(DESK, |d| d.set(percent));
    sim.run(60);
    sim.active();
    sim.run(90);
    sim.unguard();
    sim.finish(
        name,
        Want {
            values: &[],
            hold: Some(percent),
            max_writes: None,
        },
    )
}

fn docked_darker() -> Row {
    docked_lid_closed_buttons("docked, lid closed, monitor buttons darker", 35)
}

fn docked_brighter() -> Row {
    docked_lid_closed_buttons("docked, lid closed, monitor buttons brighter", 80)
}

/// The hold the user already had is replaced by what they chose while idle.
fn held_value_changed_while_idle() -> Row {
    let mut sim = Sim::new(&[DESK]);
    show(&sim, 80);
    sim.run(60);
    sim.idle();
    sim.run(120);
    show(&sim, 40);
    sim.run(30);
    sim.active();
    sim.run(90);
    sim.finish(
        "held value changed again while idle",
        kept(&[(DESK, 40)], 40),
    )
}

/// A script that dims a held monitor restores the held value.
fn held_value_dimmed_by_script() -> Row {
    let mut sim = Sim::new(&[DESK]);
    show(&sim, 80);
    sim.run(60);
    sim.idle();
    sim.run(120);
    show(&sim, 15);
    sim.run(30);
    sim.active();
    sim.run(2);
    show(&sim, 80);
    sim.run(90);
    sim.finish(
        "held value dimmed by a script and restored",
        kept(&[(DESK, 80)], 80),
    )
}

/// Locking seconds after returning, before the script has restored.
fn lock_right_after_return() -> Row {
    let mut sim = Sim::new(&[DESK]);
    sim.idle();
    sim.run(300);
    show(&sim, 35);
    sim.active();
    sim.run(3);
    sim.session(Change::Locked(true));
    sim.run(120);
    sim.session(Change::Locked(false));
    sim.run(90);
    sim.finish(
        "button press, return, lock at once",
        kept(&[(DESK, 35)], 35),
    )
}

fn brighter_while_idle_then_undone() -> Row {
    buttons_while_idle(
        "brighter while idle, undone on the first input",
        80,
        false,
        auto(DESK_DAY),
    )
}

fn user_change_just_before_locking() -> Row {
    let mut sim = Sim::new(&[DESK]);
    show(&sim, 35);
    sim.session(Change::Locked(true));
    sim.run(120);
    sim.session(Change::Locked(false));
    sim.run(90);
    sim.finish("user change just before locking", kept(&[(DESK, 35)], 35))
}

/// The same reasons as status sends them to the CLI, TUI and widget.
#[test]
fn status_names_a_waiting_display_and_offers_no_fix() {
    use crate::ipc::ProblemCode;

    let mut sim = Sim::new(&[DESK]);
    sim.run(60);
    let status = |sim: &mut Sim| {
        let now = sim.epoch0 + sim.t_ms / 1000;
        sim.runtime.status_response(now).monitors.remove(0)
    };
    assert_eq!(status(&mut sim).problem, None);

    sim.session(Change::Screens(false));
    let off = status(&mut sim);
    let problem = off.problem.expect("reason");
    assert_eq!(problem.code, ProblemCode::DisplayOff);
    assert_eq!(
        problem.message,
        "The display is off. Last known brightness: 60%."
    );
    assert_eq!(problem.fix, None);
    assert_eq!(off.last_applied_percent, Some(DAY));
    assert_eq!(off.backoff_until_epoch_s, None);
    sim.session(Change::Screens(true));

    // Silent for a while is waiting; silent for long is a fault again.
    sim.on(DESK, |d| d.silent = true);
    sim.run(60);
    let code = |status: crate::ipc::MonitorStatus| status.problem.map(|problem| problem.code);
    assert_eq!(
        code(status(&mut sim)),
        Some(ProblemCode::DisplayNotAnswering)
    );
    sim.run(1000);
    assert!(code(status(&mut sim)).is_none_or(|code| !code.is_waiting()));
}

fn repeated_idle_cycles() -> Row {
    let mut sim = Sim::new(&[DESK]);
    for _ in 0..4 {
        sim.idle();
        sim.run(40);
        sim.active();
        sim.run(8);
        show(&sim, 45); // the desktop's saved value, again
        sim.run(40);
    }
    sim.finish(
        "4 idle cycles in 8 min, desktop restores stale",
        auto(DESK_DAY),
    )
}

#[test]
fn scenario_table() {
    let scenarios: &[fn() -> Row] = &[
        idle_dim_then_activity,
        gnome_dim_without_idle_protocol,
        idle_dim_off_wake_stale_restore,
        off_across_sunset_silent,
        off_across_sunset_answering,
        lock_screen,
        lid_with_external,
        lid_close_suspends,
        unplugged_while_asleep,
        dock_undock,
        power_button_long,
        power_button_short,
        input_switch,
        kvm,
        resume_clock_jumped,
        one_never_answers,
        user_change_in_recovery,
        user_change_just_before_idle,
        video_inhibits_idle,
        user_change_held_then_expires,
        restart_while_dimmed,
        restart_while_dimmed_without_idle_signal,
        session_switch,
        tty_without_compositor,
        morning_wake_quirks,
        coarse_grid_of_five,
        coarse_grid_of_seven,
        coarse_grid_back_after_a_write,
        changed_while_locked_long,
        changed_while_locked_briefly,
        repeated_idle_cycles,
        coarse_panel_7,
        coarse_panel_15,
        own_idle_dim,
        refresh_keeps_the_hold,
        hold_survives_dim_and_lock,
        lid_without_external,
        mute_after_start,
        reading,
        reading_with_a_dim,
        reading_with_a_racing_dim,
        brighter_by_buttons_while_idle,
        darker_by_buttons_while_idle,
        brighter_while_idle_then_undone,
        user_change_just_before_locking,
        idle_script_dim_restored,
        button_press_just_before_return,
        second_press_after_return,
        panel_darker_while_idle,
        docked_darker,
        docked_brighter,
        held_value_changed_while_idle,
        held_value_dimmed_by_script,
        lock_right_after_return,
        resume_to_lock_screen,
        resume_with_screens_off,
        daemon_start_on_lock_screen,
        mute_resume_to_lock_screen,
        own_dim_with_a_hold,
        own_dim_across_sunset,
        lock_during_own_dim,
        restart_during_own_dim,
        restart_during_own_dim_behind_a_lock,
        suspend_during_own_dim,
        own_dim_turned_off,
        buttons_during_own_dim,
        desktop_dimmed_before_own_dim,
        restart_right_after_return,
        script_restores_after_restart,
        script_restores_before_the_return,
    ];
    let mut table = String::from(
        "| scenario | final | on target after | writes | dimmed/dark writes | hold | result |\n\
         |---|---|---|---|---|---|---|\n",
    );
    let mut failed = 0;
    for scenario in scenarios {
        let row = scenario();
        let result = if row.problems.is_empty() {
            String::from("ok")
        } else {
            failed += 1;
            row.problems.join("; ")
        };
        let _ = writeln!(
            table,
            "| {} | {} | {} | {} | {} | {} | {result} |",
            row.name, row.values, row.reach, row.writes, row.guarded, row.hold
        );
    }
    println!("{table}");
    assert_eq!(failed, 0, "scenarios failed:\n{table}");
}

#[test]
fn a_monitor_that_reads_old_is_written_like_a_write_only_one() {
    let run = |deaf: fn(&mut Display)| {
        let mut sim = Sim::new(&[DESK]);
        sim.on(DESK, deaf);
        // Three tries, each a hold apart, are how it is found out.
        sim.run(2 * 3600);
        let before = sim.write_count();
        sim.run(4 * 3600);
        let written = sim.write_count() - before;
        let status = sim.runtime.status_response(sim.epoch0 + sim.t_ms / 1000);
        let problem = status.monitors[0].problem.as_ref().map(|p| p.code);
        for (_, key, _) in &sim.displays {
            bench::detach(key);
        }
        (written, problem)
    };
    let (stale, problem) = run(|display| {
        display.value = 30;
        display.glitches = vec![(u64::MAX, 30)];
    });
    let (mute, _) = run(|display| display.mute = true);
    assert_eq!(problem, Some(crate::ipc::ProblemCode::ReadbackStale));
    assert!(stale <= mute + 2, "stale {stale}, write-only {mute}");
}
