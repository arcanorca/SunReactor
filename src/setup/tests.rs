//! Setup against a temporary root and HOME: no program of this machine is
//! installed, no service manager is reached.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use super::sys::{Cmd, Ctx, Io, Output, RealRunner, Runner};
use super::{displays, plasma, release, run, service};
use crate::diagnosis::{Distro, System};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const UNIT_FILE: &str = ".config/systemd/user/sunreactord.service";

#[derive(Clone, Default)]
struct Buffer(Rc<RefCell<Vec<u8>>>);

impl Write for Buffer {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Answers for the service manager, SunReactor's programs and the network;
/// `tar` and `sha256sum` are the real ones.
struct Fake {
    home: PathBuf,
    calls: RefCell<Vec<String>>,
    /// Programs that are on PATH besides the real `tar` and `sha256sum`.
    tools: RefCell<BTreeSet<&'static str>>,
    manager: Cell<bool>,
    active: Cell<bool>,
    enabled: Cell<bool>,
    daemon_alive: Cell<bool>,
    /// A command containing this text fails.
    fail: RefCell<Vec<String>>,
    /// The call with this number fails, or raises the interrupt flag.
    fail_at: Cell<Option<usize>>,
    interrupt_at: Cell<Option<usize>>,
    interrupted: Arc<AtomicBool>,
    fragment: RefCell<Option<String>>,
    /// Release assets `curl` serves.
    assets: PathBuf,
}

fn ok(stdout: &str) -> Output {
    Output {
        code: Some(0),
        stdout: stdout.to_string(),
        stderr: String::new(),
    }
}

fn status(success: bool) -> Output {
    Output {
        code: Some(i32::from(!success)),
        ..Output::default()
    }
}

impl Fake {
    fn line(cmd: &Cmd) -> String {
        std::iter::once(&cmd.program)
            .chain(&cmd.args)
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn called(&self, part: &str) -> bool {
        self.calls.borrow().iter().any(|c| c.contains(part))
    }

    fn systemctl(&self, args: &[String]) -> Output {
        if !self.manager.get() {
            return status(false);
        }
        match args[1].as_str() {
            "is-active" => status(self.active.get()),
            "is-enabled" => status(self.enabled.get()),
            "show" => ok(&format!(
                "{}\n",
                self.fragment.borrow().clone().unwrap_or_else(|| self
                    .home
                    .join(UNIT_FILE)
                    .display()
                    .to_string())
            )),
            verb => {
                match verb {
                    "enable" => self.enabled.set(true),
                    "disable" => self.enabled.set(false),
                    "start" | "restart" => self.active.set(true),
                    "stop" => self.active.set(false),
                    _ => {}
                }
                status(true)
            }
        }
    }

    /// The fake release build of the widget plugin.
    fn cmake(cmd: &Cmd) -> Output {
        if let Some((_, stage)) = cmd.envs.iter().find(|(k, _)| *k == "DESTDIR") {
            let build = PathBuf::from(&cmd.args[1]);
            let prefix = fs::read_to_string(build.join("prefix")).expect("configured");
            let (prefix, qml) = prefix.split_once('\n').expect("two lines");
            let root = super::layout::under(Path::new(stage), Path::new(prefix));
            let module = root.join(qml).join("org/sunreactor/plasma");
            for dir in [
                &module,
                &root.join("lib"),
                &root.join("share/plasma/plasmoids/x"),
            ] {
                fs::create_dir_all(dir).expect("stage");
            }
            fs::write(root.join("lib/libsunreactorplugin.so"), "new plugin").expect("so");
            fs::write(module.join("libsunreactorpluginplugin.so"), "new qml").expect("so");
            fs::write(module.join("qmldir"), "module org.sunreactor.plasma").expect("qmldir");
            fs::write(root.join("share/plasma/plasmoids/x/ignored"), "").expect("package");
        } else if cmd.args[0] == "-S" {
            let build = PathBuf::from(&cmd.args[3]);
            fs::create_dir_all(&build).expect("build dir");
            let define = |start: &str| {
                cmd.args
                    .iter()
                    .find_map(|a| a.to_str()?.strip_prefix(start).map(str::to_string))
                    .expect("define")
            };
            fs::write(
                build.join("prefix"),
                format!(
                    "{}\n{}",
                    define("-DCMAKE_INSTALL_PREFIX="),
                    define("-DKDE_INSTALL_QMLDIR=")
                ),
            )
            .expect("record");
        }
        status(true)
    }
}

impl Runner for Fake {
    fn run(&self, cmd: &Cmd) -> io::Result<Output> {
        let line = Self::line(cmd);
        let number = self.calls.borrow().len();
        self.calls.borrow_mut().push(line.clone());
        if self.interrupt_at.get() == Some(number) {
            self.interrupted.store(true, Ordering::SeqCst);
        }
        if self.fail_at.get() == Some(number)
            || self.fail.borrow().iter().any(|part| line.contains(part))
        {
            return Ok(status(false));
        }
        let program = Path::new(&cmd.program);
        let name = program.file_name().unwrap_or_default().to_string_lossy();
        let args: Vec<String> = cmd
            .args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        Ok(match name.as_ref() {
            "systemctl" => self.systemctl(&args),
            "sunreactord" | "sunreactorctl" if cmd.io != Io::Detach => {
                match args.first().map(String::as_str) {
                    Some("--version") => ok(&fs::read_to_string(program)?),
                    Some("status") => ok(&format!("daemon_alive: {}\n", self.daemon_alive.get())),
                    Some("discover") => ok(DISCOVERY),
                    _ => ok(""),
                }
            }
            "tar" | "sha256sum" => RealRunner.run(cmd)?,
            "cmake" => Self::cmake(cmd),
            "qtpaths6" => ok("/usr/lib64/qt6/qml\n"),
            "ldd" if self.tools.borrow().contains("musl") => Output {
                code: Some(1),
                stdout: String::new(),
                stderr: "musl libc (x86_64)\n".to_string(),
            },
            "date" => ok("20261224-120000\n"),
            "curl" => {
                let url = args.iter().find(|a| a.starts_with("http")).expect("url");
                let asset = self.assets.join(url.rsplit('/').next().unwrap_or_default());
                let out = PathBuf::from(&args[args.len() - 1]);
                status(fs::copy(asset, out).is_ok())
            }
            _ => status(self.tools.borrow().contains(name.as_ref())),
        })
    }

    fn find(&self, program: &str) -> Option<PathBuf> {
        match program {
            "tar" | "sha256sum" => RealRunner.find(program),
            "systemctl" => self.manager.get().then(|| program.into()),
            _ => self
                .tools
                .borrow()
                .contains(program)
                .then(|| program.into()),
        }
    }
}

const DISCOVERY: &str = r#"{
  "backends": {"ddcutil": {"status": "ok", "message": "Detected 2 external monitor(s)."}},
  "ddc_monitors": [
    {"model": "LEN P24h-20", "backend_viable": true},
    {"model": "Broken", "backend_viable": false}
  ],
  "backlight_devices": [{"device_name": "amdgpu_bl1", "backend_viable": true}]
}"#;

struct World {
    top: tempfile::TempDir,
    fake: Fake,
    vars: BTreeMap<String, String>,
    system: System,
    tty: bool,
}

struct Ran {
    code: u8,
    out: String,
    err: String,
}

impl World {
    /// A clean user with an unpacked release, on a machine with systemd.
    fn new() -> Self {
        let top = tempfile::tempdir().expect("tempdir");
        let home = top.path().join("home");
        let source = top.path().join("unpacked");
        let root = top.path().join("root");
        for dir in [&home, &source, &root, &top.path().join("assets")] {
            fs::create_dir_all(dir).expect("dir");
        }
        for binary in ["sunreactord", "sunreactorctl"] {
            executable(&source.join(binary), &format!("{binary} {VERSION}\n"));
        }
        let interrupted = Arc::new(AtomicBool::new(false));
        let fake = Fake {
            home: home.clone(),
            calls: RefCell::default(),
            tools: RefCell::default(),
            manager: Cell::new(true),
            active: Cell::new(false),
            enabled: Cell::new(false),
            daemon_alive: Cell::new(true),
            fail: RefCell::default(),
            fail_at: Cell::new(None),
            interrupt_at: Cell::new(None),
            interrupted,
            fragment: RefCell::default(),
            assets: top.path().join("assets"),
        };
        let vars = BTreeMap::from([
            ("HOME".to_string(), home.display().to_string()),
            ("SUNREACTOR_IPC_READY_ATTEMPTS".to_string(), "1".to_string()),
        ]);
        Self {
            top,
            fake,
            vars,
            tty: false,
            system: System {
                distro: Distro::Arch,
                systemd: true,
                root: false,
                container: false,
                doas: false,
                ddcutil_installed: true,
                ddcutil_rules: true,
                udev: true,
            },
        }
    }

    fn home(&self) -> PathBuf {
        self.top.path().join("home")
    }
    fn root(&self) -> PathBuf {
        self.top.path().join("root")
    }
    fn at(&self, relative: &str) -> PathBuf {
        self.home().join(relative)
    }
    fn read(&self, relative: &str) -> String {
        fs::read_to_string(self.at(relative)).unwrap_or_default()
    }
    fn set(&mut self, name: &str, value: impl AsRef<Path>) {
        self.vars
            .insert(name.to_string(), value.as_ref().display().to_string());
    }

    fn setup_from(&self, source: PathBuf, args: &[&str]) -> Ran {
        let out = Buffer::default();
        let err = Buffer::default();
        let args: Vec<String> = args.iter().map(ToString::to_string).collect();
        let code = {
            let mut ctx = Ctx {
                vars: self.vars.clone(),
                root: self.root(),
                source,
                runner: &self.fake,
                system: self.system,
                tty: self.tty,
                quiet: false,
                interrupted: Arc::clone(&self.fake.interrupted),
                out: RefCell::new(Box::new(out.clone())),
                err: RefCell::new(Box::new(err.clone())),
            };
            run(&mut ctx, &args)
        };
        let text = |b: Buffer| String::from_utf8_lossy(&b.0.borrow()).into_owned();
        Ran {
            code,
            out: text(out),
            err: text(err),
        }
    }

    fn setup(&self, args: &[&str]) -> Ran {
        self.setup_from(self.top.path().join("unpacked"), args)
    }

    /// An earlier installation, to be put back.
    fn old_installation(&self) {
        for (path, content) in OLD {
            let path = self.at(path);
            fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
            executable(&path, content);
        }
        self.fake.active.set(true);
        self.fake.enabled.set(true);
    }

    fn assert_old_installation_intact(&self, context: &str) {
        for (path, content) in OLD {
            assert_eq!(self.read(path), *content, "{context}: {path}");
        }
        assert!(self.fake.enabled.get(), "{context}: left disabled");
        assert!(self.fake.active.get(), "{context}: left stopped");
        let mut left = Vec::new();
        walk(&self.home(), &mut left);
        assert!(
            !left.iter().any(|p| p.contains(".sunreactor-new")),
            "{context}: {left:?}"
        );
    }
}

const OLD: &[(&str, &str)] = &[
    (".local/bin/sunreactord", "old daemon"),
    (".local/bin/sunreactorctl", "old CLI"),
    (UNIT_FILE, "ExecStart=%h/.local/bin/sunreactord # old\n"),
];

fn executable(path: &Path, content: &str) {
    fs::write(path, content).expect("write");
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("mode");
}

fn walk(dir: &Path, found: &mut Vec<String>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            walk(&entry.path(), found);
        } else {
            found.push(entry.path().display().to_string());
        }
    }
}

fn mode(path: PathBuf) -> u32 {
    fs::metadata(path).expect("file").permissions().mode() & 0o777
}

#[test]
fn a_fresh_installation_and_an_update_reach_a_ready_service() {
    let world = World::new();
    let first = world.setup(&[]);
    assert_eq!(first.code, 0, "{}", first.err);
    assert_eq!(mode(world.at(".local/bin/sunreactord")), 0o755);
    assert_eq!(mode(world.at(".local/bin/sunreactorctl")), 0o755);
    assert_eq!(mode(world.at(UNIT_FILE)), 0o644);
    assert!(world.fake.called("--user enable sunreactord.service"));
    assert!(world.fake.called("--user start sunreactord.service"));
    assert!(world.fake.called("discover --apply"));
    assert!(first
        .err
        .contains("Displays found: 2 (LEN P24h-20, amdgpu_bl1)."));

    let update = world.setup(&["--quiet"]);
    assert_eq!(update.code, 0, "{}", update.err);
    assert!(world.fake.called("--user restart sunreactord.service"));
    assert_eq!(update.out, "");
}

#[test]
fn a_custom_config_home_is_followed() {
    let mut world = World::new();
    let config = world.top.path().join("elsewhere");
    world.set("XDG_CONFIG_HOME", &config);
    *world.fake.fragment.borrow_mut() = Some(
        config
            .join("systemd/user/sunreactord.service")
            .display()
            .to_string(),
    );
    let ran = world.setup(&[]);
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert!(config.join("systemd/user/sunreactord.service").is_file());
}

#[test]
fn a_shadowed_unit_is_refused_and_nothing_stays() {
    let world = World::new();
    *world.fake.fragment.borrow_mut() = Some("/elsewhere/sunreactord.service".into());
    let ran = world.setup(&[]);
    assert_eq!(ran.code, 1);
    assert!(ran.err.contains("unexpected unit"), "{}", ran.err);
    assert!(ran.err.contains("previous installation was restored"));
    assert!(!world.at(".local/bin/sunreactord").exists());
    assert!(!world.at(UNIT_FILE).exists());
    assert!(!world.fake.called("--user enable"));
}

/// Each command setup runs is made to fail, one run at a time, and then to
/// receive Ctrl+C. Either the new installation is complete or the old one is.
#[test]
fn failure_at_any_step_keeps_the_old_installation() {
    let steps = {
        let world = World::new();
        world.old_installation();
        assert_eq!(world.setup(&["--no-plasma"]).code, 0);
        let calls = world.fake.calls.borrow().len();
        calls
    };
    let mut rolled_back = [0, 0];
    for interrupt in [false, true] {
        for step in 0..steps {
            let world = World::new();
            world.old_installation();
            if interrupt {
                world.fake.interrupt_at.set(Some(step));
            } else {
                world.fake.fail_at.set(Some(step));
            }
            let ran = world.setup(&["--no-plasma"]);
            let call = world.fake.calls.borrow()[step].clone();
            let context = format!("interrupt={interrupt} step {step} ({call}): {}", ran.err);
            if ran.code == 0 {
                assert_eq!(
                    world.read(".local/bin/sunreactord"),
                    format!("sunreactord {VERSION}\n"),
                    "{context}"
                );
            } else {
                rolled_back[usize::from(interrupt)] += 1;
                world.assert_old_installation_intact(&context);
            }
        }
    }
    // Versions before and after, the unit's four checks, enable, start, ready.
    assert!(rolled_back.iter().all(|n| *n >= 8), "{rolled_back:?}");
}

#[test]
fn a_file_that_cannot_be_written_keeps_the_old_installation() {
    for blocked in [".local/bin/sunreactorctl", UNIT_FILE] {
        let world = World::new();
        world.old_installation();
        // A directory where the file belongs: the rename onto it fails.
        fs::remove_file(world.at(blocked)).expect("old file");
        fs::create_dir_all(world.at(blocked).join("x")).expect("block");
        let ran = world.setup(&["--no-plasma"]);
        assert_eq!(ran.code, 1, "{blocked}");
        assert!(ran.err.contains("Could not install"), "{}", ran.err);
        assert_eq!(world.read(".local/bin/sunreactord"), "old daemon");
        assert!(world.at(blocked).is_dir());
    }
    let mut world = World::new();
    world.fake.manager.set(false);
    world.set("XDG_CONFIG_HOME", world.top.path().join("config"));
    fs::create_dir_all(
        world
            .top
            .path()
            .join("config/autostart/sunreactord.desktop/x"),
    )
    .expect("block");
    let ran = world.setup(&["--no-plasma"]);
    assert_eq!(ran.code, 1, "{}", ran.err);
    assert!(!world.at(".local/bin/sunreactord").exists());
}

#[test]
fn an_incomplete_rollback_keeps_the_saved_files() {
    let world = World::new();
    world.old_installation();
    world.fake.daemon_alive.set(false);
    world.fake.fail.borrow_mut().push("--user stop".into());
    let ran = world.setup(&["--no-plasma"]);
    assert_eq!(ran.code, 1);
    assert!(
        ran.err.contains("did not become ready on IPC"),
        "{}",
        ran.err
    );
    let kept = ran
        .err
        .split("recovery files were retained at ")
        .nth(1)
        .and_then(|rest| rest.split(".\x1b").next())
        .expect("a directory");
    assert_eq!(
        fs::read_to_string(Path::new(kept).join("0")).expect("saved"),
        "old daemon"
    );
    fs::remove_dir_all(kept).expect("cleanup");
}

#[test]
fn a_wrong_release_changes_nothing() {
    let world = World::new();
    let ran = world.setup(&["--release", "v9.9.9"]);
    assert_eq!(ran.code, 1);
    assert!(
        ran.err.contains("expected 'sunreactord 9.9.9'"),
        "{}",
        ran.err
    );
    assert!(!world.at(".local").exists());
    let ran = world.setup(&["--release", "v1/../.."]);
    assert!(ran.err.contains("Invalid release tag"), "{}", ran.err);

    let dirty = format!("sunreactord {VERSION} (991d5e4bb5d7-dirty)\n");
    executable(&world.top.path().join("unpacked/sunreactord"), &dirty);
    let ran = world.setup(&[]);
    assert_eq!(ran.code, 1);
    assert!(ran.err.contains("-dirty"), "{}", ran.err);
    assert!(!world.at(".local").exists());
}

#[test]
fn options_and_paths_are_checked() {
    let mut world = World::new();
    let ran = world.setup(&["--frobnicate"]);
    assert_eq!(ran.code, 2);
    assert!(ran.err.contains("Unknown option: --frobnicate") && ran.err.contains("Usage:"));
    assert!(world.setup(&["--help"]).out.contains("--no-service"));
    world.set("HOME", "relative");
    assert!(world.setup(&[]).err.contains("HOME must be set"));
    world.vars.remove("HOME");
    assert!(world.setup(&[]).err.contains("HOME must be set"));
}

#[test]
fn no_service_never_calls_systemctl() {
    let world = World::new();
    let ran = world.setup(&["--no-service", "--no-plasma"]);
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert!(world.at(".local/bin/sunreactord").is_file());
    assert!(!world.fake.called("systemctl"));
    assert!(!world.at(UNIT_FILE).exists());
}

#[test]
fn staging_writes_only_below_destdir() {
    let mut world = World::new();
    let stage = world.top.path().join("stage");
    world.set("DESTDIR", &stage);
    let ran = world.setup(&[]);
    assert_eq!(ran.code, 0, "{}", ran.err);
    let staged = super::layout::under(&stage, &world.home());
    assert!(staged.join(".local/bin/sunreactorctl").is_file());
    assert!(staged.join(UNIT_FILE).is_file());
    assert!(!world.fake.called("systemctl"));
    assert!(!world.at(".local").exists());
}

#[test]
fn without_a_user_manager_the_daemon_starts_at_login_and_removal_takes_it_away() {
    let world = World::new();
    world.fake.manager.set(false);
    let ran = world.setup(&["--no-plasma"]);
    assert_eq!(ran.code, 0, "{}", ran.err);
    let entry = ".config/autostart/sunreactord.desktop";
    assert_eq!(mode(world.at(entry)), 0o644);
    let text = world.read(entry);
    let exec = format!("Exec={}", world.at(".local/bin/sunreactord").display());
    for line in [
        exec.as_str(),
        "X-GNOME-Autostart-enabled=true",
        "NoDisplay=true",
    ] {
        assert!(text.lines().any(|l| l == line), "{text}");
    }
    assert!(ran.err.contains("Start the daemon now with:"));
    assert_eq!(world.setup(&["--uninstall", "--quiet"]).code, 0);
    assert!(!world.at(entry).exists());
}

#[test]
fn removal_keeps_config_and_state_until_purged() {
    let mut world = World::new();
    world.set("XDG_STATE_HOME", world.top.path().join("state"));
    assert_eq!(world.setup(&["--no-plasma"]).code, 0);
    let config = world.at(".config/sunreactor/config.toml");
    let state = world.top.path().join("state/sunreactor/runtime-state.json");
    for file in [&config, &state, &world.at(".cache/sunreactor/entry")] {
        fs::create_dir_all(file.parent().expect("parent")).expect("dirs");
        fs::write(file, "x").expect("write");
    }
    assert_eq!(world.setup(&["--remove"]).code, 0);
    assert!(!world.at(".local/bin/sunreactord").exists());
    assert!(!world.at(".local/bin/sunreactorctl").exists());
    assert!(!world.at(UNIT_FILE).exists());
    assert!(world.fake.called("--user disable sunreactord.service"));
    assert!(config.is_file() && state.is_file());
    assert_eq!(world.setup(&["--uninstall", "--purge"]).code, 0);
    assert!(!config.exists() && !state.exists() && !world.at(".cache/sunreactor").exists());
}

#[test]
fn a_packaged_program_only_gets_the_per_user_part() {
    let world = World::new();
    let source = world.root().join("usr/bin");
    fs::create_dir_all(&source).expect("dir");
    for binary in ["sunreactord", "sunreactorctl"] {
        executable(&source.join(binary), &format!("{binary} {VERSION}\n"));
    }
    let ran = world.setup_from(source.clone(), &["--no-plasma"]);
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert!(!world.at(".local").exists() && !world.at(UNIT_FILE).exists());
    assert!(world.fake.called("--user enable sunreactord.service"));
    let ran = world.setup_from(source.clone(), &["--remove"]);
    assert!(source.join("sunreactord").is_file());
    assert!(ran.err.contains("your package manager"), "{}", ran.err);
}

#[test]
fn the_unit_names_and_escapes_the_user_paths() {
    let world = World::new();
    let home = world.home();
    let layout = super::layout::Layout {
        bin: home.join(".local/bin"),
        config_home: home.join("config with space/100%"),
        state_home: home.join("state"),
        cache_home: home.join("cache"),
        data_home: home.join("data"),
        home: home.clone(),
    };
    let unit = service::render_unit(&layout);
    let home = home.display();
    for line in [
        format!("Environment=XDG_CONFIG_HOME={home}/config\\x20with\\x20space/100%%"),
        format!("Environment=XDG_STATE_HOME={home}/state"),
        format!("ExecStart=\"{home}/.local/bin/sunreactord\""),
        format!("ExecReload=\"{home}/.local/bin/sunreactorctl\" reload-config"),
    ] {
        assert!(unit.lines().any(|l| l == line), "{line}\n{unit}");
    }
    assert!(!unit.contains('@'), "{unit}");
}

#[test]
fn hints_name_only_what_is_missing() {
    let mut world = World::new();
    let dev = world.root().join("dev");
    fs::create_dir_all(&dev).expect("dev");
    fs::write(dev.join("i2c-0"), "").expect("node");
    let hints = |world: &World| {
        let err = Buffer::default();
        let ctx = Ctx {
            vars: world.vars.clone(),
            root: world.root(),
            source: world.root(),
            runner: &world.fake,
            system: world.system,
            tty: false,
            quiet: false,
            interrupted: Arc::default(),
            out: RefCell::new(Box::new(Buffer::default())),
            err: RefCell::new(Box::new(err.clone())),
        };
        displays::dependency_hints(&ctx, Path::new("/b/sunreactorctl"));
        let text = String::from_utf8_lossy(&err.0.borrow()).into_owned();
        text
    };
    assert_eq!(hints(&world), "");

    fs::remove_file(dev.join("i2c-0")).expect("remove");
    world.system.distro = Distro::OpenSuse;
    world.system.ddcutil_rules = false;
    let text = hints(&world);
    assert!(text.contains("udev-rules, no /dev/i2c-* device"), "{text}");
    assert!(text.contains("    sudo zypper install ddcutil ddcutil-i2c-udev-rules"));
    assert!(text.contains("    sudo modprobe i2c-dev"));
    assert!(text.contains("udevadm trigger --subsystem-match=i2c-dev"));
    assert!(text.contains("/b/sunreactorctl doctor prints the fix"));
    assert!(
        !text.contains("--settle") && !text.contains("usermod"),
        "{text}"
    );

    // Only openSUSE ships the udev rule as a package of its own.
    world.system.distro = Distro::Arch;
    assert!(!hints(&world).contains("udev-rules"));
}

/// A release archive and its manifests for this machine's architecture.
fn prebuilt_release(world: &World, qt_floor: &str, translated: bool) {
    let assets = &world.fake.assets;
    let tree = world.top.path().join("widget-tree");
    let module = tree.join("qml/org/sunreactor/plasma");
    let contents = tree.join("package/contents");
    for dir in [&module, &contents.join("icons")] {
        fs::create_dir_all(dir).expect("dirs");
    }
    fs::write(module.join("qmldir"), "module org.sunreactor.plasma").expect("qmldir");
    for library in ["libsunreactorplugin.so", "libsunreactorpluginplugin.so"] {
        fs::write(module.join(library), "elf").expect("so");
    }
    fs::write(tree.join("package/metadata.json"), "{}").expect("metadata");
    fs::write(contents.join("icons/org.sunreactor.plasma.svg"), "<svg/>").expect("icon");
    if translated {
        let messages = contents.join("locale/tr/LC_MESSAGES");
        fs::create_dir_all(&messages).expect("locale");
        fs::write(
            messages.join("plasma_applet_org.sunreactor.plasma.mo"),
            "mo",
        )
        .expect("mo");
    }
    let archive = format!(
        "sunreactor-widget-1.0.0-linux-{}.tar.gz",
        std::env::consts::ARCH
    );
    let packed = std::process::Command::new("tar")
        .arg("czf")
        .arg(assets.join(&archive))
        .arg("-C")
        .arg(&tree)
        .args(["package", "qml"])
        .status()
        .expect("tar");
    assert!(packed.success());
    let abi = format!("{archive} 2.14 {qt_floor}\n");
    fs::write(assets.join("ABI-METADATA"), abi).expect("abi");
    let sums: String = [archive.as_str(), "ABI-METADATA"]
        .iter()
        .map(|name| {
            let out = std::process::Command::new("sha256sum")
                .arg(name)
                .current_dir(assets)
                .output()
                .expect("sha256sum");
            String::from_utf8_lossy(&out.stdout).into_owned()
        })
        .collect();
    fs::write(assets.join("SHA256SUMS"), sums).expect("sums");
}

/// A Plasma machine with Qt 6.10, installing release v1.0.0.
fn plasma_world() -> World {
    let world = World::new();
    fs::create_dir_all(world.root().join("usr/lib")).expect("lib");
    fs::write(world.root().join("usr/lib/libQt6Core.so.6.10.2"), "").expect("qt");
    world
        .fake
        .tools
        .borrow_mut()
        .extend(["plasmashell", "kpackagetool6", "curl", "ldd"]);
    for binary in ["sunreactord", "sunreactorctl"] {
        executable(
            &world.top.path().join("unpacked").join(binary),
            &format!("{binary} 1.0.0\n"),
        );
    }
    world
}

const INSTALL_PACKAGE: &str = ".local/share/plasma/plasmoids/org.sunreactor.plasma";

fn install_widget(world: &World) -> Ran {
    world.setup(&["--release", "v1.0.0", "--no-service"])
}

#[test]
fn the_prebuilt_widget_is_installed_with_translations_and_removed_whole() {
    let world = plasma_world();
    prebuilt_release(&world, "6.8", true);
    let ran = install_widget(&world);
    assert_eq!(ran.code, 0, "{}", ran.err);
    let package = world.at(INSTALL_PACKAGE);
    assert!(
        package
            .join("contents/locale/tr/LC_MESSAGES/plasma_applet_org.sunreactor.plasma.mo")
            .is_file(),
        "{}",
        ran.err
    );
    assert!(
        world
            .at(".local/lib64/qt6/qml/org/sunreactor/plasma/qmldir")
            .exists()
            || world
                .at(".local/lib/qt6/qml/org/sunreactor/plasma/qmldir")
                .exists()
    );
    assert!(world
        .at(".local/share/icons/hicolor/scalable/apps/org.sunreactor.plasma.svg")
        .is_file());
    assert!(!world.fake.called("cmake"));

    assert_eq!(world.setup(&["--remove", "--widget", "--purge"]).code, 0);
    let mut left = Vec::new();
    walk(&world.home(), &mut left);
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn a_prebuilt_widget_that_is_tampered_with_or_untranslated_installs_nothing() {
    for (translated, tamper, reason) in [
        (false, false, "no translations"),
        (true, true, "SHA-256 mismatch"),
    ] {
        let world = plasma_world();
        prebuilt_release(&world, "6.8", translated);
        if tamper {
            let archive = fs::read_dir(&world.fake.assets)
                .expect("assets")
                .flatten()
                .find(|e| e.file_name().to_string_lossy().ends_with(".gz"))
                .expect("archive")
                .path();
            fs::OpenOptions::new()
                .append(true)
                .open(archive)
                .and_then(|mut f| f.write_all(b"x"))
                .expect("tamper");
        }
        let ran = install_widget(&world);
        assert_eq!(ran.code, 0, "the daemon stays installed: {}", ran.err);
        assert!(ran.err.contains(reason), "{}", ran.err);
        assert!(ran.err.contains("the Plasma widget is not"));
        assert!(!world.at(INSTALL_PACKAGE).exists());
        assert!(
            !world.fake.called("archive/refs/tags"),
            "no source fallback"
        );
    }
}

#[test]
fn an_older_qt_builds_from_source_and_a_failing_build_keeps_the_old_widget() {
    let world = plasma_world();
    prebuilt_release(&world, "6.11", true);
    let ran = install_widget(&world);
    assert!(
        ran.err.contains("needs Qt 6.11 or newer (found: 6.10.2)"),
        "{}",
        ran.err
    );
    assert!(world.fake.called("archive/refs/tags/v1.0.0.tar.gz"));
    assert!(ran.err.contains("Could not download Plasma widget source"));
    assert!(!world.at(INSTALL_PACKAGE).exists());
}

#[test]
fn a_musl_system_builds_the_widget_from_source() {
    let world = plasma_world();
    prebuilt_release(&world, "6.8", true);
    world.fake.tools.borrow_mut().insert("musl");
    let ran = install_widget(&world);
    assert!(
        world.fake.called("archive/refs/tags/v1.0.0.tar.gz"),
        "{}",
        ran.err
    );
}

/// A checkout's widget source, as `--plasma-source` names it.
fn local_source(world: &World) -> String {
    let source = world.top.path().join("plasma-src");
    fs::create_dir_all(source.join("package")).expect("dirs");
    fs::write(source.join("CMakeLists.txt"), "").expect("cmake");
    fs::write(source.join("package/metadata.json"), "new").expect("metadata");
    source.display().to_string()
}

/// Of the three old backups and the new one, the newest two stay.
fn assert_two_backups_of_each_kind(root: &Path) {
    for kind in ["plasma-widget", "stale-plugin"] {
        let mut kept: Vec<String> = fs::read_dir(root)
            .expect("backups")
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with(kind))
            .collect();
        kept.sort();
        assert_eq!(kept.len(), 2, "{kept:?}");
        assert!(kept[0].contains("20030101"), "{kept:?}");
    }
}

#[test]
fn a_source_build_swaps_the_widget_and_keeps_the_old_one() {
    let world = plasma_world();
    world
        .fake
        .tools
        .borrow_mut()
        .extend(["cmake", "c++", "qtpaths6", "date", "pgrep"]);
    let source = local_source(&world);
    for (path, content) in [
        (format!("{INSTALL_PACKAGE}/metadata.json"), "old package"),
        (".local/lib/libsunreactorplugin.so".into(), "old plugin"),
        (
            ".local/lib/qml/org/sunreactor/plasma/qmldir".into(),
            "stale",
        ),
        (".cache/plasmashell/qmlcache/a.qmlc".into(), "stale"),
        (".cache/plasmashell/keep".into(), "keep"),
    ] {
        let path = world.at(&path);
        fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
        fs::write(path, content).expect("write");
    }
    let backups = ".local/share/sunreactor-backups";
    for year in ["2001", "2002", "2003"] {
        for kind in ["plasma-widget", "stale-plugin"] {
            fs::create_dir_all(world.at(&format!("{backups}/{kind}-{year}0101-000000-1")))
                .expect("old backup");
        }
    }
    let args = [
        "--release",
        "v1.0.0",
        "--no-service",
        "--plasma-source",
        &source,
    ];
    let ran = world.setup(&args);
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert_eq!(
        world.read(&format!("{INSTALL_PACKAGE}/metadata.json")),
        "new"
    );
    assert_eq!(
        world.read(".local/lib/libsunreactorplugin.so"),
        "new plugin"
    );
    let module = ".local/lib64/qt6/qml/org/sunreactor/plasma/qmldir";
    assert!(world.at(module).is_file(), "{}", ran.err);
    assert!(!world.at(".local/share/plasma/plasmoids/x").exists());
    assert_two_backups_of_each_kind(&world.at(backups));
    let stamp = format!("20261224-120000-{}", std::process::id());
    let widget = format!("{backups}/plasma-widget-{stamp}");
    assert_eq!(
        world.read(&format!("{widget}/package/metadata.json")),
        "old package"
    );
    assert_eq!(
        world.read(&format!("{widget}/files/lib/libsunreactorplugin.so")),
        "old plugin"
    );
    assert!(!world.at(".local/lib/qml/org/sunreactor/plasma").exists());
    assert!(ran.err.contains("Moved stale SunReactor plugin copy"));
    assert!(!world.at(".cache/plasmashell/qmlcache").exists());
    assert!(world.at(".cache/plasmashell/keep").is_file());
    assert!(ran.err.contains("plasmashell is currently running"));
    assert!(ran
        .err
        .contains("systemctl --user restart plasma-plasmashell.service"));
    assert!(ran.err.contains("plasmashell --replace"));
    let qml_dir = world.at(".local/lib64/qt6/qml").display().to_string();
    assert_eq!(
        world.read(".config/sunreactor/plasma-qml-dir"),
        format!("{qml_dir}\n")
    );
    assert!(world
        .read(".config/plasma-workspace/env/sunreactor.sh")
        .contains(&qml_dir));

    world.fake.tools.borrow_mut().remove("pgrep");
    world.fake.fail.borrow_mut().push("cmake -S".into());
    let ran = world.setup(&args);
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert!(
        ran.err.contains("The widget build failed. Full log:"),
        "{}",
        ran.err
    );
    assert!(world
        .at(".cache/sunreactor/plasma-widget-build.log")
        .is_file());
    assert_eq!(
        world.read(&format!("{INSTALL_PACKAGE}/metadata.json")),
        "new"
    );
}

#[test]
fn the_widget_is_skipped_where_it_is_not_wanted_and_the_plan_changes_nothing() {
    let world = plasma_world();
    let source = local_source(&world);
    let plan = world.setup(&["--dry-run", "--with-plasma"]);
    assert_eq!(plan.code, 0);
    for part in [
        "decision: install",
        "prebuilt sunreactor-widget",
        INSTALL_PACKAGE,
        "stale-plugin-",
        ".local/lib/qml",
        "qmlcache",
        "systemctl --user restart plasma-plasmashell.service",
    ] {
        assert!(plan.out.contains(part), "{part}: {}", plan.out);
    }
    let plan = world.setup(&["--dry-run", "--plasma-source", &source]);
    assert!(
        plan.out.contains(&format!("source:   {source}")),
        "{}",
        plan.out
    );
    assert!(!world.at(".local").exists() && !world.at(".config").exists());

    let off = world.setup(&["--no-service", "--release", "v1.0.0", "--no-plasma"]);
    assert!(
        off.err.contains("skipped: disabled by --no-plasma"),
        "{}",
        off.err
    );
    world.fake.tools.borrow_mut().remove("plasmashell");
    let auto = install_widget(&world);
    assert!(
        auto.err.contains("plasmashell or kpackagetool6 not found"),
        "{}",
        auto.err
    );
    assert!(!world.at(INSTALL_PACKAGE).exists());
}

#[test]
fn the_environment_script_adds_the_directory_once() {
    let script = plasma::environment_script("/h/.local/lib64/qt6/qml");
    let file = tempfile::NamedTempFile::new().expect("file");
    fs::write(file.path(), script).expect("write");
    let out = std::process::Command::new("sh")
        .args([
            "-c",
            ". \"$1\"; . \"$1\"; echo \"$QML_IMPORT_PATH|$QML2_IMPORT_PATH\"",
            "_",
        ])
        .arg(file.path())
        .env("QML_IMPORT_PATH", "/a:/h/.local/lib64/qt6/qml:/b")
        .env("QML2_IMPORT_PATH", "/other")
        .output()
        .expect("sh");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "/a:/h/.local/lib64/qt6/qml:/b|/h/.local/lib64/qt6/qml:/other"
    );
}

#[test]
fn versions_compare_by_number() {
    assert!(release::version_at_least("6.8", "6.10.2"));
    assert!(release::version_at_least("6.8", "6.8"));
    assert!(!release::version_at_least("6.8", "6.7.3"));
    assert!(!release::version_at_least("6.8", "6.x"));
    assert_eq!(release::normalize("v1.2.0-rc1").expect("tag"), "1.2.0-rc1");
    assert!(release::normalize("v.1").is_err());
}

#[test]
fn archives_with_links_or_escaping_members_are_refused() {
    struct Listing(&'static str);
    impl Runner for Listing {
        fn run(&self, _: &Cmd) -> io::Result<Output> {
            Ok(ok(self.0))
        }
        fn find(&self, _: &str) -> Option<PathBuf> {
            None
        }
    }
    let world = World::new();
    for (listing, accepted) in [
        (
            "-rw-r--r-- 0/0 1 1970-01-01 00:00 package/metadata.json\n",
            true,
        ),
        (
            "-rw-r--r-- 0/0 1 1970-01-01 00:00 SunReactor/../escape\n",
            false,
        ),
        ("-rw-r--r-- 0/0 1 1970-01-01 00:00 /etc/passwd\n", false),
        ("lrwxrwxrwx 0/0 0 1970-01-01 00:00 a -> b\n", false),
        ("hrw-r--r-- 0/0 0 1970-01-01 00:00 a link to b\n", false),
    ] {
        let runner = Listing(listing);
        let ctx = Ctx {
            vars: world.vars.clone(),
            root: world.root(),
            source: world.root(),
            runner: &runner,
            system: world.system,
            tty: false,
            quiet: false,
            interrupted: Arc::default(),
            out: RefCell::new(Box::new(Buffer::default())),
            err: RefCell::new(Box::new(Buffer::default())),
        };
        assert_eq!(
            release::check_members(&ctx, Path::new("a")).is_ok(),
            accepted,
            "{listing}"
        );
    }
}

/// Real processes: only the installed daemon is stopped. They are copies of
/// `bash`; a multi-call `sleep` goes by its name and would end at once.
#[test]
fn only_the_daemon_setup_installed_is_stopped_or_restarted() {
    use std::os::unix::process::ExitStatusExt;

    let world = World::new();
    let installed = world.at("bin");
    let other = world.at("other");
    let bash = RealRunner.find("bash").expect("bash");
    let never = world.at("never");
    let made = std::process::Command::new("mkfifo").arg(&never).status();
    assert!(made.expect("mkfifo").success());
    let start = |dir: &Path| {
        fs::create_dir_all(dir).expect("dir");
        fs::copy(&bash, dir.join("sunreactord")).expect("copy");
        loop {
            match std::process::Command::new(dir.join("sunreactord"))
                .args(["-c", "read -r -t 30 _ <>\"$0\"; exit 0"])
                .arg(&never)
                .spawn()
            {
                // Another test's fork still holds the copy open for writing.
                Err(e) if e.raw_os_error() == Some(26) => std::thread::yield_now(),
                child => {
                    let child = child.expect("spawn");
                    // `spawn` can return while `exe` still names this test
                    // binary; a daemon to be replaced has long been running.
                    let exe = format!("/proc/{}/exe", child.id());
                    while fs::read_link(&exe).is_ok_and(|link| !link.ends_with("sunreactord")) {
                        std::thread::yield_now();
                    }
                    return child;
                }
            }
        }
    };
    let ctx = Ctx {
        vars: world.vars.clone(),
        root: PathBuf::from("/"),
        source: world.root(),
        runner: &world.fake,
        system: world.system,
        tty: false,
        quiet: false,
        interrupted: Arc::default(),
        out: RefCell::new(Box::new(Buffer::default())),
        err: RefCell::new(Box::new(Buffer::default())),
    };
    let mut ours = start(&installed);
    let mut theirs = start(&other);
    service::stop_running_daemon(&ctx, &installed);
    assert_eq!(ours.wait().expect("wait").signal(), Some(15));
    assert!(theirs.try_wait().expect("wait").is_none());

    let mut old = start(&installed);
    let new = world.at("new");
    fs::write(&new, "new").expect("write");
    fs::rename(&new, installed.join("sunreactord")).expect("replace");
    let waiter = std::thread::spawn(move || old.wait().expect("wait"));
    service::restart_replaced_daemon(&ctx, &installed);
    assert_eq!(waiter.join().expect("join").signal(), Some(15));
    assert!(world.fake.called("bin/sunreactord"));
    theirs.kill().expect("kill");
    theirs.wait().expect("wait");
}

/// A packaged program, where only the unit is changed.
fn packaged(world: &World) -> PathBuf {
    let source = world.root().join("usr/bin");
    fs::create_dir_all(&source).expect("dir");
    for binary in ["sunreactord", "sunreactorctl"] {
        executable(&source.join(binary), &format!("{binary} {VERSION}\n"));
    }
    source
}

#[test]
fn a_packaged_service_that_fails_is_disabled_again() {
    let world = World::new();
    let source = packaged(&world);
    world.fake.fail.borrow_mut().push("--user start".into());
    let ran = world.setup_from(source, &["--no-plasma"]);
    assert_eq!(ran.code, 1);
    assert!(
        ran.err.contains("previous installation was restored"),
        "{}",
        ran.err
    );
    assert!(!world.fake.enabled.get());
}

#[test]
fn a_per_user_installation_beside_a_package_is_named_not_started() {
    let world = World::new();
    world.old_installation();
    let source = packaged(&world);
    let ran = world.setup_from(source.clone(), &["--no-plasma"]);
    assert_eq!(ran.code, 1);
    for part in [".local/bin/sunreactord", "setup --remove", "Nothing was"] {
        assert!(ran.err.contains(part), "{part}: {}", ran.err);
    }
    assert!(!world.fake.called("--user enable"));
    world.assert_old_installation_intact("refused");

    assert_eq!(world.setup_from(source.clone(), &["--remove"]).code, 0);
    assert!(!world.at(".local/bin/sunreactord").exists() && !world.at(UNIT_FILE).exists());
    assert_eq!(world.setup_from(source, &["--no-plasma"]).code, 0);
}

#[test]
fn a_rollback_puts_back_modes_and_links() {
    let world = World::new();
    world.old_installation();
    let daemon = world.at(".local/bin/sunreactord");
    fs::set_permissions(&daemon, fs::Permissions::from_mode(0o700)).expect("mode");
    let dotfile = world.at("dotfiles/sunreactord.service");
    fs::create_dir_all(dotfile.parent().expect("parent")).expect("dirs");
    fs::rename(world.at(UNIT_FILE), &dotfile).expect("move");
    std::os::unix::fs::symlink(&dotfile, world.at(UNIT_FILE)).expect("link");
    world.fake.fail.borrow_mut().push("--user restart".into());
    let ran = world.setup(&["--no-plasma"]);
    assert_eq!(ran.code, 1);
    assert_eq!(mode(daemon), 0o700);
    assert_eq!(
        fs::read_link(world.at(UNIT_FILE)).expect("still a link"),
        dotfile
    );
    assert_eq!(fs::read_to_string(&dotfile).expect("target"), OLD[2].1);
}

#[test]
fn a_widget_that_fails_half_way_is_put_back_whole() {
    let world = plasma_world();
    prebuilt_release(&world, "6.8", true);
    let metadata = format!("{INSTALL_PACKAGE}/metadata.json");
    let icon = ".local/share/icons/hicolor/scalable/apps/org.sunreactor.plasma.svg";
    for (path, content) in [(metadata.as_str(), "old package"), (icon, "")] {
        let path = world.at(path);
        fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
        fs::write(path, content).expect("write");
    }
    // A directory where a file belongs: the rename over it fails.
    fs::remove_file(world.at(icon)).expect("file");
    fs::create_dir_all(world.at(icon).join("taken")).expect("dir");
    let ran = install_widget(&world);
    assert!(
        ran.err.contains("previous widget was put back"),
        "{}",
        ran.err
    );
    assert_eq!(world.read(&metadata), "old package");
    let mut left = Vec::new();
    walk(&world.at(".local/lib64"), &mut left);
    walk(&world.at(".local/lib"), &mut left);
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn the_autostart_command_is_quoted_as_the_desktop_entry_asks() {
    for (path, value) in [
        ("/home/a/.local/bin/d", "/home/a/.local/bin/d"),
        ("/home/a b/d", "\"/home/a b/d\""),
        ("/home/100%/d", "/home/100%%/d"),
        ("/home/$x/d", "\"/home/\\\\$x/d\""),
    ] {
        assert_eq!(service::exec_value(Path::new(path)), value, "{path}");
    }
}

/// Where systemd is installed, it accepts the unit setup renders.
#[test]
fn systemd_accepts_the_rendered_unit() {
    let world = World::new();
    assert_eq!(world.setup(&["--no-plasma"]).code, 0);
    let unit = world.at(UNIT_FILE);
    let Ok(out) = std::process::Command::new("systemd-analyze")
        .args(["--user", "verify"])
        .arg(&unit)
        .env("XDG_RUNTIME_DIR", world.top.path())
        .output()
    else {
        return;
    };
    let complaints = String::from_utf8_lossy(&out.stderr);
    assert!(
        !complaints.contains(&unit.display().to_string()),
        "{complaints}"
    );
}

#[test]
fn the_unit_loads_from_a_home_with_any_name() {
    if RealRunner.find("systemd-analyze").is_none() {
        return;
    }
    for name in ["plain", "a$HOME", "ö ü", "o'brien"] {
        let top = tempfile::tempdir().expect("tempdir");
        let home = top.path().join(name);
        let layout = super::layout::Layout {
            bin: home.join(".local/bin"),
            config_home: home.join(".config"),
            state_home: home.join(".local/state"),
            cache_home: home.join(".cache"),
            data_home: home.join(".local/share"),
            home: home.clone(),
        };
        fs::create_dir_all(&layout.bin).expect("bin");
        for binary in ["sunreactord", "sunreactorctl"] {
            executable(&layout.bin.join(binary), "#!/bin/sh\n");
        }
        let unit = top.path().join("sunreactord.service");
        fs::write(&unit, service::render_unit(&layout)).expect("unit");
        let out = std::process::Command::new("systemd-analyze")
            .args(["--user", "verify"])
            .arg(&unit)
            .output()
            .expect("verify");
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        let ours: Vec<&str> = said
            .lines()
            .filter(|l| l.contains(top.path().to_str().unwrap()))
            .collect();
        assert!(out.status.success() && ours.is_empty(), "{name}: {said}");
    }
}

#[test]
fn building_from_source_ends_in_setup() {
    let readme = include_str!("../../README.md");
    let section = readme
        .split("<summary><b>Build from source</b></summary>")
        .nth(1)
        .and_then(|rest| rest.split("</details>").next())
        .expect("the section");
    assert!(section.contains("target/release/sunreactorctl setup"));
    assert!(!section.contains("contrib/systemd"), "{section}");
}

#[test]
fn a_relative_xdg_directory_is_never_purged() {
    let mut world = World::new();
    let relative = format!("relative-xdg-{}", std::process::id());
    world.set("XDG_DATA_HOME", &relative);
    let victim = PathBuf::from(&relative).join("sunreactor-backups/keep");
    fs::create_dir_all(victim.parent().unwrap()).expect("dir");
    fs::write(&victim, "x").expect("file");
    let ran = world.setup(&["--uninstall", "--purge"]);
    let kept = victim.is_file();
    let _ = fs::remove_dir_all(&relative);
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert!(kept, "a relative XDG_DATA_HOME was purged under the cwd");
}

#[test]
fn the_stale_sweep_keeps_the_plugin_under_any_spelling() {
    for spelled in [".local/lib/../lib64/qt6/qml", "link"] {
        let mut world = World::new();
        world.fake.tools.borrow_mut().extend([
            "plasmashell",
            "kpackagetool6",
            "cmake",
            "c++",
            "qtpaths6",
        ]);
        let installed = world.at(".local/lib64/qt6/qml");
        fs::create_dir_all(&installed).expect("qml");
        if spelled == "link" {
            std::os::unix::fs::symlink(&installed, world.at("link")).expect("link");
        }
        world.set("QML_IMPORT_PATH", world.at(spelled));
        let source = world.top.path().join("src/plasma");
        fs::create_dir_all(source.join("package")).expect("src");
        fs::write(source.join("CMakeLists.txt"), "").expect("cmake");
        fs::write(source.join("package/metadata.json"), "{}").expect("json");
        let source = source.display().to_string();
        let ran = world.setup(&["--plasma-source", &source]);
        assert!(
            installed.join("org/sunreactor/plasma/qmldir").is_file(),
            "{spelled}: {}",
            ran.err
        );
    }
}

#[test]
fn packaged_removal_keeps_a_unit_of_the_users_own() {
    let world = World::new();
    let source = world.root().join("usr/bin");
    fs::create_dir_all(&source).expect("dir");
    for binary in ["sunreactord", "sunreactorctl"] {
        executable(&source.join(binary), &format!("{binary} {VERSION}\n"));
    }
    let unit = world.at(UNIT_FILE);
    fs::create_dir_all(unit.parent().unwrap()).expect("dir");
    fs::write(&unit, "[Service]\nExecStart=/usr/bin/sunreactord --mine\n").expect("unit");
    world.setup_from(source, &["--remove"]);
    assert!(unit.is_file(), "the user's own unit is gone");
}

#[test]
fn purge_alone_is_refused_and_installs_nothing() {
    let world = World::new();
    let ran = world.setup(&["--purge", "--no-plasma"]);
    assert!(
        ran.code != 0 && !world.at(".local/bin/sunreactord").exists(),
        "installed instead: {}",
        ran.err
    );
}

#[test]
fn empty_and_relative_xdg_values_are_ignored() {
    for value in ["", "relative"] {
        let mut world = World::new();
        for name in ["XDG_CONFIG_HOME", "XDG_STATE_HOME", "XDG_DATA_HOME"] {
            world.set(name, value);
        }
        let ran = world.setup(&["--no-plasma"]);
        assert_eq!(ran.code, 0, "{}", ran.err);
        assert!(world.at(UNIT_FILE).is_file());
    }
}

#[test]
fn a_directory_in_place_of_a_binary_changes_nothing() {
    let world = World::new();
    fs::create_dir_all(world.at(".local/bin/sunreactord/kept")).expect("dir");
    let ran = world.setup(&["--no-plasma"]);
    assert_eq!(ran.code, 1);
    assert!(ran.err.contains("Nothing was changed"), "{}", ran.err);
    assert!(world.at(".local/bin/sunreactord/kept").is_dir());
}

/// Answers every command with one output and records the program names.
struct Says(Output, RefCell<Vec<String>>, &'static [&'static str]);

impl Runner for Says {
    fn run(&self, cmd: &Cmd) -> io::Result<Output> {
        self.1
            .borrow_mut()
            .push(cmd.program.to_string_lossy().into_owned());
        Ok(self.0.clone())
    }
    fn find(&self, program: &str) -> Option<PathBuf> {
        self.2.contains(&program).then(|| program.into())
    }
}

fn ctx_over<'a>(world: &World, runner: &'a Says) -> Ctx<'a> {
    Ctx {
        vars: world.vars.clone(),
        root: world.root(),
        source: PathBuf::new(),
        runner,
        system: world.system,
        tty: false,
        quiet: true,
        interrupted: Arc::default(),
        out: RefCell::new(Box::new(io::sink())),
        err: RefCell::new(Box::new(io::sink())),
    }
}

#[test]
fn only_a_successful_absolute_answer_names_the_system_qml_directory() {
    let world = World::new();
    for (code, stdout, taken) in [
        (0, "/opt/qt/qml\n", true),
        (1, "/opt/qt/qml\n", false),
        (0, "relative/qml\n", false),
        (0, "/opt/qt/qml\n/other\n", false),
    ] {
        let runner = Says(
            Output {
                code: Some(code),
                stdout: stdout.into(),
                stderr: String::new(),
            },
            RefCell::default(),
            &["qtpaths6"],
        );
        let found = super::plasma::system_qml_dir(&ctx_over(&world, &runner));
        assert_eq!(
            found == Path::new("/opt/qt/qml"),
            taken,
            "{stdout:?} {code}"
        );
    }
}

#[test]
fn the_icon_cache_is_rebuilt_only_with_the_tool_and_the_icons() {
    let world = World::new();
    let ran = |tools: &'static [&'static str], icons: bool| {
        let layout =
            super::layout::Layout::new(&ctx_over(&world, &Says(ok(""), RefCell::default(), &[])))
                .expect("layout");
        let hicolor = layout.data_home.join("icons/hicolor");
        let _ = fs::remove_dir_all(&hicolor);
        if icons {
            fs::create_dir_all(&hicolor).expect("icons");
        }
        let runner = Says(ok(""), RefCell::default(), tools);
        super::plasma::refresh_caches(&ctx_over(&world, &runner), &layout);
        let called = runner.1.borrow().clone();
        called.iter().any(|c| c == "gtk-update-icon-cache")
    };
    assert!(ran(&["gtk-update-icon-cache"], true));
    assert!(!ran(&["gtk-update-icon-cache"], false));
    assert!(!ran(&[], true));
}

#[test]
fn a_packaged_setup_rolls_back_only_what_it_touched() {
    // Failing before anything is asked of the manager: nothing to restore.
    for (fails, said) in [
        ("--user daemon-reload", "Nothing was changed."),
        // Enabling was attempted, starting was not.
        ("--user enable", "previous installation was restored"),
    ] {
        let world = World::new();
        let source = packaged(&world);
        world.fake.fail.borrow_mut().push(fails.into());
        let ran = world.setup_from(source, &["--no-plasma"]);
        assert_eq!(ran.code, 1);
        assert!(ran.err.contains(said), "{fails}: {}", ran.err);
    }
}

#[test]
fn a_packaged_widget_makes_a_per_user_copy_a_shadow() {
    let world = World::new();
    let source = packaged(&world);
    let copy = world.at(".local/share/plasma/plasmoids/org.sunreactor.plasma");
    fs::create_dir_all(&copy).expect("copy");
    let ran = world.setup_from(source.clone(), &["--no-plasma"]);
    assert_eq!(ran.code, 0, "{}", ran.err);
    // The package brought no widget, so this user still gets the widget step.
    assert!(ran.err.contains("Plasma widget skipped"), "{}", ran.err);
    fs::create_dir_all(
        world
            .root()
            .join("usr/share/plasma/plasmoids/org.sunreactor.plasma"),
    )
    .expect("packaged");
    let ran = world.setup_from(source, &["--no-plasma"]);
    assert_eq!(ran.code, 1);
    assert!(ran.err.contains("setup --remove --widget"), "{}", ran.err);
}

#[test]
fn the_dashboard_opens_only_on_a_terminal_that_wants_output() {
    for (tty, args, opens) in [
        (true, &["--no-plasma"][..], true),
        (true, &["--no-plasma", "--quiet"][..], false),
    ] {
        let mut world = World::new();
        world.tty = tty;
        assert_eq!(world.setup(args).code, 0);
        assert_eq!(world.fake.called("sunreactorctl tui"), opens, "{args:?}");
    }
}

#[test]
fn a_path_with_a_newline_or_a_quote_is_refused_before_anything_is_written() {
    for bad in ["a\nb", "a\"b"] {
        let mut world = World::new();
        world.set("XDG_STATE_HOME", world.top.path().join(bad));
        let ran = world.setup(&["--no-plasma"]);
        assert_eq!(ran.code, 1, "{bad:?}");
        assert!(ran.err.contains("STATE_HOME must not"), "{}", ran.err);
        assert!(!world.at(".local").exists());
    }
}

#[test]
fn removing_the_widget_keeps_the_users_own_environment_file() {
    let conf = ".config/environment.d/10-qml-import-path.conf";
    for own in [false, true] {
        let world = World::new();
        let text = if own {
            String::from("QML_IMPORT_PATH=\"/mine\"\n")
        } else {
            let dir = world.at(".local/lib64/qt6/qml");
            super::plasma::environment_conf(&dir.display().to_string())
        };
        fs::create_dir_all(world.at(conf).parent().expect("parent")).expect("dirs");
        fs::write(world.at(conf), &text).expect("conf");
        assert_eq!(world.setup(&["--uninstall", "--widget"]).code, 0);
        assert_eq!(world.at(conf).exists(), own, "{text}");
    }
}

#[test]
fn a_widget_left_behind_is_named_only_when_it_is_not_being_removed() {
    for (args, named) in [
        (&["--uninstall"][..], true),
        (&["--uninstall", "--widget"][..], false),
    ] {
        let world = World::new();
        fs::create_dir_all(world.at(".local/share/plasma/plasmoids/org.sunreactor.plasma"))
            .expect("widget");
        let ran = world.setup(args);
        assert_eq!(ran.err.contains("was left in place"), named, "{}", ran.err);
    }
}

#[test]
fn readiness_is_asked_as_often_as_told() {
    let mut world = World::new();
    world.set("SUNREACTOR_IPC_READY_ATTEMPTS", "2");
    world.fake.daemon_alive.set(false);
    assert_eq!(world.setup(&["--no-plasma"]).code, 1);
    let asked = world.fake.calls.borrow();
    assert_eq!(
        asked
            .iter()
            .filter(|c| c.ends_with("sunreactorctl status"))
            .count(),
        2
    );
}

#[test]
fn a_stopped_plasmashell_is_not_called_running() {
    let world = plasma_world();
    prebuilt_release(&world, "6.8", true);
    world.fake.tools.borrow_mut().insert("pgrep");
    world.fake.fail.borrow_mut().push("-x plasmashell".into());
    let ran = install_widget(&world);
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert!(!ran.err.contains("is currently running"), "{}", ran.err);
}

#[test]
fn the_real_runner_reports_exit_codes_and_finds_only_executables() {
    for io in [Io::Capture, Io::Inherit] {
        for (program, code) in [("true", 0), ("false", 1)] {
            let ran = RealRunner.run(&Cmd::new(program).io(io)).expect("run");
            assert_eq!(ran.code, Some(code), "{program} {io:?}");
        }
    }
    let ran = RealRunner
        .run(&Cmd::new("true").io(Io::Detach))
        .expect("run");
    assert!(ran.success());

    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("tool");
    fs::write(&file, "").expect("file");
    let name = file.to_str().expect("utf8");
    assert_eq!(RealRunner.find(name), None);
    executable(&file, "");
    assert_eq!(RealRunner.find(name), Some(file.clone()));
}

/// systemd refuses a backslash in the program it runs, and expands `$` in an
/// argument.
#[test]
fn a_unit_runs_an_awkward_path_and_an_impossible_one_is_refused() {
    let world = World::new();
    let ctx_layout = |home: &str| {
        let mut vars = world.vars.clone();
        vars.insert("HOME".into(), home.into());
        let ctx = Ctx {
            vars,
            root: world.root(),
            source: world.root(),
            runner: &world.fake,
            system: world.system,
            tty: false,
            quiet: false,
            interrupted: Arc::default(),
            out: RefCell::new(Box::new(Buffer::default())),
            err: RefCell::new(Box::new(Buffer::default())),
        };
        super::layout::Layout::new(&ctx).expect("layout")
    };
    let unit = service::render_unit(&ctx_layout("/h/a\\b$c"));
    assert!(
        unit.contains("ExecStart=/usr/bin/env \"/h/a\\\\b$$c/.local/bin/sunreactord\""),
        "{unit}"
    );
    assert!(ctx_layout("/h/a\\b$c").validate().is_ok());
    let refused = ctx_layout("/h/a\tb").validate().expect_err("refused");
    assert!(refused.to_string().contains("HOME"), "{refused}");
}
