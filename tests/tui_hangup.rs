//! Closing the terminal ends the TUI quickly, saves a pending edit and exits
//! with status 0. Runs on a pseudo-terminal, with no daemon and no hardware.
#![cfg(all(target_os = "linux", feature = "tui"))]

use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

const CONFIG: &str = "[[monitors]]\nlogical_id = \"desk\"\nbackend = \"ddc\"\n\
                      transition_gamma = 1.0\nserial = \"NONE\"\n";

/// The terminal side of a new pseudo-terminal, and the program's side.
fn pseudo_terminal() -> (File, OwnedFd) {
    let size = libc::winsize {
        ws_row: 30,
        ws_col: 100,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    let (mut master, mut slave) = (0, 0);
    // SAFETY: both descriptors are written before they are used, and owned here.
    unsafe {
        let made = libc::openpty(
            &raw mut master,
            &raw mut slave,
            std::ptr::null_mut(),
            std::ptr::null(),
            &raw const size,
        );
        assert_eq!(made, 0, "openpty");
        // The program must not hold its own terminal open.
        assert_eq!(libc::fcntl(master, libc::F_SETFD, libc::FD_CLOEXEC), 0);
        assert_eq!(libc::fcntl(slave, libc::F_SETFD, libc::FD_CLOEXEC), 0);
        (File::from_raw_fd(master), OwnedFd::from_raw_fd(slave))
    }
}

/// Reads until `wanted` was printed, answering the terminal queries.
fn read_until(terminal: &mut File, wanted: &str) {
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut seen = Vec::new();
    let mut chunk = [0; 4096];
    while !String::from_utf8_lossy(&seen).contains(wanted) {
        assert!(
            Instant::now() < deadline,
            "never printed {wanted:?}: {}",
            String::from_utf8_lossy(&seen)
        );
        let mut ready = libc::pollfd {
            fd: terminal.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one valid entry.
        if unsafe { libc::poll(&raw mut ready, 1, 100) } < 1 {
            continue;
        }
        let read = terminal.read(&mut chunk).expect("terminal");
        seen.extend_from_slice(&chunk[..read]);
        if chunk[..read].windows(3).any(|w| w == b"\x1b[c") {
            terminal.write_all(b"\x1b[?62c").expect("answer");
        }
    }
}

fn wait(child: &mut Child, limit: Duration) -> Option<ExitStatus> {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        if let Some(status) = child.try_wait().expect("wait") {
            return Some(status);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    None
}

/// `controlling`: the terminal sends `SIGHUP` when it closes. Without it only
/// the closed file says so.
fn closing_the_terminal(controlling: bool) {
    let home = tempfile::tempdir().expect("tempdir");
    let config = home.path().join(".config/sunreactor/config.toml");
    fs::create_dir_all(config.parent().expect("parent")).expect("config dir");
    fs::write(&config, CONFIG).expect("config");
    let runtime = home.path().join("run");
    fs::create_dir(&runtime).expect("runtime dir");
    fs::set_permissions(&runtime, fs::Permissions::from_mode(0o700)).expect("mode");

    let (mut terminal, side) = pseudo_terminal();
    let stdio = || Stdio::from(side.try_clone().expect("descriptor"));
    let mut command = Command::new(env!("CARGO_BIN_EXE_sunreactorctl"));
    command
        .arg("tui")
        .env_clear()
        .env("HOME", home.path())
        .env("XDG_RUNTIME_DIR", &runtime)
        .env("PATH", "/nonexistent")
        .env("TERM", "xterm-256color")
        .env("LANG", "C.UTF-8")
        .stdin(stdio())
        .stdout(stdio())
        .stderr(stdio());
    if controlling {
        // SAFETY: only async-signal-safe calls between fork and exec.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY, 0) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
    let mut child = command.spawn().expect("tui");
    drop(command);
    drop(side);

    read_until(&mut terminal, "Offline");
    // The second page, then one step of the curve: saved only after a pause.
    terminal.write_all(b"2").expect("key");
    read_until(&mut terminal, "Gamma");
    // `?` is handled right after the step, so once help shows the edit is made
    // and still pending.
    terminal.write_all(b"\x1b[C?").expect("keys");
    read_until(&mut terminal, "Everywhere");
    drop(terminal);

    let status = wait(&mut child, Duration::from_secs(5));
    if status.is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    assert_eq!(
        status.and_then(|status| status.code()),
        Some(0),
        "controlling terminal: {controlling}"
    );
    let saved = fs::read_to_string(&config).expect("config");
    assert!(saved.contains("transition_gamma = 1.05"), "{saved}");
}

#[test]
fn closing_the_controlling_terminal_ends_the_tui_with_the_edit_saved() {
    closing_the_terminal(true);
}

#[test]
fn a_terminal_that_hangs_up_without_a_signal_ends_the_tui_too() {
    closing_the_terminal(false);
}
