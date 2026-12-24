//! Virtual displays for the scenario simulator (test builds only).
//!
//! The dispatch functions and the connector probe ask here first, so the real
//! decision code runs unchanged against monitors with real quirks: silent in
//! standby, factory values after power-on, ignored writes, coarse step grids.
//! Displays are keyed by their selector (DDC serial or sysfs path); a monitor
//! without a display on the bench goes to its real backend.

use crate::backends::{BackendError, BackendKind, BackendObservation, BackendWrite};
use crate::config::MonitorConfig;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

/// One virtual display. Times are simulator milliseconds.
#[derive(Debug)]
pub(crate) struct Display {
    pub(crate) value: u8,
    pub(crate) now_ms: u64,
    /// The kernel reports the connector as connected.
    pub(crate) plugged: bool,
    /// Does not answer DDC at all (standby, waking, switched away).
    pub(crate) silent: bool,
    /// Takes writes but no longer answers reads.
    pub(crate) mute: bool,
    /// No EDID names it and its bus: a quick probe leaves it unread.
    pub(crate) unverified: bool,
    /// The panel shows nothing (blanked, lid closed, asleep), whether or not
    /// it still answers. Writing to it now is writing to a sleeping display.
    pub(crate) dark: bool,
    /// Until this time the monitor reads this value and ignores writes.
    pub(crate) glitches: Vec<(u64, u8)>,
    pub(crate) ignore_writes: u8,
    /// Every n-th read fails with a NULL response (0 = never).
    pub(crate) null_every: u32,
    pub(crate) step: u8,
    /// Raw levels of a coarse laptop panel (`max_brightness`), if any.
    pub(crate) levels: Option<u16>,
    pub(crate) reads: u32,
    /// A desktop dim to this value that lands just before the next write: after
    /// the daemon's read, ahead of its command.
    pub(crate) dim_before_write: Option<u8>,
    /// `(time, percent, display was dark, value shown before)` per write.
    pub(crate) writes: Vec<(u64, u8, bool, u8)>,
}

impl Display {
    pub(crate) fn new(value: u8) -> Self {
        Self {
            value,
            now_ms: 0,
            plugged: true,
            silent: false,
            mute: false,
            unverified: false,
            dark: false,
            glitches: Vec::new(),
            ignore_writes: 0,
            null_every: 0,
            step: 1,
            levels: None,
            reads: 0,
            dim_before_write: None,
            writes: Vec::new(),
        }
    }

    /// Value the monitor itself (or the desktop) sets, snapped to its grid.
    pub(crate) fn set(&mut self, percent: u8) {
        if let Some(max) = self.levels {
            // sysfs: the write rounds to a raw level, the readback floors it.
            let raw = ((u16::from(percent) * max + 50) / 100).max(u16::from(percent > 0));
            self.value = (raw * 100 / max).min(100) as u8;
            return;
        }
        let step = u16::from(self.step.max(1));
        self.value = ((u16::from(percent) + step / 2) / step * step).min(100) as u8;
    }

    fn glitch(&self) -> Option<u8> {
        self.glitches
            .iter()
            .find(|(until, _)| self.now_ms < *until)
            .map(|(_, value)| *value)
    }
}

pub(crate) type Handle = Arc<Mutex<Display>>;

static BENCH: Mutex<BTreeMap<String, Handle>> = Mutex::new(BTreeMap::new());

fn key(monitor: &MonitorConfig) -> Option<String> {
    let selector = &monitor.selector;
    selector
        .serial
        .clone()
        .or_else(|| selector.sysfs_path.clone())
}

fn display(monitor: &MonitorConfig) -> Option<Handle> {
    BENCH
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&key(monitor)?)
        .cloned()
}

/// Puts `display` on the bench under `key` (the monitor's serial or sysfs path).
pub(crate) fn attach(key: String, display: Display) -> Handle {
    let handle = Arc::new(Mutex::new(display));
    BENCH
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(key, Arc::clone(&handle));
    handle
}

pub(crate) fn detach(key: &str) {
    BENCH
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(key);
}

fn no_answer(message: &str) -> BackendError {
    BackendError::Io {
        backend: BackendKind::Ddc,
        program: String::from("bench"),
        message: message.to_owned(),
        attempts: 1,
    }
}

pub(super) fn read(monitor: &MonitorConfig) -> Option<Result<BackendObservation, BackendError>> {
    let handle = display(monitor)?;
    let mut display = handle.lock().unwrap_or_else(PoisonError::into_inner);
    display.reads += 1;
    if !display.plugged || display.silent || display.mute {
        return Some(Err(no_answer("timed out")));
    }
    if display.null_every > 0 && display.reads % display.null_every == 0 {
        return Some(Err(no_answer("DDC null response")));
    }
    let percent = display.glitch().unwrap_or(display.value);
    Some(Ok(BackendObservation { percent }))
}

pub(super) fn quick_read(
    monitor: &MonitorConfig,
) -> Option<Result<Option<BackendObservation>, BackendError>> {
    let unverified = display(monitor)?
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .unverified;
    if unverified {
        return Some(Ok(None));
    }
    read(monitor).map(|result| result.map(Some))
}

pub(super) fn write(
    monitor: &MonitorConfig,
    percent: u8,
) -> Option<Result<BackendWrite, BackendError>> {
    let handle = display(monitor)?;
    let mut display = handle.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(dim) = display.dim_before_write.take() {
        display.set(dim);
    }
    let entry = (display.now_ms, percent, display.dark, display.value);
    display.writes.push(entry);
    if !display.plugged || display.silent {
        return Some(Err(no_answer("timed out")));
    }
    if display.ignore_writes > 0 {
        display.ignore_writes -= 1;
    } else if display.glitch().is_none() {
        display.set(percent);
    }
    // A coarse panel reports what it really took.
    let applied_percent = if display.levels.is_some() {
        display.value
    } else {
        percent
    };
    Some(Ok(BackendWrite {
        backend: monitor.backend,
        applied_percent,
        attempts: 1,
        detail: String::new(),
    }))
}

pub(super) fn unplugged(monitor: &MonitorConfig) -> Option<bool> {
    let handle = display(monitor)?;
    let display = handle.lock().unwrap_or_else(PoisonError::into_inner);
    Some(!display.plugged)
}
