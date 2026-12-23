//! Mocks for the desktop and hardware sides. Everything talks over a private
//! bus and fake sysfs trees, never to the machine running the tests.

// D-Bus methods take `&self` whether or not the mock has state to read.
#![allow(clippy::unused_self)]

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::{listen, lock, Address, Bus, Link};
use crate::backends::{BackendKind, ProcessRunner};
use crate::config::{MonitorConfig, MonitorSelector};
use crate::process::{CommandError, CommandOutput};

/// Deadline of the mock calls, generous enough for a loaded machine.
pub(crate) const SHORT: Duration = Duration::from_secs(2);
pub(crate) const NOWHERE: &str = "unix:path=/nonexistent/sunreactor-test-bus";

pub(crate) struct PrivateBus {
    daemon: Child,
    pub(crate) address: String,
}

impl PrivateBus {
    /// `None` (test skipped) on a machine without `dbus-daemon`.
    pub(crate) fn start() -> Option<Self> {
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
    pub(crate) fn builder(&self) -> zbus::connection::Builder<'static> {
        zbus::connection::Builder::address(self.address.as_str()).unwrap()
    }

    pub(crate) fn build(
        builder: zbus::connection::Builder<'static>,
        name: &'static str,
    ) -> zbus::Connection {
        zbus::block_on(builder.name(name).unwrap().build()).unwrap()
    }

    pub(crate) fn serve<I: zbus::object_server::Interface>(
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

/// A monitor or panel as the hardware sees it.
#[derive(Debug, Default)]
pub(crate) struct Panel {
    pub(crate) percent: u8,
    /// DDC does not answer.
    pub(crate) asleep: bool,
    /// Writes the monitor acknowledges and then drops.
    pub(crate) ignores: u32,
    /// Writes by SunReactor over DDC/CI.
    pub(crate) writes: u32,
    /// Writes by the desktop that changed something.
    pub(crate) desktop_writes: u32,
}

pub(crate) type Hardware = Arc<Mutex<Panel>>;

pub(crate) fn hardware(percent: u8) -> Hardware {
    Arc::new(Mutex::new(Panel {
        percent,
        ..Panel::default()
    }))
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
    /// `KWin`'s stored value, 0..=10000.
    stored: Arc<Mutex<i32>>,
    hardware: Option<Hardware>,
    writes: Writes,
}

/// What `PowerDevil` does with a value `KWin` sends it: it reads the monitor and
/// writes only a different value.
fn power_devil_writes(hardware: &Hardware, stored: i32) {
    let percent = u8::try_from((stored + 50) / 100).unwrap();
    let mut panel = lock(hardware);
    if !panel.asleep && panel.percent != percent {
        panel.percent = percent;
        panel.desktop_writes += 1;
    }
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
        *lock(&self.stored)
    }
    #[zbus(property)]
    fn max_brightness(&self) -> i32 {
        10000
    }
    fn set_brightness_with_context(&self, brightness: i32, flags: u32, context: String) {
        lock(&self.writes).push((self.name.clone(), brightness, flags, context));
        // `KWin` ignores a value equal to the one it holds.
        let mut stored = lock(&self.stored);
        if *stored != brightness {
            *stored = brightness;
            if let Some(hardware) = &self.hardware {
                power_devil_writes(hardware, brightness);
            }
        }
    }
}

/// A mock `PowerDevil` offering `(object name, label, is internal)` displays.
pub(crate) struct Kde {
    connection: zbus::Connection,
    writes: Writes,
    stored: BTreeMap<String, (Arc<Mutex<i32>>, Option<Hardware>)>,
}

impl Kde {
    pub(crate) fn start(bus: &PrivateBus, displays: &[(&str, &str, bool)]) -> Self {
        Self::with(bus, displays, &[], false)
    }

    /// `hardware[i]` is the monitor behind `displays[i]`.
    pub(crate) fn with(
        bus: &PrivateBus,
        displays: &[(&str, &str, bool)],
        hardware: &[Hardware],
        hang: bool,
    ) -> Self {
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
        let mut stored = BTreeMap::new();
        for (index, (name, label, internal)) in displays.iter().enumerate() {
            let value = Arc::new(Mutex::new(9000));
            let behind = hardware.get(index).cloned();
            stored.insert((*name).to_owned(), (Arc::clone(&value), behind.clone()));
            let display = KdeDisplay {
                name: (*name).to_owned(),
                label: (*label).to_owned(),
                internal: *internal,
                stored: value,
                hardware: behind,
                writes: Arc::clone(&writes),
            };
            builder = builder
                .serve_at(format!("/org/kde/ScreenBrightness/{name}"), display)
                .unwrap();
        }
        let connection = PrivateBus::build(builder, "org.kde.ScreenBrightness");
        Self {
            connection,
            writes,
            stored,
        }
    }

    pub(crate) fn stored(&self, display: &str) -> i32 {
        *lock(&self.stored[display].0)
    }

    /// The monitor comes back and `KWin` writes its stored value again.
    pub(crate) fn restore(&self, display: &str) {
        let (stored, hardware) = &self.stored[display];
        let value = *lock(stored);
        if let Some(hardware) = hardware {
            power_devil_writes(hardware, value);
        }
    }

    pub(crate) fn set_stored(&self, display: &str, value: i32) {
        *lock(&self.stored[display].0) = value;
    }

    /// The user drags `KWin`'s slider: it writes the monitor and announces it.
    pub(crate) fn slide(&self, display: &str, value: i32) {
        self.set_stored(display, value);
        self.restore(display);
        self.announce(display, value, ":1.999", "");
    }

    pub(crate) fn announce(&self, display: &str, value: i32, sender: &str, context: &str) {
        zbus::block_on(self.connection.emit_signal(
            None::<()>,
            "/org/kde/ScreenBrightness",
            "org.kde.ScreenBrightness",
            "BrightnessChanged",
            &(display, value, sender, context),
        ))
        .unwrap();
    }

    pub(crate) fn take_writes(&self) -> Vec<(String, i32, u32, String)> {
        std::mem::take(&mut lock(&self.writes))
    }
}

/// `(subsystem, device, raw)` of every logind write.
pub(crate) type PanelWrites = Arc<Mutex<Vec<(String, String, u32)>>>;

struct LogindSession {
    refuse: bool,
    writes: PanelWrites,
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
        lock(&self.writes).push((subsystem, name, brightness));
        Ok(())
    }
}

pub(crate) fn logind(bus: &PrivateBus, refuse: bool, writes: &PanelWrites) -> zbus::Connection {
    bus.serve(
        "org.freedesktop.login1",
        "/org/freedesktop/login1/session/auto",
        LogindSession {
            refuse,
            writes: Arc::clone(writes),
        },
    )
}

struct SystemdManager(Vec<String>);

#[zbus::interface(name = "org.freedesktop.systemd1.Manager")]
impl SystemdManager {
    #[zbus(property)]
    fn environment(&self) -> Vec<String> {
        self.0.clone()
    }
}

pub(crate) fn systemd(bus: &PrivateBus, environment: &str) -> zbus::Connection {
    bus.serve(
        "org.freedesktop.systemd1",
        "/org/freedesktop/systemd1",
        SystemdManager(vec![environment.to_owned()]),
    )
}

/// Fake sysfs trees plus the runtime directory holding the Wayland socket.
pub(crate) struct Machine {
    pub(crate) root: tempfile::TempDir,
}

impl Machine {
    pub(crate) fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        for directory in ["drm", "backlight", "run"] {
            fs::create_dir_all(root.path().join(directory)).unwrap();
        }
        fs::write(root.path().join("run/wayland-7"), "").unwrap();
        Self { root }
    }

    pub(crate) fn drm(&self) -> PathBuf {
        self.root.path().join("drm")
    }

    /// A connected monitor on I2C bus `bus`.
    pub(crate) fn connect(&self, connector: &str, model: &str, bus: u8) {
        let directory = self.drm().join(connector);
        fs::create_dir_all(directory.join(format!("i2c-{bus}"))).unwrap();
        fs::write(directory.join("status"), "connected\n").unwrap();
        let mut edid = [0_u8; 128];
        edid[1..7].fill(0xff);
        edid[57] = 0xfc;
        let text = format!("{model}\n");
        edid[59..59 + text.len()].copy_from_slice(text.as_bytes());
        fs::write(directory.join("edid"), edid).unwrap();
    }

    pub(crate) fn panel(&self, device: &str, max: u32) {
        let directory = self.root.path().join("backlight").join(device);
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("max_brightness"), max.to_string()).unwrap();
        fs::write(directory.join("brightness"), "0").unwrap();
    }

    pub(crate) fn link(&self, session: &str, system: &str) -> Arc<Link> {
        let mut session = Bus::new(Address::At(session.to_owned()));
        session.timeout = SHORT;
        let mut system = Bus::new(Address::At(system.to_owned()));
        system.timeout = SHORT;
        let mut link = Link::new(
            session,
            system,
            self.drm(),
            self.root.path().join("backlight"),
        );
        link.runtime_dir = Some(self.root.path().join("run"));
        link.wayland_display = Some(String::from("wayland-7"));
        link.since_epoch_s = 0;
        Arc::new(link)
    }
}

/// Answers `kscreen-doctor`, speaks DDC/CI for the monitors on its buses and
/// accepts every other command.
pub(crate) struct Runner {
    pub(crate) link: Arc<Link>,
    pub(crate) outputs: Mutex<String>,
    /// How long `kscreen-doctor` takes.
    pub(crate) kscreen_delay: Duration,
    pub(crate) buses: BTreeMap<String, Hardware>,
    /// A program that exits 1.
    pub(crate) broken: &'static str,
    commands: Mutex<Vec<String>>,
}

impl Runner {
    pub(crate) fn new(link: Arc<Link>, outputs: &str) -> Self {
        Self {
            link,
            outputs: Mutex::new(outputs.to_owned()),
            kscreen_delay: Duration::ZERO,
            buses: BTreeMap::new(),
            broken: "",
            commands: Mutex::default(),
        }
    }

    /// How many commands since the last call started with `program`.
    pub(crate) fn took(&self, program: &str) -> usize {
        std::mem::take(&mut *lock(&self.commands))
            .iter()
            .filter(|command| command.starts_with(program))
            .count()
    }

    fn ddc(&self, args: &[String]) -> (Option<i32>, String) {
        let monitor = args
            .iter()
            .position(|arg| arg == "--bus")
            .and_then(|at| self.buses.get(&args[at + 1]));
        let Some(monitor) = monitor else {
            return (Some(0), String::new());
        };
        let mut monitor = lock(monitor);
        if monitor.asleep {
            return (Some(1), String::from("DDC communication failed"));
        }
        if args.iter().any(|arg| arg == "getvcp") {
            return (Some(0), format!("VCP 10 C {} 100", monitor.percent));
        }
        if args.iter().any(|arg| arg == "setvcp") {
            monitor.writes += 1;
            if monitor.ignores > 0 {
                monitor.ignores -= 1;
            } else {
                monitor.percent = args.last().unwrap().parse().unwrap();
            }
        }
        (Some(0), String::new())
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
        let (exit_code, stdout) = if line.contains("kscreen-doctor -j") {
            std::thread::sleep(self.kscreen_delay);
            (
                Some(0),
                format!("{{\"outputs\":[{}]}}", lock(&self.outputs)),
            )
        } else if program == self.broken {
            (Some(1), String::new())
        } else if program == "ddcutil" {
            self.ddc(args)
        } else {
            (Some(0), String::new())
        };
        lock(&self.commands).push(line);
        Ok(CommandOutput {
            stdout,
            stderr: String::new(),
            exit_code,
        })
    }

    fn desktop(&self) -> Option<&Link> {
        Some(&self.link)
    }
}

pub(crate) fn output(name: &str, ddc_allowed: bool) -> String {
    format!(r#"{{"name":"{name}","enabled":true,"brightness":1,"ddcCiAllowed":{ddc_allowed}}}"#)
}

pub(crate) fn external(model: &str, connector: &str) -> MonitorConfig {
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

pub(crate) fn panel(device: &str) -> MonitorConfig {
    MonitorConfig {
        logical_id: String::from("panel"),
        selector: MonitorSelector {
            sysfs_path: Some(device.to_owned()),
            ..MonitorSelector::default()
        },
        ..MonitorConfig::default()
    }
}

/// Starts listening and returns once a signal arrives.
pub(crate) fn listening(link: &Arc<Link>, kde: &Kde) {
    listen(Arc::downgrade(link));
    let deadline = Instant::now() + Duration::from_secs(5);
    while lock(&link.announced).kde.is_empty() && Instant::now() < deadline {
        kde.announce("display1", 100, ":1.999", "");
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(100));
    lock(&link.announced).kde.clear();
}
