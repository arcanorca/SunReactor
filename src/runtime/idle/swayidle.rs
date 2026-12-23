//! `swayidle` for wlroots compositors without `ext-idle-notify` support here.

use super::command::cli_binary;
use super::watcher::IdleWatcher;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

/// Spawns `swayidle` as a long-lived child process. swayidle natively
/// monitors Wayland idle events and executes `sunreactorctl idle-dim`
/// on timeout and `sunreactorctl idle-wake` on resume.
///
/// Returns `None` if swayidle is not installed or fails to start.
pub(super) fn spawn(timeout_minutes: u64) -> Option<IdleWatcher> {
    let timeout_seconds = timeout_minutes.checked_mul(60)?;

    // SAFETY: pre_exec sets PR_SET_PDEATHSIG so the child is killed when the
    // daemon exits. This is called between fork() and exec() where only
    // async-signal-safe operations are permitted; prctl is safe here.
    let child = match unsafe {
        Command::new("swayidle")
            .arg("-w")
            .arg("timeout")
            .arg(timeout_seconds.to_string())
            .arg(format!("{} idle-dim", cli_binary().display()))
            .arg("resume")
            .arg(format!("{} idle-wake", cli_binary().display()))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            })
            .spawn()
    } {
        Ok(child) => child,
        Err(error) => {
            tracing::info!(
                reason = %format!("failed to start swayidle: {error}"),
                "idle_watcher_swayidle_skipped"
            );
            return None;
        }
    };

    tracing::info!(strategy = "swayidle", "idle_watcher_started");

    Some(IdleWatcher::process(child))
}
