//! The one place a hardware write happens and is booked: the concurrent writes
//! of a tick, the probe's correction and every fade step go through here.

use super::plan::{PlannedWrite, WorkItem};
use crate::apply::decision::record_attempted_hardware_write;
use crate::apply::dispatch::apply_monitor_target;
use crate::apply::types::{ApplyRecord, ApplySettings};
use crate::backends::{BackendError, BackendKind, BackendWrite, ProcessRunner};
use crate::config::MonitorConfig;
use crate::state::{FailureBackoffState, RuntimeState};
use std::thread::ScopedJoinHandle;

/// The result of one planned target after the write phase.
pub(super) enum Outcome<'a> {
    Skipped(ApplyRecord),
    Written {
        write: PlannedWrite<'a>,
        result: Result<BackendWrite, BackendError>,
    },
}

/// A write that failed, with the backoff it earned.
pub(super) struct FailedWrite {
    pub(super) error: BackendError,
    pub(super) backoff: FailureBackoffState,
}

/// Books one write of `percent` to `monitor`: the write budget, then the new
/// baseline, or the reason status shows and the backoff.
pub(super) fn book(
    state: &mut RuntimeState,
    monitor: &MonitorConfig,
    percent: u8,
    result: Result<BackendWrite, BackendError>,
    now_epoch_s: u64,
) -> Result<BackendWrite, FailedWrite> {
    record_attempted_hardware_write(
        state,
        &monitor.logical_id,
        now_epoch_s,
        &result,
        "hardware_write",
    );
    match result {
        Ok(done) => {
            state.record_write_success(
                &monitor.logical_id,
                percent,
                done.applied_percent,
                now_epoch_s,
            );
            Ok(done)
        }
        Err(error) => {
            state.note_write_problem(
                &monitor.logical_id,
                crate::diagnosis::classify_write_error(monitor.backend, &error),
            );
            let backoff = state.record_apply_failure(
                &monitor.logical_id,
                monitor.backend,
                error.failure_kind(),
                now_epoch_s,
            );
            Err(FailedWrite { error, backoff })
        }
    }
}

/// Runs every planned write concurrently, one scoped thread per target.
///
/// Invariant: all threads are spawned (in plan order) before any is joined,
/// and outcomes keep plan order. Skip items pass through untouched. Writes
/// share no mutable state; runtime state is only updated in the commit phase.
pub(super) fn dispatch_all<'a, R: ProcessRunner + Sync>(
    runner: &R,
    settings: &ApplySettings,
    work: Vec<WorkItem<'a>>,
) -> Vec<Outcome<'a>> {
    enum Pending<'a, 'scope> {
        Skipped(ApplyRecord),
        Running(
            PlannedWrite<'a>,
            ScopedJoinHandle<'scope, Result<BackendWrite, BackendError>>,
        ),
    }

    std::thread::scope(|scope| {
        let pending = work
            .into_iter()
            .map(|item| match item {
                WorkItem::Skip(record) => Pending::Skipped(record),
                WorkItem::Dispatch(write) => Pending::Running(
                    write,
                    scope.spawn(move || {
                        apply_monitor_target(
                            runner,
                            write.monitor,
                            write.target,
                            write.applied_percent,
                            settings,
                        )
                    }),
                ),
            })
            .collect::<Vec<_>>();

        pending
            .into_iter()
            .map(|pending| match pending {
                Pending::Skipped(record) => Outcome::Skipped(record),
                Pending::Running(write, handle) => Outcome::Written {
                    write,
                    // A panicking backend must not take the daemon down: it
                    // becomes an I/O failure so backoff handles it.
                    result: handle.join().unwrap_or_else(|_| Err(dispatch_panicked())),
                },
            })
            .collect()
    })
}

fn dispatch_panicked() -> BackendError {
    BackendError::Io {
        backend: BackendKind::Backlight,
        program: String::from("apply_monitor_target"),
        message: String::from("thread panicked during hardware dispatch"),
        attempts: 0,
    }
}
