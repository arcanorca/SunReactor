//! KDE beside the hardware: the daemon's own probe against a mock monitor on
//! DDC/CI and a mock `KWin` that writes its stored value to the same monitor.

use super::*;
use crate::backends::ddc::use_drm_root_for_test;
use crate::backends::desktop::testkit::{
    external, hardware, listening, output, Hardware, Kde, Machine, PrivateBus, Runner,
};
use crate::runtime::topology::ReconcileAction;
use chrono::DateTime;

const MONITORS: [(&str, &str, u8); 2] = [
    ("Mi Monitor", "card1-DP-3", 5),
    ("LEN P24h-20", "card1-DP-1", 4),
];

struct Scene {
    runtime: DaemonRuntime,
    runner: Runner,
    kde: Kde,
    monitors: Vec<Hardware>,
    now: DateTime<Utc>,
    _machine: Machine,
    _state: tempfile::TempDir,
    _bus: PrivateBus,
}

impl Drop for Scene {
    fn drop(&mut self) {
        use_drm_root_for_test(None);
    }
}

/// `count` monitors the daemon has just set to 40 % and told KDE about. The
/// policy target stays 40 % whatever the sun does.
fn scene(count: usize) -> Option<Scene> {
    let bus = PrivateBus::start()?;
    let machine = Machine::new();
    let mut config = test_config_report();
    config.config.monitors = Vec::new();
    let mut displays = Vec::new();
    let mut outputs = Vec::new();
    let mut monitors = Vec::new();
    for (index, (model, connector, i2c)) in MONITORS.into_iter().take(count).enumerate() {
        machine.connect(connector, model, i2c);
        let mut monitor = external(model, connector);
        monitor.min_pct = 40;
        monitor.max_pct = 40;
        config.config.monitors.push(monitor);
        displays.push((["display1", "display2"][index], model, false));
        outputs.push(output(connector.trim_start_matches("card1-"), true));
        monitors.push(hardware(40));
    }
    use_drm_root_for_test(Some(&machine.drm()));
    let kde = Kde::with(&bus, &displays, &monitors, false);
    let mut runner = Runner::new(machine.link(&bus.address, &bus.address), &outputs.join(","));
    for (monitor, (_, _, i2c)) in monitors.iter().zip(MONITORS) {
        runner.buses.insert(i2c.to_string(), Arc::clone(monitor));
    }
    let state = tempfile::tempdir().unwrap();
    let mut runtime = DaemonRuntime::bootstrap_with_paths(
        config,
        state.path().join("state.json"),
        state.path().join("control.sock"),
    )
    .unwrap();
    // Start-up's recovery window corrects every deviation; these scenes are
    // about an ordinary afternoon.
    runtime.recovery_until_epoch_s = None;
    let now = Utc::now();
    for (model, ..) in MONITORS.into_iter().take(count) {
        let written_at = u64::try_from(now.timestamp()).unwrap() - 60;
        runtime.state.record_apply_success(model, 40, written_at);
    }
    let mut scene = Scene {
        runtime,
        runner,
        kde,
        monitors,
        now,
        _machine: machine,
        _state: state,
        _bus: bus,
    };
    scene.follow();
    assert_eq!(scene.kde.take_writes().len(), count);
    Some(scene)
}

impl Scene {
    fn follow(&mut self) {
        let link = Arc::clone(&self.runner.link);
        self.runtime.follow_desktop_with(&link, &self.runner);
    }

    /// One wake probe as the loop runs it, twenty seconds after the last.
    fn probe(&mut self) -> ProbeOutcome {
        self.now += chrono::Duration::seconds(20);
        let outcome = self.runtime.run_wake_probe(self.now, &self.runner);
        self.follow();
        outcome
    }

    fn monitor(&self) -> std::sync::MutexGuard<'_, crate::backends::desktop::testkit::Panel> {
        self.monitors[0].lock().unwrap()
    }

    /// Writes to the first monitor by SunReactor and by `KWin`.
    fn writes(&self) -> (u32, u32) {
        let monitor = self.monitor();
        (monitor.writes, monitor.desktop_writes)
    }

    /// The first monitor stops answering, long enough to count as gone, and
    /// comes back.
    fn sleep_and_wake(&mut self, at_percent: u8) {
        self.monitor().asleep = true;
        for _ in 0..4 {
            self.probe();
        }
        assert!(self.runtime.unreachable_monitors.contains("Mi Monitor"));
        let mut monitor = self.monitor();
        monitor.asleep = false;
        monitor.percent = at_percent;
    }

    fn held(&self) -> Option<u8> {
        self.runtime
            .external_holds
            .get("Mi Monitor")
            .map(|hold| hold.observed_percent)
    }
}

#[test]
fn a_wake_at_zero_is_repaired_although_kde_holds_the_target() {
    let Some(mut scene) = scene(1) else { return };
    scene.sleep_and_wake(0);
    assert_eq!(
        scene.kde.stored("display1"),
        4000,
        "KDE has nothing to redo"
    );

    scene.probe();

    assert_eq!(scene.monitor().percent, 40);
    assert_eq!(scene.monitor().writes, 1);
    assert_eq!(scene.held(), None);
}

#[test]
fn a_wake_at_15_with_the_first_write_ignored_is_repaired() {
    let Some(mut scene) = scene(1) else { return };
    scene.sleep_and_wake(15);
    scene.monitor().ignores = 1;

    scene.probe();
    assert_eq!(scene.monitor().percent, 15);
    scene.probe();

    assert_eq!(scene.monitor().percent, 40);
    assert_eq!(scene.monitor().writes, 2);
    assert_eq!(scene.held(), None);
}

#[test]
fn a_sleeping_monitor_is_unreachable_although_kde_answers() {
    let Some(mut scene) = scene(1) else { return };
    scene.monitor().asleep = true;

    for _ in 0..4 {
        let outcome = scene.probe();
        assert_eq!((outcome.answered, outcome.unreachable), (0, 1));
    }

    assert!(scene.runtime.unreachable_monitors.contains("Mi Monitor"));
    assert_eq!(scene.monitor().writes, 0);
    assert!(scene.kde.take_writes().is_empty());
}

#[test]
fn a_change_on_the_monitors_buttons_is_seen_and_held() {
    let Some(mut scene) = scene(1) else { return };
    scene.monitor().percent = 70;

    scene.probe();
    scene.probe();

    assert_eq!(scene.held(), Some(70));
    assert_eq!(scene.monitor().percent, 70);
    // KDE is told the held value, which costs the monitor nothing.
    assert_eq!(scene.writes(), (0, 0));
    assert_eq!(scene.kde.stored("display1"), 7000);
}

#[test]
fn a_wake_during_a_hold_keeps_the_users_choice() {
    let Some(mut scene) = scene(1) else { return };
    scene.monitor().percent = 70;
    scene.probe();
    scene.probe();
    assert_eq!(scene.held(), Some(70));

    // The monitor wakes with a value of its own and KWin restores what it holds.
    scene.sleep_and_wake(100);
    scene.kde.restore("display1");
    scene.probe();
    scene.probe();

    assert_eq!(scene.monitor().percent, 70);
    assert_eq!(scene.held(), Some(70));
    assert_eq!(scene.monitor().writes, 0);
}

#[test]
fn a_hold_that_moves_on_is_told_again() {
    let Some(mut scene) = scene(1) else { return };
    listening(&scene.runner.link, &scene.kde);
    scene.follow();
    scene.kde.slide("display1", 7000);
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while scene.held().is_none() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
        scene.follow();
    }
    assert!(scene.kde.take_writes().is_empty(), "KDE's own value");

    // The buttons now: KDE has to hear of it.
    scene.monitor().percent = 25;
    scene.probe();
    scene.probe();

    assert_eq!(scene.held(), Some(25));
    assert_eq!(scene.kde.stored("display1"), 2500);
}

#[test]
fn a_restore_with_the_screens_off_is_not_a_users_change() {
    let Some(mut scene) = scene(1) else { return };
    listening(&scene.runner.link, &scene.kde);
    scene.follow();
    scene.runtime.session.screens_off = true;

    scene.kde.slide("display1", 7000);
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(20));
        scene.follow();
    }

    assert_eq!(scene.held(), None);
    assert!(scene.kde.take_writes().is_empty());
}

#[test]
fn a_change_on_kdes_slider_is_held_at_once() {
    let Some(mut scene) = scene(1) else { return };
    listening(&scene.runner.link, &scene.kde);
    scene.follow();

    scene.kde.slide("display1", 7000);
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while scene.held().is_none() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
        scene.follow();
    }
    assert_eq!(scene.held(), Some(70));
    scene.probe();

    assert_eq!(scene.monitor().percent, 70);
    assert_eq!(scene.monitor().writes, 0);
    assert_eq!(scene.kde.stored("display1"), 7000);
    assert!(scene.kde.take_writes().is_empty());
}

#[test]
fn the_daemon_and_kwin_do_not_oscillate() {
    let Some(mut scene) = scene(1) else { return };
    // KDE kept a value from before SunReactor's first write and restores it.
    scene.kde.set_stored("display1", 9000);
    scene.sleep_and_wake(40);
    scene.kde.restore("display1");
    assert_eq!(scene.monitor().percent, 90);
    scene.probe();
    assert_eq!(scene.monitor().percent, 40);
    assert_eq!(scene.kde.stored("display1"), 4000);

    let written = scene.writes();
    for _ in 0..5 {
        scene.kde.restore("display1");
        scene.probe();
    }
    assert_eq!(scene.writes(), written);
    assert_eq!(scene.monitor().percent, 40);
    assert_eq!(scene.held(), None);
}

/// Ten fade steps on two monitors with a slow `kscreen-doctor`: the steps ask
/// the desktop nothing, and it is told once when the fade is over.
#[test]
fn a_fade_asks_the_desktop_nothing_until_it_ends() {
    let Some(mut scene) = scene(2) else { return };
    scene.runner.kscreen_delay = Duration::from_millis(130);
    scene.runner.took("env");
    for (model, ..) in MONITORS {
        assert!(scene.runtime.fade_engine.maybe_enqueue(model, 40, 80));
    }
    let present = [ReconcileAction::Present, ReconcileAction::Present];

    let (mut steps, mut slowest) = (0, Duration::ZERO);
    while scene.runtime.fade_engine.is_fading() {
        let started = std::time::Instant::now();
        let now = scene.now;
        for step in scene
            .runtime
            .fade_engine
            .process_tick_steps(u64::try_from(now.timestamp()).unwrap())
        {
            scene
                .runtime
                .apply_fade_step(&step, now, &scene.runner, &present);
        }
        if scene.runtime.fade_engine.is_fading() {
            scene.follow();
            assert_eq!(scene.runner.took("env"), 0);
            assert!(scene.kde.take_writes().is_empty());
        }
        slowest = slowest.max(started.elapsed());
        steps += 1;
    }
    let started = std::time::Instant::now();
    scene.follow();
    let telling = started.elapsed();

    println!("{steps} steps, slowest {slowest:?}, telling KDE afterwards {telling:?}");
    assert_eq!(steps, 10);
    assert_eq!(scene.runner.took("env"), 1, "one kscreen-doctor for both");
    let told: Vec<_> = scene
        .kde
        .take_writes()
        .into_iter()
        .map(|write| write.1)
        .collect();
    assert_eq!(told, [8000, 8000]);
    // The IPC client waits 15 s for an answer.
    assert!(telling < Duration::from_secs(5));
}

#[test]
fn a_hold_still_proving_itself_is_not_told_to_kde() {
    let Some(mut scene) = scene(1) else { return };
    let hour_ago = std::time::Instant::now().checked_sub(Duration::from_hours(1));
    scene.runtime.seat_known_since = Some(hour_ago.expect("uptime"));
    let seat = crate::runtime::presence::Session::default();
    scene
        .runtime
        .observe_presence(seat, true, scene.now, &scene.runner);
    scene.monitor().percent = 25;
    scene
        .runtime
        .observe_presence(seat, false, scene.now, &scene.runner);
    assert_eq!(scene.held(), Some(25));

    scene.follow();

    assert!(scene.kde.take_writes().is_empty());
    assert_eq!(scene.kde.stored("display1"), 4000);
}

/// What the loop calls, with the daemon's own link. No monitor is configured,
/// so nothing is run or written.
#[test]
fn following_the_desktop_drops_a_hold_it_no_longer_has() {
    use crate::backends::desktop::use_link_for_test;
    let machine = Machine::new();
    let nowhere = "unix:path=/nonexistent/sunreactor-test";
    use_link_for_test(Some(Box::leak(Box::new(machine.link(nowhere, nowhere)))));
    let mut config = test_config_report();
    config.config.monitors = Vec::new();
    let state = tempfile::tempdir().unwrap();
    let mut runtime = DaemonRuntime::bootstrap_with_paths(
        config,
        state.path().join("state.json"),
        state.path().join("control.sock"),
    )
    .unwrap();
    runtime.desktop_holds.insert(String::from("gone"), 30);

    runtime.follow_desktop();

    use_link_for_test(None);
    assert!(runtime.desktop_holds.is_empty());
}
