//! What the daemon writes to its log (ticks, failed writes, bad connections)
//! and how much of it.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tracing::{error, info};
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::{fmt, reload, Registry};

use crate::apply::{ApplyRecord, ApplyStatus};
use crate::backends::FailureKind;
use crate::config::LogLevel;
use crate::ipc;
use crate::runtime::orchestrator::{DaemonRuntime, RuntimeError, TickReport};

/// Maximum size of `sunreactord.log` before rotating to `sunreactord.log.old`
/// (total disk usage stays bounded at roughly twice this limit).
pub const DAEMON_LOG_MAX_BYTES: u64 = 1024 * 1024;
pub const DAEMON_LOG_FILE_NAME: &str = "sunreactord.log";

/// Small append-only log writer that rotates `path` to `<path>.old` once it
/// would exceed `max_bytes`.
#[derive(Clone)]
pub struct RotatingLogWriter {
    inner: Arc<Mutex<RotatingLogState>>,
}

struct RotatingLogState {
    path: PathBuf,
    backup: PathBuf,
    max_bytes: u64,
    size: u64,
    file: Option<File>,
}

impl RotatingLogWriter {
    pub fn open(path: PathBuf, max_bytes: u64) -> io::Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut backup = path.as_os_str().to_owned();
        backup.push(".old");
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        let size = file.metadata().map_or(0, |m| m.len());
        Ok(Self {
            inner: Arc::new(Mutex::new(RotatingLogState {
                path,
                backup: PathBuf::from(backup),
                max_bytes: max_bytes.max(1024),
                size,
                file: Some(file),
            })),
        })
    }

    pub fn write_line(&self, line: &str) {
        let mut writer = self.make_writer_for();
        let _ = writeln!(writer, "{line}");
    }

    fn make_writer_for(&self) -> RotatingLogHandle {
        RotatingLogHandle {
            inner: Arc::clone(&self.inner),
        }
    }
}

pub struct RotatingLogHandle {
    inner: Arc<Mutex<RotatingLogState>>,
}

impl Write for RotatingLogHandle {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut state = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.size > 0 && state.size.saturating_add(buf.len() as u64) > state.max_bytes {
            state.file.take();
            let _ = fs::remove_file(&state.backup);
            let _ = fs::rename(&state.path, &state.backup);
            state.file = OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .open(&state.path)
                .ok();
            state.size = 0;
        }
        if let Some(file) = state.file.as_mut() {
            let written = file.write(buf)?;
            state.size = state.size.saturating_add(written as u64);
            Ok(written)
        } else {
            Ok(buf.len())
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        let mut state = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(file) = state.file.as_mut() {
            file.flush()?;
        }
        Ok(())
    }
}

impl<'a> fmt::MakeWriter<'a> for RotatingLogWriter {
    type Writer = RotatingLogHandle;

    fn make_writer(&'a self) -> Self::Writer {
        self.make_writer_for()
    }
}

/// Reads the last `max_lines` non-empty lines of `path` (bounded to the tail
/// 64 KiB so a large log cannot bloat a report).
#[must_use]
pub fn read_log_tail(path: &Path, max_lines: usize) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    let start = bytes.len().saturating_sub(64 * 1024);
    let text = String::from_utf8_lossy(&bytes[start..]);
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines.is_empty() {
        return None;
    }
    let keep = lines.len().saturating_sub(max_lines);
    Some(lines[keep..].join("\n"))
}

/// Changes how much the daemon logs while it runs.
pub type LogLevelHandle = reload::Handle<LevelFilter, Registry>;

/// The daemon's log: compact lines on `writer`, at `info` until the config has
/// been read.
///
/// Install it with `set_global_default`, not `init`: `init` would also pass on
/// the `log` records of dependencies, and the HTTP client logs request URLs,
/// which carry the weather API key.
pub fn daemon_subscriber<W>(writer: W) -> (impl tracing::Subscriber + Send + Sync, LogLevelHandle)
where
    W: for<'writer> fmt::MakeWriter<'writer> + Send + Sync + 'static,
{
    let (level, handle) = reload::Layer::new(LevelFilter::INFO);
    let lines = fmt::layer()
        .compact()
        .with_ansi(false)
        .with_target(false)
        .with_writer(writer);
    (Registry::default().with(level).with(lines), handle)
}

impl DaemonRuntime {
    /// From now on the log follows `[daemon] log_level`, across reloads.
    pub fn follow_log_level(&mut self, handle: LogLevelHandle) {
        self.log_level_handle = Some(handle);
        self.apply_log_level();
    }

    pub(super) fn apply_log_level(&self) {
        let Some(handle) = &self.log_level_handle else {
            return;
        };
        let level = match self.config.daemon.log_level {
            LogLevel::Error => LevelFilter::ERROR,
            LogLevel::Warn => LevelFilter::WARN,
            LogLevel::Info => LevelFilter::INFO,
            LogLevel::Debug => LevelFilter::DEBUG,
            LogLevel::Trace => LevelFilter::TRACE,
        };
        if let Err(error) = handle.reload(level) {
            tracing::warn!(error = %error, "log_level_unchanged");
        }
    }
}

/// How the drain loop reacts to an error from `accept()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(any(unix, windows)), allow(dead_code))]
pub(super) enum AcceptErrorAction {
    /// One connection was bad (foreign UID, peer reset, configure failure):
    /// log it, drop it, keep serving.
    DropConnection,
    /// Resource exhaustion (EMFILE/ENFILE/ENOMEM/ENOBUFS): back off briefly,
    /// then keep serving.
    BackOff,
    /// The listener itself is unusable: the only case that stops the loop.
    ListenerDead,
}

pub(super) const ACCEPT_BACKOFF: Duration = Duration::from_millis(50);

pub(super) fn classify_ipc_accept_error(error: &ipc::IpcError) -> AcceptErrorAction {
    #[cfg(not(any(unix, windows)))]
    let _ = error;
    #[cfg(unix)]
    if let ipc::IpcError::Io { source, .. } = error {
        match source.raw_os_error() {
            Some(code)
                if [libc::EMFILE, libc::ENFILE, libc::ENOMEM, libc::ENOBUFS].contains(&code) =>
            {
                return AcceptErrorAction::BackOff;
            }
            Some(code)
                if [
                    libc::EBADF,
                    libc::EINVAL,
                    libc::ENOTSOCK,
                    libc::EFAULT,
                    libc::EOPNOTSUPP,
                ]
                .contains(&code) =>
            {
                return AcceptErrorAction::ListenerDead;
            }
            _ => {}
        }
    }
    #[cfg(windows)]
    if let ipc::IpcError::Io { source, .. } = error {
        if let Some(code) = source.raw_os_error() {
            return classify_windows_accept_error_code(code as u32);
        }
    }
    AcceptErrorAction::DropConnection
}

#[cfg(windows)]
fn classify_windows_accept_error_code(code: u32) -> AcceptErrorAction {
    use windows_sys::Win32::Foundation::{
        ERROR_INVALID_FUNCTION, ERROR_INVALID_HANDLE, ERROR_NOT_ENOUGH_MEMORY,
        ERROR_NO_SYSTEM_RESOURCES, ERROR_OUTOFMEMORY, ERROR_PIPE_BUSY, ERROR_TOO_MANY_OPEN_FILES,
    };
    match code {
        ERROR_TOO_MANY_OPEN_FILES
        | ERROR_NOT_ENOUGH_MEMORY
        | ERROR_OUTOFMEMORY
        | ERROR_NO_SYSTEM_RESOURCES
        | ERROR_PIPE_BUSY => AcceptErrorAction::BackOff,
        ERROR_INVALID_HANDLE | ERROR_INVALID_FUNCTION => AcceptErrorAction::ListenerDead,
        _ => AcceptErrorAction::DropConnection,
    }
}

#[cfg(all(test, windows))]
mod windows_accept_tests {
    use super::*;
    use windows_sys::Win32::Foundation::{
        ERROR_ACCESS_DENIED, ERROR_BROKEN_PIPE, ERROR_INVALID_FUNCTION, ERROR_INVALID_HANDLE,
        ERROR_NOT_ENOUGH_MEMORY, ERROR_NO_DATA, ERROR_NO_SYSTEM_RESOURCES, ERROR_OUTOFMEMORY,
        ERROR_PIPE_BUSY, ERROR_PIPE_NOT_CONNECTED, ERROR_TOO_MANY_OPEN_FILES,
    };

    #[test]
    fn windows_accept_errors_classify_bad_clients_as_drop_not_dead() {
        for code in [
            ERROR_ACCESS_DENIED,
            ERROR_BROKEN_PIPE,
            ERROR_NO_DATA,
            ERROR_PIPE_NOT_CONNECTED,
        ] {
            let err = ipc::IpcError::Io {
                target: String::from(r"\\.\pipe\SunReactor\test"),
                source: std::io::Error::from_raw_os_error(code as i32),
            };
            assert_eq!(
                classify_ipc_accept_error(&err),
                AcceptErrorAction::DropConnection
            );
        }
        for code in [
            ERROR_TOO_MANY_OPEN_FILES,
            ERROR_NOT_ENOUGH_MEMORY,
            ERROR_OUTOFMEMORY,
            ERROR_NO_SYSTEM_RESOURCES,
            ERROR_PIPE_BUSY,
        ] {
            let err = ipc::IpcError::Io {
                target: String::from(r"\\.\pipe\SunReactor\test"),
                source: std::io::Error::from_raw_os_error(code as i32),
            };
            assert_eq!(classify_ipc_accept_error(&err), AcceptErrorAction::BackOff);
        }
        for code in [ERROR_INVALID_HANDLE, ERROR_INVALID_FUNCTION] {
            let err = ipc::IpcError::Io {
                target: String::from(r"\\.\pipe\SunReactor\test"),
                source: std::io::Error::from_raw_os_error(code as i32),
            };
            assert_eq!(
                classify_ipc_accept_error(&err),
                AcceptErrorAction::ListenerDead
            );
        }
    }
}

/// Minimum gap between two logged accept errors; the rest are counted.
const ACCEPT_ERROR_LOG_INTERVAL: Duration = Duration::from_secs(10);

/// Logs per-connection accept errors at most once per
/// [`ACCEPT_ERROR_LOG_INTERVAL`], reporting how many were suppressed.
#[derive(Debug, Default)]
pub(super) struct AcceptLog {
    last: Option<Instant>,
    suppressed: u64,
}

impl AcceptLog {
    pub(super) fn note(&mut self, error: &ipc::IpcError, action: AcceptErrorAction) {
        let now = Instant::now();
        if self
            .last
            .is_some_and(|at| now.duration_since(at) < ACCEPT_ERROR_LOG_INTERVAL)
        {
            self.suppressed += 1;
            return;
        }
        self.last = Some(now);
        tracing::warn!(
            error = %error,
            action = ?action,
            suppressed_since_last_log = std::mem::take(&mut self.suppressed),
            "ipc_accept_error; connection dropped"
        );
    }
}

pub(super) fn log_tick(report: &TickReport) {
    let degraded_monitors = report
        .apply_summary
        .records
        .iter()
        .filter(|record| {
            matches!(
                record.status,
                ApplyStatus::Failed | ApplyStatus::SkippedBackoff
            )
        })
        .count();

    info!(
        tick_duration_ms = report.tick_duration.as_millis(),
        monitors_evaluated = report.monitors_evaluated,
        writes_attempted = report.apply_summary.attempted,
        writes_skipped = report.apply_summary.skipped,
        writes_succeeded = report.apply_summary.succeeded,
        failures = report.apply_summary.failed,
        transient_failures = report.apply_summary.transient_failures,
        persistent_failures = report.apply_summary.persistent_failures,
        backoff_skips = report.apply_summary.backoff_skips,
        degraded_monitors = degraded_monitors,
        solar_elevation_deg = format!("{:.2}", report.solar.elevation_deg),
        manual_override = report.manual_override_active,
        suspended = report.suspended,
        weather_modifier = report.weather_modifier_applied,
        "tick"
    );

    for record in &report.apply_summary.records {
        if record.status == ApplyStatus::Failed {
            log_apply_failure(record);
        }
    }
}

pub(super) fn log_tick_error(error: &RuntimeError) {
    error!(
        recoverable = true,
        error_kind = runtime_error_kind(error),
        error = %error,
        "tick_failed"
    );
}

fn log_apply_failure(record: &ApplyRecord) {
    let failure_kind = match record.failure_kind {
        Some(FailureKind::Transient) => "transient",
        Some(FailureKind::Persistent) => "persistent",
        None => "unknown",
    };
    let should_log = record
        .consecutive_failures
        .is_none_or(should_log_failure_count);

    if !should_log {
        return;
    }

    let backend = record.backend.map_or_else(
        || String::from("unknown"),
        |b| format!("{b:?}").to_ascii_lowercase(),
    );

    if let Some(until_epoch_s) = record.backoff_until_epoch_s {
        error!(
            logical_id = %record.logical_id,
            backend = %backend,
            failure_kind = failure_kind,
            requested_percent = record.requested_percent,
            applied_percent = record.applied_percent,
            attempts = record.attempts,
            consecutive_failures = record.consecutive_failures.unwrap_or(0),
            detail = %record.detail,
            backoff_until_epoch_s = until_epoch_s,
            "apply_failed"
        );
    } else {
        error!(
            logical_id = %record.logical_id,
            backend = %backend,
            failure_kind = failure_kind,
            requested_percent = record.requested_percent,
            applied_percent = record.applied_percent,
            attempts = record.attempts,
            consecutive_failures = record.consecutive_failures.unwrap_or(0),
            detail = %record.detail,
            "apply_failed"
        );
    }
}

fn should_log_failure_count(consecutive_failures: u32) -> bool {
    consecutive_failures <= 3 || consecutive_failures.is_power_of_two()
}

fn runtime_error_kind(error: &RuntimeError) -> &'static str {
    match error {
        RuntimeError::Config(_) => "config",
        RuntimeError::Ipc(_) => "ipc",
        RuntimeError::Paths(_) => "paths",
        RuntimeError::Policy(_) => "policy",
        RuntimeError::Solar(_) => "solar",
        RuntimeError::State(_) => "state",
        RuntimeError::Io { .. } => "io",
    }
}

#[cfg(test)]
mod rotating_log_tests {
    use super::*;

    #[test]
    fn rotating_log_caps_size_and_keeps_one_backup() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(DAEMON_LOG_FILE_NAME);
        let backup = dir.path().join("sunreactord.log.old");
        let writer = RotatingLogWriter::open(path.clone(), 1024).expect("open");
        let payload = "x".repeat(400);
        for i in 0..6 {
            writer.write_line(&format!("line-{i} {payload}"));
        }
        assert!(path.exists());
        assert!(backup.exists());
        assert!(fs::metadata(&path).expect("meta").len() <= 1024);
        let tail = read_log_tail(&path, 2).expect("tail");
        assert!(tail.contains("line-5"), "{tail}");
    }
}
