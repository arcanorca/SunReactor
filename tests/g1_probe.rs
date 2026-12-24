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

#[test]
fn day_curve_reply_fits_the_frame() {
    let location = Location::from_timezone_name(41.0, 29.0, "Europe/Istanbul").unwrap();
    let config = SolarPolicyConfig::default();
    let mut first_too_big = None;
    for count in 1..=16 {
        let monitors: Vec<_> = (0..count)
            .map(|i| monitor(&format!("external-monitor-{i}"), &[]))
            .collect();
        let inputs = PreviewInputs {
            location: &location,
            config: &config,
            monitors: &monitors,
        };
        let now = Utc.with_ymd_and_hms(2026, 6, 21, 9, 0, 0).unwrap();
        let curve = day_curve(&inputs, now, 10, Some(0.9)).unwrap();
        let bytes = serde_json::to_vec(&ResponseEnvelope::day_curve(DayCurveResponse::from_curve(
            &curve,
            now.timestamp() as u64,
        )))
        .unwrap()
        .len();
        println!("{count} monitors: {bytes} bytes");
        if bytes > 64 * 1024 && first_too_big.is_none() {
            first_too_big = Some(count);
        }
    }
    assert_eq!(first_too_big, None);
}

/// The agent of `OpenWeatherProvider` (same timeouts), against a server that
/// keeps each read just inside the limit.
#[test]
fn a_dripping_server_does_not_hold_the_weather_worker_forever() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = stream.read(&mut [0; 1024]);
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\n");
        for _ in 0..12 {
            std::thread::sleep(std::time::Duration::from_millis(600));
            if stream.write_all(b" ").is_err() {
                return;
            }
        }
    });
    let limit = std::time::Duration::from_secs(1);
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(limit)
        .timeout_read(limit)
        .timeout_write(limit)
        .build();
    let started = std::time::Instant::now();
    let result = agent
        .get(&format!("http://{address}/"))
        .call()
        .map(|r| r.into_string().map(|s| s.len()));
    println!(
        "{:?} after {:?}",
        result.map(|r| r.map_err(|e| e.to_string())),
        started.elapsed()
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
}

/// docs/PROTOCOL.md: "a client treats ... an unknown code as `unknown`".
#[test]
fn an_unknown_error_code_from_a_newer_daemon_still_parses() {
    let reply = r#"{"version":1,"response":"error","code":"rate_limited","message":"m"}"#;
    let parsed: Result<ResponseEnvelope, _> = serde_json::from_str(reply);
    println!("{parsed:?}");
    assert!(parsed.is_ok());
}
