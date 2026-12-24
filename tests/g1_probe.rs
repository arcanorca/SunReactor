//! Independent grading probes (G1). Each test prints what the code does; an
//! assertion states what a user would expect, so a failing test is a finding.
#![cfg(target_os = "linux")]

use chrono::{DateTime, Duration, TimeZone, Utc};
use sunreactor::config::{MonitorConfig, MonitorMilestoneAdjustment, SolarPolicyConfig};
use sunreactor::ipc::{DayCurveResponse, ResponseEnvelope};
use sunreactor::policy::milestones::AutomationMilestone;
use sunreactor::policy::preview::{day_curve, PreviewInputs};
use sunreactor::solar::Location;

fn monitor(id: &str, offsets: &[(AutomationMilestone, i16)]) -> MonitorConfig {
    MonitorConfig {
        logical_id: id.to_owned(),
        min_pct: 0,
        max_pct: 100,
        milestone_adjustments: offsets
            .iter()
            .map(|&(milestone, minutes_offset)| MonitorMilestoneAdjustment {
                milestone,
                minutes_offset,
            })
            .collect(),
        ..MonitorConfig::default()
    }
}

/// docs/PROTOCOL.md: "a client treats ... an unknown code as `unknown`".
#[test]
fn an_unknown_error_code_from_a_newer_daemon_still_parses() {
    let reply = r#"{"version":1,"response":"error","code":"rate_limited","message":"m"}"#;
    let parsed: Result<ResponseEnvelope, _> = serde_json::from_str(reply);
    println!("{parsed:?}");
    assert!(parsed.is_ok());
}
