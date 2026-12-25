use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
#[cfg(unix)]
use std::fs::{File, OpenOptions};
#[cfg(unix)]
use std::io;
use std::path::Path;
#[cfg(unix)]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
#[cfg(unix)]
use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::Duration;
use std::time::Instant;

use crate::config::{MonitorConfig, MonitorSelector};
use crate::ddcutil::DdcutilClient;

use super::CommandOutput;
use super::{
    clamp_percent, command_failure, map_command_error, BackendError, BackendKind, BackendWrite,
    ProcessRunner, RealProcessRunner,
};

const DDC_BRIGHTNESS_VCP_CODE: &str = "10";
/// Upper bound for the extra reads of the write path (max lookup, readback
/// after a failed write), so they never add more than a few seconds.
const AUX_READ_TIMEOUT: Duration = Duration::from_secs(3);
const DEFAULT_DDC_ADDRESS: u16 = 0x37;
#[cfg(unix)]
const DDC_LOCK_FILE_NAME: &str = "sunreactor_i2c.lock";
#[cfg(unix)]
static DDC_LOCK_OPEN_WARNED: AtomicBool = AtomicBool::new(false);
/// DDC traffic is serialized per bus: ddcutil itself takes a flock per
/// `/dev/i2c` device (2.0 and later), and two buses are two cables. A command
/// that names no bus (`detect`, an identity search) walks all of them, so it
/// runs alone. Threads queue here: without the queue sibling writers would
/// burn their per-command timeout polling the flock and fail into backoff.
#[cfg(unix)]
struct Queues {
    all: RwLock<()>,
    buses: [Mutex<()>; 256],
}

#[cfg(unix)]
impl Queues {
    const fn new() -> Self {
        Self {
            all: RwLock::new(()),
            buses: [const { Mutex::new(()) }; 256],
        }
    }
}

#[cfg(unix)]
static QUEUES: Queues = Queues::new();

/// VCP 0x10 maximum learned from the last successful read, per monitor.
/// Writes scale percent to this range; an unknown monitor is assumed to use
/// the common 0..=100 range.
static VCP_MAX_CACHE: Mutex<BTreeMap<String, u16>> = Mutex::new(BTreeMap::new());

/// When the write path last looked a VCP maximum up, per monitor. A monitor
/// that did not answer (asleep, waking) is asked again, but not often.
static VCP_MAX_ASKED: Mutex<BTreeMap<String, Instant>> = Mutex::new(BTreeMap::new());
const VCP_MAX_RETRY: Duration = Duration::from_mins(15);

fn max_cache() -> MutexGuard<'static, BTreeMap<String, u16>> {
    VCP_MAX_CACHE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn max_cache_key(selector: &MonitorSelector, identity: &DdcSelectorPlan) -> String {
    format!(
        "{}|{}",
        selector.connector.as_deref().unwrap_or("").trim(),
        identity.description
    )
}

fn learned_max(key: &str) -> u16 {
    max_cache().get(key).copied().unwrap_or(100)
}

/// Raw VCP value for a brightness percent: `round(percent * max / 100)`.
/// Exact for `max == 100`. For `max < 100` several percents share one raw
/// step, so percent -> raw -> percent is only stable to that resolution.
fn percent_to_raw(percent: u8, max: u16) -> u16 {
    let raw = (u32::from(percent.min(100)) * u32::from(max) + 50) / 100;
    u16::try_from(raw).unwrap_or(max)
}

/// The percent a monitor with this `max` reads back after `percent` is
/// written. Equal to `percent` for every value when `max >= 100`; for
/// `max < 100` it snaps to the raw step (e.g. max 50 turns odd percents into
/// the next even one). `quantize(quantize(p)) == quantize(p)`, so callers
/// that compare a readback with a wanted value must compare against the
/// reported `applied_percent` (which is already quantized), not the raw wish,
/// or they would rewrite the panel for nothing.
#[cfg(test)]
fn quantize_percent(percent: u8, max: u16) -> u8 {
    raw_to_percent(percent_to_raw(percent, max), max)
}

/// Brightness percent for a raw reading: `round(current * 100 / max)`.
fn raw_to_percent(current: u16, max: u16) -> u8 {
    let percent = (u32::from(current) * 100 + u32::from(max) / 2) / u32::from(max.max(1));
    u8::try_from(percent.min(100)).unwrap_or(100)
}

/// DDC access held for one ddcutil invocation: one bus, or all of them.
///
/// Fields drop in declaration order: the cross-process flocks are released
/// before the next in-process writer is let through. The lock is reentrant per
/// thread: a thread already holding one gets a no-op guard, so nested helpers
/// (a read inside a write, a locked runner inside a locked section) can never
/// deadlock on the non-reentrant process locks.
#[cfg(unix)]
#[derive(Debug)]
// The guards are only held, until the drop.
#[allow(dead_code)]
struct DdcLock {
    files: Vec<File>,
    bus: Option<MutexGuard<'static, ()>>,
    shared: Option<RwLockReadGuard<'static, ()>>,
    alone: Option<RwLockWriteGuard<'static, ()>>,
    owner: bool,
}

/// The bus a ddcutil command line names, if it names one.
#[cfg(unix)]
fn bus_of(args: &[String]) -> Option<u8> {
    let at = args.iter().position(|arg| arg == "--bus")?;
    args.get(at + 1)?.parse().ok()
}

#[cfg(unix)]
impl Drop for DdcLock {
    fn drop(&mut self) {
        if self.owner {
            DDC_LOCK_HELD.with(|held| held.set(false));
        }
    }
}

#[cfg(unix)]
thread_local! {
    static DDC_LOCK_HELD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runner decorator that takes the DDC lock around every `ddcutil` invocation
/// (detect, capabilities, getvcp, setvcp), so discovery and reads never
/// interleave with writes on the same I2C bus. Other programs pass
/// through untouched. Safe to nest inside an already locked section.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) struct DdcLockedRunner<'a, R: ProcessRunner> {
    inner: &'a R,
    #[cfg(unix)]
    lock_path: Option<std::path::PathBuf>,
}

impl<'a, R: ProcessRunner> DdcLockedRunner<'a, R> {
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub(crate) fn new(inner: &'a R) -> Self {
        Self {
            inner,
            #[cfg(unix)]
            lock_path: None,
        }
    }

    #[cfg(all(unix, test))]
    fn with_lock_path(inner: &'a R, lock_path: std::path::PathBuf) -> Self {
        Self {
            inner,
            lock_path: Some(lock_path),
        }
    }
}

impl<R: ProcessRunner> ProcessRunner for DdcLockedRunner<'_, R> {
    fn run(
        &self,
        program: &str,
        args: &[String],
        timeout: Duration,
    ) -> Result<crate::process::CommandOutput, crate::process::CommandError> {
        #[cfg(unix)]
        let _lock = if program == "ddcutil" {
            Some(
                match &self.lock_path {
                    Some(path) => acquire_ddc_lock_at(path, bus_of(args), timeout),
                    None => acquire_ddc_lock(bus_of(args), timeout),
                }
                .map_err(|error| crate::process::CommandError::Io {
                    program: program.to_owned(),
                    message: error.to_string(),
                })?,
            )
        } else {
            None
        };
        self.inner.run(program, args, timeout)
    }
}

pub fn apply(monitor: &MonitorConfig, percent: u8) -> Result<BackendWrite, BackendError> {
    apply_with_runner(
        &RealProcessRunner,
        monitor,
        percent,
        Duration::from_secs(10),
    )
}

pub(crate) fn apply_with_runner<R: ProcessRunner>(
    runner: &R,
    monitor: &MonitorConfig,
    percent: u8,
    timeout: Duration,
) -> Result<BackendWrite, BackendError> {
    apply_with_runner_in(runner, monitor, percent, timeout, drm_root())
}

fn apply_with_runner_in<R: ProcessRunner>(
    runner: &R,
    monitor: &MonitorConfig,
    percent: u8,
    timeout: Duration,
    drm: &Path,
) -> Result<BackendWrite, BackendError> {
    let percent = clamp_percent(percent);
    let identity_selection = build_selector(&monitor.selector)?;
    let bus_selection = verified_bus_selection(&identity_selection, &monitor.selector, drm);
    let mut use_bus = bus_selection.is_some();
    refuse_other_model_on_bus(&monitor.selector, &identity_selection, drm)?;
    let cache_key = max_cache_key(&monitor.selector, &identity_selection);

    let mut attempts = 0u8;

    loop {
        let selection = if let (Some(selection), true) = (&bus_selection, use_bus) {
            selection
        } else {
            refuse_ambiguous_identity(&monitor.selector, drm)?;
            &identity_selection
        };

        // One lock section per attempt: the maximum lookup, the write and the
        // post-failure readback must not interleave with other DDC traffic.
        #[cfg(unix)]
        let _lock = acquire_ddc_lock(bus_of(&selection.args), timeout)
            .map_err(|error| error.with_attempts(attempts))?;

        ensure_max_known(runner, monitor, selection, &cache_key, timeout, drm);
        let max = learned_max(&cache_key);
        let raw = percent_to_raw(percent, max);
        let args = build_setvcp_args(selection, raw);

        attempts += 1;
        let run_result = DdcutilClient::run_with_compatible_arguments(runner, &args, timeout);

        let error = match run_result {
            Ok(output) if output.success() => {
                return Ok(BackendWrite {
                    backend: BackendKind::Ddc,
                    applied_percent: raw_to_percent(raw, max),
                    attempts,
                    detail: format!("applied via ddcutil using {}", selection.description),
                });
            }
            Ok(output) => command_failure(BackendKind::Ddc, "ddcutil", &output),
            Err(error) => map_command_error(BackendKind::Ddc, error),
        };
        if attempts == 1 && (use_bus || should_retry(&error)) {
            // The failed command may still have taken effect (a non-zero exit
            // after the value was set). One cheap read decides: if the panel
            // already holds the target, a second write is pure EEPROM wear.
            if let Some(applied_percent) =
                readback_matches_target(runner, selection, &cache_key, percent, timeout)
            {
                return Ok(BackendWrite {
                    backend: BackendKind::Ddc,
                    applied_percent,
                    attempts,
                    detail: format!(
                        "applied via ddcutil using {} (confirmed by readback after a failed exit)",
                        selection.description
                    ),
                });
            }
            // A bus that stopped answering falls back to ddcutil's own
            // identity matching for the retry, where that names one display.
            // Among twins only the bus is safe, and a refused fallback must
            // not replace the error that was really met.
            if refuse_ambiguous_identity(&monitor.selector, drm).is_ok() {
                use_bus = false;
                continue;
            }
            if should_retry(&error) {
                continue;
            }
        }
        return Err(error.with_attempts(attempts));
    }
}

fn getvcp_args(selection: &DdcSelectorPlan) -> Vec<String> {
    let mut args = vec![String::from("--noconfig"), String::from("--terse")];
    args.extend(selection.args.iter().cloned());
    args.push(String::from("getvcp"));
    args.push(String::from(DDC_BRIGHTNESS_VCP_CODE));
    args
}

/// Whether the maximum is due to be asked for, noting that it now is.
fn ask_for_max_now(cache_key: &str, now: Instant) -> bool {
    let mut asked = VCP_MAX_ASKED.lock().unwrap_or_else(PoisonError::into_inner);
    let due = asked
        .get(cache_key)
        .is_none_or(|last| now.saturating_duration_since(*last) >= VCP_MAX_RETRY);
    if due {
        asked.insert(cache_key.to_owned(), now);
    }
    due
}

/// Learns the monitor's VCP maximum before its first write, so a forced first
/// write to a max=255 monitor does not use the 0..=100 assumption. At most one
/// bounded getvcp per monitor per [`VCP_MAX_RETRY`]; it is skipped when the maximum is
/// already known from a read, or the display is powered off. Failure keeps the
/// 100 default until a later write asks again.
fn ensure_max_known<R: ProcessRunner>(
    runner: &R,
    monitor: &MonitorConfig,
    selection: &DdcSelectorPlan,
    cache_key: &str,
    timeout: Duration,
    drm: &Path,
) {
    if max_cache().contains_key(cache_key) {
        return;
    }
    if !ask_for_max_now(cache_key, Instant::now()) {
        return;
    }
    if connector_is_powered_off(&monitor.selector, drm) {
        return;
    }
    let args = getvcp_args(selection);
    let learned =
        DdcutilClient::run_with_compatible_arguments(runner, &args, timeout.min(AUX_READ_TIMEOUT))
            .ok()
            .filter(CommandOutput::success)
            .and_then(|output| {
                crate::ddcutil::parser::parse_getvcp_brightness(&output.stdout).ok()
            });
    if let Some(value) = learned {
        max_cache().insert(cache_key.to_owned(), value.maximum);
    } else {
        tracing::warn!(
            monitor = %monitor.logical_id,
            "ddc_vcp_max_unknown_before_first_write; assuming 0..=100"
        );
    }
}

/// One getvcp after a failed setvcp. `Some(applied_percent)` when the monitor
/// already reports the raw value the target maps to.
fn readback_matches_target<R: ProcessRunner>(
    runner: &R,
    selection: &DdcSelectorPlan,
    cache_key: &str,
    percent: u8,
    timeout: Duration,
) -> Option<u8> {
    let args = getvcp_args(selection);
    let output =
        DdcutilClient::run_with_compatible_arguments(runner, &args, timeout.min(AUX_READ_TIMEOUT))
            .ok()?;
    if !output.success() {
        return None;
    }
    let value = crate::ddcutil::parser::parse_getvcp_brightness(&output.stdout).ok()?;
    max_cache().insert(cache_key.to_owned(), value.maximum);
    let target_raw = percent_to_raw(percent, value.maximum);
    (value.current == target_raw).then(|| raw_to_percent(target_raw, value.maximum))
}

#[cfg(unix)]
fn acquire_ddc_lock(bus: Option<u8>, timeout: Duration) -> Result<DdcLock, BackendError> {
    // Unit tests must not contend with (or touch) a real daemon's lock file.
    #[cfg(test)]
    let lock_path = std::env::temp_dir().join(format!(
        "sunreactor-test-{}-{DDC_LOCK_FILE_NAME}",
        std::process::id()
    ));
    #[cfg(not(test))]
    let lock_path = crate::paths::runtime_socket_dir().map_or_else(
        |_| {
            let uid = rustix::process::geteuid().as_raw();
            std::path::PathBuf::from(format!("/run/user/{uid}/sunreactor/{DDC_LOCK_FILE_NAME}"))
        },
        |path| path.join(DDC_LOCK_FILE_NAME),
    );
    acquire_ddc_lock_at(&lock_path, bus, timeout)
}

#[cfg(unix)]
/// Waits (unbounded) for the in-process DDC queue, then takes the
/// cross-process flocks within `timeout`: the file at `lock_path` shared with
/// a file of the bus's own, or, without a bus, that file alone.
fn acquire_ddc_lock_at(
    lock_path: &Path,
    bus: Option<u8>,
    timeout: Duration,
) -> Result<DdcLock, BackendError> {
    acquire_ddc_lock_in(&QUEUES, lock_path, bus, timeout)
}

#[cfg(unix)]
fn acquire_ddc_lock_in(
    queues: &'static Queues,
    lock_path: &Path,
    bus: Option<u8>,
    timeout: Duration,
) -> Result<DdcLock, BackendError> {
    use rustix::fs::FlockOperation::{NonBlockingLockExclusive, NonBlockingLockShared};

    let mut lock = DdcLock {
        files: Vec::new(),
        bus: None,
        shared: None,
        alone: None,
        owner: false,
    };
    if DDC_LOCK_HELD.with(std::cell::Cell::get) {
        return Ok(lock);
    }
    // The locks guard no data, so a panic in a previous holder leaves nothing
    // inconsistent; recover the guard instead of propagating the poison.
    if let Some(bus) = bus {
        lock.shared = Some(queues.all.read().unwrap_or_else(PoisonError::into_inner));
        lock.bus = Some(
            queues.buses[usize::from(bus)]
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
    } else {
        lock.alone = Some(queues.all.write().unwrap_or_else(PoisonError::into_inner));
    }
    let deadline = Instant::now()
        .checked_add(timeout)
        .unwrap_or_else(Instant::now);
    let mut wanted = vec![(
        lock_path.to_path_buf(),
        if bus.is_some() {
            NonBlockingLockShared
        } else {
            NonBlockingLockExclusive
        },
    )];
    if let Some(bus) = bus {
        let mut name = lock_path.as_os_str().to_owned();
        name.push(format!(".{bus}"));
        wanted.push((name.into(), NonBlockingLockExclusive));
    }
    for (path, operation) in wanted {
        match flock_by(&path, operation, deadline, timeout)? {
            Some(file) => lock.files.push(file),
            None => break,
        }
    }
    DDC_LOCK_HELD.with(|held| held.set(true));
    lock.owner = true;
    Ok(lock)
}

/// Flocks `path` before `deadline`. `None`: the file cannot be opened, and DDC
/// goes on without the cross-process lock.
#[cfg(unix)]
fn flock_by(
    path: &Path,
    operation: rustix::fs::FlockOperation,
    deadline: Instant,
    timeout: Duration,
) -> Result<Option<File>, BackendError> {
    let file = match OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(path)
    {
        Ok(file) => file,
        Err(error) => {
            if !DDC_LOCK_OPEN_WARNED.swap(true, Ordering::AcqRel) {
                tracing::warn!(path = %path.display(), error = %error, "ddc_lock_unavailable_continuing_without_lock");
            }
            return Ok(None);
        }
    };
    loop {
        match rustix::fs::flock(&file, operation) {
            Ok(()) => return Ok(Some(file)),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() || crate::process::stopping() {
                    return Err(BackendError::CommandTimeout {
                        backend: BackendKind::Ddc,
                        program: String::from(DDC_LOCK_FILE_NAME),
                        after: timeout,
                        detail: format!("timed out acquiring {}", path.display()),
                        attempts: 1,
                    });
                }
                std::thread::sleep(Duration::from_millis(25).min(remaining));
            }
            Err(error) => {
                return Err(BackendError::Io {
                    backend: BackendKind::Ddc,
                    program: String::from(DDC_LOCK_FILE_NAME),
                    message: format!("failed to acquire {}: {error}", path.display()),
                    attempts: 1,
                });
            }
        }
    }
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn read_with_runner<R: ProcessRunner>(
    runner: &R,
    monitor: &MonitorConfig,
    timeout: Duration,
) -> Result<super::BackendObservation, BackendError> {
    read_with_runner_in(runner, monitor, timeout, drm_root())
}

#[cfg(any(target_os = "linux", test))]
fn read_with_runner_in<R: ProcessRunner>(
    runner: &R,
    monitor: &MonitorConfig,
    timeout: Duration,
    drm: &Path,
) -> Result<super::BackendObservation, BackendError> {
    let runner = &DdcLockedRunner::new(runner);
    let identity_selection = build_selector(&monitor.selector)?;
    refuse_other_model_on_bus(&monitor.selector, &identity_selection, drm)?;
    let cache_key = max_cache_key(&monitor.selector, &identity_selection);
    let read = |selection: &DdcSelectorPlan| {
        let mut args = vec![String::from("--noconfig"), String::from("--terse")];
        args.extend(selection.args.iter().cloned());
        args.push(String::from("getvcp"));
        args.push(String::from(DDC_BRIGHTNESS_VCP_CODE));
        DdcutilClient::run_with_compatible_arguments(runner, &args, timeout)
    };
    let bus_output = verified_bus_selection(&identity_selection, &monitor.selector, drm)
        .map(|selection| read(&selection));
    let output = match bus_output {
        Some(output) if output.as_ref().is_ok_and(CommandOutput::success) => output,
        // Among twins there is no identity search to fall back to: what the
        // bus said is the answer.
        Some(output) if refuse_ambiguous_identity(&monitor.selector, drm).is_err() => output,
        _ => {
            refuse_ambiguous_identity(&monitor.selector, drm)?;
            read(&identity_selection)
        }
    }
    .map_err(|error| map_command_error(BackendKind::Ddc, error))?;
    parse_and_learn(&output, &cache_key)
}

/// Reads brightness only over the EDID-verified bus, never through ddcutil's
/// slow identity search.
///
/// Returns `Ok(None)` when the monitor has no verifiable connector, so callers
/// can leave it to regular ticks. A monitor that is still waking fails fast
/// with an error instead of stalling for seconds.
#[cfg(target_os = "linux")]
pub(crate) fn read_verified_bus_with_runner<R: ProcessRunner>(
    runner: &R,
    monitor: &MonitorConfig,
    timeout: Duration,
) -> Result<Option<super::BackendObservation>, BackendError> {
    read_verified_bus_in(runner, monitor, timeout, drm_root())
}

#[cfg(any(target_os = "linux", test))]
fn read_verified_bus_in<R: ProcessRunner>(
    runner: &R,
    monitor: &MonitorConfig,
    timeout: Duration,
    drm: &Path,
) -> Result<Option<super::BackendObservation>, BackendError> {
    let runner = &DdcLockedRunner::new(runner);
    let identity_selection = build_selector(&monitor.selector)?;
    let Some(selection) = verified_bus_selection(&identity_selection, &monitor.selector, drm)
    else {
        return Ok(None);
    };
    // A display the kernel reports as powered off cannot answer, and asking
    // over I2C would only add bus traffic. Reading the connector's power state
    // costs microseconds and works on every desktop and display server.
    if connector_is_powered_off(&monitor.selector, drm) {
        return Err(BackendError::Io {
            backend: BackendKind::Ddc,
            program: String::from("drm"),
            message: String::from("display is powered off"),
            attempts: 0,
        });
    }
    let mut args = vec![String::from("--noconfig"), String::from("--terse")];
    args.extend(selection.args.iter().cloned());
    args.push(String::from("getvcp"));
    args.push(String::from(DDC_BRIGHTNESS_VCP_CODE));
    let output = DdcutilClient::run_with_compatible_arguments(runner, &args, timeout)
        .map_err(|error| map_command_error(BackendKind::Ddc, error))?;
    let cache_key = max_cache_key(&monitor.selector, &identity_selection);
    parse_and_learn(&output, &cache_key).map(Some)
}

#[cfg(any(target_os = "linux", test))]
fn parse_and_learn(
    output: &CommandOutput,
    cache_key: &str,
) -> Result<super::BackendObservation, BackendError> {
    let (observation, max) = parse_brightness_output(output)?;
    max_cache().insert(cache_key.to_owned(), max);
    Ok(observation)
}

/// Returns the observation and the monitor's VCP maximum. A reading with
/// `max == 0` or `current > max` is an error, not a clamped value.
#[cfg(any(target_os = "linux", test))]
fn parse_brightness_output(
    output: &CommandOutput,
) -> Result<(super::BackendObservation, u16), BackendError> {
    if !output.success() {
        return Err(command_failure(BackendKind::Ddc, "ddcutil", output));
    }
    let value =
        crate::ddcutil::parser::parse_getvcp_brightness(&output.stdout).map_err(|error| {
            BackendError::Io {
                backend: BackendKind::Ddc,
                program: String::from("ddcutil"),
                message: error.to_string(),
                attempts: 1,
            }
        })?;
    Ok((
        super::BackendObservation {
            percent: raw_to_percent(value.current, value.maximum),
        },
        value.maximum,
    ))
}

/// A model beside `ddc_bus` says which monitor was meant on that bus. A
/// connector that owns the bus and names another one stops every command; a
/// bus no connector owns is judged by the topology observation alone.
fn refuse_other_model_on_bus(
    selector: &MonitorSelector,
    plan: &DdcSelectorPlan,
    root: &Path,
) -> Result<(), BackendError> {
    let (DdcSelectorKind::Bus(bus), Some(model)) = (&plan.kind, normalized(&selector.model)) else {
        return Ok(());
    };
    let other = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| connector_bus(path) == Some(*bus))
        .filter_map(|path| EdidIdentity::parse(&std::fs::read(path.join("edid")).ok()?))
        .any(|found| {
            found
                .model
                .is_some_and(|found| !found.eq_ignore_ascii_case(&model))
        });
    if other {
        return Err(BackendError::Io {
            backend: BackendKind::Ddc,
            program: String::from("ddcutil"),
            message: format!("display not found: bus {bus} holds another model than `{model}`"),
            attempts: 0,
        });
    }
    Ok(())
}

/// ddcutil's own identity search (`--model`, `--sn`, `--edid`) silently picks
/// the first match. When two connected displays are indistinguishable by the
/// selector's identity fields, that could be the wrong monitor, so the search
/// is refused and only the EDID-verified connector bus may be used.
fn refuse_ambiguous_identity(selector: &MonitorSelector, root: &Path) -> Result<(), BackendError> {
    if identity_match_count(selector, root) > 1 {
        return Err(BackendError::Io {
            backend: BackendKind::Ddc,
            program: String::from("ddcutil"),
            message: String::from(
                "refusing ddcutil identity search: several connected displays match this selector",
            ),
            attempts: 0,
        });
    }
    Ok(())
}

fn identity_match_count(selector: &MonitorSelector, root: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(root) else {
        return 0;
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| {
            let directory = entry.path();
            let connected = std::fs::read_to_string(directory.join("status"))
                .is_ok_and(|status| status.trim() == "connected");
            connected
                && std::fs::read(directory.join("edid"))
                    .ok()
                    .and_then(|bytes| EdidIdentity::parse(&bytes))
                    .is_some_and(|identity| identity.matches(selector))
        })
        .count()
}

/// A connected display as the kernel and its EDID describe it.
#[cfg(target_os = "linux")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ConnectedDisplay {
    /// sysfs directory, e.g. `card1-DP-1`.
    pub(crate) directory: String,
    /// Connector name compositors use, e.g. `DP-1`.
    pub(crate) output: String,
    pub(crate) model: Option<String>,
    /// Whether it is the display `selector` describes.
    pub(crate) matches: bool,
}

/// Every connected connector under `root`, marked against `selector`. Without
/// identity fields the selector matches by connector name or DDC bus.
#[cfg(target_os = "linux")]
pub(crate) fn connected_displays(selector: &MonitorSelector, root: &Path) -> Vec<ConnectedDisplay> {
    let identified = [&selector.edid, &selector.serial, &selector.model]
        .into_iter()
        .any(|field| normalized(field).is_some());
    std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            if std::fs::read_to_string(path.join("status")).ok()?.trim() != "connected" {
                return None;
            }
            let directory = entry.file_name().into_string().ok()?;
            let output = directory.split_once('-')?.1.to_owned();
            let identity = std::fs::read(path.join("edid"))
                .ok()
                .and_then(|bytes| EdidIdentity::parse(&bytes));
            let matches = if identified {
                identity
                    .as_ref()
                    .is_some_and(|found| found.matches(selector))
            } else {
                normalized(&selector.connector).as_deref() == Some(directory.as_str())
                    || selector.ddc_bus.is_some() && selector.ddc_bus == connector_bus(&path)
            };
            Some(ConnectedDisplay {
                directory,
                output,
                model: identity.and_then(|found| found.model),
                matches,
            })
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DdcSelectorPlan {
    args: Vec<String>,
    pub(crate) description: String,
    kind: DdcSelectorKind,
}

impl DdcSelectorPlan {
    #[must_use]
    pub(crate) fn is_bus_only(&self) -> bool {
        matches!(self.kind, DdcSelectorKind::Bus(_))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DdcSelectorRelation {
    Equal,
    ProvablyDisjoint,
    MayOverlap,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum DdcSelectorKind {
    Bus(u8),
    Serial(String),
    SerialModel { serial: String, model: String },
    Model(String),
}

fn normalize_compare(value: &str) -> String {
    value.trim().to_ascii_lowercase()
}

fn build_setvcp_args(selection: &DdcSelectorPlan, raw: u16) -> Vec<String> {
    let mut args = vec![String::from("--noconfig"), String::from("--noverify")];
    args.extend(selection.args.iter().cloned());
    args.push(String::from("setvcp"));
    args.push(String::from(DDC_BRIGHTNESS_VCP_CODE));
    args.push(raw.to_string());
    args
}

/// Where the kernel lists display connectors.
#[cfg(not(test))]
fn drm_root() -> &'static Path {
    Path::new("/sys/class/drm")
}

#[cfg(test)]
thread_local! {
    static TEST_DRM_ROOT: std::cell::Cell<Option<&'static Path>> =
        const { std::cell::Cell::new(None) };
}

/// Unit tests must never observe the host's displays: they see nothing, or the
/// fake tree their thread pointed this at.
#[cfg(test)]
fn drm_root() -> &'static Path {
    TEST_DRM_ROOT
        .get()
        .unwrap_or(Path::new("/nonexistent/sunreactor-test-drm"))
}

/// Points this test thread's DDC backend at `root`, or back at nothing.
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn use_drm_root_for_test(root: Option<&Path>) {
    TEST_DRM_ROOT.set(root.map(|root| &*Box::leak(root.to_path_buf().into_boxed_path())));
}

/// Whether the kernel reports this monitor's connector as disconnected.
///
/// The sysfs `dpms` and `enabled` attributes are deliberately ignored: they
/// mirror the legacy DPMS property, which atomic-modesetting compositors
/// (KWin, Mutter, wlroots) never update. On amdgpu they read `Off` /
/// `disabled` for displays that are lit, so trusting them silently disabled
/// every wake probe and made each readback look like a power transition.
/// Sleep is detected from DDC itself (repeated failed reads) instead.
fn connector_is_powered_off(selector: &MonitorSelector, root: &Path) -> bool {
    let Some(connector) = normalized(&selector.connector) else {
        return false;
    };
    if connector.contains('/') || connector.starts_with('.') {
        return false;
    }
    std::fs::read_to_string(root.join(&connector).join("status"))
        .is_ok_and(|status| !status.trim().eq_ignore_ascii_case("connected"))
}

/// Connector power probe for callers outside this module (sysfs only, no DDC).
#[cfg(target_os = "linux")]
pub(crate) fn connector_powered_off(selector: &MonitorSelector) -> bool {
    connector_is_powered_off(selector, drm_root())
}

/// Whether the display `selector` describes is plugged in. `None` when the
/// kernel cannot say: it lists no connectors, or the one the selector names
/// holds something whose identity does not tell.
#[cfg(target_os = "linux")]
pub(crate) fn connection(selector: &MonitorSelector) -> Option<bool> {
    connection_in(selector, drm_root())
}

#[cfg(target_os = "linux")]
fn connection_in(selector: &MonitorSelector, root: &Path) -> Option<bool> {
    let listed = std::fs::read_dir(root)
        .ok()?
        .filter_map(Result::ok)
        .any(|entry| entry.path().join("status").is_file());
    if !listed {
        return None;
    }
    let connected = connected_displays(selector, root);
    if connected.iter().any(|display| display.matches) {
        return Some(true);
    }
    let identified = [&selector.edid, &selector.serial, &selector.model]
        .into_iter()
        .any(|field| normalized(field).is_some());
    let Some(connector) = normalized(&selector.connector) else {
        // A bus number alone says nothing once the bus is not listed.
        return identified.then_some(false);
    };
    let Some(there) = connected
        .iter()
        .find(|display| display.directory == connector)
    else {
        return Some(false);
    };
    // Another model on its connector is another display.
    let other = there
        .model
        .as_ref()
        .zip(normalized(&selector.model))
        .is_some_and(|(found, wanted)| !found.eq_ignore_ascii_case(&wanted));
    other.then_some(false)
}

/// Addresses a monitor by its I2C bus once the connector's current EDID proves
/// it is the configured display.
///
/// Selecting by serial, model, or EDID makes ddcutil probe every bus first,
/// which takes several seconds on some systems. The connector's own EDID gives
/// the same identity evidence locally, and its I2C bus is then addressed
/// directly. Every configured identity field must match; otherwise the normal
/// ddcutil selection is used.
fn verified_bus_selection(
    identity: &DdcSelectorPlan,
    selector: &MonitorSelector,
    root: &Path,
) -> Option<DdcSelectorPlan> {
    if matches!(identity.kind, DdcSelectorKind::Bus(_)) {
        return None;
    }
    let connector = normalized(&selector.connector)?;
    if connector.contains('/') || connector.starts_with('.') {
        return None;
    }
    let directory = root.join(&connector);
    let status = std::fs::read_to_string(directory.join("status")).ok()?;
    if status.trim() != "connected" {
        return None;
    }
    let edid = std::fs::read(directory.join("edid")).ok()?;
    let identity_edid = EdidIdentity::parse(&edid)?;
    if !identity_edid.matches(selector) {
        return None;
    }
    let bus = connector_bus(&directory)?;
    Some(DdcSelectorPlan {
        args: vec![String::from("--bus"), bus.to_string()],
        description: format!("{} on bus {bus}", identity.description),
        kind: identity.kind.clone(),
    })
}

/// The connector's DDC bus: a DisplayPort AUX adapter listed inside the
/// connector, or the adapter its `ddc` link names.
fn connector_bus(directory: &Path) -> Option<u8> {
    let parse = |name: &str| name.strip_prefix("i2c-")?.parse::<u8>().ok();
    let mut aux: Vec<u8> = std::fs::read_dir(directory)
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|entry| parse(entry.file_name().to_str()?))
        .collect();
    aux.sort_unstable();
    match aux.as_slice() {
        [bus] => return Some(*bus),
        [] => {}
        _ => return None,
    }
    let link = std::fs::read_link(directory.join("ddc")).ok()?;
    parse(link.file_name()?.to_str()?)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct EdidIdentity {
    hex: String,
    model: Option<String>,
    serial: Option<String>,
}

impl EdidIdentity {
    fn parse(bytes: &[u8]) -> Option<Self> {
        const HEADER: [u8; 8] = [0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00];
        if bytes.len() < 128 || bytes[..8] != HEADER {
            return None;
        }
        let mut model = None;
        let mut serial = None;
        for descriptor in bytes[54..126].chunks_exact(18) {
            if descriptor[..3] != [0, 0, 0] {
                continue;
            }
            // Decoded like ddcutil's output (the same raw bytes, read as
            // UTF-8), so a name outside ASCII still matches the selector
            // that discovery wrote from that output.
            let raw = &descriptor[5..];
            let end = raw
                .iter()
                .position(|byte| *byte == 0x0a || *byte == 0)
                .unwrap_or(raw.len());
            let text = String::from_utf8_lossy(&raw[..end]).trim().to_owned();
            match descriptor[3] {
                0xfc if !text.is_empty() => model = Some(text),
                0xff if !text.is_empty() => serial = Some(text),
                _ => {}
            }
        }
        let hex = bytes[..128].iter().fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        });
        Some(Self { hex, model, serial })
    }

    fn matches(&self, selector: &MonitorSelector) -> bool {
        let edid = normalized(&selector.edid);
        let serial = normalized(&selector.serial);
        let model = normalized(&selector.model);
        if edid.is_none() && serial.is_none() && model.is_none() {
            return false;
        }
        edid.is_none_or(|edid| edid.to_ascii_lowercase() == self.hex)
            && serial.is_none_or(|serial| self.serial.as_deref() == Some(serial.as_str()))
            && model.is_none_or(|model| {
                self.model
                    .as_deref()
                    .is_some_and(|found| found.eq_ignore_ascii_case(&model))
            })
    }
}

fn build_selector(selector: &MonitorSelector) -> Result<DdcSelectorPlan, BackendError> {
    let serial = normalized(&selector.serial);
    let model = normalized(&selector.model);
    let edid = normalized(&selector.edid);
    let connector = normalized(&selector.connector);
    let sysfs_path = normalized(&selector.sysfs_path);

    if sysfs_path.is_some() {
        return Err(BackendError::InvalidSelector {
            backend: BackendKind::Ddc,
            field: "sysfs_path",
            message: String::from("sysfs_path only applies to backlight devices"),
        });
    }

    if let Some(address) = selector.ddc_address {
        if address != DEFAULT_DDC_ADDRESS {
            return Err(BackendError::InvalidSelector {
                backend: BackendKind::Ddc,
                field: "ddc_address",
                message: format!(
                    "only the standard DDC/CI slave address {DEFAULT_DDC_ADDRESS} is supported"
                ),
            });
        }
    }

    if edid.is_some() {
        return Err(BackendError::InvalidSelector {
            backend: BackendKind::Ddc,
            field: "edid",
            message: String::from(
                "not supported; name the monitor with `serial` or `model`, and `connector`",
            ),
        });
    }

    if let Some(serial) = serial {
        let mut args = vec![String::from("--sn"), serial.clone()];
        let mut description = format!("serial `{serial}`");
        let kind = if let Some(model) = model {
            args.push(String::from("--model"));
            args.push(model.clone());
            let _ = write!(description, " and model `{model}`");
            DdcSelectorKind::SerialModel {
                serial: normalize_compare(&serial),
                model: normalize_compare(&model),
            }
        } else {
            DdcSelectorKind::Serial(normalize_compare(&serial))
        };

        return Ok(DdcSelectorPlan {
            args,
            description,
            kind,
        });
    }

    if let Some(bus) = selector.ddc_bus {
        return Ok(DdcSelectorPlan {
            args: vec![String::from("--bus"), bus.to_string()],
            description: format!("bus {bus}"),
            kind: DdcSelectorKind::Bus(bus),
        });
    }

    if let Some(model) = model {
        let args = vec![String::from("--model"), model.clone()];
        let description = format!("model `{model}`");

        return Ok(DdcSelectorPlan {
            args,
            description,
            kind: DdcSelectorKind::Model(normalize_compare(&model)),
        });
    }

    if connector.is_some() {
        return Err(BackendError::MissingSelector {
            backend: BackendKind::Ddc,
            expected: "serial, model, or ddc_bus; connector alone is not stable enough for apply",
        });
    }

    Err(BackendError::MissingSelector {
        backend: BackendKind::Ddc,
        expected: "serial, model, or ddc_bus",
    })
}

pub(crate) fn selector_plan(selector: &MonitorSelector) -> Result<DdcSelectorPlan, BackendError> {
    build_selector(selector)
}

pub(crate) fn effective_selector_args(
    selector: &MonitorSelector,
) -> Result<Vec<String>, BackendError> {
    Ok(build_selector(selector)?.args)
}

pub(crate) fn selector_relation(
    left: &MonitorSelector,
    right: &MonitorSelector,
) -> Result<DdcSelectorRelation, BackendError> {
    let connectors = (normalized(&left.connector), normalized(&right.connector));
    let left = selector_plan(left)?.kind;
    let right = selector_plan(right)?.kind;
    // Two connectors are two displays, whatever their EDIDs have in common.
    let by_bus = |kind: &DdcSelectorKind| matches!(kind, DdcSelectorKind::Bus(_));
    if let (Some(a), Some(b)) = connectors {
        if a != b && !by_bus(&left) && !by_bus(&right) {
            return Ok(DdcSelectorRelation::ProvablyDisjoint);
        }
    }
    Ok(match (&left, &right) {
        (DdcSelectorKind::Bus(a), DdcSelectorKind::Bus(b)) => {
            if a == b {
                DdcSelectorRelation::Equal
            } else {
                DdcSelectorRelation::ProvablyDisjoint
            }
        }
        (DdcSelectorKind::Serial(a), DdcSelectorKind::Serial(b)) => {
            if a == b {
                DdcSelectorRelation::Equal
            } else {
                DdcSelectorRelation::ProvablyDisjoint
            }
        }
        (
            DdcSelectorKind::SerialModel {
                serial: a,
                model: am,
            },
            DdcSelectorKind::SerialModel {
                serial: b,
                model: bm,
            },
        ) => {
            if a != b || am != bm {
                DdcSelectorRelation::ProvablyDisjoint
            } else {
                DdcSelectorRelation::Equal
            }
        }
        (DdcSelectorKind::Model(a), DdcSelectorKind::Model(b)) => {
            if a == b {
                DdcSelectorRelation::Equal
            } else {
                DdcSelectorRelation::ProvablyDisjoint
            }
        }
        (DdcSelectorKind::Model(a), DdcSelectorKind::SerialModel { model: b, .. })
        | (DdcSelectorKind::SerialModel { model: b, .. }, DdcSelectorKind::Model(a)) => {
            if a == b {
                DdcSelectorRelation::MayOverlap
            } else {
                DdcSelectorRelation::ProvablyDisjoint
            }
        }
        (DdcSelectorKind::Serial(a), DdcSelectorKind::SerialModel { serial: b, .. })
        | (DdcSelectorKind::SerialModel { serial: b, .. }, DdcSelectorKind::Serial(a)) => {
            if a == b {
                DdcSelectorRelation::MayOverlap
            } else {
                DdcSelectorRelation::ProvablyDisjoint
            }
        }
        _ => DdcSelectorRelation::MayOverlap,
    })
}

pub(crate) fn selector_matches_discovery(
    selector: &MonitorSelector,
    monitor: &crate::discovery::DdcMonitorDiscovery,
) -> Result<bool, BackendError> {
    let plan = selector_plan(selector)?;
    let matches = match &plan.kind {
        DdcSelectorKind::Bus(bus) => {
            monitor.bus_number == Some(u32::from(*bus))
                && normalized_compare(&selector.model).is_none_or(|model| {
                    normalized_compare(&monitor.model).is_none_or(|found| found == model)
                })
        }
        DdcSelectorKind::Serial(serial) => {
            normalized_compare(&monitor.serial).is_some_and(|value| value == *serial)
        }
        DdcSelectorKind::SerialModel { serial, model } => {
            normalized_compare(&monitor.serial).is_some_and(|value| value == *serial)
                && normalized_compare(&monitor.model).is_some_and(|value| value == *model)
        }
        DdcSelectorKind::Model(model) => {
            normalized_compare(&monitor.model).is_some_and(|value| value == *model)
        }
    };
    Ok(matches)
}

/// The connected connectors whose EDID the selector's identity fields match,
/// whether or not the display on them answers.
pub(crate) fn edid_connectors(selector: &MonitorSelector) -> BTreeSet<String> {
    #[cfg(target_os = "linux")]
    {
        let identified = [&selector.edid, &selector.serial, &selector.model]
            .into_iter()
            .any(|field| normalized(field).is_some());
        if identified {
            return connected_displays(selector, drm_root())
                .into_iter()
                .filter(|display| display.matches)
                .map(|display| display.directory)
                .collect();
        }
    }
    let _ = selector;
    BTreeSet::new()
}

/// The observed displays `selector` addresses: those its identity fields
/// match, and among several of them the one on the connector it names.
pub(crate) fn addressed_displays<'a>(
    selector: &MonitorSelector,
    monitors: &'a [crate::discovery::DdcMonitorDiscovery],
) -> Result<Vec<&'a crate::discovery::DdcMonitorDiscovery>, BackendError> {
    let mut matching = Vec::new();
    for monitor in monitors {
        if selector_matches_discovery(selector, monitor)? {
            matching.push(monitor);
        }
    }
    if let Some(connector) = normalized(&selector.connector) {
        let here = |monitor: &&crate::discovery::DdcMonitorDiscovery| {
            monitor.connector.as_deref() == Some(connector.as_str())
        };
        if matching.iter().any(here) {
            matching.retain(here);
        }
    }
    Ok(matching)
}

pub(crate) fn selector_match_count(
    selector: &MonitorSelector,
    monitors: &[crate::discovery::DdcMonitorDiscovery],
) -> Result<usize, BackendError> {
    Ok(addressed_displays(selector, monitors)?.len())
}

fn normalized(value: &Option<String>) -> Option<String> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn normalized_compare(value: &Option<String>) -> Option<String> {
    value.as_deref().map(normalize_compare)
}

fn should_retry(error: &BackendError) -> bool {
    matches!(
        error,
        BackendError::CommandTimeout { .. }
            | BackendError::CommandFailed {
                transient: true,
                ..
            }
    )
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::fs::OpenOptions;
    use std::time::Duration;

    use crate::backends::testutil::FakeRunner;
    #[cfg(unix)]
    use crate::backends::ProcessRunner;
    use crate::config::{MonitorConfig, MonitorSelector};

    use super::{
        apply_with_runner, apply_with_runner_in, read_with_runner_in, selector_relation,
        DdcSelectorRelation, EdidIdentity,
    };
    #[cfg(target_os = "linux")]
    use super::{build_selector, verified_bus_selection};

    #[cfg(unix)]
    #[test]
    fn ddc_lock_times_out_without_blocking_indefinitely() {
        let temp = tempfile::tempdir().expect("tempdir");
        let lock_path = temp.path().join("ddc.lock");
        let holder = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&lock_path)
            .expect("lock file");
        rustix::fs::flock(&holder, rustix::fs::FlockOperation::LockExclusive)
            .expect("holder should acquire lock");

        let started = std::time::Instant::now();
        let error = super::acquire_ddc_lock_at(&lock_path, Some(200), Duration::from_millis(60))
            .expect_err("contended lock should time out");
        assert!(matches!(error, super::BackendError::CommandTimeout { .. }));
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    /// Sibling monitors in one apply run dispatch DDC writes concurrently.
    /// They must queue for the bus in-process instead of spending their
    /// per-command timeout on the cross-process flock and failing.
    #[cfg(unix)]
    #[test]
    fn in_process_ddc_writers_wait_their_turn_instead_of_timing_out() {
        let temp = tempfile::tempdir().expect("tempdir");
        let lock_path = temp.path().join("ddc.lock");
        let holder_path = lock_path.clone();
        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let holder = std::thread::spawn(move || {
            let lock =
                super::acquire_ddc_lock_at(&holder_path, Some(202), Duration::from_millis(60))
                    .expect("first writer acquires the lock");
            held_tx.send(()).expect("signal held");
            // Longer than the second writer's timeout, like a slow setvcp.
            std::thread::sleep(Duration::from_millis(200));
            drop(lock);
        });
        held_rx.recv().expect("holder took the lock");

        let second = super::acquire_ddc_lock_at(&lock_path, Some(202), Duration::from_millis(60));
        holder.join().expect("holder thread");
        assert!(
            second.is_ok(),
            "in-process writer should wait for the bus, got {second:?}"
        );
    }

    fn getvcp_args_for_bus(bus: &str) -> [&str; 6] {
        ["--noconfig", "--terse", "--bus", bus, "getvcp", "10"]
    }

    #[test]
    fn first_write_learns_vcp_max_once_before_writing() {
        let monitor = bus_monitor(201);
        let runner = FakeRunner::new()
            .with_success(
                "ddcutil",
                &getvcp_args_for_bus("201"),
                "VCP code 0x10 (Brightness): current value = 10, max value = 255\n",
            )
            .with_success(
                "ddcutil",
                &[
                    "--noconfig",
                    "--noverify",
                    "--bus",
                    "201",
                    "setvcp",
                    "10",
                    "128",
                ],
                "",
            )
            .with_success(
                "ddcutil",
                &[
                    "--noconfig",
                    "--noverify",
                    "--bus",
                    "201",
                    "setvcp",
                    "10",
                    "255",
                ],
                "",
            );

        let first = apply_with_runner(&runner, &monitor, 50, Duration::from_secs(4))
            .expect("forced first write succeeds");
        assert_eq!(first.attempts, 1);
        let second = apply_with_runner(&runner, &monitor, 100, Duration::from_secs(4))
            .expect("second write succeeds");
        assert_eq!(second.applied_percent, 100);

        let calls = runner.calls();
        assert!(
            calls[0].contains("getvcp"),
            "max is learned before the write"
        );
        assert!(
            calls[1].ends_with("setvcp|10|128"),
            "raw uses max 255: {calls:?}"
        );
        assert_eq!(
            calls.iter().filter(|call| call.contains("getvcp")).count(),
            1,
            "the lookup happens once per monitor per process"
        );
    }

    #[test]
    fn failed_lookup_is_not_retried_and_keeps_default_range() {
        let monitor = bus_monitor(202);
        let runner = FakeRunner::new()
            .with_success(
                "ddcutil",
                &[
                    "--noconfig",
                    "--noverify",
                    "--bus",
                    "202",
                    "setvcp",
                    "10",
                    "40",
                ],
                "",
            )
            .with_success(
                "ddcutil",
                &[
                    "--noconfig",
                    "--noverify",
                    "--bus",
                    "202",
                    "setvcp",
                    "10",
                    "41",
                ],
                "",
            );
        apply_with_runner(&runner, &monitor, 40, Duration::from_secs(4)).expect("write");
        apply_with_runner(&runner, &monitor, 41, Duration::from_secs(4)).expect("write");
        assert_eq!(
            runner
                .calls()
                .iter()
                .filter(|call| call.contains("getvcp"))
                .count(),
            1
        );
    }

    #[test]
    fn nonzero_setvcp_exit_with_matching_readback_is_not_written_twice() {
        let monitor = bus_monitor(203);
        let setvcp = [
            "--noconfig",
            "--noverify",
            "--bus",
            "203",
            "setvcp",
            "10",
            "30",
        ];
        let runner = FakeRunner::new()
            .with_success(
                "ddcutil",
                &getvcp_args_for_bus("203"),
                "VCP code 0x10 (Brightness): current value = 5, max value = 100\n",
            )
            .with_output("ddcutil", &setvcp, Some(1), "", "Device or resource busy")
            .with_success(
                "ddcutil",
                &getvcp_args_for_bus("203"),
                "VCP code 0x10 (Brightness): current value = 30, max value = 100\n",
            );

        let write = apply_with_runner(&runner, &monitor, 30, Duration::from_secs(4))
            .expect("readback proves the write landed");
        assert_eq!(write.attempts, 1);
        assert_eq!(write.applied_percent, 30);
        assert_eq!(
            runner
                .calls()
                .iter()
                .filter(|call| call.contains("setvcp"))
                .count(),
            1,
            "no second setvcp"
        );
    }

    #[test]
    fn nonzero_setvcp_exit_with_different_readback_retries_and_counts_both_attempts() {
        let monitor = bus_monitor(204);
        let setvcp = [
            "--noconfig",
            "--noverify",
            "--bus",
            "204",
            "setvcp",
            "10",
            "30",
        ];
        let runner = FakeRunner::new()
            .with_success(
                "ddcutil",
                &getvcp_args_for_bus("204"),
                "VCP code 0x10 (Brightness): current value = 5, max value = 100\n",
            )
            .with_output("ddcutil", &setvcp, Some(1), "", "Device or resource busy")
            .with_success(
                "ddcutil",
                &getvcp_args_for_bus("204"),
                "VCP code 0x10 (Brightness): current value = 5, max value = 100\n",
            )
            .with_success("ddcutil", &setvcp, "");

        let write = apply_with_runner(&runner, &monitor, 30, Duration::from_secs(4))
            .expect("retry succeeds");
        assert_eq!(write.attempts, 2, "every actual setvcp is counted");
    }

    #[cfg(unix)]
    #[test]
    fn locked_runner_serializes_ddcutil_and_is_reentrant() {
        let temp = tempfile::tempdir().expect("tempdir");
        let lock_path = temp.path().join("ddc.lock");
        let inner = FakeRunner::new().with_success("ddcutil", &["detect"], "ok");

        // Reentrant: running a locked ddcutil call inside a locked section on
        // the same thread must not deadlock.
        {
            let _held = super::acquire_ddc_lock_at(&lock_path, None, Duration::from_secs(1))
                .expect("outer lock");
            let runner = super::DdcLockedRunner::with_lock_path(&inner, lock_path.clone());
            runner
                .run("ddcutil", &[String::from("detect")], Duration::from_secs(1))
                .expect("nested call must not deadlock");
        }

        // Cross-thread: the call waits for the holder.
        let inner = FakeRunner::new().with_success("ddcutil", &["detect"], "ok");
        let held =
            super::acquire_ddc_lock_at(&lock_path, None, Duration::from_secs(1)).expect("lock");
        let worker_path = lock_path.clone();
        std::thread::scope(|scope| {
            let handle = scope.spawn(|| {
                let runner = super::DdcLockedRunner::with_lock_path(&inner, worker_path);
                runner.run("ddcutil", &[String::from("detect")], Duration::from_secs(5))
            });
            std::thread::sleep(Duration::from_millis(150));
            assert!(inner.calls().is_empty(), "detect must wait for the holder");
            drop(held);
            handle
                .join()
                .expect("worker")
                .expect("detect runs after release");
        });
        assert_eq!(inner.calls().len(), 1);
    }

    /// A minimal EDID base block with a monitor name and serial descriptor.
    fn edid(model: &str, serial: &str) -> Vec<u8> {
        let mut bytes = vec![0_u8; 128];
        bytes[..8].copy_from_slice(&[0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00]);
        for (slot, (tag, text)) in [(0xfc_u8, model), (0xff, serial)].into_iter().enumerate() {
            let start = 54 + 18 * slot;
            bytes[start + 3] = tag;
            let mut field = text.as_bytes().to_vec();
            field.push(0x0a);
            field.resize(13, b' ');
            bytes[start + 5..start + 18].copy_from_slice(&field);
        }
        bytes
    }

    fn connector(
        root: &std::path::Path,
        name: &str,
        status: &str,
        edid: &[u8],
    ) -> std::path::PathBuf {
        let directory = root.join(name);
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("status"), format!("{status}\n")).unwrap();
        std::fs::write(directory.join("edid"), edid).unwrap();
        directory
    }

    fn identified(connector: &str, model: &str, serial: Option<&str>) -> MonitorSelector {
        MonitorSelector {
            connector: Some(String::from(connector)),
            model: Some(String::from(model)),
            serial: serial.map(String::from),
            ..MonitorSelector::default()
        }
    }

    #[test]
    fn bus_only_read_never_falls_back_to_the_identity_search() {
        let root = tempfile::tempdir().unwrap();
        let dp = connector(
            root.path(),
            "card1-DP-1",
            "connected",
            &edid("Mi Monitor", "X1"),
        );
        std::fs::create_dir(dp.join("i2c-7")).unwrap();
        let monitor = ddc_monitor(identified("card1-DP-1", "Mi Monitor", None));

        let awake = FakeRunner::new().with_success(
            "ddcutil",
            &["--noconfig", "--terse", "--bus", "7", "getvcp", "10"],
            "VCP 10 C 41 100\n",
        );
        let observed =
            super::read_verified_bus_in(&awake, &monitor, Duration::from_secs(1), root.path())
                .expect("read")
                .expect("verified bus");
        assert_eq!(observed.percent, 41);

        // A waking monitor fails on its bus; no model-based lookup is tried.
        let waking = FakeRunner::new().with_output(
            "ddcutil",
            &["--noconfig", "--terse", "--bus", "7", "getvcp", "10"],
            Some(1),
            "",
            "No monitor detected on bus /dev/i2c-7",
        );
        assert!(super::read_verified_bus_in(
            &waking,
            &monitor,
            Duration::from_secs(1),
            root.path()
        )
        .is_err());
        assert_eq!(waking.calls().len(), 1);

        // Without a verifiable connector there is nothing to probe.
        let unverified = ddc_monitor(identified("card1-DP-9", "Mi Monitor", None));
        let none = FakeRunner::new();
        assert!(super::read_verified_bus_in(
            &none,
            &unverified,
            Duration::from_secs(1),
            root.path()
        )
        .expect("no error")
        .is_none());
        assert!(none.calls().is_empty());
    }

    #[test]
    fn only_a_disconnected_connector_skips_the_bus() {
        let root = tempfile::tempdir().unwrap();
        let dp = connector(
            root.path(),
            "card1-DP-1",
            "connected",
            &edid("Mi Monitor", "X1"),
        );
        std::fs::create_dir(dp.join("i2c-7")).unwrap();
        let monitor = ddc_monitor(identified("card1-DP-1", "Mi Monitor", None));
        let read = || {
            let runner = FakeRunner::new().with_success(
                "ddcutil",
                &["--noconfig", "--terse", "--bus", "7", "getvcp", "10"],
                "VCP 10 C 41 100\n",
            );
            let result =
                super::read_verified_bus_in(&runner, &monitor, Duration::from_secs(1), root.path());
            (result, runner.calls().len())
        };

        // No `dpms` attribute: the kernel tells us nothing, so DDC is used.
        let (result, calls) = read();
        assert_eq!(result.expect("read").map(|value| value.percent), Some(41));
        assert_eq!(calls, 1);

        std::fs::write(dp.join("dpms"), "On\n").unwrap();
        let (result, calls) = read();
        assert_eq!(result.expect("read").map(|value| value.percent), Some(41));
        assert_eq!(calls, 1);

        // A stale legacy `dpms`/`enabled` (atomic KMS never updates them) must
        // not stop a lit display from being read.
        std::fs::write(dp.join("dpms"), "Off\n").unwrap();
        std::fs::write(dp.join("enabled"), "disabled\n").unwrap();
        let (result, calls) = read();
        assert_eq!(result.expect("read").map(|value| value.percent), Some(41));
        assert_eq!(calls, 1, "legacy dpms is ignored");

        // A disconnected connector has nothing to verify against.
        std::fs::write(dp.join("dpms"), "On\n").unwrap();
        std::fs::write(dp.join("status"), "disconnected\n").unwrap();
        let (result, calls) = read();
        assert!(result.expect("no verified connector").is_none());
        assert_eq!(calls, 0);
    }

    #[test]
    fn edid_identity_reads_name_and_serial_descriptors() {
        let identity = EdidIdentity::parse(&edid("LEN P24h-20", "V305PTDA")).unwrap();
        assert_eq!(identity.model.as_deref(), Some("LEN P24h-20"));
        assert_eq!(identity.serial.as_deref(), Some("V305PTDA"));
        assert_eq!(identity.hex.len(), 256);
        assert!(EdidIdentity::parse(&[0_u8; 128]).is_none());
        assert!(EdidIdentity::parse(&edid("A", "B")[..100]).is_none());
    }

    #[test]
    fn damaged_edids_are_rejected_or_read_without_nonsense() {
        let mut rng = crate::fuzz::Rng(0x5EED);
        let sample = edid("LEN P24h-20", "V305PTDA");
        for _ in 0..4000 {
            let mut bytes = sample.clone();
            for _ in 0..=rng.below(12) {
                let at = rng.below(bytes.len());
                bytes[at] = rng.next() as u8;
            }
            if rng.below(4) == 0 {
                bytes.truncate(rng.below(bytes.len()));
            }
            if let Some(identity) = EdidIdentity::parse(&bytes) {
                assert_eq!(identity.hex.len(), 256);
                for text in [identity.model, identity.serial].into_iter().flatten() {
                    assert!(!text.is_empty() && text.chars().count() <= 13);
                }
            }
        }
    }

    #[test]
    fn raw_steps_stay_in_range_and_follow_the_percent_for_every_maximum() {
        for max in [1, 2, 3, 7, 15, 50, 99, 100, 101, 255, 1000, 65534, u16::MAX] {
            let mut previous = 0;
            for percent in 0..=100 {
                let raw = super::percent_to_raw(percent, max);
                assert!(raw <= max && raw >= previous, "{percent}% of {max}: {raw}");
                previous = raw;
                assert!(super::raw_to_percent(raw, max) <= 100);
            }
            assert_eq!((super::percent_to_raw(0, max), previous), (0, max));
        }
    }

    #[test]
    fn a_name_outside_ascii_still_matches_what_discovery_wrote() {
        let mut bytes = edid("Buro", "S1");
        // 0xFC is not valid UTF-8 on its own, as monitors send it.
        bytes[54 + 5 + 1] = 0xfc;
        let identity = EdidIdentity::parse(&bytes).unwrap();
        // ddcutil prints the raw bytes; the daemon reads its output lossily.
        let printed = String::from_utf8_lossy(b"B\xfcro").into_owned();
        assert_eq!(identity.model.as_deref(), Some(printed.as_str()));
        assert!(identity.matches(&identified("card1-DP-1", &printed, Some("S1"))));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn bus_is_used_only_when_the_connector_edid_proves_identity() {
        let root = tempfile::tempdir().unwrap();
        let dp = connector(
            root.path(),
            "card1-DP-1",
            "connected",
            &edid("Mi Monitor", "X1"),
        );
        std::fs::create_dir(dp.join("i2c-7")).unwrap();
        std::os::unix::fs::symlink("../../../i2c-2", dp.join("ddc")).unwrap();
        let hdmi = connector(
            root.path(),
            "card1-HDMI-A-1",
            "connected",
            &edid("Other", "S2"),
        );
        std::os::unix::fs::symlink("../../../i2c-5", hdmi.join("ddc")).unwrap();
        connector(
            root.path(),
            "card1-DP-2",
            "disconnected",
            &edid("Mi Monitor", "X1"),
        );

        let plan = |selector: &MonitorSelector| {
            let identity = build_selector(selector).unwrap();
            verified_bus_selection(&identity, selector, root.path()).map(|plan| plan.args.join(" "))
        };
        // DisplayPort: the AUX adapter inside the connector wins over `ddc`.
        assert_eq!(
            plan(&identified("card1-DP-1", "Mi Monitor", None)).as_deref(),
            Some("--bus 7")
        );
        // As everywhere else, the case of a model does not matter.
        assert_eq!(
            plan(&identified("card1-DP-1", "MI MONITOR", None)).as_deref(),
            Some("--bus 7")
        );
        assert_eq!(
            plan(&identified("card1-DP-1", "Mi Monitor", Some("X1"))).as_deref(),
            Some("--bus 7")
        );
        // Other connectors use their `ddc` adapter.
        assert_eq!(
            plan(&identified("card1-HDMI-A-1", "Other", None)).as_deref(),
            Some("--bus 5")
        );
        // Any mismatching identity keeps ddcutil's own matching.
        assert_eq!(
            plan(&identified("card1-DP-1", "Mi Monitor", Some("X2"))),
            None
        );
        assert_eq!(plan(&identified("card1-DP-1", "Other", None)), None);
        assert_eq!(plan(&identified("card1-DP-2", "Mi Monitor", None)), None);
        assert_eq!(plan(&identified("card1-DP-9", "Mi Monitor", None)), None);
        assert_eq!(plan(&identified("../card1-DP-1", "Mi Monitor", None)), None);
        // Without an identity field the connector alone proves nothing.
        let connector_only = MonitorSelector {
            connector: Some(String::from("card1-DP-1")),
            ddc_bus: Some(3),
            ..MonitorSelector::default()
        };
        assert_eq!(plan(&connector_only), None);
    }

    #[test]
    fn verified_bus_writes_directly_and_falls_back_when_the_bus_fails() {
        let root = tempfile::tempdir().unwrap();
        let dp = connector(
            root.path(),
            "card1-DP-1",
            "connected",
            &edid("Mi Monitor", "X1"),
        );
        std::fs::create_dir(dp.join("i2c-7")).unwrap();
        let monitor = ddc_monitor(identified("card1-DP-1", "Mi Monitor", None));

        let fast = FakeRunner::new().with_success(
            "ddcutil",
            &[
                "--noconfig",
                "--noverify",
                "--bus",
                "7",
                "setvcp",
                "10",
                "40",
            ],
            "",
        );
        let write = apply_with_runner_in(&fast, &monitor, 40, Duration::from_secs(4), root.path())
            .expect("bus write");
        assert_eq!(write.attempts, 1);
        assert!(write.detail.contains("bus 7"), "{}", write.detail);

        let fallback = FakeRunner::new()
            .with_output(
                "ddcutil",
                &[
                    "--noconfig",
                    "--noverify",
                    "--bus",
                    "7",
                    "setvcp",
                    "10",
                    "40",
                ],
                Some(1),
                "",
                "No monitor detected on bus /dev/i2c-7",
            )
            .with_success(
                "ddcutil",
                &[
                    "--noconfig",
                    "--noverify",
                    "--model",
                    "Mi Monitor",
                    "setvcp",
                    "10",
                    "40",
                ],
                "",
            );
        let write =
            apply_with_runner_in(&fallback, &monitor, 40, Duration::from_secs(4), root.path())
                .expect("fallback write");
        assert_eq!(write.attempts, 2);

        let read = FakeRunner::new()
            .with_output(
                "ddcutil",
                &["--noconfig", "--terse", "--bus", "7", "getvcp", "10"],
                Some(1),
                "",
                "No monitor detected on bus /dev/i2c-7",
            )
            .with_success(
                "ddcutil",
                &[
                    "--noconfig",
                    "--terse",
                    "--model",
                    "Mi Monitor",
                    "getvcp",
                    "10",
                ],
                "VCP 10 C 33 100\n",
            );
        let observed = read_with_runner_in(&read, &monitor, Duration::from_secs(4), root.path())
            .expect("fallback read");
        assert_eq!(observed.percent, 33);
    }

    #[test]
    fn selector_semantics_distinguish_equality_from_overlap() {
        let model = MonitorSelector {
            model: Some(String::from("U2720Q")),
            ..MonitorSelector::default()
        };
        let serial_model = MonitorSelector {
            serial: Some(String::from("ABC123")),
            model: Some(String::from("U2720Q")),
            ..MonitorSelector::default()
        };
        let other_serial_model = MonitorSelector {
            serial: Some(String::from("BBB")),
            model: Some(String::from("U2720Q")),
            ..MonitorSelector::default()
        };
        let other_model = MonitorSelector {
            model: Some(String::from("OTHER")),
            ..MonitorSelector::default()
        };

        assert_eq!(
            selector_relation(&model, &serial_model).unwrap(),
            DdcSelectorRelation::MayOverlap
        );
        assert_eq!(
            selector_relation(&serial_model, &other_serial_model).unwrap(),
            DdcSelectorRelation::ProvablyDisjoint
        );
        assert_eq!(
            selector_relation(&model, &other_model).unwrap(),
            DdcSelectorRelation::ProvablyDisjoint
        );
        assert_eq!(
            selector_relation(
                &MonitorSelector {
                    serial: Some(String::from("ABC123")),
                    ..MonitorSelector::default()
                },
                &MonitorSelector {
                    serial: Some(String::from("abc123")),
                    ..MonitorSelector::default()
                },
            )
            .unwrap(),
            DdcSelectorRelation::Equal
        );
        assert_eq!(
            selector_relation(
                &MonitorSelector {
                    ddc_bus: Some(7),
                    ..MonitorSelector::default()
                },
                &MonitorSelector {
                    ddc_bus: Some(8),
                    ..MonitorSelector::default()
                },
            )
            .unwrap(),
            DdcSelectorRelation::ProvablyDisjoint
        );
        assert_eq!(
            selector_relation(
                &MonitorSelector {
                    ddc_bus: Some(7),
                    ..MonitorSelector::default()
                },
                &MonitorSelector {
                    serial: Some(String::from("ABC123")),
                    ..MonitorSelector::default()
                },
            )
            .unwrap(),
            DdcSelectorRelation::MayOverlap
        );

        let mi_model = MonitorSelector {
            model: Some(String::from("Mi Monitor")),
            connector: Some(String::from("card1-DP-1")),
            ..MonitorSelector::default()
        };
        let len_serial_model = MonitorSelector {
            serial: Some(String::from("V305PTDA")),
            model: Some(String::from("LEN P24h-20")),
            connector: Some(String::from("card1-DP-3")),
            ddc_bus: Some(9),
            ..MonitorSelector::default()
        };
        assert_eq!(
            selector_relation(&mi_model, &len_serial_model).unwrap(),
            DdcSelectorRelation::ProvablyDisjoint
        );

        let model_with_bus = MonitorSelector {
            model: Some(String::from("Mi Monitor")),
            ddc_bus: Some(7),
            ..MonitorSelector::default()
        };
        let plan = super::selector_plan(&model_with_bus).expect("model selector should be valid");
        assert_eq!(plan.args, ["--bus", "7"]);
    }

    #[test]
    fn retries_once_for_transient_ddc_failures_and_uses_stable_selectors() {
        let monitor = ddc_monitor(MonitorSelector {
            connector: Some(String::from("card1-DP-1")),
            serial: Some(String::from("ABC123")),
            model: Some(String::from("U2720Q")),
            edid: None,
            sysfs_path: None,
            ddc_bus: Some(7),
            ddc_address: Some(0x37),
        });
        let runner = FakeRunner::new()
            .with_output(
                "ddcutil",
                &[
                    "--noconfig",
                    "--noverify",
                    "--sn",
                    "ABC123",
                    "--model",
                    "U2720Q",
                    "setvcp",
                    "10",
                    "64",
                ],
                Some(1),
                "",
                "Device or resource busy",
            )
            .with_success(
                "ddcutil",
                &[
                    "--noconfig",
                    "--noverify",
                    "--sn",
                    "ABC123",
                    "--model",
                    "U2720Q",
                    "setvcp",
                    "10",
                    "64",
                ],
                "",
            );

        let result = apply_with_runner(&runner, &monitor, 64, Duration::from_secs(4))
            .expect("ddc write should succeed");

        assert_eq!(result.applied_percent, 64);
        assert_eq!(result.attempts, 2);

        let calls = runner.calls();
        let writes: Vec<_> = calls
            .iter()
            .filter(|call| call.contains("setvcp"))
            .collect();
        assert_eq!(writes.len(), 2);
        assert!(writes[0].contains("|--sn|ABC123|--model|U2720Q|setvcp|10|64"));
        assert!(!writes[0].contains("|--bus|7|"));
        // Reads stay bounded: one max lookup plus one readback before the retry.
        assert!(calls.iter().filter(|call| call.contains("getvcp")).count() <= 2);
    }

    #[test]
    fn falls_back_to_bus_when_no_stable_ddc_selector_exists() {
        let monitor = ddc_monitor(MonitorSelector {
            connector: Some(String::from("card1-DP-3")),
            serial: None,
            model: None,
            edid: None,
            sysfs_path: None,
            ddc_bus: Some(9),
            ddc_address: None,
        });
        let runner = FakeRunner::new().with_success(
            "ddcutil",
            &[
                "--noconfig",
                "--noverify",
                "--bus",
                "9",
                "setvcp",
                "10",
                "42",
            ],
            "",
        );

        let result = apply_with_runner(&runner, &monitor, 42, Duration::from_secs(4))
            .expect("ddc write should succeed");

        assert_eq!(result.attempts, 1);
        assert!(result.detail.contains("bus 9"));
    }

    #[test]
    fn rejects_connector_only_selector() {
        let monitor = ddc_monitor(MonitorSelector {
            connector: Some(String::from("card1-DP-1")),
            serial: None,
            model: None,
            edid: None,
            sysfs_path: None,
            ddc_bus: None,
            ddc_address: None,
        });
        let runner = FakeRunner::new();

        let error = apply_with_runner(&runner, &monitor, 50, Duration::from_secs(4))
            .expect_err("connector-only selector must fail");

        assert!(error
            .to_string()
            .contains("connector alone is not stable enough"));
    }

    #[test]
    fn reads_current_brightness_from_terse_vcp_output() {
        let monitor = ddc_monitor(MonitorSelector {
            connector: None,
            serial: None,
            model: None,
            edid: None,
            sysfs_path: None,
            ddc_bus: Some(7),
            ddc_address: None,
        });
        let runner = FakeRunner::new().with_success(
            "ddcutil",
            &["--noconfig", "--terse", "--bus", "7", "getvcp", "10"],
            "VCP 10 C 37 100\n",
        );
        let observation =
            super::read_with_runner(&runner, &monitor, Duration::from_secs(4)).expect("read");
        assert_eq!(observation.percent, 37);
    }

    #[test]
    fn retries_timeouts_only_once() {
        let monitor = ddc_monitor(MonitorSelector {
            connector: None,
            serial: None,
            model: None,
            edid: None,
            sysfs_path: None,
            ddc_bus: Some(6),
            ddc_address: None,
        });
        let runner = FakeRunner::new()
            .with_timeout(
                "ddcutil",
                &[
                    "--noconfig",
                    "--noverify",
                    "--bus",
                    "6",
                    "setvcp",
                    "10",
                    "55",
                ],
                Duration::from_secs(4),
                "timed out",
            )
            .with_timeout(
                "ddcutil",
                &[
                    "--noconfig",
                    "--noverify",
                    "--bus",
                    "6",
                    "setvcp",
                    "10",
                    "55",
                ],
                Duration::from_secs(4),
                "timed out again",
            );

        let error = apply_with_runner(&runner, &monitor, 55, Duration::from_secs(4))
            .expect_err("second timeout should fail");

        assert!(error.to_string().contains("timed out"));
        let calls = runner.calls();
        assert_eq!(
            calls.iter().filter(|call| call.contains("setvcp")).count(),
            2
        );
        assert!(calls.iter().filter(|call| call.contains("getvcp")).count() <= 2);
    }

    #[test]
    fn legacy_ddcutil_without_noconfig_falls_back_and_succeeds() {
        let monitor = ddc_monitor(MonitorSelector {
            connector: None,
            serial: None,
            model: None,
            edid: None,
            sysfs_path: None,
            ddc_bus: Some(9),
            ddc_address: None,
        });

        // Test write fallback
        let write_runner = FakeRunner::new()
            .with_success("ddcutil", &["--help"], "--brief")
            .with_output(
                "ddcutil",
                &[
                    "--noconfig",
                    "--noverify",
                    "--bus",
                    "9",
                    "setvcp",
                    "10",
                    "60",
                ],
                Some(1),
                "",
                "ddcutil option parsing failed: Unknown option --noconfig\n",
            )
            .with_success("ddcutil", &["--bus", "9", "setvcp", "10", "60"], "");

        let write_result = apply_with_runner(&write_runner, &monitor, 60, Duration::from_secs(4))
            .expect("write with fallback should succeed");
        assert_eq!(write_result.applied_percent, 60);

        // Test read fallback
        let read_runner = FakeRunner::new()
            .with_success("ddcutil", &["--help"], "--brief")
            .with_output(
                "ddcutil",
                &["--noconfig", "--terse", "--bus", "9", "getvcp", "10"],
                Some(1),
                "",
                "ddcutil option parsing failed: Unknown option --noconfig\n",
            )
            .with_success(
                "ddcutil",
                &["--brief", "--bus", "9", "getvcp", "10"],
                "VCP code 0x10 (Brightness): current value = 60, max value = 100\n",
            );

        let read_result = super::read_with_runner(&read_runner, &monitor, Duration::from_secs(4))
            .expect("read with fallback should succeed");
        assert_eq!(read_result.percent, 60);
    }

    #[test]
    fn legacy_fallback_does_not_mask_real_errors() {
        let monitor = ddc_monitor(MonitorSelector {
            ddc_bus: Some(9),
            ..MonitorSelector::default()
        });

        // Permission denied must fail without retrying without --noconfig
        let perm_runner = FakeRunner::new().with_output(
            "ddcutil",
            &[
                "--noconfig",
                "--noverify",
                "--bus",
                "9",
                "setvcp",
                "10",
                "60",
            ],
            Some(1),
            "",
            "Error: Permission denied accessing /dev/i2c-9\n",
        );

        let perm_err = apply_with_runner(&perm_runner, &monitor, 60, Duration::from_secs(4))
            .expect_err("permission denied must fail immediately");
        assert!(perm_err.to_string().contains("Permission denied"));

        // Unsupported VCP must fail without retrying without --noconfig
        let vcp_runner = FakeRunner::new().with_output(
            "ddcutil",
            &["--noconfig", "--terse", "--bus", "9", "getvcp", "10"],
            Some(1),
            "",
            "VCP feature 0x10 is not supported\n",
        );

        let vcp_err = super::read_with_runner(&vcp_runner, &monitor, Duration::from_secs(4))
            .expect_err("unsupported VCP must fail immediately");
        assert!(vcp_err.to_string().contains("not supported"));
    }

    fn bus_monitor(bus: u8) -> MonitorConfig {
        ddc_monitor(MonitorSelector {
            ddc_bus: Some(bus),
            ..MonitorSelector::default()
        })
    }

    const NO_DRM: &str = "/nonexistent-drm";

    /// One display taking seconds per command holds up its own bus, not the
    /// other one.
    #[cfg(unix)]
    #[test]
    fn a_slow_bus_does_not_delay_another() {
        // Queues of its own: another test's `detect` waiting in the shared ones
        // would hold this second bus back while the first is held.
        static QUEUES: super::Queues = super::Queues::new();
        let temp = tempfile::tempdir().expect("tempdir");
        let path = temp.path().join("ddc.lock");
        let lock = |bus| super::acquire_ddc_lock_in(&QUEUES, &path, bus, Duration::from_millis(60));
        std::thread::scope(|scope| {
            let (held_tx, held_rx) = std::sync::mpsc::channel();
            let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
            scope.spawn(move || {
                let _slow = lock(Some(210)).expect("first bus");
                held_tx.send(()).expect("held");
                let _ = done_rx.recv();
            });
            held_rx.recv().expect("held");
            let started = std::time::Instant::now();
            drop(lock(Some(211)).expect("another bus"));
            assert!(started.elapsed() < Duration::from_secs(1));
            done_tx.send(()).expect("done");
        });
    }

    /// `detect` walks every bus, so it waits for all and all wait for it.
    #[cfg(unix)]
    #[test]
    fn a_command_without_a_bus_runs_alone() {
        let temp = tempfile::tempdir().expect("tempdir");
        let path = temp.path().join("ddc.lock");
        let hold = |name: &str| {
            let file = OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(temp.path().join(name))
                .expect("lock file");
            rustix::fs::flock(&file, rustix::fs::FlockOperation::LockExclusive).expect("holder");
            file
        };
        let lock = |bus| super::acquire_ddc_lock_at(&path, bus, Duration::from_millis(40));
        // Another process's command on bus 212.
        let other = hold("ddc.lock.212");
        lock(Some(212)).expect_err("its bus is taken");
        drop(lock(Some(213)).expect("another is free"));
        drop(other);
        // Another process's detect.
        let detect = hold("ddc.lock");
        lock(Some(212)).expect_err("every bus is taken");
        lock(None).expect_err("so is detect");
        drop(detect);
        drop(lock(None).expect("free again"));
        let args = |line: &str| line.split(' ').map(String::from).collect::<Vec<_>>();
        assert_eq!(
            super::bus_of(&args("--noconfig --bus 7 getvcp 10")),
            Some(7)
        );
        assert_eq!(super::bus_of(&args("--noconfig --terse detect")), None);
    }

    #[test]
    fn an_unanswered_maximum_is_asked_for_again_later() {
        let start = std::time::Instant::now();
        let ask =
            |after: u64| super::ask_for_max_now("retry-test", start + Duration::from_secs(after));
        assert!(ask(0));
        assert!(!ask(899));
        assert!(ask(900));
        assert!(!ask(901));
    }

    #[test]
    fn percent_raw_scaling_round_trips_exactly_for_max_100() {
        for percent in 0..=100u8 {
            let raw = super::percent_to_raw(percent, 100);
            assert_eq!(raw, u16::from(percent));
            assert_eq!(super::raw_to_percent(raw, 100), percent);
        }
        // max >= 100 is stable too; max < 100 only to the raw resolution.
        for percent in 0..=100u8 {
            let raw = super::percent_to_raw(percent, 255);
            assert_eq!(super::raw_to_percent(raw, 255), percent);
        }
        assert_eq!(super::percent_to_raw(100, 50), 50);
        assert_eq!(super::percent_to_raw(50, 50), 25);
        assert_eq!(super::raw_to_percent(25, 50), 50);
        assert_eq!(super::raw_to_percent(7, 7), 100);
    }

    #[test]
    fn write_then_read_is_idempotent_so_no_redundant_writes() {
        for percent in 0..=100u8 {
            assert_eq!(super::quantize_percent(percent, 100), percent);
            assert_eq!(super::quantize_percent(percent, 255), percent);
        }
        // max 50 cannot represent every percent; the readback is the
        // quantized value and stays a fixed point.
        for percent in 0..=100u8 {
            let once = super::quantize_percent(percent, 50);
            assert_eq!(super::quantize_percent(once, 50), once);
            assert!(once.abs_diff(percent) <= 1);
        }
    }

    #[test]
    fn applied_percent_reports_what_the_monitor_will_read_back() {
        let drm = std::path::Path::new(NO_DRM);
        let monitor = bus_monitor(35);
        let read = FakeRunner::new().with_success(
            "ddcutil",
            &["--noconfig", "--terse", "--bus", "35", "getvcp", "10"],
            "VCP 10 C 10 50\n",
        );
        read_with_runner_in(&read, &monitor, Duration::from_secs(4), drm).expect("read");
        let write = FakeRunner::new().with_success(
            "ddcutil",
            &[
                "--noconfig",
                "--noverify",
                "--bus",
                "35",
                "setvcp",
                "10",
                "26",
            ],
            "",
        );
        let result =
            apply_with_runner_in(&write, &monitor, 51, Duration::from_secs(4), drm).expect("write");
        assert_eq!(result.applied_percent, 52);
        assert_eq!(write.calls().len(), 1);
    }

    #[test]
    fn read_scales_by_max_and_the_learned_max_scales_later_writes() {
        let drm = std::path::Path::new(NO_DRM);
        let monitor = bus_monitor(31);
        let read = FakeRunner::new().with_success(
            "ddcutil",
            &["--noconfig", "--terse", "--bus", "31", "getvcp", "10"],
            "VCP 10 C 128 255\n",
        );
        let observed =
            read_with_runner_in(&read, &monitor, Duration::from_secs(4), drm).expect("read");
        assert_eq!(observed.percent, 50);

        let write = FakeRunner::new().with_success(
            "ddcutil",
            &[
                "--noconfig",
                "--noverify",
                "--bus",
                "31",
                "setvcp",
                "10",
                "128",
            ],
            "",
        );
        apply_with_runner_in(&write, &monitor, 50, Duration::from_secs(4), drm).expect("write");
    }

    #[test]
    fn write_uses_learned_max_and_unknown_monitors_default_to_100() {
        let drm = std::path::Path::new(NO_DRM);
        let monitor = bus_monitor(32);
        let read = FakeRunner::new().with_success(
            "ddcutil",
            &["--noconfig", "--terse", "--bus", "32", "getvcp", "10"],
            "VCP 10 C 25 50\n",
        );
        let observed =
            read_with_runner_in(&read, &monitor, Duration::from_secs(4), drm).expect("read");
        assert_eq!(observed.percent, 50);
        let write = FakeRunner::new().with_success(
            "ddcutil",
            &[
                "--noconfig",
                "--noverify",
                "--bus",
                "32",
                "setvcp",
                "10",
                "50",
            ],
            "",
        );
        apply_with_runner_in(&write, &monitor, 100, Duration::from_secs(4), drm).expect("write");

        let unknown = bus_monitor(33);
        let write = FakeRunner::new().with_success(
            "ddcutil",
            &[
                "--noconfig",
                "--noverify",
                "--bus",
                "33",
                "setvcp",
                "10",
                "73",
            ],
            "",
        );
        apply_with_runner_in(&write, &unknown, 73, Duration::from_secs(4), drm).expect("write");
    }

    #[test]
    fn impossible_readbacks_are_errors_not_values() {
        let drm = std::path::Path::new(NO_DRM);
        let monitor = bus_monitor(34);
        for reply in [
            "VCP 10 C 5 0\n",
            "VCP 10 C 101 100\n",
            "VCP 10 ERR\n",
            "",
            "Display not found\n",
        ] {
            let runner = FakeRunner::new().with_success(
                "ddcutil",
                &["--noconfig", "--terse", "--bus", "34", "getvcp", "10"],
                reply,
            );
            assert!(
                read_with_runner_in(&runner, &monitor, Duration::from_secs(4), drm).is_err(),
                "{reply:?}"
            );
        }
        // A failed read must not poison the learned max.
        let write = FakeRunner::new().with_success(
            "ddcutil",
            &[
                "--noconfig",
                "--noverify",
                "--bus",
                "34",
                "setvcp",
                "10",
                "40",
            ],
            "",
        );
        apply_with_runner_in(&write, &monitor, 40, Duration::from_secs(4), drm).expect("write");
    }

    #[test]
    fn renumbered_bus_is_resolved_from_the_connector_on_every_write() {
        let root = tempfile::tempdir().unwrap();
        let dp = connector(
            root.path(),
            "card1-DP-1",
            "connected",
            &edid("Mi Monitor", ""),
        );
        let monitor = ddc_monitor(identified("card1-DP-1", "Mi Monitor", None));
        for bus in ["7", "12"] {
            for entry in std::fs::read_dir(&dp).unwrap().flatten() {
                if entry.file_name().to_string_lossy().starts_with("i2c-") {
                    std::fs::remove_dir(entry.path()).unwrap();
                }
            }
            std::fs::create_dir(dp.join(format!("i2c-{bus}"))).unwrap();
            let runner = FakeRunner::new().with_success(
                "ddcutil",
                &[
                    "--noconfig",
                    "--noverify",
                    "--bus",
                    bus,
                    "setvcp",
                    "10",
                    "30",
                ],
                "",
            );
            let write =
                apply_with_runner_in(&runner, &monitor, 30, Duration::from_secs(4), root.path())
                    .expect("write");
            assert!(write.detail.contains(&format!("bus {bus}")));
        }
    }

    /// Two panels with the same EDID and no serial, on buses 7 and 8.
    fn twins(root: &std::path::Path) {
        for (name, bus) in [("card1-DP-1", "i2c-7"), ("card1-DP-2", "i2c-8")] {
            let dir = connector(root, name, "connected", &edid("Twin", ""));
            std::fs::create_dir(dir.join(bus)).unwrap();
        }
    }

    const TWIN_GET: [&str; 6] = ["--noconfig", "--terse", "--bus", "7", "getvcp", "10"];
    const TWIN_SET: [&str; 7] = [
        "--noconfig",
        "--noverify",
        "--bus",
        "7",
        "setvcp",
        "10",
        "40",
    ];

    #[test]
    fn a_twin_monitor_stays_on_its_bus_after_a_transient_write_failure() {
        let root = tempfile::tempdir().unwrap();
        twins(root.path());
        let runner = FakeRunner::new()
            .with_success("ddcutil", &TWIN_GET, "VCP 10 C 60 100\n")
            .with_output(
                "ddcutil",
                &TWIN_SET,
                Some(1),
                "",
                "DDC communication failed",
            )
            .with_output(
                "ddcutil",
                &TWIN_GET,
                Some(1),
                "",
                "DDC communication failed",
            )
            .with_success("ddcutil", &TWIN_SET, "");
        let monitor = ddc_monitor(identified("card1-DP-1", "Twin", None));
        let write =
            apply_with_runner_in(&runner, &monitor, 40, Duration::from_secs(1), root.path())
                .expect("the second try on the same bus lands");
        assert_eq!(write.attempts, 2);
    }

    #[test]
    fn a_twin_monitor_read_reports_the_real_error() {
        let root = tempfile::tempdir().unwrap();
        twins(root.path());
        let runner = FakeRunner::new().with_output(
            "ddcutil",
            &TWIN_GET,
            Some(1),
            "",
            "EACCES(13): Permission denied /dev/i2c-7",
        );
        let monitor = ddc_monitor(identified("card1-DP-1", "Twin", None));
        let error = read_with_runner_in(&runner, &monitor, Duration::from_secs(1), root.path())
            .expect_err("fails");
        assert!(error.to_string().contains("Permission"), "got: {error}");
    }

    #[test]
    fn identical_serialless_monitors_never_fall_back_to_the_first_match() {
        let root = tempfile::tempdir().unwrap();
        let first = connector(
            root.path(),
            "card1-DP-1",
            "connected",
            &edid("Mi Monitor", ""),
        );
        std::fs::create_dir(first.join("i2c-7")).unwrap();
        let second = connector(
            root.path(),
            "card1-DP-2",
            "connected",
            &edid("Mi Monitor", ""),
        );
        std::fs::create_dir(second.join("i2c-9")).unwrap();
        let monitor = ddc_monitor(identified("card1-DP-2", "Mi Monitor", None));
        let bus_args = [
            "--noconfig",
            "--noverify",
            "--bus",
            "9",
            "setvcp",
            "10",
            "40",
        ];

        // The verified bus targets the right connector.
        let ok = FakeRunner::new().with_success("ddcutil", &bus_args, "");
        let write = apply_with_runner_in(&ok, &monitor, 40, Duration::from_secs(4), root.path())
            .expect("bus write");
        assert!(write.detail.contains("bus 9"));

        // If that bus fails, `--model` would hit either monitor: the bus's
        // own error stands and nothing else is tried.
        let failing = FakeRunner::new()
            .with_output("ddcutil", &bus_args, Some(1), "", "No monitor")
            .with_output("ddcutil", &bus_args, Some(1), "", "No monitor");
        let error =
            apply_with_runner_in(&failing, &monitor, 40, Duration::from_secs(4), root.path())
                .expect_err("ambiguous fallback must fail");
        assert!(error.to_string().contains("No monitor"), "got: {error}");
        assert!(failing.calls().iter().all(|call| !call.contains("--model")));

        // Same for reads.
        let read = FakeRunner::new().with_output(
            "ddcutil",
            &["--noconfig", "--terse", "--bus", "9", "getvcp", "10"],
            Some(1),
            "",
            "No monitor",
        );
        let error = read_with_runner_in(&read, &monitor, Duration::from_secs(4), root.path())
            .expect_err("ambiguous read fallback must fail");
        assert!(error.to_string().contains("No monitor"), "got: {error}");
        assert!(read.calls().iter().all(|call| !call.contains("--model")));
    }

    fn ddc_monitor(selector: MonitorSelector) -> MonitorConfig {
        MonitorConfig {
            logical_id: String::from("desk"),
            backend: crate::backends::BackendKind::Ddc,
            enabled: true,
            allow_topology_retargeting: false,
            min_pct: 0,
            max_pct: 100,
            gain: 1.0,
            transition_gamma: 1.4,
            milestone_adjustments: Vec::new(),
            control_path: None,
            selector,
        }
    }

    #[test]
    fn two_selectors_are_disjoint_only_when_that_is_certain() {
        use DdcSelectorRelation::{Equal, MayOverlap, ProvablyDisjoint};
        let text = |value: &str| (!value.is_empty()).then(|| String::from(value));
        let named = |serial: &str, model: &str| MonitorSelector {
            serial: text(serial),
            model: text(model),
            ..MonitorSelector::default()
        };
        let on_bus = |bus| MonitorSelector {
            ddc_bus: Some(bus),
            ..MonitorSelector::default()
        };
        for (left, right, expected) in [
            (on_bus(4), on_bus(4), Equal),
            (on_bus(4), on_bus(5), ProvablyDisjoint),
            (named("S1", ""), named("s1", ""), Equal),
            (named("S1", ""), named("S2", ""), ProvablyDisjoint),
            (named("", "M1"), named("", "m1"), Equal),
            (named("", "M1"), named("", "M2"), ProvablyDisjoint),
            (named("S1", "M1"), named("S1", "M1"), Equal),
            (named("S1", "M1"), named("S2", "M1"), ProvablyDisjoint),
            (named("S1", "M1"), named("S1", "M2"), ProvablyDisjoint),
            (named("", "M1"), named("S1", "M1"), MayOverlap),
            (named("", "M2"), named("S1", "M1"), ProvablyDisjoint),
            (named("S1", ""), named("S1", "M1"), MayOverlap),
            (named("S2", ""), named("S1", "M1"), ProvablyDisjoint),
            (named("S1", ""), named("", "M1"), MayOverlap),
        ] {
            for (first, second) in [(&left, &right), (&right, &left)] {
                assert_eq!(
                    selector_relation(first, second).unwrap(),
                    expected,
                    "{first:?} / {second:?}"
                );
            }
        }
    }

    #[test]
    fn an_edid_selector_is_refused_with_the_keys_to_use_instead() {
        let error = super::selector_plan(&MonitorSelector {
            edid: Some("0f".repeat(128)),
            model: Some(String::from("Twin")),
            ..MonitorSelector::default()
        })
        .expect_err("an EDID never selected anything");
        for key in ["edid", "serial", "model", "connector"] {
            assert!(error.to_string().contains(key), "{error}");
        }
    }

    /// A bus number outlives the monitor that had it: with a model beside it,
    /// what the connector's EDID says is checked before any command.
    #[test]
    fn a_bus_selector_with_a_model_never_writes_another_model() {
        let root = tempfile::tempdir().unwrap();
        let dp = connector(root.path(), "card1-DP-1", "connected", &edid("Other", ""));
        std::fs::create_dir(dp.join("i2c-7")).unwrap();
        let monitor = ddc_monitor(MonitorSelector {
            model: Some(String::from("Twin")),
            ddc_bus: Some(7),
            ..MonitorSelector::default()
        });
        let runner = FakeRunner::new();
        let timeout = Duration::from_secs(1);
        apply_with_runner_in(&runner, &monitor, 40, timeout, root.path()).expect_err("write");
        read_with_runner_in(&runner, &monitor, timeout, root.path()).expect_err("read");
        assert!(runner.calls().is_empty(), "{:?}", runner.calls());
    }

    #[test]
    fn discovered_monitors_are_counted_by_every_identity_field() {
        let monitors = crate::ddcutil::parser::parse_ddc_detect(
            "Display 1\n   Monitor: A:M1:S1\nDisplay 2\n   Monitor: A:M1:S2\n",
        )
        .into_iter()
        .map(crate::discovery::model::RawDdcMonitor::into_discovery)
        .collect::<Vec<_>>();
        let count = |serial: &str, model: &str| {
            super::selector_match_count(
                &MonitorSelector {
                    serial: (!serial.is_empty()).then(|| serial.to_owned()),
                    model: Some(model.to_owned()),
                    ..MonitorSelector::default()
                },
                &monitors,
            )
            .unwrap()
        };
        assert_eq!(count("", "M1"), 2);
        assert_eq!(count("S1", "M1"), 1);
        assert_eq!(count("S1", "M2"), 0);
        assert_eq!(count("S9", "M1"), 0);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn only_connected_displays_count_and_match() {
        let root = tempfile::tempdir().unwrap();
        let first = edid("LEN P24h-20", "S1");
        connector(root.path(), "card1-DP-1", "connected", &first);
        connector(root.path(), "card1-DP-2", "disconnected", &first);
        // The disconnected port still holds the EDID of what left it.
        let selector = identified("card1-DP-1", "LEN P24h-20", None);
        assert_eq!(super::identity_match_count(&selector, root.path()), 1);
        assert!(super::refuse_ambiguous_identity(&selector, root.path()).is_ok());

        let second = connector(root.path(), "card1-DP-3", "connected", &first);
        assert!(super::refuse_ambiguous_identity(&selector, root.path()).is_err());

        std::fs::create_dir(second.join("i2c-9")).unwrap();
        let matching = |selector: MonitorSelector| {
            let mut found = super::connected_displays(&selector, root.path())
                .into_iter()
                .filter(|display| display.matches)
                .map(|display| display.output)
                .collect::<Vec<_>>();
            found.sort();
            found
        };
        let by = |connector: Option<&str>, ddc_bus| MonitorSelector {
            connector: connector.map(String::from),
            ddc_bus,
            ..MonitorSelector::default()
        };
        assert_eq!(matching(by(Some("card1-DP-1"), None)), ["DP-1"]);
        assert_eq!(matching(by(None, Some(9))), ["DP-3"]);
        assert_eq!(matching(by(None, Some(8))), Vec::<String>::new());
        assert_eq!(matching(by(None, None)), Vec::<String>::new());
    }

    #[test]
    fn a_connector_name_cannot_leave_the_drm_directory() {
        let root = tempfile::tempdir().unwrap();
        let drm = root.path().join("drm");
        std::fs::create_dir_all(&drm).unwrap();
        connector(&drm, "card1-DP-1", "disconnected", &edid("M", "S"));
        let nested = drm.join("sub");
        connector(&nested, "card", "disconnected", &edid("M", "S"));
        connector(root.path(), "outside", "disconnected", &edid("M", "S"));
        let off = |name: &str| super::connector_is_powered_off(&identified(name, "M", None), &drm);
        assert!(off("card1-DP-1"));
        assert!(
            !off("card1-DP-9"),
            "an unknown connector is not known to be off"
        );
        assert!(!off("sub/card"));
        assert!(!off("../outside"));

        connector(&nested, "live", "connected", &edid("M", "S"));
        std::fs::create_dir(nested.join("live/i2c-4")).unwrap();
        let selector = identified("sub/live", "M", None);
        let plan = super::selector_plan(&selector).unwrap();
        assert!(super::verified_bus_selection(&plan, &selector, &drm).is_none());

        #[cfg(target_os = "linux")]
        {
            super::use_drm_root_for_test(Some(&drm));
            let powered_off = super::connector_powered_off(&identified("card1-DP-1", "M", None));
            super::use_drm_root_for_test(None);
            assert!(powered_off);
        }
    }

    #[test]
    fn empty_descriptors_give_no_name_and_the_whole_block_is_compared() {
        let identity = EdidIdentity::parse(&edid("", "")).unwrap();
        assert_eq!((&identity.model, &identity.serial), (&None, &None));
        let by_edid = |hex: String| MonitorSelector {
            edid: Some(hex),
            ..MonitorSelector::default()
        };
        assert!(identity.matches(&by_edid(identity.hex.to_uppercase())));
        assert!(!identity.matches(&by_edid("0".repeat(256))));
    }

    #[cfg(unix)]
    #[test]
    fn a_released_lock_is_really_taken_again() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("lock");
        let take =
            || super::acquire_ddc_lock_at(&path, None, Duration::from_secs(1)).expect("lock");
        drop(take());
        let outer = take();
        assert!(outer.owner);
        assert!(!take().owner, "a nested guard holds nothing of its own");
        assert!(outer.owner);
    }
}
