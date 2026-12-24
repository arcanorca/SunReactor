//! Independent grading probes (G1). Each test prints what the code does; an
//! assertion states what a user would expect, so a failing test is a finding.
#![cfg(target_os = "linux")]

use chrono::{DateTime, Duration, TimeZone, Utc};
use sunreactor::config::{MonitorConfig, MonitorMilestoneAdjustment, SolarPolicyConfig};
use sunreactor::ipc::{DayCurveResponse, ResponseEnvelope};
use sunreactor::policy::milestones::AutomationMilestone;
use sunreactor::policy::preview::{day_curve, PreviewInputs};
use sunreactor::solar::Location;
use sunreactor::state::RuntimeState;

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
fn one_monitors_override_time_does_not_change_anothers() {
    let mut state = RuntimeState::default();
    state.set_monitor_override("a", 40, Some(1_000 + 600)); // `--minutes 10`
    state.set_monitor_override("b", 60, None); // until resumed
    let after = state.effective_control(1_000 + 3_600);
    assert_eq!(
        after.monitor_override_percent("a"),
        None,
        "a was set for 10 minutes"
    );
}

#[test]
fn a_later_short_override_does_not_end_an_indefinite_one() {
    let mut state = RuntimeState::default();
    state.set_monitor_override("a", 40, None);
    state.set_monitor_override("b", 60, Some(1_600));
    let after = state.effective_control(5_000);
    assert_eq!(after.monitor_override_percent("a"), Some(40));
}

#[test]
fn an_indefinite_override_survives_the_curve_passing_its_value() {
    let mut state = RuntimeState::default();
    state.set_monitor_override("a", 40, None);
    state.refresh_effective_control(100, [("a", 55)]);
    state.refresh_effective_control(200, [("a", 40)]); // evening passes 40%
    let later = state.refresh_effective_control(300, [("a", 15)]);
    assert_eq!(later.monitor_override_percent("a"), Some(40));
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

/// Largest change between two adjacent minutes over three days.
fn worst_step(
    location: &Location,
    config: &SolarPolicyConfig,
    monitors: &[MonitorConfig],
    start: DateTime<Utc>,
) -> (u8, DateTime<Utc>, u8, u8) {
    let inputs = PreviewInputs {
        location,
        config,
        monitors,
    };
    let mut worst = (0, start, 0, 0);
    for chunk in 0..3_i64 {
        let from = start + Duration::days(chunk) - Duration::minutes(1);
        let curve = &inputs.sample_curves(from, 1, 1442, None).unwrap()[0];
        for (i, pair) in curve.windows(2).enumerate() {
            let d = pair[0].abs_diff(pair[1]);
            if d > worst.0 {
                worst = (d, from + Duration::minutes(i as i64), pair[0], pair[1]);
            }
        }
    }
    worst
}

#[test]
fn the_curve_never_jumps() {
    let places = [
        (0.0, 0.0, "UTC"),
        (41.0, 29.0, "Europe/Istanbul"),
        (51.5, -0.1, "Europe/London"),
        (-33.9, 151.2, "Australia/Sydney"),
        (1.87, -157.4, "Pacific/Kiritimati"),
        (-13.8, -171.7, "Pacific/Apia"),
        (-17.7, 178.0, "Pacific/Fiji"),
        (64.1, -21.9, "Atlantic/Reykjavik"),
        (61.2, -149.9, "America/Anchorage"),
        (65.0, 25.5, "Europe/Helsinki"),
        (68.4, 17.4, "Europe/Oslo"),
        (69.65, 18.96, "Europe/Oslo"),
        (72.0, 19.0, "Europe/Oslo"),
        (78.2, 15.6, "Arctic/Longyearbyen"),
        (-77.8, 166.7, "Antarctica/McMurdo"),
        (30.0, 31.2, "Africa/Cairo"),
        (40.0, 75.9, "Asia/Shanghai"),
    ];
    let offsets: [&[(AutomationMilestone, i16)]; 3] = [
        &[],
        &[
            (AutomationMilestone::Rise50, 90),
            (AutomationMilestone::Fall50, -60),
        ],
        &[
            (AutomationMilestone::NightFloor, 180),
            (AutomationMilestone::RiseStart, -180),
        ],
    ];
    let mut bad = Vec::new();
    for (latitude, longitude, zone) in places {
        let location = Location::from_timezone_name(latitude, longitude, zone).unwrap();
        for month in 1..=12 {
            for day in [5, 20, 27] {
                let start = Utc.with_ymd_and_hms(2026, month, day, 0, 0, 0).unwrap();
                for (kind, offset) in offsets.iter().enumerate() {
                    for adaptive in [true, false] {
                        let config = SolarPolicyConfig {
                            use_adaptive_zenith: adaptive,
                            ..SolarPolicyConfig::default()
                        };
                        let monitors = [monitor("a", offset)];
                        let (d, at, a, b) = worst_step(&location, &config, &monitors, start);
                        if d > 8 {
                            bad.push((d, zone, latitude, at, a, b, kind, adaptive));
                        }
                    }
                }
            }
        }
    }
    bad.sort_by_key(|x| std::cmp::Reverse(x.0));
    println!("{} sampled windows with a step over 8 points", bad.len());
    let mut seen = std::collections::BTreeSet::new();
    for x in &bad {
        if seen.insert((x.1, (x.2 * 10.0) as i64, x.6, x.7)) {
            println!("{x:?}");
        }
    }
    // Offset set 1 packs milestones into one minute on short days; that step is
    // what the user asked for, so only the other sets are asserted.
    assert!(bad.iter().all(|x| x.6 == 1));
}

#[test]
fn every_place_and_date_has_an_ordered_schedule_or_a_reason() {
    let config = SolarPolicyConfig::default();
    let monitors = [monitor("a", &[])];
    let mut problems = Vec::new();
    for latitude in [-90.0, -89.9, -66.6, -45.0, 0.0, 45.0, 66.6, 89.9, 90.0] {
        for longitude in [-180.0, -90.0, 0.0, 90.0, 180.0] {
            for zone in ["UTC", "Pacific/Kiritimati", "Pacific/Pago_Pago"] {
                let location = Location::from_timezone_name(latitude, longitude, zone).unwrap();
                let inputs = PreviewInputs {
                    location: &location,
                    config: &config,
                    monitors: &monitors,
                };
                for (y, m, d) in [(2028, 2, 29), (2026, 3, 20), (2026, 6, 21), (2026, 12, 31)] {
                    let now = Utc.with_ymd_and_hms(y, m, d, 23, 59, 59).unwrap();
                    match day_curve(&inputs, now, 10, None) {
                        Ok(curve) => {
                            let times: Vec<_> = curve.monitors[0]
                                .milestones
                                .iter()
                                .map(|m| m.adjusted_time_local)
                                .collect();
                            if times.windows(2).any(|w| w[0] > w[1]) {
                                problems.push(format!(
                                    "unordered {latitude} {longitude} {zone} {y}-{m}-{d}"
                                ));
                            }
                        }
                        Err(e) => {
                            problems.push(format!("{latitude} {longitude} {zone} {y}-{m}-{d}: {e}"))
                        }
                    }
                }
            }
        }
    }
    for p in problems.iter().take(10) {
        println!("{p}");
    }
    assert!(problems.is_empty(), "{}", problems.len());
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

/// The status reply says the weather is not dimming while a monitor whose
/// night floor was moved later is still lit and dimmed.
#[test]
fn reported_weather_multiplier_matches_what_is_applied() {
    use sunreactor::policy::{compute_policy, PolicyContext};
    let location = Location::from_timezone_name(41.0, 29.0, "Europe/Istanbul").unwrap();
    let config = SolarPolicyConfig::default();
    let monitors = [monitor("a", &[(AutomationMilestone::NightFloor, 180)])];
    let mut at = Utc.with_ymd_and_hms(2026, 3, 20, 14, 0, 0).unwrap();
    for _ in 0..600 {
        let out = compute_policy(&PolicyContext {
            now_utc: at,
            location: &location,
            config: &config,
            monitors: &monitors,
            weather_multiplier: Some(0.5),
        })
        .unwrap();
        let lit = out.targets[0].effective_daylight_factor > 0.01;
        assert!(
            !lit || out.weather_multiplier < 1.0,
            "{at}: applied x0.5 (factor {}), reported {}",
            out.targets[0].effective_daylight_factor,
            out.weather_multiplier
        );
        at += Duration::minutes(1);
    }
}

/// Adaptive zenith: how much the day's peak changes from one date to the next
/// where the noon sun is near the night threshold.
#[test]
fn the_daily_peak_does_not_flip_between_full_and_night() {
    let location = Location::from_timezone_name(73.5, 19.0, "Europe/Oslo").unwrap();
    let config = SolarPolicyConfig::default();
    let monitors = [monitor("a", &[])];
    let inputs = PreviewInputs {
        location: &location,
        config: &config,
        monitors: &monitors,
    };
    let mut peaks = Vec::new();
    for day in 0..30 {
        let now = Utc.with_ymd_and_hms(2026, 11, 20, 11, 0, 0).unwrap() + Duration::days(day);
        let curve = day_curve(&inputs, now, 1, None).unwrap();
        peaks.push((
            now.date_naive(),
            curve.monitors[0]
                .samples
                .iter()
                .map(|s| s.percent)
                .max()
                .unwrap(),
        ));
    }
    println!("{peaks:?}");
    assert!(peaks.windows(2).all(|p| p[0].1.abs_diff(p[1].1) <= 40));
}
