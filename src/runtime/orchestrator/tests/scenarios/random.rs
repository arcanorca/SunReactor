//! Seeded random runs of the simulator: whatever happens in whatever order,
//! five things must hold.
//!
//! 1. After calm the monitor shows the target, or a value a person chose.
//! 2. No hold without a person.
//! 3. No write to a dark or disconnected display.
//! 4. At most [`WRITES_PER_HOUR`] writes per monitor per hour. A fade counts
//!    as one, as it does for the daemon's own write budget.
//! 5. After a wake and calm nothing stays dimmed, even when the wake arrived
//!    while a hardware call held the loop.
//!
//! A failing seed is shrunk to the shortest list of events that still fails.
//! `SUNREACTOR_SIM_SEEDS=5000 cargo test random_runs` runs longer.

use super::*;
use crate::ipc::{Request, Response};
use crate::runtime::front_desk::answer_for_the_loop;

const FIXED_SEEDS: u64 = 60;
const EVENTS: usize = 30;
const WRITES_PER_HOUR: usize = 90;
/// Time without anything happening before rule 1 is judged: longer than the
/// write budget's ten-minute window, which may park a fade's last value.
const CALM_S: u64 = 900;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Event {
    /// Input stops; the desktop may dim the hardware itself, and SunReactor's
    /// own watcher may ask for its idle dim.
    Idle {
        desktop_dims: bool,
        own_dim: bool,
    },
    /// A hardware call hangs: the loop does not come round, and the front desk
    /// takes what the watcher sends meanwhile.
    Hang {
        seconds: u64,
        user: Meanwhile,
    },
    Return,
    Lock {
        dims: bool,
    },
    Blank {
        silent: bool,
    },
    Lid,
    Sleep {
        seconds: u64,
        factory: Option<u8>,
    },
    Unplug {
        factory: u8,
    },
    Silence {
        seconds: u64,
    },
    /// The monitor's own buttons.
    Button {
        monitor: usize,
        percent: u8,
    },
    /// The desktop's brightness slider.
    Slider {
        monitor: usize,
        percent: u8,
    },
    Restart,
    /// Nothing happens while the sun moves.
    Wait {
        seconds: u64,
    },
}

/// What the person does while the loop hangs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Meanwhile {
    Nothing,
    Leaves,
    Returns,
    ReturnsAndLeaves,
}

/// splitmix64: small, seeded and the same everywhere.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }

    fn flip(&mut self) -> bool {
        self.below(2) == 0
    }

    /// Never 0, 50 or 100: those are what a monitor resets itself to.
    fn chosen(&mut self) -> u8 {
        loop {
            let percent = 5 + self.below(91) as u8;
            if percent != 50 {
                return percent;
            }
        }
    }

    fn factory(&mut self) -> u8 {
        [0, 50, 100][self.below(3) as usize]
    }

    fn event(&mut self) -> Event {
        match self.below(19) {
            0 | 1 => Event::Idle {
                desktop_dims: self.flip(),
                own_dim: self.flip(),
            },
            16..=18 => Event::Hang {
                seconds: 6 + self.below(300),
                user: [
                    Meanwhile::Nothing,
                    Meanwhile::Leaves,
                    Meanwhile::Returns,
                    Meanwhile::ReturnsAndLeaves,
                ][self.below(4) as usize],
            },
            2 | 3 => Event::Return,
            4 => Event::Lock { dims: self.flip() },
            5 => Event::Blank {
                silent: self.flip(),
            },
            6 => Event::Lid,
            7 => Event::Sleep {
                seconds: 60 + self.below(8 * 3600),
                factory: self.flip().then(|| self.factory()),
            },
            8 => Event::Unplug {
                factory: self.factory(),
            },
            9 => Event::Silence {
                seconds: 5 + self.below(900),
            },
            10 | 11 => Event::Button {
                monitor: self.below(2) as usize,
                percent: self.chosen(),
            },
            12 => Event::Slider {
                monitor: self.below(2) as usize,
                percent: self.chosen(),
            },
            13 => Event::Restart,
            _ => Event::Wait {
                seconds: {
                    let bound = if self.flip() { 60 } else { 3 * 3600 };
                    2 + self.below(bound)
                },
            },
        }
    }
}

const IDS: [&str; 2] = [DESK, PANEL];

/// The simulator plus what the world around the daemon remembers.
struct World {
    sim: Sim,
    /// What the desktop saved before dimming, to put back on input.
    saved: Vec<(&'static str, u8)>,
    lid_closed: bool,
    idle: bool,
    /// SunReactor's watcher asked for its dim and has not taken it back.
    own_dimmed: bool,
    /// The idle signal the front desk keeps for the loop.
    kept: Option<Request>,
    /// Every value a person chose, per monitor.
    chosen: Vec<(&'static str, u8)>,
    broken: Option<String>,
}

impl World {
    fn new() -> Self {
        Self {
            sim: Sim::new(&IDS),
            saved: Vec::new(),
            lid_closed: false,
            idle: false,
            own_dimmed: false,
            kept: None,
            chosen: Vec::new(),
            broken: None,
        }
    }

    /// The desktop dims what it can reach: the panel's backlight, and with a
    /// script of the user's also the external monitor.
    fn desktop_dim(&mut self) {
        for id in IDS {
            if self.saved.iter().any(|(saved, _)| *saved == id) || (id == PANEL && self.lid_closed)
            {
                continue;
            }
            let shows = self.sim.value(id);
            self.saved.push((id, shows));
            self.sim
                .on(id, |d| d.set((u16::from(shows) * 30 / 100) as u8));
        }
    }

    fn desktop_restore(&mut self) {
        for (id, percent) in std::mem::take(&mut self.saved) {
            self.sim.on(id, |d| d.set(percent));
        }
    }

    fn darken(&mut self, dark: bool, silent: bool) {
        for id in IDS {
            let shut = id == PANEL && self.lid_closed;
            self.sim.on(id, |d| {
                d.dark = dark || shut;
                d.silent = silent && id == DESK;
            });
        }
    }

    /// Input arrives, after whatever the absence was.
    fn come_back(&mut self) {
        if self.sim.seat.screens_off {
            self.darken(false, false);
            self.sim.session(Change::Screens(true));
        }
        if self.sim.seat.locked {
            self.sim.session(Change::Locked(false));
        }
        let was_idle = std::mem::replace(&mut self.idle, false);
        self.sim.active();
        if std::mem::take(&mut self.own_dimmed) {
            self.sim.ipc(Request::IdleWake);
        }
        if was_idle || !self.saved.is_empty() {
            self.sim.run(1);
            self.desktop_restore();
        }
        self.sim.run(2);
    }

    fn leave(&mut self, desktop_dims: bool, own_dim: bool) {
        self.idle = true;
        self.sim.idle();
        self.sim.run(120);
        if own_dim && !self.sim.seat.screens_off {
            self.own_dimmed = true;
            self.sim.ipc(Request::IdleDim);
        }
        if desktop_dims && !self.sim.seat.screens_off {
            self.desktop_dim();
        }
        self.sim.run(30);
    }

    /// An idle signal that reaches the front desk instead of the loop.
    fn knock(&mut self, request: Request) {
        let answer = answer_for_the_loop(request, None, &mut self.kept);
        assert!(!matches!(answer.response, Response::Error { .. }) || self.kept.is_none());
    }

    /// The loop is stuck in a hardware call for `seconds`.
    fn hang(&mut self, seconds: u64, user: Meanwhile) {
        self.sim.asleep = true;
        self.sim.run(seconds);
        let returns = matches!(user, Meanwhile::Returns | Meanwhile::ReturnsAndLeaves);
        if returns && self.idle {
            // Input: the desktop restores what it dimmed without the daemon.
            self.idle = false;
            self.sim.user_idle = false;
            if self.sim.seat.screens_off {
                self.darken(false, false);
                self.sim.seat.screens_off = false;
            }
            self.sim.seat.locked = false;
            self.desktop_restore();
            if std::mem::take(&mut self.own_dimmed) {
                self.knock(Request::IdleWake);
            }
            self.sim.run(2);
        }
        if matches!(user, Meanwhile::Leaves | Meanwhile::ReturnsAndLeaves)
            && !self.idle
            && !self.sim.seat.screens_off
        {
            self.idle = true;
            self.sim.user_idle = true;
            self.own_dimmed = true;
            self.knock(Request::IdleDim);
        }
        self.sim.asleep = false;
        // As the loop does when it comes round: the kept signal first.
        if let Some(signal) = self.kept.take() {
            self.sim.ipc(signal);
        }
        self.sim.run(10);
    }

    fn apply(&mut self, event: Event) {
        match event {
            Event::Hang { seconds, user } => self.hang(seconds, user),
            Event::Idle {
                desktop_dims,
                own_dim,
            } => {
                if !self.idle {
                    self.leave(desktop_dims, own_dim);
                }
            }
            Event::Return => self.come_back(),
            Event::Lock { dims } => {
                if !self.sim.seat.locked {
                    self.sim.session(Change::Locked(true));
                    self.sim.run(5);
                    if dims && !self.sim.seat.screens_off {
                        self.desktop_dim();
                    }
                    self.sim.run(60);
                }
            }
            Event::Blank { silent } => {
                self.idle = true;
                self.sim.idle();
                self.darken(true, silent);
                self.sim.session(Change::Screens(false));
                self.sim.run(600);
            }
            Event::Lid => {
                self.lid_closed = !self.lid_closed;
                let closed = self.lid_closed;
                self.sim.session(Change::Lid(closed));
                let off = self.sim.seat.screens_off;
                self.sim.on(PANEL, |d| d.dark = closed || off);
                self.sim.run(10);
            }
            Event::Sleep { seconds, factory } => self.sleep(seconds, factory),
            Event::Unplug { factory } => self.replug(factory),
            Event::Silence { seconds } => {
                self.sim.on(DESK, |d| d.silent = true);
                self.sim.run(seconds);
                let still = self.sim.seat.screens_off;
                self.sim.on(DESK, |d| d.silent = still && d.silent);
                self.sim.run(5);
            }
            Event::Button { monitor, percent } => {
                let id = IDS[monitor];
                // A laptop panel has no buttons of its own; its keys reach the
                // monitor the same way, with input.
                if id == PANEL {
                    self.come_back();
                    if self.lid_closed {
                        return;
                    }
                }
                if !self.sim.seat.screens_off {
                    self.chosen.push((id, percent));
                    self.sim.on(id, |d| d.set(percent));
                    self.sim.run(40);
                }
            }
            Event::Slider { monitor, percent } => {
                let id = IDS[monitor];
                self.come_back();
                if id == PANEL && self.lid_closed {
                    return;
                }
                self.chosen.push((id, percent));
                self.sim.on(id, |d| d.set(percent));
                self.sim
                    .runtime
                    .adopt_desktop_changes(vec![(id.to_owned(), percent)]);
                self.sim.run(20);
            }
            Event::Restart => {
                self.sim.restart();
                // The dim is not saved, and the old watcher is gone with it.
                self.own_dimmed = false;
                // The new watcher counts from its own start.
                let idle = self.idle;
                self.sim.user_idle = false;
                self.sim.run(31);
                self.sim.user_idle = idle;
                self.sim.run(10);
            }
            Event::Wait { seconds } => self.sim.run(seconds),
        }
    }

    fn sleep(&mut self, seconds: u64, factory: Option<u8>) {
        self.sim.suspend();
        self.darken(true, true);
        self.sim.run(1);
        if !self.sim.seat.screens_off {
            self.darken(false, false);
        }
        if let Some(percent) = factory {
            self.sim.on(DESK, |d| d.set(percent));
        }
        self.sim.resume(seconds);
        self.sim.run(20);
        self.come_back();
    }

    /// The external monitor is unplugged and comes back with `factory`.
    fn replug(&mut self, factory: u8) {
        self.sim.on(DESK, |d| {
            d.plugged = false;
            d.dark = true;
        });
        self.sim.hotplug();
        self.sim.run(120);
        let off = self.sim.seat.screens_off;
        self.sim.on(DESK, |d| {
            d.plugged = true;
            d.dark = off;
            d.set(factory);
        });
        self.sim.hotplug();
        self.saved.retain(|(id, _)| *id != DESK);
        self.sim.run(10);
    }

    /// Rule 2, after every event.
    fn check_holds(&mut self, event: Event) {
        // A hold found on return proves itself for a few seconds first.
        if self.sim.runtime.settling.is_some() {
            return;
        }
        for (logical_id, hold) in &self.sim.runtime.external_holds {
            let by_person = self.chosen.iter().any(|(id, percent)| {
                id == logical_id && percent.abs_diff(hold.observed_percent) <= 2
            });
            if !by_person && self.broken.is_none() {
                self.broken = Some(format!(
                    "rule 2: {logical_id} held at {} after {event:?}, chosen {:?}",
                    hold.observed_percent, self.chosen
                ));
            }
        }
    }

    /// Everything is put right and left alone, then rules 1, 3 and 4.
    fn judge(mut self) -> Option<String> {
        if self.lid_closed {
            self.apply(Event::Lid);
        }
        self.come_back();
        self.sim.run(CALM_S);
        if self.sim.runtime.state.desktop_idle_dimmed {
            self.broken
                .get_or_insert(String::from("rule 5: still dimmed after the wake"));
        }
        // At sunrise the target moves a few points within one tick.
        let (target, before) = (self.sim.target(), self.sim.target_before(70));
        let near = target.min(before).saturating_sub(2)..=target.max(before) + 2;
        for id in IDS {
            let shows = self.sim.value(id);
            let held = self
                .sim
                .runtime
                .external_holds
                .get(id)
                .is_some_and(|hold| hold.observed_percent.abs_diff(shows) <= 2);
            let chosen = self
                .chosen
                .iter()
                .any(|(of, percent)| *of == id && percent.abs_diff(shows) <= 2);
            if !near.contains(&shows) && !held && !chosen {
                self.broken
                    .get_or_insert(format!("rule 1: {id} shows {shows}, target {target}"));
            }
            let mut writes = Vec::new();
            self.sim.on(id, |d| writes = d.writes.clone());
            if let Some((at, percent, ..)) = writes.iter().find(|(_, _, dark, _)| *dark) {
                self.broken.get_or_insert(format!(
                    "rule 3: {id} written {percent} while dark at {}s",
                    at / 1000
                ));
            }
            // The steps of a fade land in one pass of the loop.
            writes.dedup_by_key(|(at, ..)| *at);
            let burst = writes
                .iter()
                .enumerate()
                .map(|(first, (from, ..))| {
                    writes[first..]
                        .iter()
                        .take_while(|(at, ..)| at - from < 3_600_000)
                        .count()
                })
                .max()
                .unwrap_or(0);
            if burst > WRITES_PER_HOUR {
                self.broken
                    .get_or_insert(format!("rule 4: {id} written {burst} times in an hour"));
            }
        }
        for (_, key, _) in &self.sim.displays {
            bench::detach(key);
        }
        TEST_EPOCH_S.with(|c| c.set(None));
        TEST_INSTANT.with(|c| c.set(None));
        self.broken
    }
}

fn run(events: &[Event]) -> Option<String> {
    let mut world = World::new();
    for &event in events {
        world.apply(event);
        world.check_holds(event);
    }
    world.judge()
}

/// Drops events while the run still breaks a rule.
fn shrink(mut events: Vec<Event>) -> (Vec<Event>, String) {
    let mut why = run(&events).expect("a failing run");
    let mut index = 0;
    while index < events.len() {
        let mut fewer = events.clone();
        fewer.remove(index);
        match run(&fewer) {
            Some(still) => {
                events = fewer;
                why = still;
            }
            None => index += 1,
        }
    }
    (events, why)
}

#[test]
fn random_runs() {
    // `3000`, or `1000..2000` to split a long run over processes.
    let asked = std::env::var("SUNREACTOR_SIM_SEEDS").unwrap_or_default();
    let (from, to) = asked.split_once("..").unwrap_or(("0", &asked));
    let from: u64 = from.parse().unwrap_or(0);
    let to = to.parse().unwrap_or(FIXED_SEEDS);
    for seed in from..to {
        let mut dice = Dice(seed);
        let events: Vec<Event> = (0..EVENTS).map(|_| dice.event()).collect();
        if run(&events).is_some() {
            let (events, why) = shrink(events);
            panic!("seed {seed}: {why}\n{events:#?}");
        }
    }
}

/// Sequences longer runs failed on, so that the normal suite keeps them.
#[test]
#[allow(clippy::too_many_lines)] // a table of sequences
fn found_by_longer_runs() {
    use Event::{
        Blank, Button, Hang, Idle, Lock, Restart, Return, Silence, Sleep, Slider, Unplug, Wait,
    };
    use Meanwhile::{Leaves, Returns};
    let dimmed_twice = Idle {
        desktop_dims: true,
        own_dim: true,
    };
    let runs: [&[Event]; 6] = [
        // A correction put off by the write budget was later held as a choice.
        &[
            dimmed_twice,
            Unplug { factory: 50 },
            Lock { dims: true },
            Slider {
                monitor: 1,
                percent: 25,
            },
            Hang {
                seconds: 252,
                user: Returns,
            },
        ],
        &[
            dimmed_twice,
            Slider {
                monitor: 0,
                percent: 23,
            },
            Sleep {
                seconds: 76,
                factory: Some(100),
            },
            Hang {
                seconds: 252,
                user: Returns,
            },
        ],
        // The desktop restored over a button press made while it was dimmed.
        &[
            dimmed_twice,
            Button {
                monitor: 0,
                percent: 32,
            },
            Return,
            Return,
            Wait { seconds: 5 },
        ],
        // The target restored by the desktop left the baseline at the dim.
        &[
            dimmed_twice,
            Blank { silent: true },
            Hang {
                seconds: 258,
                user: Returns,
            },
            Hang {
                seconds: 289,
                user: Leaves,
            },
        ],
        // A hold dropped as a restore left the baseline at the dim.
        &[
            Silence { seconds: 701 },
            Silence { seconds: 508 },
            dimmed_twice,
            Silence { seconds: 438 },
            Wait { seconds: 876 },
            Blank { silent: true },
            Slider {
                monitor: 0,
                percent: 65,
            },
            Unplug { factory: 0 },
            dimmed_twice,
            Button {
                monitor: 0,
                percent: 32,
            },
            Wait { seconds: 723 },
            Wait { seconds: 4512 },
            Return,
            Hang {
                seconds: 126,
                user: Returns,
            },
        ],
        // The write budget ran out in a fade, and the parked fade blinded the
        // probes while the desktop restored its value.
        &[
            dimmed_twice,
            Restart,
            Button {
                monitor: 0,
                percent: 86,
            },
            Button {
                monitor: 1,
                percent: 12,
            },
            Idle {
                desktop_dims: false,
                own_dim: false,
            },
            Button {
                monitor: 1,
                percent: 59,
            },
        ],
    ];
    for events in runs {
        assert_eq!(run(events), None, "{events:#?}");
    }
}
