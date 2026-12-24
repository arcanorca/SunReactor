use std::fmt;
use std::io::{self, Read};
use std::process::{Child, Command, Stdio};

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread::{self, JoinHandle};

#[cfg(target_os = "linux")]
use rustix::process::{waitid, Pid, WaitId, WaitidOptions};

#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::time::{Duration, Instant};

const POLL_INTERVAL: Duration = Duration::from_millis(10);
/// Maximum bytes captured per output stream before the command is killed.
const MAX_CAPTURE_BYTES: usize = 1024 * 1024;
/// How long to wait for a SIGKILLed child before abandoning it to a reaper.
const REAP_GRACE: Duration = Duration::from_secs(2);
/// How often a reader waiting on a quiet pipe looks whether to give up.
#[cfg(target_os = "linux")]
const READER_POLL_MS: i32 = 50;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CommandOutput {
    pub(crate) stdout: String,
    pub(crate) stderr: String,
    pub(crate) exit_code: Option<i32>,
}

impl CommandOutput {
    pub(crate) fn success(&self) -> bool {
        self.exit_code == Some(0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CommandError {
    Missing {
        program: String,
    },
    Timeout {
        program: String,
        after: Duration,
        stdout: String,
        stderr: String,
    },
    Io {
        program: String,
        message: String,
    },
}

impl std::error::Error for CommandError {}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing { program } => write!(f, "{program} is not installed"),
            Self::Timeout {
                program,
                after,
                stdout,
                stderr,
            } => {
                let detail = first_non_empty_line(stderr)
                    .or_else(|| first_non_empty_line(stdout))
                    .unwrap_or_else(|| String::from("process timed out"));
                write!(
                    f,
                    "{program} timed out after {}s: {detail}",
                    after.as_secs()
                )
            }
            Self::Io { program, message } => write!(f, "{program}: {message}"),
        }
    }
}

pub(crate) trait ProcessRunner {
    fn run(
        &self,
        program: &str,
        args: &[String],
        timeout: Duration,
    ) -> Result<CommandOutput, CommandError>;

    /// The desktop and logind brightness paths, where this runner has them.
    #[cfg(target_os = "linux")]
    fn desktop(&self) -> Option<&crate::backends::desktop::Link> {
        None
    }
}

static STOPPING: OnceLock<Arc<AtomicBool>> = OnceLock::new();

/// Once `stopping` is set (a signal handler may do that at any moment), the
/// running command is killed and no new one is started. For the daemon, so
/// that a hung `ddcutil` does not hold up its exit. Set once per process.
pub fn cancel_commands_on(stopping: Arc<AtomicBool>) {
    let _ = STOPPING.set(stopping);
}

pub(crate) fn stopping() -> bool {
    STOPPING
        .get()
        .is_some_and(|flag| flag.load(Ordering::Relaxed))
}

pub(crate) struct RealProcessRunner;

impl ProcessRunner for RealProcessRunner {
    #[cfg(target_os = "linux")]
    fn desktop(&self) -> Option<&crate::backends::desktop::Link> {
        crate::backends::desktop::link()
    }

    fn run(
        &self,
        program: &str,
        args: &[String],
        timeout: Duration,
    ) -> Result<CommandOutput, CommandError> {
        if stopping() {
            return Err(CommandError::Io {
                program: program.to_owned(),
                message: String::from("not started: stopping"),
            });
        }
        let mut command = Command::new(program);
        // Parsers read what the programs print: keep it untranslated.
        command.args(args).env("LC_ALL", "C");
        let deadline = Instant::now()
            .checked_add(timeout)
            .unwrap_or_else(Instant::now);
        supervise(command, program, timeout, &mut || {
            Instant::now() >= deadline || stopping()
        })
    }
}

/// Runs `command` as an isolated process group while retaining ownership of its
/// direct child until cleanup is complete. Stdout and stderr are drained
/// concurrently (each capped at [`MAX_CAPTURE_BYTES`]) so verbose children
/// cannot block on full pipes. The group is killed once `expired` says so;
/// cleanup is then bounded by [`REAP_GRACE`]: a child stuck in uninterruptible
/// sleep is handed to a detached reaper thread instead of blocking the caller.
/// `timeout` only names the deadline in the error.
fn supervise(
    mut command: Command,
    program: &str,
    timeout: Duration,
    expired: &mut dyn FnMut() -> bool,
) -> Result<CommandOutput, CommandError> {
    let failed = |message: String| CommandError::Io {
        program: program.to_owned(),
        message,
    };
    // A child in its own process group would be stopped, not answered, if it
    // tried to read from a terminal.
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    command.process_group(0);
    let mut child = command
        .spawn()
        .map_err(|error| map_spawn_error(program, &error))?;

    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        let _ = terminate_process_group(&child);
        abandon_to_reaper(child);
        return Err(failed(String::from("failed to capture output")));
    };
    let overflow = Arc::new(AtomicBool::new(false));
    let stop = Arc::new(AtomicBool::new(false));
    let stdout = spawn_reader(stdout, Arc::clone(&overflow), Arc::clone(&stop));
    let stderr = spawn_reader(stderr, Arc::clone(&overflow), Arc::clone(&stop));

    let exited = loop {
        if overflow.load(Ordering::Acquire) {
            break false;
        }
        match child_exited_without_reaping(&child) {
            Ok(true) => break true,
            Ok(false) if expired() => break false,
            Ok(false) => thread::sleep(POLL_INTERVAL),
            Err(error) => {
                let _ = terminate_process_group(&child);
                stop.store(true, Ordering::Release);
                abandon_to_reaper(child);
                return Err(failed(error.to_string()));
            }
        }
    };

    // The non-reaping observation guarantees the direct child is still waitable
    // while this numeric process-group signal is sent. A direct child can exit
    // while a same-group descendant still owns the capture pipes, so the group
    // is closed before the readers are joined.
    let group_error = terminate_process_group(&child).err();
    let grace_deadline = Instant::now() + REAP_GRACE;
    if !wait_reaped_bounded(&mut child, grace_deadline) {
        // Uninterruptible child: never block the caller on it.
        stop.store(true, Ordering::Release);
        abandon_to_reaper(child);
        let message = format!(
            "child did not exit {}s after SIGKILL; abandoned to reaper",
            REAP_GRACE.as_secs()
        );
        return Err(if exited {
            failed(message)
        } else {
            CommandError::Timeout {
                program: program.to_owned(),
                after: timeout,
                stdout: String::new(),
                stderr: message,
            }
        });
    }
    let status = child.try_wait().ok().flatten();
    let stdout = join_reader_bounded(stdout, &stop, program, "stdout", grace_deadline);
    let stderr = join_reader_bounded(stderr, &stop, program, "stderr", grace_deadline);
    for outcome in [&stdout, &stderr] {
        if let ReaderOutcome::Failed(error) = outcome {
            return Err(error.clone());
        }
    }
    if let Some(error) = group_error {
        return Err(failed(format!(
            "failed to terminate the process group: {error}"
        )));
    }
    if !exited {
        return Err(CommandError::Timeout {
            program: program.to_owned(),
            after: timeout,
            stdout: stdout.into_text(),
            stderr: stderr.into_text(),
        });
    }
    if matches!(stdout, ReaderOutcome::Stuck) || matches!(stderr, ReaderOutcome::Stuck) {
        return Err(failed(String::from(
            "output pipe did not close after child exit",
        )));
    }
    let status = status.ok_or_else(|| failed(String::from("failed to reap completed child")))?;
    Ok(CommandOutput {
        stdout: stdout.into_text(),
        stderr: stderr.into_text(),
        exit_code: status.code(),
    })
}

/// Polls `try_wait` until the child is reaped or `deadline` passes.
fn wait_reaped_bounded(child: &mut Child, deadline: Instant) -> bool {
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) => {}
            // ECHILD and friends: nothing left to wait for.
            Err(_) => return true,
        }
        let now = Instant::now();
        if now >= deadline {
            return false;
        }
        thread::sleep(POLL_INTERVAL.min(deadline - now));
    }
}

/// Hands a child that would not die to a detached thread that blocks on `wait`,
/// so the zombie is reaped whenever the kernel finally releases it and the
/// caller never blocks.
fn abandon_to_reaper(mut child: Child) {
    let spawned = thread::Builder::new()
        .name(String::from("process-reaper"))
        .spawn(move || {
            let _ = child.wait();
        });
    if let Err(error) = spawned {
        tracing::warn!(error = %error, "process_reaper_spawn_failed");
    }
}

enum ReaderOutcome {
    Text(String),
    Failed(CommandError),
    Stuck,
}

impl ReaderOutcome {
    fn into_text(self) -> String {
        match self {
            Self::Text(text) => text,
            Self::Failed(_) | Self::Stuck => String::new(),
        }
    }
}

fn join_reader_bounded(
    handle: JoinHandle<io::Result<Vec<u8>>>,
    stop: &AtomicBool,
    program: &str,
    stream: &str,
    deadline: Instant,
) -> ReaderOutcome {
    loop {
        if handle.is_finished() {
            return match join_reader(handle, program, stream) {
                Ok(text) => ReaderOutcome::Text(text),
                Err(error) => ReaderOutcome::Failed(error),
            };
        }
        let now = Instant::now();
        if now >= deadline {
            // Something outside the process group still holds the pipe. The
            // reader notices within one poll and ends.
            stop.store(true, Ordering::Release);
            return ReaderOutcome::Stuck;
        }
        thread::sleep(POLL_INTERVAL.min(deadline - now));
    }
}

#[cfg(target_os = "linux")]
fn child_exited_without_reaping(child: &Child) -> io::Result<bool> {
    let pid = Pid::from_child(child);
    let status = waitid(
        WaitId::Pid(pid),
        WaitidOptions::EXITED | WaitidOptions::NOHANG | WaitidOptions::NOWAIT,
    )?;
    // Only exits are asked for, so any report is one: a normal exit or a signal.
    Ok(status.is_some())
}

#[cfg(target_os = "windows")]
#[allow(clippy::unnecessary_wraps)]
fn child_exited_without_reaping(child: &Child) -> io::Result<bool> {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    };

    let pid = child.id();
    let handle = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        )
    };
    if handle.is_null() {
        return Ok(true);
    }
    let wait_res = unsafe { WaitForSingleObject(handle, 0) };
    unsafe { CloseHandle(handle) };
    Ok(wait_res == WAIT_OBJECT_0)
}

#[cfg(unix)]
fn terminate_process_group(child: &std::process::Child) -> io::Result<()> {
    let pgid = child.id() as libc::pid_t;
    let result = unsafe { libc::kill(-pgid, libc::SIGKILL) };
    if result == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    // The group emptied with its leader's exit.
    if error.raw_os_error() == Some(libc::ESRCH) {
        Ok(())
    } else {
        Err(error)
    }
}

#[cfg(target_os = "windows")]
fn terminate_process_group(child: &std::process::Child) -> io::Result<()> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};

    let pid = child.id();
    let handle = unsafe { OpenProcess(PROCESS_TERMINATE, 0, pid) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    let res = unsafe { TerminateProcess(handle, 1) };
    unsafe { CloseHandle(handle) };
    if res != 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn map_spawn_error(program: &str, error: &io::Error) -> CommandError {
    if error.kind() == io::ErrorKind::NotFound {
        CommandError::Missing {
            program: program.to_owned(),
        }
    } else {
        CommandError::Io {
            program: program.to_owned(),
            message: error.to_string(),
        }
    }
}

/// The reading end of a child's output.
trait Pipe: Read + Send + 'static {
    /// Waits briefly for data or end of file. A platform without such a wait
    /// reports ready and blocks in the read.
    fn readable(&self) -> bool;
}

#[cfg(target_os = "linux")]
impl<T: Read + Send + std::os::fd::AsFd + 'static> Pipe for T {
    fn readable(&self) -> bool {
        use rustix::event::{poll, PollFd, PollFlags};
        let mut fds = [PollFd::new(self, PollFlags::IN)];
        // Anything else wrong with the descriptor surfaces in the read.
        !matches!(
            poll(&mut fds, READER_POLL_MS),
            Ok(0) | Err(rustix::io::Errno::INTR)
        )
    }
}

#[cfg(not(target_os = "linux"))]
impl<T: Read + Send + 'static> Pipe for T {
    fn readable(&self) -> bool {
        true
    }
}

fn spawn_reader(
    mut reader: impl Pipe,
    overflow: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
) -> JoinHandle<io::Result<Vec<u8>>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let mut chunk = [0_u8; 8192];
        while !stop.load(Ordering::Acquire) {
            if !reader.readable() {
                continue;
            }
            let read = match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(read) => read,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            };
            if bytes.len() + read > MAX_CAPTURE_BYTES {
                // Dropping the reader closes the pipe; the supervisor sees the
                // flag and terminates the process group.
                overflow.store(true, Ordering::Release);
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("output exceeded {MAX_CAPTURE_BYTES} bytes"),
                ));
            }
            bytes.extend_from_slice(&chunk[..read]);
        }
        Ok(bytes)
    })
}

fn join_reader(
    handle: JoinHandle<io::Result<Vec<u8>>>,
    program: &str,
    stream: &str,
) -> Result<String, CommandError> {
    let bytes = handle
        .join()
        .map_err(|_| CommandError::Io {
            program: program.to_owned(),
            message: format!("{stream} reader thread panicked"),
        })?
        .map_err(|error| CommandError::Io {
            program: program.to_owned(),
            message: format!("failed to read {stream}: {error}"),
        })?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

pub(crate) fn command_failure_detail(output: &CommandOutput) -> String {
    first_non_empty_line(&output.stderr)
        .or_else(|| first_non_empty_line(&output.stdout))
        .unwrap_or_else(|| match output.exit_code {
            Some(code) => format!("exit code {code}"),
            None => String::from("killed by a signal"),
        })
}

pub(crate) fn first_non_empty_line(value: &str) -> Option<String> {
    value.lines().find_map(|line| {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_owned())
        }
    })
}

#[cfg(unix)]
#[cfg(test)]
mod tests {
    use super::{
        child_exited_without_reaping, supervise, Command, CommandError, CommandOutput,
        ProcessRunner, RealProcessRunner, MAX_CAPTURE_BYTES,
    };
    use std::collections::VecDeque;
    use std::io::{self, Read, Write};
    use std::os::unix::process::CommandExt;
    use std::path::Path;
    use std::process::Stdio;
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    /// Only a bound on a broken test; nothing here waits this long otherwise.
    const PATIENCE: Duration = Duration::from_mins(1);

    fn shell(script: &str, arg: &Path) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script, "sunreactor-test"]).arg(arg);
        command
    }

    /// Runs `script` and lets its deadline pass the moment it creates `$1/ready`,
    /// so a slow machine only makes the test slower, never different.
    fn expire_when_ready(script: &str, dir: &Path) -> Result<CommandOutput, CommandError> {
        let ready = dir.join("ready");
        let started = Instant::now();
        supervise(
            shell(script, dir),
            "sh",
            Duration::from_secs(1),
            &mut || ready.exists() || started.elapsed() > PATIENCE,
        )
    }

    /// Runs `script` with a deadline it never meets.
    fn run_to_end(script: &str, dir: &Path) -> Result<CommandOutput, CommandError> {
        supervise(shell(script, dir), "sh", PATIENCE, &mut || false)
    }

    fn workdir() -> tempfile::TempDir {
        tempfile::tempdir().expect("temp dir")
    }

    /// True once the process is gone or only its exit status is left.
    fn is_dead(dir: &Path) -> bool {
        let pid = std::fs::read_to_string(dir.join("pid")).expect("pid should be recorded");
        let stat = Path::new("/proc").join(pid.trim()).join("stat");
        let deadline = Instant::now() + PATIENCE;
        while Instant::now() < deadline {
            let Ok(stat) = std::fs::read_to_string(&stat) else {
                return true;
            };
            if stat
                .rsplit_once(") ")
                .is_some_and(|(_, rest)| rest.starts_with(['Z', 'X']))
            {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    #[test]
    fn normal_completion_captures_stdout_and_stderr() {
        let output = run_to_end("printf normal-out; printf normal-err >&2", workdir().path())
            .expect("command should complete");
        assert!(output.success());
        assert_eq!(output.exit_code, Some(0));
        assert_eq!(output.stdout, "normal-out");
        assert_eq!(output.stderr, "normal-err");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn non_reaping_observation_leaves_child_waitable_until_final_wait() {
        let mut child = Command::new("sh")
            .args(["-c", "exit 23"])
            .process_group(0)
            .spawn()
            .expect("child should spawn");

        let deadline = Instant::now() + PATIENCE;
        while Instant::now() < deadline {
            if child_exited_without_reaping(&child).expect("waitid should work") {
                let status = child.wait().expect("final wait should reap child");
                assert_eq!(status.code(), Some(23));
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = child.kill();
        let _ = child.wait();
        panic!("child did not exit within the test bound");
    }

    #[test]
    fn a_child_killed_by_a_signal_is_an_exit_not_a_timeout() {
        let output = run_to_end("printf partial; kill -SEGV $$", workdir().path())
            .expect("a crashed child has finished");
        assert_eq!(output.exit_code, None);
        assert_eq!(output.stdout, "partial");
        assert_eq!(super::command_failure_detail(&output), "partial");
        let silent = CommandOutput {
            stdout: String::new(),
            stderr: String::new(),
            exit_code: None,
        };
        assert_eq!(super::command_failure_detail(&silent), "killed by a signal");
    }

    #[test]
    fn timeout_kills_and_reaps_direct_child() {
        let dir = workdir();
        let error = expire_when_ready(
            "printf '%s' $$ > \"$1/pid\"; printf before-timeout; printf error-before-timeout >&2; \
             : > \"$1/ready\"; exec sleep 600",
            dir.path(),
        )
        .expect_err("long-running command should time out");
        let CommandError::Timeout { stdout, stderr, .. } = error else {
            panic!("long-running command did not time out: {error:?}");
        };
        assert_eq!(stdout, "before-timeout");
        assert_eq!(stderr, "error-before-timeout");
        // Reaped, not left as a zombie.
        let pid = std::fs::read_to_string(dir.path().join("pid")).expect("pid");
        assert!(!Path::new("/proc").join(pid).exists());
    }

    #[test]
    fn inherited_pipe_writer_is_cleaned_after_direct_child_exit() {
        let dir = workdir();
        let output = run_to_end(
            "(printf descendant-marker; : > \"$1/written\"; exec sleep 600) & \
             printf '%s' $! > \"$1/pid\"; while [ ! -e \"$1/written\" ]; do sleep 0.01; done; \
             printf direct-marker",
            dir.path(),
        )
        .expect("direct child should exit normally");
        assert!(output.stdout.contains("direct-marker"));
        assert!(output.stdout.contains("descendant-marker"));
        assert!(is_dead(dir.path()));
    }

    #[test]
    fn timeout_with_inherited_pipe_writer_cleans_process_group() {
        let dir = workdir();
        let error = expire_when_ready(
            "(printf descendant-marker; : > \"$1/written\"; exec sleep 600) & \
             printf '%s' $! > \"$1/pid\"; while [ ! -e \"$1/written\" ]; do sleep 0.01; done; \
             printf direct-marker; : > \"$1/ready\"; exec sleep 600",
            dir.path(),
        )
        .expect_err("direct child should time out");
        let CommandError::Timeout { stdout, .. } = error else {
            panic!("long-running command did not time out: {error:?}");
        };
        assert!(stdout.contains("direct-marker"));
        assert!(stdout.contains("descendant-marker"));
        assert!(is_dead(dir.path()));
    }

    #[test]
    fn timeout_path_handles_output_larger_than_pipe_buffers() {
        let error = expire_when_ready(
            "dd if=/dev/zero bs=1k count=512 2>/dev/null; \
             dd if=/dev/zero bs=1k count=512 >&2 2>/dev/null; : > \"$1/ready\"; exec sleep 600",
            workdir().path(),
        )
        .expect_err("command should time out after producing large output");
        let CommandError::Timeout { stdout, stderr, .. } = error else {
            panic!("large-output command did not time out: {error:?}");
        };
        assert_eq!(stdout.len(), 512 * 1024);
        assert_eq!(stderr.len(), 512 * 1024);
    }

    #[test]
    fn repeated_timeouts_return_without_accumulating_workers() {
        for _ in 0..8 {
            let error = RealProcessRunner
                .run(
                    "sh",
                    &[String::from("-c"), String::from("exec sleep 600")],
                    Duration::from_millis(50),
                )
                .expect_err("command should time out");
            assert!(matches!(error, CommandError::Timeout { .. }));
        }
    }

    #[test]
    fn output_over_the_cap_kills_the_child_and_is_an_error() {
        for redirect in ["", ">&2"] {
            let error = run_to_end(
                &format!("dd if=/dev/zero bs=1k count=2048 {redirect} 2>/dev/null; exec sleep 600"),
                workdir().path(),
            )
            .expect_err("oversized output must be an error");
            let CommandError::Io { message, .. } = error else {
                panic!("expected Io error, got {error:?}");
            };
            assert!(message.contains("exceeded"), "{message}");
        }
    }

    #[test]
    fn output_exactly_at_the_cap_is_kept() {
        let count = MAX_CAPTURE_BYTES / 1024;
        let output = run_to_end(
            &format!("dd if=/dev/zero bs=1k count={count} 2>/dev/null"),
            workdir().path(),
        )
        .expect("the cap itself is allowed");
        assert_eq!(output.stdout.len(), MAX_CAPTURE_BYTES);
    }

    #[test]
    fn a_reader_that_is_given_up_closes_its_pipe_instead_of_leaking() {
        // A quiet writer that stays: what an escaped descendant looks like.
        let mut child = Command::new("cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("cat should spawn");
        let pipe = child.stdout.take().expect("piped");
        let stop = Arc::new(AtomicBool::new(false));
        let handle = super::spawn_reader(pipe, Arc::default(), Arc::clone(&stop));

        let outcome = super::join_reader_bounded(handle, &stop, "cat", "stdout", Instant::now());
        assert!(matches!(outcome, super::ReaderOutcome::Stuck));

        // With the reading end gone, the writer's next byte ends it.
        let mut stdin = child.stdin.take().expect("piped");
        let deadline = Instant::now() + PATIENCE;
        while child.try_wait().expect("wait").is_none() {
            assert!(Instant::now() < deadline, "the reader is still there");
            let _ = stdin.write_all(b"x");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_child_gets_no_input_and_an_untranslated_locale() {
        let args = [
            String::from("-c"),
            String::from("cat; printf %s \"$LC_ALL\""),
        ];
        let output = RealProcessRunner
            .run("sh", &args, PATIENCE)
            .expect("cat sees end of input at once");
        assert_eq!(output.stdout, "C");
    }

    #[test]
    fn abandoned_child_is_reaped_by_detached_thread() {
        let mut child = Command::new("cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .expect("child should spawn");
        let stdin = child.stdin.take();
        let pid = child.id().to_string();
        assert!(!super::wait_reaped_bounded(
            &mut child,
            Instant::now() + Duration::from_millis(20)
        ));
        super::abandon_to_reaper(child);
        drop(stdin);
        let deadline = Instant::now() + PATIENCE;
        while Path::new("/proc").join(&pid).exists() {
            assert!(
                Instant::now() < deadline,
                "abandoned child {pid} left a zombie"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn missing_executable_preserves_missing_error() {
        let error = RealProcessRunner
            .run(
                "/sunreactor/nonexistent/process",
                &[],
                Duration::from_secs(1),
            )
            .expect_err("missing executable should fail");
        assert!(matches!(error, CommandError::Missing { .. }));
    }

    #[test]
    fn nonzero_exit_preserves_output_and_exit_code() {
        let output = run_to_end(
            "printf failed-out; printf failed-err >&2; exit 23",
            workdir().path(),
        )
        .expect("spawn should succeed despite nonzero exit");
        assert!(!output.success());
        assert_eq!(output.exit_code, Some(23));
        assert_eq!(output.stdout, "failed-out");
        assert_eq!(output.stderr, "failed-err");
    }

    #[test]
    fn errors_say_which_program_and_what_it_last_said() {
        let timeout = |stdout: &str, stderr: &str| {
            CommandError::Timeout {
                program: String::from("ddcutil"),
                after: Duration::from_secs(8),
                stdout: stdout.to_owned(),
                stderr: stderr.to_owned(),
            }
            .to_string()
        };
        assert_eq!(timeout("out", "\nerr\n"), "ddcutil timed out after 8s: err");
        assert_eq!(timeout("out", ""), "ddcutil timed out after 8s: out");
        assert_eq!(
            timeout("", ""),
            "ddcutil timed out after 8s: process timed out"
        );
        let program = String::from("ddcutil");
        assert_eq!(
            CommandError::Missing {
                program: program.clone()
            }
            .to_string(),
            "ddcutil is not installed"
        );
        let message = String::from("broken");
        assert_eq!(
            CommandError::Io { program, message }.to_string(),
            "ddcutil: broken"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_pipe_held_from_outside_the_group_is_an_error_not_half_an_answer() {
        for held in [">/dev/null", "2>/dev/null"] {
            let dir = workdir();
            let script = format!(
                "setsid sh -c 'echo $$ > \"$1/pid\"; : > \"$1/ready\"; exec sleep 600' sh \"$1\" \
                 {held} & while [ ! -e \"$1/ready\" ]; do sleep 0.01; done; printf answer"
            );
            let result = run_to_end(&script, dir.path());
            let pid = std::fs::read_to_string(dir.path().join("pid")).expect("pid");
            let _ = Command::new("kill").arg(pid.trim()).status();
            let Err(CommandError::Io { message, .. }) = result else {
                panic!("{held}: {result:?}");
            };
            assert!(message.contains("did not close"), "{message}");
        }
    }

    #[test]
    fn a_reader_told_to_stop_ends_while_its_writer_stays_quiet() {
        let mut child = Command::new("cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("cat should spawn");
        let pipe = child.stdout.take().expect("piped");
        let stop = Arc::new(AtomicBool::new(false));
        let handle = super::spawn_reader(pipe, Arc::default(), Arc::clone(&stop));
        // Long enough for the reader to be waiting on the pipe.
        std::thread::sleep(Duration::from_millis(100));
        stop.store(true, std::sync::atomic::Ordering::Release);
        let deadline = Instant::now() + PATIENCE;
        while !handle.is_finished() {
            assert!(Instant::now() < deadline, "the reader is still waiting");
            std::thread::sleep(Duration::from_millis(5));
        }
        drop(child.stdin.take());
        let _ = child.wait();
    }

    /// Always readable to `poll`; answers from a script.
    struct Scripted(std::fs::File, VecDeque<io::Result<usize>>);

    impl Read for Scripted {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            self.1.pop_front().unwrap_or(Ok(0))
        }
    }

    #[cfg(target_os = "linux")]
    impl std::os::fd::AsFd for Scripted {
        fn as_fd(&self) -> std::os::fd::BorrowedFd<'_> {
            self.0.as_fd()
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn an_interrupted_read_goes_on_and_any_other_error_is_reported() {
        let read = |replies: [io::Result<usize>; 2]| {
            let script = Scripted(
                std::fs::File::open("/dev/null").expect("/dev/null"),
                replies.into_iter().collect(),
            );
            super::spawn_reader(script, Arc::default(), Arc::default())
                .join()
                .expect("reader")
        };
        let interrupted = || Err(io::Error::from(io::ErrorKind::Interrupted));
        assert_eq!(read([interrupted(), Ok(3)]).expect("goes on").len(), 3);
        let broken = read([Err(io::Error::other("broken")), Ok(3)]);
        assert_eq!(broken.expect_err("reported").to_string(), "broken");
    }

    #[test]
    fn a_child_outside_a_group_of_its_own_has_nothing_to_kill() {
        let mut child = Command::new("true").spawn().expect("spawn");
        super::terminate_process_group(&child).expect("no such group is not a failure");
        let _ = child.wait();
    }
}
