//! The real daemon and CLI against a fake `ddcutil`, in private XDG
//! directories with `dry_run = true`: nothing can reach the user's session or
//! write to hardware.
#![cfg(target_os = "linux")]

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

const DENIED: &str = include_str!("fixtures/ddcutil/v3_0_2_denied.txt");
/// What the widget's client test parses; the daemon must send the same.
const WIDGET_FIXTURE: &str = include_str!("fixtures/ipc/status_denied.json");

struct Sandbox {
    dir: tempfile::TempDir,
    daemon: Option<Child>,
}

impl Sandbox {
    fn start(detect_output: &str, config: &str) -> Self {
        Self::start_with(detect_output, config, "*) exit 1 ;;")
    }

    /// `other` is the fake's answer to every command not named here.
    fn start_with(detect_output: &str, config: &str, other: &str) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        for sub in ["bin", "config/sunreactor", "state", "runtime", "cache"] {
            fs::create_dir_all(dir.path().join(sub)).expect("sandbox dir");
        }
        fs::set_permissions(
            dir.path().join("runtime"),
            fs::Permissions::from_mode(0o700),
        )
        .expect("runtime mode");
        fs::write(dir.path().join("detect.txt"), detect_output).expect("detect");
        fs::write(dir.path().join("config/sunreactor/config.toml"), config).expect("config");
        let ddcutil = dir.path().join("bin/ddcutil");
        fs::write(
            &ddcutil,
            format!(
                "#!/bin/sh\ncase \"$*\" in\n  *detect*) /bin/cat '{}' ;;\n  \
                 *capabilities*) echo '   Feature: 10 (Brightness)' ;;\n  \
                 {other}\nesac\n",
                dir.path().join("detect.txt").display()
            ),
        )
        .expect("fake ddcutil");
        fs::set_permissions(&ddcutil, fs::Permissions::from_mode(0o755)).expect("exec bit");

        let mut sandbox = Self { dir, daemon: None };
        sandbox.daemon = Some(
            sandbox
                .command(env!("CARGO_BIN_EXE_sunreactord"))
                .stdout(Stdio::null())
                .stderr(fs::File::create(sandbox.path("daemon.log")).expect("log"))
                .spawn()
                .expect("daemon"),
        );
        sandbox
    }

    fn command(&self, program: &str) -> Command {
        let root = self.dir.path();
        let mut command = Command::new(program);
        command
            .env_clear()
            .env("PATH", root.join("bin"))
            .env("HOME", root)
            .env("XDG_CONFIG_HOME", root.join("config"))
            .env("XDG_STATE_HOME", root.join("state"))
            .env("XDG_CACHE_HOME", root.join("cache"))
            .env("XDG_RUNTIME_DIR", root.join("runtime"));
        command
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.dir.path().join(relative)
    }

    /// Polls `status` until `ready` accepts the body.
    fn status_until(&self, ready: impl Fn(&Value) -> bool) -> Value {
        let socket = self.path("runtime/sunreactor/control.sock");
        let started = Instant::now();
        let mut last = Value::Null;
        while started.elapsed() < Duration::from_secs(20) {
            if let Some(status) = request_status(&socket) {
                if ready(&status) {
                    return status;
                }
                last = status;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let log = fs::read_to_string(self.path("daemon.log")).unwrap_or_default();
        panic!("daemon never reached the expected status: {last:#}\n{log}");
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        if let Some(mut daemon) = self.daemon.take() {
            let _ = daemon.kill();
            let _ = daemon.wait();
        }
    }
}

fn request_status(socket: &Path) -> Option<Value> {
    let mut stream = UnixStream::connect(socket).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    stream
        .write_all(b"{\"version\":1,\"request\":\"status\"}\n")
        .ok()?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).ok()?;
    let response: Value = serde_json::from_str(&line).ok()?;
    response.get("status").cloned()
}

#[test]
fn denied_detect_reaches_ipc_and_cli() {
    let sandbox = Sandbox::start(
        DENIED,
        "[daemon]\ndry_run = true\ndesktop_idle_sync = false\n\n\
         [[monitors]]\nlogical_id = \"desk\"\nbackend = \"ddc\"\nserial = \"SN123\"\nconnector = \"card1-DP-1\"\n",
    );
    let status = sandbox.status_until(|status| status["monitors"][0]["problem"].is_object());

    let expected: Value = serde_json::from_str(WIDGET_FIXTURE).expect("fixture");
    let problem = &status["monitors"][0]["problem"];
    for field in ["code", "message"] {
        assert_eq!(problem[field], expected["problem"][field], "{field}");
    }
    let fix = problem["fix"].as_str().expect("fix command");
    // The exact command depends on the machine the test runs on.
    assert!(fix.contains("i2c"), "{fix}");
    assert_eq!(status["display_problem"]["code"], "i2c_permission_denied");
    // The verdicts the widget draws from, decided by the daemon.
    assert_eq!(status["blocking_problem"]["code"], "i2c_permission_denied");
    assert_eq!(status["monitors"][0]["state"], "unavailable");
    assert_eq!(status["monitors"][0]["drivable"], false);
    assert!(
        status["monitors"][0]["target_percent"].is_u64(),
        "{status:#}"
    );

    let output = sandbox
        .command(env!("CARGO_BIN_EXE_sunreactorctl"))
        .arg("status")
        .output()
        .expect("sunreactorctl");
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        text.contains("    problem: i2c_permission_denied: Permission denied"),
        "{text}"
    );
    assert!(text.contains(" state=unavailable"), "{text}");
    assert!(text.contains(&format!("    fix: {fix}")), "{text}");
}

#[test]
fn first_run_adopts_the_detected_display_with_safe_limits() {
    let sandbox = Sandbox::start(
        "Display 1\n   I2C bus:  /dev/i2c-4\n   DRM connector:  card1-DP-1\n   \
         Monitor:  DEL:DELL U2720Q:SN123\n",
        "[daemon]\ndry_run = true\ndesktop_idle_sync = false\n",
    );
    let status = sandbox.status_until(|status| {
        status["monitors"]
            .as_array()
            .is_some_and(|monitors| monitors.iter().any(|monitor| monitor["backend"] == "ddc"))
    });
    let monitor = status["monitors"]
        .as_array()
        .and_then(|monitors| monitors.iter().find(|monitor| monitor["backend"] == "ddc"))
        .expect("adopted monitor");
    assert_eq!(monitor["min_pct"], 15);
    assert_eq!(monitor["max_pct"], 50);
    let config = fs::read_to_string(sandbox.path("config/sunreactor/config.toml")).expect("config");
    assert!(config.contains("SN123"), "{config}");
}

/// `systemctl stop` while `ddcutil` hangs: the daemon kills it, starts no
/// other one and is gone within two seconds.
#[test]
fn a_hung_ddcutil_does_not_hold_up_the_stop() {
    let dir = tempfile::tempdir().expect("tempdir");
    let calls = dir.path().join("calls");
    // Every command but `detect` notes its own pid and hangs.
    let hang = format!("*) echo $$ >> '{}'; exec /bin/sleep 30 ;;", calls.display());
    let mut sandbox = Sandbox::start_with(
        "Display 1\n   I2C bus:  /dev/i2c-4\n   DRM connector:  card9-DP-9\n   \
         Monitor:  DEL:DELL U2720Q:SN123\n",
        "[daemon]\ndesktop_idle_sync = false\n\n\
         [[monitors]]\nlogical_id = \"desk\"\nbackend = \"ddc\"\nserial = \"SN123\"\n",
        &hang,
    );
    let pids = || fs::read_to_string(&calls).unwrap_or_default();
    let started = Instant::now();
    while pids().is_empty() {
        assert!(started.elapsed() < Duration::from_secs(20), "nothing hung");
        std::thread::sleep(Duration::from_millis(20));
    }
    let before = pids();

    let mut daemon = sandbox.daemon.take().expect("daemon");
    let asked = Instant::now();
    let pid = daemon.id().to_string();
    let sent = Command::new("kill").args(["-TERM", &pid]).status();
    assert!(sent.is_ok_and(|status| status.success()));
    while daemon.try_wait().expect("wait").is_none() {
        if asked.elapsed() > Duration::from_secs(2) {
            let _ = daemon.kill();
            panic!("still running two seconds after SIGTERM");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(pids(), before, "a new command was started");
    for child in before.lines() {
        assert!(!Path::new("/proc").join(child).exists(), "{child} lives");
    }
}
