//! The desktop link against mocks on a private bus.

use std::fs;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::testkit::{
    external, hardware, listening, logind, output, panel, systemd, Kde, Machine, PanelWrites,
    PrivateBus, Runner, NOWHERE, SHORT,
};
use super::{listen, lock, CallError, Mirror};
use crate::backends::route::{apply, explain};
use crate::backends::{BackendError, BackendWrite};
use crate::config::{ControlPath, MonitorConfig};

const MI: (&str, &str, bool) = ("display1", "Xiaomi Mi Monitor", false);

fn write(runner: &Runner, monitor: &MonitorConfig, percent: u8) -> BackendWrite {
    apply(runner, monitor, percent, SHORT, SHORT).expect("write")
}

/// Mirrors a write of `percent` made at `at`.
fn sync(runner: &Runner, monitor: &MonitorConfig, percent: u8, at: u64) -> Option<Mirror> {
    runner
        .link
        .sync(runner, std::slice::from_ref(monitor), |_| {
            Some((percent, at))
        });
    runner.link.mirror_of(&monitor.logical_id)
}

/// Two monitors with KDE allowed to drive both over DDC/CI.
fn two_monitors(bus: &PrivateBus) -> (Machine, Runner) {
    let machine = Machine::new();
    machine.connect("card1-DP-1", "LEN P24h-20", 4);
    machine.connect("card1-DP-3", "Mi Monitor", 5);
    let link = machine.link(&bus.address, &bus.address);
    let outputs = format!("{},{}", output("DP-1", true), output("DP-3", true));
    (machine, Runner::new(link, &outputs))
}

#[test]
fn kde_is_told_of_new_writes_whatever_the_list_order_and_names() {
    let Some(bus) = PrivateBus::start() else {
        return;
    };
    let (_machine, runner) = two_monitors(&bus);
    let monitor = external("Mi Monitor", "card1-DP-3");

    for (at, (first, second)) in [("display7", "display3"), ("display9", "display12")]
        .into_iter()
        .enumerate()
    {
        let at = at as u64 + 1;
        let kde = Kde::start(
            &bus,
            &[
                (first, "Xiaomi Corporation Mi Monitor", false),
                (second, "Lenovo Group Limited LEN P24h-20", false),
            ],
        );
        assert_eq!(sync(&runner, &monitor, 42, at), Some(Mirror::InStep));
        assert_eq!(
            kde.take_writes(),
            [(first.to_owned(), 4200, 1, String::from("sunreactor"))]
        );
        // The same write again is not news.
        sync(&runner, &monitor, 42, at);
        assert!(kde.take_writes().is_empty());
    }
}

#[test]
fn reading_and_writing_never_go_through_the_desktop() {
    let Some(bus) = PrivateBus::start() else {
        return;
    };
    let (_machine, runner) = two_monitors(&bus);
    let kde = Kde::start(&bus, &[MI]);
    let monitor = external("Mi Monitor", "card1-DP-3");

    write(&runner, &monitor, 42);
    // setvcp, plus a getvcp when the monitor's maximum is not known yet.
    assert!(runner.took("ddcutil") >= 1);
    assert_eq!(runner.link.path_of("Mi Monitor").unwrap().path, "ddcutil");
    assert!(kde.take_writes().is_empty());
}

#[test]
fn software_dimming_is_never_selected() {
    let Some(bus) = PrivateBus::start() else {
        return;
    };
    let (_machine, runner) = two_monitors(&bus);
    let kde = Kde::start(&bus, &[MI]);
    let monitor = external("Mi Monitor", "card1-DP-3");
    let disallowed = output("DP-3", false);
    let hdr = r#"{"name":"DP-3","enabled":true,"brightness":1,"ddcCiAllowed":true,"hdr":true}"#;
    let old_plasma = r#"{"name":"DP-3","enabled":true}"#;

    for (at, (json, reason)) in [
        (disallowed.as_str(), "DDC/CI"),
        (hdr, "HDR"),
        (old_plasma, "no brightness control"),
    ]
    .into_iter()
    .enumerate()
    {
        *lock(&runner.outputs) = json.to_owned();
        let mirror = sync(&runner, &monitor, 42, at as u64 + 1);
        assert!(
            matches!(&mirror, Some(Mirror::PictureOnly(why)) if why.contains(reason)),
            "{reason}: {mirror:?}"
        );
        assert!(kde.take_writes().is_empty(), "{reason}");
    }
}

#[test]
fn identical_monitors_are_never_guessed() {
    let Some(bus) = PrivateBus::start() else {
        return;
    };
    let machine = Machine::new();
    machine.connect("card1-DP-1", "Mi Monitor", 4);
    machine.connect("card1-DP-3", "Mi Monitor", 5);
    let kde = Kde::start(&bus, &[MI, ("display2", "Xiaomi Mi Monitor", false)]);
    let outputs = format!("{},{}", output("DP-1", true), output("DP-3", true));
    let runner = Runner::new(machine.link(&bus.address, &bus.address), &outputs);

    for (at, connector) in [(1, "card1-DP-1"), (2, "card1-DP-3")] {
        let mirror = sync(&runner, &external("Mi Monitor", connector), 42, at);
        assert!(
            matches!(&mirror, Some(Mirror::Ambiguous(why)) if why.contains("several")),
            "{mirror:?}"
        );
    }
    assert!(kde.take_writes().is_empty());
}

#[test]
fn hotplug_and_a_restarted_service_are_picked_up() {
    let Some(bus) = PrivateBus::start() else {
        return;
    };
    let (_machine, runner) = two_monitors(&bus);
    let monitor = external("Mi Monitor", "card1-DP-3");

    // Not there yet (started before the desktop).
    assert_eq!(sync(&runner, &monitor, 10, 1), None);

    let kde = Kde::start(&bus, &[MI]);
    assert_eq!(sync(&runner, &monitor, 20, 2), Some(Mirror::InStep));
    drop(kde);

    // Unplugged from KDE's list.
    let kde = Kde::start(&bus, &[]);
    assert!(matches!(
        sync(&runner, &monitor, 30, 3),
        Some(Mirror::Ambiguous(_))
    ));
    drop(kde);

    let kde = Kde::start(&bus, &[MI]);
    assert_eq!(sync(&runner, &monitor, 40, 4), Some(Mirror::InStep));
    assert_eq!(kde.take_writes().len(), 1);
}

#[test]
fn a_hung_service_costs_one_deadline_and_is_left_alone() {
    let Some(bus) = PrivateBus::start() else {
        return;
    };
    let (_machine, runner) = two_monitors(&bus);
    let _kde = Kde::with(&bus, &[MI], &[], true);
    let monitor = external("Mi Monitor", "card1-DP-3");

    let started = Instant::now();
    assert_eq!(sync(&runner, &monitor, 42, 1), None);
    assert!(started.elapsed() < Duration::from_secs(8));

    let started = Instant::now();
    sync(&runner, &monitor, 43, 2);
    assert!(started.elapsed() < SHORT, "asked again");
}

#[test]
fn no_session_bus_is_quiet() {
    let machine = Machine::new();
    machine.connect("card1-DP-3", "Mi Monitor", 5);
    let runner = Runner::new(machine.link(NOWHERE, NOWHERE), &output("DP-3", true));
    let monitor = external("Mi Monitor", "card1-DP-3");

    assert_eq!(sync(&runner, &monitor, 42, 1), None);
    assert_eq!(runner.took("env"), 0);
}

#[test]
fn a_daemon_started_before_the_desktop_finds_wayland_through_systemd() {
    let Some(bus) = PrivateBus::start() else {
        return;
    };
    let (_machine, mut runner) = two_monitors(&bus);
    Arc::get_mut(&mut runner.link).unwrap().wayland_display = None;
    let _kde = Kde::start(&bus, &[MI]);
    let monitor = external("Mi Monitor", "card1-DP-3");

    assert!(matches!(
        sync(&runner, &monitor, 42, 1),
        Some(Mirror::Failed(_))
    ));
    assert_eq!(
        runner.took("env"),
        0,
        "kscreen-doctor aborts without a socket"
    );

    let _systemd = systemd(&bus, "WAYLAND_DISPLAY=wayland-7");
    assert_eq!(sync(&runner, &monitor, 43, 2), Some(Mirror::InStep));
    assert_eq!(
        runner.took("env WAYLAND_DISPLAY=wayland-7 kscreen-doctor -j"),
        1
    );
}

#[test]
fn control_path_pins_a_path_and_leaves_the_desktop_alone() {
    let Some(bus) = PrivateBus::start() else {
        return;
    };
    let (machine, runner) = two_monitors(&bus);
    let kde = Kde::start(&bus, &[MI]);
    let mut monitor = external("Mi Monitor", "card1-DP-3");
    monitor.control_path = Some(ControlPath::Ddcutil);

    write(&runner, &monitor, 42);
    assert_eq!(sync(&runner, &monitor, 42, 1), None);
    assert!(kde.take_writes().is_empty());

    machine.panel("intel_backlight", 937);
    let mut internal = panel("intel_backlight");
    internal.control_path = Some(ControlPath::Logind);
    let refused = apply(&runner, &internal, 42, SHORT, SHORT);
    assert!(matches!(refused, Err(BackendError::Io { attempts: 0, .. })));
    assert_eq!(runner.took("brightnessctl"), 0);
    assert_eq!(explain(&runner, &internal).0, "unavailable");
}

#[test]
fn a_panel_is_written_by_logind_then_the_direct_paths_and_kde_is_told_its_step() {
    let Some(bus) = PrivateBus::start() else {
        return;
    };
    let machine = Machine::new();
    machine.connect("card1-eDP-1", "Panel", 3);
    machine.panel("intel_backlight", 937);
    let kde = Kde::start(&bus, &[("display1", "Built-in Screen", true)]);
    let runner = Runner::new(
        machine.link(&bus.address, &bus.address),
        r#"{"name":"eDP-1","enabled":true,"brightness":1}"#,
    );
    let monitor = panel("intel_backlight");
    let writes = PanelWrites::default();

    let session = logind(&bus, false, &writes);
    assert_eq!(write(&runner, &monitor, 50).applied_percent, 50);
    assert_eq!(explain(&runner, &monitor).0, "logind");
    assert_eq!(
        *lock(&writes),
        [(
            String::from("backlight"),
            String::from("intel_backlight"),
            469
        )]
    );
    assert_eq!(sync(&runner, &monitor, 50, 1), Some(Mirror::InStep));
    // Raw 469 of 1..=937 is exactly half of KDE's range.
    assert_eq!(kde.take_writes()[0].1, 5000);
    drop(session);

    // The direct paths see no `/sys` under test; sysfs before brightnessctl is
    // covered by the backlight tests.
    let _session = logind(&bus, true, &writes);
    write(&runner, &monitor, 50);
    let report = runner.link.path_of("panel").unwrap();
    assert_eq!(report.path, "brightnessctl");
    assert!(report.why.contains("logind refused"), "{}", report.why);
    assert_eq!(runner.took("brightnessctl"), 1);
}

/// Waits for the listener to have delivered something.
fn changes(runner: &Runner, monitors: &[MonitorConfig]) -> Vec<(String, u8)> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let changes = runner.link.take_user_changes(runner, monitors);
        if !changes.is_empty() || Instant::now() > deadline {
            return changes;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn only_the_users_own_changes_are_reported() {
    let Some(bus) = PrivateBus::start() else {
        return;
    };
    let (_machine, runner) = two_monitors(&bus);
    let kde = Kde::start(&bus, &[MI]);
    let monitors = [external("Mi Monitor", "card1-DP-3")];
    listening(&runner.link, &kde);

    // Nothing has been written yet, so KDE is not known to be in step.
    kde.announce("display1", 4000, "(internal)", "brightness_key");
    std::thread::sleep(Duration::from_millis(200));
    assert!(runner.link.take_user_changes(&runner, &monitors).is_empty());
    sync(&runner, &monitors[0], 42, 1);

    kde.announce("display1", 1000, "", "");
    kde.announce("display1", 2000, "(internal)", "profile_brightness");
    kde.announce("display1", 3000, ":1.999", "sunreactor");
    std::thread::sleep(Duration::from_millis(200));
    assert!(runner.link.take_user_changes(&runner, &monitors).is_empty());

    kde.announce("display1", 4000, "(internal)", "brightness_key");
    assert_eq!(
        changes(&runner, &monitors),
        [(String::from("Mi Monitor"), 40)]
    );
    kde.announce("display1", 7000, ":1.999", "");
    assert_eq!(
        changes(&runner, &monitors),
        [(String::from("Mi Monitor"), 70)]
    );
}

#[test]
fn a_gnome_change_is_read_from_the_panel_it_wrote() {
    let Some(bus) = PrivateBus::start() else {
        return;
    };
    let machine = Machine::new();
    machine.panel("intel_backlight", 1000);
    let _session = logind(&bus, false, &PanelWrites::default());
    let runner = Runner::new(machine.link(&bus.address, &bus.address), "");
    let monitors = [panel("intel_backlight")];
    write(&runner, &monitors[0], 40);
    assert_eq!(runner.link.path_of("panel").unwrap().path, "logind");
    listen(Arc::downgrade(&runner.link));

    // gnome-shell wrote the panel and says so, without a value.
    fs::write(
        machine
            .root
            .path()
            .join("backlight/intel_backlight/brightness"),
        "650",
    )
    .unwrap();
    let shell = zbus::block_on(bus.builder().build()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut changes = Vec::new();
    while changes.is_empty() && Instant::now() < deadline {
        zbus::block_on(shell.emit_signal(
            None::<()>,
            "/org/gnome/Shell/Brightness",
            "org.gnome.Shell.Brightness",
            "BrightnessChanged",
            &(),
        ))
        .unwrap();
        // Longer than the settle time, or each signal would restart it.
        std::thread::sleep(super::GNOME_SETTLE + Duration::from_millis(100));
        let settles_at = runner.link.settles_at();
        changes = runner.link.take_user_changes(&runner, &monitors);
        // The loop sleeps until then.
        assert!(changes.is_empty() || settles_at.is_some_and(|at| at <= Instant::now()));
    }
    assert_eq!(changes, [(String::from("panel"), 65)]);
}

#[test]
fn kde_restoring_its_value_finds_ours() {
    let Some(bus) = PrivateBus::start() else {
        return;
    };
    let (_machine, mut runner) = two_monitors(&bus);
    let monitor_hardware = hardware(40);
    runner
        .buses
        .insert(String::from("5"), Arc::clone(&monitor_hardware));
    let kde = Kde::with(&bus, &[MI], std::slice::from_ref(&monitor_hardware), false);

    sync(&runner, &external("Mi Monitor", "card1-DP-3"), 40, 1);
    assert_eq!(kde.stored("display1"), 4000);
    kde.restore("display1");
    let panel = lock(&monitor_hardware);
    assert_eq!(panel.percent, 40);
    assert_eq!(panel.desktop_writes, 0, "PowerDevil skips an equal value");
}

#[test]
fn a_failed_write_names_the_path_it_was_tried_on() {
    let machine = Machine::new();
    let mut runner = Runner::new(machine.link(NOWHERE, NOWHERE), "");
    runner.broken = "brightnessctl";
    let used = || runner.link.path_of("panel").expect("a path").path;

    let mut monitor = panel("intel_backlight");
    apply(&runner, &monitor, 50, SHORT, SHORT).expect_err("nothing to write to");
    assert_eq!(used(), "sysfs");
    assert_eq!(explain(&runner, &monitor).0, "sysfs");

    monitor.control_path = Some(ControlPath::Brightnessctl);
    apply(&runner, &monitor, 50, SHORT, SHORT).expect_err("brightnessctl fails");
    assert_eq!(used(), "brightnessctl");
    assert_eq!(explain(&runner, &monitor).0, "brightnessctl");
}

#[test]
fn a_kde_announcement_never_reads_the_panel_as_a_gnome_change() {
    let Some(bus) = PrivateBus::start() else {
        return;
    };
    let machine = Machine::new();
    machine.panel("intel_backlight", 1000);
    let _session = logind(&bus, false, &PanelWrites::default());
    let runner = Runner::new(machine.link(&bus.address, &bus.address), "");
    let monitors = [panel("intel_backlight")];
    write(&runner, &monitors[0], 40);

    lock(&runner.link.announced)
        .kde
        .insert(String::from("display1"), 7000);
    assert_eq!(runner.link.take_user_changes(&runner, &monitors), []);
}

#[test]
fn a_service_that_says_no_is_not_a_broken_bus() {
    let Some(bus) = PrivateBus::start() else {
        return;
    };
    let _session = logind(&bus, false, &PanelWrites::default());
    let link = Machine::new().link(&bus.address, &bus.address);
    let asked = |member: &str| {
        link.session.call::<_, ()>(
            "org.freedesktop.login1",
            "/org/freedesktop/login1/session/auto",
            "org.freedesktop.login1.Session",
            member,
            &(),
        )
    };
    let refused = asked("NoSuchMethod").expect_err("refused");
    assert!(matches!(refused, CallError::Refused(_)), "{refused:?}");
    assert!(refused.to_string().contains("NoSuchMethod"), "{refused}");
    assert_eq!(CallError::Timeout.to_string(), "no answer in time");
    let failed = CallError::Failed(String::from("gone"));
    assert_eq!(failed.to_string(), "gone");
}
