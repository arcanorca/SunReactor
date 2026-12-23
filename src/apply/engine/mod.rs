//! The apply pipeline: turns one [`PolicyOutput`] into backend writes.
//!
//! One run has four phases, always in this order:
//!
//! 1. **resolve** ([`plan::ResolvedSettings`]) — pick the effective settings
//!    and cancel fades when smooth transitions are off;
//! 2. **plan** ([`plan::plan_targets`]) — walk policy targets sequentially, in
//!    policy order, through the gate chain; gates may read hardware and update
//!    runtime state, holds and fades;
//! 3. **write** ([`write::dispatch_all`]) — run every planned write
//!    concurrently, one scoped thread per target;
//! 4. **commit** ([`summary::commit`]) — fold the outcomes into runtime state
//!    and an [`ApplySummary`], again in policy order.
//!
//! The wake probe ([`probe_and_correct_with_external_state`]) is a separate,
//! cheaper reconciliation loop that shares the external-change rules in
//! [`gate`].

mod deviation;
mod fade_step;
mod gate;
mod plan;
mod probe;
mod refusal;
mod summary;
#[cfg(test)]
mod tests;
mod write;

pub(crate) use fade_step::{apply_fade_step, FadeInputs};
pub(crate) use gate::is_reset_shaped;
#[cfg(test)]
use probe::probe_and_correct_with;
pub(crate) use probe::{probe_and_correct_with_external_state, ProbeInputs, ProbeSinks};

use super::types::{ApplySettings, ApplySummary, ExternalHold, Presence};
use crate::backends::ProcessRunner;
use crate::config::MonitorConfig;
use crate::policy::PolicyOutput;
use crate::runtime::fade::FadeEngine;
use crate::runtime::topology::ReconcileAction;
use crate::state::RuntimeState;
use std::collections::BTreeMap;

/// Read-only inputs of one apply run. Everything is borrowed; nothing is
/// cloned.
pub(crate) struct ApplyInputs<'a, R> {
    pub monitors: &'a [MonitorConfig],
    pub policy: &'a PolicyOutput,
    pub runner: &'a R,
    pub now_epoch_s: u64,
    /// Settings derived from config; replaced wholesale by `settings_override`.
    pub default_settings: ApplySettings,
    /// Manual (IPC) settings. `Some` also bypasses failure backoff.
    pub settings_override: Option<ApplySettings>,
    /// Topology verdicts indexed like `monitors`. Empty disables topology
    /// gating; a monitor without a verdict is not gated.
    pub reconcile_actions: &'a [ReconcileAction],
    /// While `now_epoch_s` is before this deadline, drift is corrected instead
    /// of being treated as an external change.
    pub recovery_until_epoch_s: Option<u64>,
    pub presence: Presence,
}

/// The mutable runtime collaborators an apply run, a probe or a fade step
/// updates.
pub(crate) struct ApplySinks<'a> {
    pub state: &'a mut RuntimeState,
    pub fade_engine: Option<&'a mut FadeEngine>,
    /// `None` disables external-change detection entirely.
    pub external_holds: Option<&'a mut BTreeMap<String, ExternalHold>>,
}

/// Runs the resolve → plan → write → commit pipeline described in the module
/// docs: applies `policy` to the monitors the topology allows, honouring holds.
pub(crate) fn apply<R: ProcessRunner + Sync>(
    inputs: &ApplyInputs<'_, R>,
    mut sinks: ApplySinks<'_>,
) -> ApplySummary {
    let resolved = plan::ResolvedSettings::resolve(inputs, &mut sinks);
    let work = plan::plan_targets(inputs, &resolved, &mut sinks);
    let outcomes = write::dispatch_all(inputs.runner, &resolved.settings, work);
    summary::commit(outcomes, sinks.state, inputs.now_epoch_s)
}
