//! A second simulator check, written apart from `random.rs` with invariants of
//! its own. `SECOND_FROM`, `SECOND_TO`, `SECOND_STEPS` widen the run.

use super::*;

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

#[derive(Default)]
struct World {
    idle: bool,
    dimmed: Vec<(&'static str, u8)>,
    locked: bool,
    screens_off: bool,
    inactive: bool,
    lid: bool,
    powered_off: bool,
    unplugged: bool,
    person: Vec<(&'static str, u8)>,
    cycled_while_taken: bool,
}

impl World {
    fn sync_dark(&self, sim: &Sim) {
        for id in [DESK, PANEL] {
            let dark = self.screens_off || self.inactive || (id == PANEL && self.lid);
            sim.on(id, |d| d.dark = dark);
        }
    }
    fn taken(&self) -> bool {
        self.locked || self.screens_off || self.inactive
    }
}

fn reason(sim: &Sim, id: &str) -> Option<String> {
    let status = sim.runtime.status_response(sim.epoch0 + sim.t_ms / 1000);
    let m = status.monitors.iter().find(|m| m.logical_id == id)?;
    if let Some(hold) = &m.external_hold {
        return Some(format!("hold {hold:?}"));
    }
    if m.contested {
        return Some("contested".into());
    }
    if let Some(problem) = &m.problem {
        return Some(format!("problem {problem:?}"));
    }
    if m.backoff_until_epoch_s
        .is_some_and(|until| until > status.now_epoch_s)
    {
        return Some("backoff".into());
    }
    if m.override_percent.is_some() || status.global_override_percent.is_some() || status.suspended
    {
        return Some("override".into());
    }
    None
}

// One event loop with its invariants, read from top to bottom.
#[allow(clippy::too_many_lines, clippy::nonminimal_bool)]
fn sequence(seed: u64, steps: u32, failures: &mut Vec<String>) {
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut sim = Sim::new(&[DESK, PANEL]);
    let mut w = World::default();
    let mut trace: Vec<String> = Vec::new();
    let mut bad: Vec<String> = Vec::new();

    for _ in 0..steps {
        let kind = rng.below(14);
        let id = if rng.below(2) == 0 { DESK } else { PANEL };
        let before: Vec<usize> = [DESK, PANEL].iter().map(|i| sim.writes_of(i)).collect();
        let mut power_event = false;
        let what = match kind {
            0 if !w.idle => {
                w.idle = true;
                sim.user_idle = true;
                sim.observe();
                if rng.below(2) == 0 {
                    sim.run(5);
                    for i in [DESK, PANEL] {
                        let v = sim.value(i);
                        if v > 10 {
                            w.dimmed.push((i, v));
                            sim.on(i, |d| d.set(10));
                        }
                    }
                }
                "idle"
            }
            0 | 1 if w.idle => {
                for (i, v) in std::mem::take(&mut w.dimmed) {
                    sim.on(i, |d| d.set(v));
                }
                w.idle = false;
                sim.active();
                "active"
            }
            2 => {
                w.locked = !w.locked;
                sim.session(Change::Locked(w.locked));
                if w.locked {
                    "lock"
                } else {
                    "unlock"
                }
            }
            3 => {
                w.screens_off = !w.screens_off;
                w.sync_dark(&sim);
                sim.session(Change::Screens(!w.screens_off));
                if w.screens_off {
                    "screens off"
                } else {
                    "screens on"
                }
            }
            4 => {
                sim.each(|d| d.dark = true);
                sim.suspend();
                let seconds = 5 + rng.below(20_000);
                for i in [DESK, PANEL] {
                    if rng.below(4) == 0 {
                        sim.on(i, |d| d.set(50));
                    }
                }
                w.sync_dark(&sim);
                sim.resume(seconds);
                power_event = true;
                "sleep+resume"
            }
            5 => {
                w.lid = !w.lid;
                w.sync_dark(&sim);
                sim.session(Change::Lid(w.lid));
                if w.lid {
                    "lid close"
                } else {
                    "lid open"
                }
            }
            6 if !w.powered_off => {
                w.powered_off = true;
                sim.on(DESK, |d| d.silent = true);
                "desk power off"
            }
            6 => {
                w.powered_off = false;
                let factory = [0, 50, 100][rng.below(3) as usize];
                sim.on(DESK, |d| {
                    d.silent = false;
                    d.value = factory;
                });
                w.person.retain(|(i, _)| *i != DESK);
                power_event = true;
                "desk power on factory"
            }
            7 if !w.unplugged => {
                w.unplugged = true;
                sim.on(DESK, |d| d.plugged = false);
                sim.hotplug();
                "unplug"
            }
            7 => {
                w.unplugged = false;
                let factory = [30, 50, 100][rng.below(3) as usize];
                sim.on(DESK, |d| {
                    d.plugged = true;
                    d.value = factory;
                });
                sim.hotplug();
                w.person.retain(|(i, _)| *i != DESK);
                power_event = true;
                "replug"
            }
            8 | 9
                if !w.idle
                    && !w.taken()
                    && !(id == PANEL && w.lid)
                    && !(id == DESK && (w.powered_off || w.unplugged)) =>
            {
                let v = 25 + rng.below(20) as u8;
                sim.on(id, |d| d.set(v));
                w.person.retain(|(i, _)| *i != id);
                w.person.push((id, v));
                "person changes"
            }
            10 => {
                let by = 30 + rng.below(3000);
                if rng.below(2) == 0 {
                    sim.jump_clock(by);
                    "clock forward"
                } else {
                    sim.epoch0 -= by;
                    "clock back"
                }
            }
            11 => {
                w.inactive = !w.inactive;
                w.sync_dark(&sim);
                sim.session(Change::Active(!w.inactive));
                if w.inactive {
                    "user switch away"
                } else {
                    "user switch back"
                }
            }
            12 if rng.below(3) == 0 => {
                sim.restart();
                // A restarted daemon reads the seat again before anything.
                sim.observe();
                power_event = false;
                "restart"
            }
            13 => {
                // two events in the same instant
                w.locked = !w.locked;
                w.screens_off = !w.screens_off;
                w.sync_dark(&sim);
                sim.seat.locked = w.locked;
                sim.seat.screens_off = w.screens_off;
                sim.observe();
                sim.hotplug();
                "lock+screens+hotplug"
            }
            _ => "wait",
        };
        let seconds = if rng.below(10) == 0 {
            600 + rng.below(1200)
        } else {
            1 + rng.below(90)
        };
        sim.run(seconds);
        trace.push(format!(
            "{what}({id}) +{seconds}s -> desk {} panel {}",
            sim.value(DESK),
            sim.value(PANEL)
        ));
        // A monitor power-cycled behind the lock is restored by design.
        w.cycled_while_taken = w.taken() && (w.cycled_while_taken || power_event);
        for (n, i) in [DESK, PANEL].iter().enumerate() {
            let mut new = Vec::new();
            sim.on(i, |d| new = d.writes[before[n]..].to_vec());
            for (at, pct, dark, was) in new {
                if dark {
                    bad.push(format!("DARK write {i} {pct} at {at}"));
                }
                if pct < NIGHT {
                    bad.push(format!("LOW write {i} {pct} at {at}"));
                }
                if w.taken() && !w.cycled_while_taken && kind != 4 && kind != 13 {
                    bad.push(format!(
                        "TAKEN write {i} {pct} (showed {was}) at {at} [{what}]"
                    ));
                }
                let deaf = *i == DESK && (w.powered_off || w.unplugged);
                if w.idle && was == 10 && !power_event && !w.cycled_while_taken && !deaf {
                    bad.push(format!("DIM fight {i} {pct} over dim at {at} [{what}]"));
                }
            }
        }
        if !bad.is_empty() {
            break;
        }
    }

    // Everything quiet and normal again.
    if bad.is_empty() {
        for (i, v) in std::mem::take(&mut w.dimmed) {
            sim.on(i, |d| d.set(v));
        }
        let was_unplugged = w.unplugged;
        sim.on(DESK, |d| {
            d.silent = false;
            d.plugged = true;
        });
        w = World {
            person: w.person,
            ..World::default()
        };
        w.sync_dark(&sim);
        sim.seat = Session::default();
        sim.user_idle = false;
        sim.observe();
        if was_unplugged {
            sim.hotplug();
        }
        sim.run(60);
        let off = |sim: &mut Sim| -> Vec<String> {
            let target = sim.target();
            [DESK, PANEL]
                .iter()
                .filter_map(|i| {
                    let v = sim.value(i);
                    let person = w.person.iter().any(|(p, x)| p == i && x.abs_diff(v) <= 3);
                    (v.abs_diff(target) > 1 && !person && reason(sim, i).is_none())
                        .then(|| format!("{i}={v} target {target}, no reason in status"))
                })
                .collect()
        };
        let at60 = off(&mut sim);
        if !at60.is_empty() {
            let mut extra = 0;
            let mut still = at60.clone();
            for more in [60, 240, 600] {
                sim.run(more);
                extra += more;
                still = off(&mut sim);
                if still.is_empty() {
                    break;
                }
            }
            bad.push(format!("UNSETTLED {at60:?}; after +{extra}s {still:?}"));
        }
    }
    if !bad.is_empty() {
        let tail = if std::env::var_os("SECOND_FULL").is_some() {
            0
        } else {
            trace.len().saturating_sub(8)
        };
        failures.push(format!(
            "seed {seed} step {}: {:?}\n    {}",
            trace.len(),
            &bad[..bad.len().min(3)],
            trace[tail..].join("\n    ")
        ));
    }
    for (_, key, _) in &sim.displays {
        bench::detach(key);
    }
}

#[test]
fn random_events_end_right_or_explained() {
    let from: u64 = std::env::var("SECOND_FROM")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let to: u64 = std::env::var("SECOND_TO")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(20);
    let steps: u32 = std::env::var("SECOND_STEPS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(25);
    let mut failures = Vec::new();
    for seed in from..to {
        sequence(seed, steps, &mut failures);
    }
    assert!(
        failures.is_empty(),
        "{} of {} sequences:\n{}",
        failures.len(),
        to - from,
        failures.join("\n")
    );
}

/// Two displays answer the desk's selector: nothing is written, so status must say why.
#[test]
fn an_ambiguous_monitor_gives_a_reason_in_status() {
    let mut sim = Sim::new(&[DESK]);
    let mut snapshot = sim.runtime.last_capabilities.clone().expect("topology");
    let mut twin = snapshot.ddc_present[0].clone();
    twin.occurrence_id = "twin".into();
    snapshot.ddc_present.push(twin);
    sim.runtime.apply_published_snapshot(snapshot);
    sim.on(DESK, |d| d.value = 90);
    sim.run(300);
    let status = sim.runtime.status_response(sim.epoch0 + sim.t_ms / 1000);
    let desk = &status.monitors[0];
    assert!(
        desk.problem.is_some() || status.display_problem.is_some(),
        "value {} is never corrected; status: state {:?} drivable {:?} topology {:?}",
        sim.value(DESK),
        desk.state,
        desk.drivable,
        desk.topology
    );
    for (_, key, _) in &sim.displays {
        bench::detach(key);
    }
}

/// A DRM event while the desktop has dimmed an idle user's screens must not undim them.
#[test]
fn a_hotplug_event_does_not_undim_an_idle_screen() {
    for (name, event) in [("hotplug", 0), ("hotplug+screens cycle", 1)] {
        let mut sim = Sim::new(&[DESK, PANEL]);
        sim.idle();
        sim.run(5);
        sim.each(|d| d.set(10));
        sim.run(120);
        let before = sim.write_count();
        if event == 1 {
            sim.session(Change::Screens(false));
            sim.session(Change::Screens(true));
        }
        sim.hotplug();
        sim.run(90);
        assert_eq!(
            (
                sim.value(DESK),
                sim.value(PANEL),
                sim.write_count() - before
            ),
            (10, 10, 0),
            "{name}"
        );
        for (_, key, _) in &sim.displays {
            bench::detach(key);
        }
    }
}

/// A value a person set on the monitor stays through ordinary events.
#[test]
fn a_persons_value_stays_through_ordinary_events() {
    type Event = fn(&mut Sim);
    let events: [(&str, Event); 8] = [
        ("nothing", |_| {}),
        ("lock/unlock", |s| {
            s.session(Change::Locked(true));
            s.run(120);
            s.session(Change::Locked(false));
        }),
        ("screens off/on", |s| {
            s.session(Change::Screens(false));
            s.run(120);
            s.session(Change::Screens(true));
        }),
        ("idle dim/return", |s| {
            s.idle();
            s.run(5);
            let before = s.value(DESK);
            s.on(DESK, |d| d.set(10));
            s.run(300);
            s.on(DESK, |d| d.set(before));
            s.active();
        }),
        ("hotplug", |s| s.hotplug()),
        ("clock +2h", |s| s.jump_clock(7200)),
        ("restart", |s| s.restart()),
        ("sleep/resume", |s| {
            s.suspend();
            s.resume(120);
        }),
    ];
    let mut lost = Vec::new();
    for (name, event) in events {
        for set in [35_u8, 80] {
            let mut sim = Sim::new(&[DESK]);
            sim.on(DESK, |d| d.set(set));
            sim.run(120);
            assert_eq!(sim.value(DESK), set, "{name}: not held to begin with");
            event(&mut sim);
            sim.run(120);
            if sim.value(DESK) != set {
                lost.push(format!("{name}: {set} became {}", sim.value(DESK)));
            }
            for (_, key, _) in &sim.displays {
                bench::detach(key);
            }
        }
    }
    assert!(lost.is_empty(), "{lost:?}");
}

/// What an ambiguous display really gets: ticks, explicit requests, wake probes.
#[test]
fn nothing_is_written_to_an_ambiguous_monitor() {
    for unverified in [false, true] {
        let mut sim = Sim::new(&[DESK]);
        sim.on(DESK, |d| d.unverified = unverified);
        let mut snapshot = sim.runtime.last_capabilities.clone().expect("topology");
        let mut twin = snapshot.ddc_present[0].clone();
        twin.occurrence_id = "twin".into();
        snapshot.ddc_present.push(twin);
        sim.runtime.apply_published_snapshot(snapshot);
        let before = sim.writes_of(DESK);
        sim.ipc(Request::SetOverride {
            monitor_id: Some(DESK.into()),
            percent: 30,
            minutes: None,
        });
        sim.run(120);
        assert_eq!(
            sim.writes_of(DESK) - before,
            0,
            "quick read unavailable: {unverified}"
        );
        for (_, key, _) in &sim.displays {
            bench::detach(key);
        }
    }
}
