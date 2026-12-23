//! The idle dim is asked for over IPC, like any other client would.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// `sunreactorctl` installed next to the running daemon, falling back to
/// `PATH`. User services often run without `~/.local/bin` on `PATH`.
pub(super) fn cli_binary() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(crate::CLI_BINARY)))
        .filter(|path| path.is_file())
        .unwrap_or_else(|| PathBuf::from(crate::CLI_BINARY))
}

/// Fires a `sunreactorctl` subcommand (`idle-dim` or `idle-wake`) as a
/// short-lived child process. Failures are logged but do not stop the
/// polling loop.
pub(super) fn fire_sunreactorctl(subcommand: &str) {
    let result = Command::new(cli_binary())
        .arg(subcommand)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();

    match result {
        Ok(mut child) => {
            // Wait up to 10 s for the command to complete, then abandon.
            let start = Instant::now();
            let deadline = Duration::from_secs(10);
            loop {
                match child.try_wait() {
                    Ok(Some(_)) => break,
                    Ok(None) => {
                        if start.elapsed() >= deadline {
                            tracing::info!(
                                cmd = subcommand,
                                "xprintidle_poll_sunreactorctl_timeout"
                            );
                            let _ = child.kill();
                            let _ = child.wait();
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    Err(error) => {
                        tracing::info!(
                            cmd = subcommand,
                            error = %error,
                            "xprintidle_poll_sunreactorctl_error"
                        );
                        let _ = child.kill();
                        let _ = child.wait();
                        break;
                    }
                }
            }
        }
        Err(error) => {
            tracing::info!(
                cmd = subcommand,
                error = %error,
                "xprintidle_poll_sunreactorctl_spawn_failed"
            );
        }
    }
}
