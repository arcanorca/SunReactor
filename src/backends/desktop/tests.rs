//! Every test talks to mock services on its own private bus, never to the
//! session or system bus of the machine running it.

// D-Bus methods take `&self` whether or not the mock has state to read.
#![allow(clippy::unused_self)]

use std::fs;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::{listen, Address, Bus, Link};
use crate::backends::route::{apply, explain, probe};
use crate::backends::{BackendError, BackendKind, BackendWrite, ProcessRunner};
use crate::config::{ControlPath, MonitorConfig, MonitorSelector};
use crate::process::{CommandError, CommandOutput};

/// Deadline of the mock calls, generous enough for a loaded machine.
const SHORT: Duration = Duration::from_secs(2);

struct PrivateBus {
    daemon: Child,
    address: String,
}

impl PrivateBus {
    /// `None` (test skipped) on a machine without `dbus-daemon`.
    fn start() -> Option<Self> {
        let spawned = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        let Ok(mut daemon) = spawned else {
            eprintln!("skipped: dbus-daemon is not installed");
            return None;
        };
        let mut address = String::new();
        BufReader::new(daemon.stdout.take()?)
            .read_line(&mut address)
            .ok()?;
        Some(Self {
            daemon,
            address: address.trim().to_owned(),
        })
    }

    /// A connection to fill with `serve_at` before [`PrivateBus::build`]:
    /// objects added to a running connection can miss the first calls.
    fn builder(&self) -> zbus::connection::Builder<'static> {
        zbus::connection::Builder::address(self.address.as_str()).unwrap()
    }

    fn build(builder: zbus::connection::Builder<'static>, name: &'static str) -> zbus::Connection {
        zbus::block_on(builder.name(name).unwrap().build()).unwrap()
    }

    fn serve<I: zbus::object_server::Interface>(
        &self,
        name: &'static str,
        path: &'static str,
        object: I,
    ) -> zbus::Connection {
        Self::build(self.builder().serve_at(path, object).unwrap(), name)
    }
}

impl Drop for PrivateBus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

/// `(object, value, flags, context)` of every `SetBrightnessWithContext`.
type Writes = Arc<Mutex<Vec<(String, i32, u32, String)>>>;

struct KdeRoot {
    names: Vec<String>,
    hang: bool,
}

#[zbus::interface(name = "org.kde.ScreenBrightness")]
impl KdeRoot {
    #[zbus(property, name = "DisplaysDBusNames")]
    async fn displays(&self) -> Vec<String> {
        if self.hang {
            async_io::Timer::after(Duration::from_secs(10)).await;
        }
        self.names.clone()
    }
}

struct KdeDisplay {
    name: String,
    label: String,
    internal: bool,
    writes: Writes,
}

#[zbus::interface(name = "org.kde.ScreenBrightness.Display")]
impl KdeDisplay {
    #[zbus(property)]
    fn label(&self) -> String {
        self.label.clone()
    }
    #[zbus(property)]
    fn is_internal(&self) -> bool {
        self.internal
    }
    #[zbus(property)]
    fn brightness(&self) -> i32 {
        6000
    }
    #[zbus(property)]
    fn max_brightness(&self) -> i32 {
        10000
    }
    fn set_brightness_with_context(&self, brightness: i32, flags: u32, context: String) {
        self.writes
            .lock()
            .unwrap()
            .push((self.name.clone(), brightness, flags, context));
    }
}

/// A mock `PowerDevil` offering `(object name, label, is internal)` displays.
struct Kde {
    connection: zbus::Connection,
    writes: Writes,
}

impl Kde {
    fn start(bus: &PrivateBus, displays: &[(&str, &str, bool)], hang: bool) -> Self {
        let writes = Writes::default();
        let root = KdeRoot {
            names: displays
                .iter()
                .map(|(name, ..)| (*name).to_owned())
                .collect(),
            hang,
        };
        let mut builder = bus
            .builder()
            .serve_at("/org/kde/ScreenBrightness", root)
            .unwrap();
        for (name, label, internal) in displays {
            let display = KdeDisplay {
                name: (*name).to_owned(),
                label: (*label).to_owned(),
                internal: *internal,
                writes: Arc::clone(&writes),
            };
            builder = builder
                .serve_at(format!("/org/kde/ScreenBrightness/{name}"), display)
                .unwrap();
        }
        let connection = PrivateBus::build(builder, "org.kde.ScreenBrightness");
        Self { connection, writes }
    }

    fn announce(&self, display: &str, value: i32, sender: &str, context: &str) {
        zbus::block_on(self.connection.emit_signal(
            None::<()>,
            "/org/kde/ScreenBrightness",
            "org.kde.ScreenBrightness",
            "BrightnessChanged",
            &(display, value, sender, context),
        ))
        .unwrap();
    }

    fn take_writes(&self) -> Vec<(String, i32, u32, String)> {
        std::mem::take(&mut self.writes.lock().unwrap())
    }
}

struct LogindSession {
    refuse: bool,
    writes: Arc<Mutex<Vec<(String, String, u32)>>>,
}

#[zbus::interface(name = "org.freedesktop.login1.Session")]
impl LogindSession {
    #[zbus(property)]
    fn active(&self) -> bool {
        !self.refuse
    }
    fn set_brightness(
        &self,
        subsystem: String,
        name: String,
        brightness: u32,
    ) -> zbus::fdo::Result<()> {
        if self.refuse {
            return Err(zbus::fdo::Error::AccessDenied(String::from("not active")));
        }
        self.writes
            .lock()
            .unwrap()
            .push((subsystem, name, brightness));
        Ok(())
    }
}

struct SystemdManager(Vec<String>);

#[zbus::interface(name = "org.freedesktop.systemd1.Manager")]
impl SystemdManager {
    #[zbus(property)]
    fn environment(&self) -> Vec<String> {
        self.0.clone()
    }
}

/// Fake sysfs trees plus the runtime directory holding the Wayland socket.
struct Machine {
    root: tempfile::TempDir,
}

impl Machine {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        for directory in ["drm", "backlight", "run"] {
            fs::create_dir_all(root.path().join(directory)).unwrap();
        }
        fs::write(root.path().join("run/wayland-7"), "").unwrap();
        Self { root }
    }

    fn connect(&self, connector: &str, model: &str) {
        let directory = self.root.path().join("drm").join(connector);
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("status"), "connected\n").unwrap();
        let mut edid = [0_u8; 128];
        edid[1..7].fill(0xff);
        edid[57] = 0xfc;
        let text = format!("{model}\n");
        edid[59..59 + text.len()].copy_from_slice(text.as_bytes());
        fs::write(directory.join("edid"), edid).unwrap();
    }

    fn panel(&self, device: &str, max: u32) {
        let directory = self.root.path().join("backlight").join(device);
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("max_brightness"), max.to_string()).unwrap();
        fs::write(directory.join("brightness"), "0").unwrap();
    }

    fn link(&self, session: &str, system: &str) -> Arc<Link> {
        let mut session = Bus::new(Address::At(session.to_owned()));
        session.timeout = SHORT;
        let mut system = Bus::new(Address::At(system.to_owned()));
        system.timeout = SHORT;
        let mut link = Link::new(
            session,
            system,
            self.root.path().join("drm"),
            self.root.path().join("backlight"),
        );
        link.runtime_dir = Some(self.root.path().join("run"));
        link.wayland_display = Some(String::from("wayland-7"));
        Arc::new(link)
    }
}

/// Answers `kscreen-doctor` and accepts every `ddcutil`/`brightnessctl` call.
struct Runner {
    link: Arc<Link>,
    kscreen: Mutex<String>,
    commands: Mutex<Vec<String>>,
}

impl Runner {
    fn new(link: Arc<Link>, outputs: &str) -> Self {
        Self {
            link,
            kscreen: Mutex::new(format!("{{\"outputs\":[{outputs}]}}")),
            commands: Mutex::default(),
        }
    }

    fn took(&self, program: &str) -> bool {
        std::mem::take(&mut *self.commands.lock().unwrap())
            .iter()
            .any(|command| command.starts_with(program))
    }
}

impl ProcessRunner for Runner {
    fn run(
        &self,
        program: &str,
        args: &[String],
        _timeout: Duration,
    ) -> Result<CommandOutput, CommandError> {
        let line = format!("{program} {}", args.join(" "));
        let stdout = if line.contains("kscreen-doctor -j") {
            self.kscreen.lock().unwrap().clone()
        } else {
            String::new()
        };
        self.commands.lock().unwrap().push(line);
        Ok(CommandOutput {
            stdout,
            stderr: String::new(),
            exit_code: Some(0),
        })
    }

    fn desktop(&self) -> Option<&Link> {
        Some(&self.link)
    }
}

const NOWHERE: &str = "unix:path=/nonexistent/sunreactor-test-bus";

fn output(name: &str, ddc_allowed: bool) -> String {
    format!(r#"{{"name":"{name}","enabled":true,"brightness":1,"ddcCiAllowed":{ddc_allowed}}}"#)
}

fn external(model: &str, connector: &str) -> MonitorConfig {
    MonitorConfig {
        logical_id: model.to_owned(),
        backend: BackendKind::Ddc,
        selector: MonitorSelector {
            connector: Some(connector.to_owned()),
            model: Some(model.to_owned()),
            ..MonitorSelector::default()
        },
        ..MonitorConfig::default()
    }
}

fn panel(device: &str) -> MonitorConfig {
    MonitorConfig {
        logical_id: String::from("panel"),
        selector: MonitorSelector {
            sysfs_path: Some(device.to_owned()),
            ..MonitorSelector::default()
        },
        ..MonitorConfig::default()
    }
}

fn write(runner: &Runner, monitor: &MonitorConfig, percent: u8) -> BackendWrite {
    apply(runner, monitor, percent, SHORT, SHORT).expect("write")
}

fn path_of(runner: &Runner, monitor: &MonitorConfig) -> (&'static str, String) {
    let report = runner.link.path_of(&monitor.logical_id).expect("a report");
    (report.path, report.why)
}

/// Two monitors with KDE allowed to drive both over DDC/CI.
fn two_monitors(bus: &PrivateBus) -> (Machine, Runner) {
    let machine = Machine::new();
    machine.connect("card1-DP-1", "LEN P24h-20");
    machine.connect("card1-DP-3", "Mi Monitor");
    let link = machine.link(&bus.address, &bus.address);
    let outputs = format!("{},{}", output("DP-1", true), output("DP-3", true));
    (machine, Runner::new(link, &outputs))
}

#[test]
fn kde_writes_where_it_drives_the_hardware_whatever_the_list_order_and_names() {
    let Some(bus) = PrivateBus::start() else {
        return;
    };
    let (_machine, runner) = two_monitors(&bus);
    let monitor = external("Mi Monitor", "card1-DP-3");

    for (first, second) in [("display7", "display3"), ("display9", "display12")] {
        let kde = Kde::start(
            &bus,
            &[
                (first, "Xiaomi Corporation Mi Monitor", false),
                (second, "Lenovo Group Limited LEN P24h-20", false),
            ],
            false,
        );
        assert_eq!(write(&runner, &monitor, 42).applied_percent, 42);
        assert_eq!(
            kde.take_writes(),
            [(first.to_owned(), 4200, 1, String::from("sunreactor"))]
        );
        assert!(!runner.took("ddcutil"));
        assert_eq!(path_of(&runner, &monitor), ("kde", String::new()));
        let read = probe(&runner, &monitor, SHORT, SHORT).unwrap().unwrap();
        assert_eq!(read.percent, 60);
        drop(kde);
    }
}

#[test]
fn software_dimming_is_never_selected() {
    let Some(bus) = PrivateBus::start() else {
        return;
    };
    let (_machine, runner) = two_monitors(&bus);
    let kde = Kde::start(&bus, &[("display1", "Xiaomi Mi Monitor", false)], false);
    let monitor = external("Mi Monitor", "card1-DP-3");
    let disallowed = output("DP-3", false);
    let hdr = r#"{"name":"DP-3","enabled":true,"brightness":1,"ddcCiAllowed":true,"hdr":true}"#;
    let old_plasma = r#"{"name":"DP-3","enabled":true}"#;

    for (json, reason) in [
        (disallowed.as_str(), "DDC/CI"),
        (hdr, "HDR"),
        (old_plasma, "no brightness control"),
    ] {
        *runner.kscreen.lock().unwrap() = format!("{{\"outputs\":[{json}]}}");
        write(&runner, &monitor, 42);
        assert!(runner.took("ddcutil"), "{reason}");
        assert!(kde.take_writes().is_empty(), "{reason}");
        let (path, why) = path_of(&runner, &monitor);
        assert_eq!(path, "ddcutil");
        assert!(why.contains(reason), "{why}");
    }
}

#[test]
fn identical_monitors_are_never_guessed() {
    let Some(bus) = PrivateBus::start() else {
        return;
    };
    let machine = Machine::new();
    machine.connect("card1-DP-1", "Mi Monitor");
    machine.connect("card1-DP-3", "Mi Monitor");
    let kde = Kde::start(
        &bus,
        &[
            ("display1", "Xiaomi Mi Monitor", false),
            ("display2", "Xiaomi Mi Monitor", false),
        ],
        false,
    );
    let outputs = format!("{},{}", output("DP-1", true), output("DP-3", true));
    let runner = Runner::new(machine.link(&bus.address, &bus.address), &outputs);

    for connector in ["card1-DP-1", "card1-DP-3"] {
        let monitor = external("Mi Monitor", connector);
        write(&runner, &monitor, 42);
        assert!(path_of(&runner, &monitor).1.contains("several"));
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
    let mi = ("display1", "Xiaomi Mi Monitor", false);

    // Not there yet (started before the desktop).
    write(&runner, &monitor, 10);
    assert_eq!(path_of(&runner, &monitor).0, "ddcutil");

    let kde = Kde::start(&bus, &[mi], false);
    write(&runner, &monitor, 20);
    assert_eq!(path_of(&runner, &monitor).0, "kde");
    drop(kde);

    // Unplugged from KDE's list.
    let kde = Kde::start(&bus, &[], false);
    write(&runner, &monitor, 30);
    assert_eq!(path_of(&runner, &monitor).0, "ddcutil");
    drop(kde);

    let kde = Kde::start(&bus, &[mi], false);
    write(&runner, &monitor, 40);
    assert_eq!(kde.take_writes().len(), 1);
}

#[test]
fn a_hung_service_falls_back_within_the_deadline_and_is_left_alone() {
    let Some(bus) = PrivateBus::start() else {
        return;
    };
    let (_machine, runner) = two_monitors(&bus);
    let _kde = Kde::start(&bus, &[("display1", "Xiaomi Mi Monitor", false)], true);
    let monitor = external("Mi Monitor", "card1-DP-3");

    let started = Instant::now();
    write(&runner, &monitor, 42);
    assert!(started.elapsed() < Duration::from_secs(8));
    assert!(runner.took("ddcutil"));

    let started = Instant::now();
    write(&runner, &monitor, 43);
    assert!(
        started.elapsed() < Duration::from_millis(500),
        "asked again"
    );
    assert!(path_of(&runner, &monitor).1.contains("did not answer"));
}

#[test]
fn no_session_bus_is_a_quiet_fallback() {
    let machine = Machine::new();
    machine.connect("card1-DP-3", "Mi Monitor");
    let runner = Runner::new(machine.link(NOWHERE, NOWHERE), &output("DP-3", true));
    let monitor = external("Mi Monitor", "card1-DP-3");

    write(&runner, &monitor, 42);
    assert!(runner.took("ddcutil"));
    assert!(path_of(&runner, &monitor).1.contains("no KDE"));
}

#[test]
fn a_daemon_started_before_the_desktop_finds_wayland_through_systemd() {
    let Some(bus) = PrivateBus::start() else {
        return;
    };
    let (_machine, mut runner) = two_monitors(&bus);
    Arc::get_mut(&mut runner.link).unwrap().wayland_display = None;
    let _kde = Kde::start(&bus, &[("display1", "Xiaomi Mi Monitor", false)], false);
    let monitor = external("Mi Monitor", "card1-DP-3");

    write(&runner, &monitor, 42);
    assert_eq!(path_of(&runner, &monitor).0, "ddcutil");
    assert!(
        !runner.took("env"),
        "kscreen-doctor aborts without a socket"
    );

    let _systemd = bus.serve(
        "org.freedesktop.systemd1",
        "/org/freedesktop/systemd1",
        SystemdManager(vec![String::from("WAYLAND_DISPLAY=wayland-7")]),
    );
    write(&runner, &monitor, 43);
    assert!(runner.took("env WAYLAND_DISPLAY=wayland-7 kscreen-doctor -j"));
    assert_eq!(path_of(&runner, &monitor).0, "kde");
}

#[test]
fn control_path_pins_a_path() {
    let Some(bus) = PrivateBus::start() else {
        return;
    };
    let (_machine, runner) = two_monitors(&bus);
    let kde = Kde::start(&bus, &[("display1", "Xiaomi Mi Monitor", false)], false);
    let mut monitor = external("Mi Monitor", "card1-DP-3");

    monitor.control_path = Some(ControlPath::Ddcutil);
    write(&runner, &monitor, 42);
    assert!(runner.took("ddcutil"));
    assert!(kde.take_writes().is_empty());
    assert_eq!(path_of(&runner, &monitor).1, "pinned by control_path");

    monitor.control_path = Some(ControlPath::Desktop);
    *runner.kscreen.lock().unwrap() = format!("{{\"outputs\":[{}]}}", output("DP-3", false));
    let refused = apply(&runner, &monitor, 42, SHORT, SHORT);
    assert!(matches!(refused, Err(BackendError::Io { attempts: 0, .. })));
    assert!(!runner.took("ddcutil"));
}

#[test]
fn a_panel_goes_kde_then_logind_then_the_direct_paths() {
    let Some(bus) = PrivateBus::start() else {
        return;
    };
    let machine = Machine::new();
    machine.connect("card1-eDP-1", "Panel");
    machine.panel("intel_backlight", 937);
    let runner = Runner::new(
        machine.link(&bus.address, &bus.address),
        r#"{"name":"eDP-1","enabled":true,"brightness":1}"#,
    );
    let monitor = panel("intel_backlight");
    let sysfs = machine
        .root
        .path()
        .join("backlight/intel_backlight/brightness");

    let kde = Kde::start(&bus, &[("display1", "Built-in Screen", true)], false);
    write(&runner, &monitor, 50);
    assert_eq!(path_of(&runner, &monitor).0, "kde");
    assert_eq!(kde.take_writes()[0].1, 5000);
    drop(kde);

    let writes = Arc::default();
    let logind = |refuse| {
        bus.serve(
            "org.freedesktop.login1",
            "/org/freedesktop/login1/session/auto",
            LogindSession {
                refuse,
                writes: Arc::clone(&writes),
            },
        )
    };
    let session = logind(false);
    assert_eq!(write(&runner, &monitor, 50).applied_percent, 50);
    assert_eq!(path_of(&runner, &monitor).0, "logind");
    assert_eq!(explain(&runner, &monitor).0, "logind");
    assert_eq!(
        *writes.lock().unwrap(),
        [(
            String::from("backlight"),
            String::from("intel_backlight"),
            469
        )]
    );
    assert_eq!(
        fs::read_to_string(&sysfs).unwrap(),
        "0",
        "logind wrote, not us"
    );
    drop(session);

    // The direct paths see no `/sys` under test; sysfs before brightnessctl is
    // covered by the backlight tests.
    let _session = logind(true);
    write(&runner, &monitor, 50);
    let (path, why) = path_of(&runner, &monitor);
    assert_eq!(path, "brightnessctl");
    assert!(why.contains("logind refused"), "{why}");
    assert!(runner.took("brightnessctl"));
}

#[test]
fn only_the_users_own_changes_are_reported() {
    let Some(bus) = PrivateBus::start() else {
        return;
    };
    let (_machine, runner) = two_monitors(&bus);
    let kde = Kde::start(&bus, &[("display1", "Xiaomi Mi Monitor", false)], false);
    let monitors = [external("Mi Monitor", "card1-DP-3")];
    write(&runner, &monitors[0], 42);
    listen(Arc::downgrade(&runner.link));

    let wait = |link: &Link| {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let changes = link.take_user_changes(&monitors);
            if !changes.is_empty() || Instant::now() > deadline {
                return changes;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    // Wait until the listener subscribed.
    let deadline = Instant::now() + Duration::from_secs(5);
    while runner.link.announced.lock().unwrap().kde.is_empty() && Instant::now() < deadline {
        kde.announce("display1", 100, ":1.999", "");
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(100));
    runner.link.take_user_changes(&monitors);

    kde.announce("display1", 1000, "", "");
    kde.announce("display1", 2000, "(internal)", "profile_brightness");
    kde.announce("display1", 3000, ":1.999", "sunreactor");
    std::thread::sleep(Duration::from_millis(200));
    assert!(runner.link.take_user_changes(&monitors).is_empty());

    kde.announce("display1", 4000, "(internal)", "brightness_key");
    assert_eq!(wait(&runner.link), [(String::from("Mi Monitor"), 40)]);
    kde.announce("display1", 7000, ":1.999", "");
    assert_eq!(wait(&runner.link), [(String::from("Mi Monitor"), 70)]);
}

#[test]
fn a_gnome_change_is_read_from_the_panel_it_wrote() {
    let Some(bus) = PrivateBus::start() else {
        return;
    };
    let machine = Machine::new();
    machine.panel("intel_backlight", 1000);
    let _session = bus.serve(
        "org.freedesktop.login1",
        "/org/freedesktop/login1/session/auto",
        LogindSession {
            refuse: false,
            writes: Arc::default(),
        },
    );
    let runner = Runner::new(machine.link(&bus.address, &bus.address), "");
    let monitors = [panel("intel_backlight")];
    write(&runner, &monitors[0], 40);
    assert_eq!(path_of(&runner, &monitors[0]).0, "logind");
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
        changes = runner.link.take_user_changes(&monitors);
    }
    assert_eq!(changes, [(String::from("panel"), 65)]);
}
