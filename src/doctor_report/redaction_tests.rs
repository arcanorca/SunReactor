//! What the report promises to redact.

use super::*;

fn ctx() -> RedactionContext {
    RedactionContext {
        home: Some(String::from("/home/alice")),
        username: Some(String::from("alice")),
        ..RedactionContext::default()
    }
}

#[test]
fn every_toml_spelling_of_the_location_is_redacted() {
    let mut leaked = Vec::new();
    for toml in [
        "location = { city = \"Kadikoy\", latitude = 41.01384, longitude = 28.94966 }",
        "location.latitude = 41.01384\nlocation.city = \"Kadikoy\"",
        "[location]\nlatitude = 41.01384 # Kadikoy",
        "[location]\ncity = \"\"\"\nKadikoy\"\"\"",
    ] {
        let out = redact_config(toml, &ctx());
        if out.contains("41.01384") || out.contains("Kadikoy") {
            leaked.push(out);
        }
    }
    assert!(leaked.is_empty(), "{leaked:#?}");
}

#[test]
fn a_config_error_does_not_quote_secrets() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("config.toml");
    std::fs::write(&path, "[location]\nlatitude = 41.01384x\n").expect("write");
    let error = crate::config::load_from_path(&path)
        .expect_err("invalid")
        .to_string();
    let line = redact_text(&format!("[FAIL] SR-CONFIG-ERR: {error}"), &ctx());
    assert!(!line.contains("41.01384"), "{line}");
}

#[test]
fn serials_become_labels_that_tell_monitors_apart() {
    let edid = redact_config("edid = \"00ffffffffffff0010ac\"", &ctx());
    assert!(!edid.contains("00ffffff"), "{edid}");
    let report =
        crate::discovery::discover_with_runner(&Twins, std::path::Path::new("/nonexistent"));
    let config =
        "[[monitors]]\nlogical_id = \"dell-sn-left-1\"\nselector = { serial = \"SN-LEFT-1\" }\n";
    let out = render_report(
        &ReportInputs {
            discovery_json: serde_json::to_string_pretty(&discovery_view(&report)).ok(),
            config_text: Ok(String::from(config)),
            doctor_lines: vec![String::from("[WARN] dell-u27-sn-right-2 (#SN-RIGHT-2)")],
            ..inputs()
        },
        &ctx(),
    );
    let lower = out.to_lowercase();
    assert!(
        !lower.contains("sn-left") && !lower.contains("sn-right"),
        "{out}"
    );
    assert!(out.contains("\"serial\": \"<serial-1>\""), "{out}");
    assert!(out.contains("\"serial\": \"<serial-2>\""), "{out}");
    assert!(out.contains("dell-u27-<serial-2> (#<serial-2>)"), "{out}");
    assert!(out.contains("logical_id = \"dell-<serial-1>\""), "{out}");
}

#[test]
fn a_broken_file_is_still_redacted_line_by_line() {
    let broken = "location.latitude = 41.01384\nlocation.city = \"\"\"\nKadikoy\n\"\"\"\nbroken =";
    let out = redact_config(broken, &ctx());
    assert!(
        !out.contains("41.01384") && !out.contains("Kadikoy"),
        "{out}"
    );
}

fn inputs() -> ReportInputs {
    ReportInputs {
        version: String::new(),
        git_hash: None,
        os_release: None,
        kernel: None,
        session_type: None,
        desktop: None,
        wayland_display: false,
        doctor_lines: Vec::new(),
        doctor_healthy: None,
        discovery_json: None,
        discovery_summary: None,
        daemon: DaemonProbe::NotChecked,
        config_path: None,
        config_text: Ok(String::new()),
        daemon_log_tail: None,
        displays: DisplayEvidence::default(),
    }
}

/// Two monitors of one model with their own serial numbers.
struct Twins;

impl crate::process::ProcessRunner for Twins {
    fn run(
        &self,
        program: &str,
        args: &[String],
        _timeout: std::time::Duration,
    ) -> Result<crate::process::CommandOutput, crate::process::CommandError> {
        let stdout = if program == "ddcutil" && args.last().is_some_and(|a| a == "detect") {
            "Display 1\n   I2C bus: /dev/i2c-1\n   Monitor: DEL:U27:SN-LEFT-1\n\
             Display 2\n   I2C bus: /dev/i2c-2\n   Monitor: DEL:U27:SN-RIGHT-2\n"
        } else {
            "Feature: 10 (Brightness)\n"
        };
        let stdout = String::from(stdout);
        Ok(crate::process::CommandOutput {
            stdout,
            stderr: String::new(),
            exit_code: Some(0),
        })
    }
}

/// NOAA's approximation: the equation of time in minutes and the declination in
/// radians. It is the attacker's tool, not the daemon's ephemeris.
fn noaa(at: chrono::DateTime<chrono::Utc>) -> (f64, f64) {
    use chrono::{Datelike, Timelike};
    let g = std::f64::consts::TAU / 365.0
        * (f64::from(at.ordinal0()) + (f64::from(at.hour()) - 12.0) / 24.0);
    let eot = 229.18
        * (0.000_075 + 0.001_868 * g.cos()
            - 0.032_077 * g.sin()
            - 0.014_615 * (2.0 * g).cos()
            - 0.040_849 * (2.0 * g).sin());
    let dec = 0.006_918 - 0.399_912 * g.cos() + 0.070_257 * g.sin() - 0.006_758 * (2.0 * g).cos()
        + 0.000_907 * (2.0 * g).sin()
        - 0.002_697 * (3.0 * g).cos()
        + 0.001_48 * (3.0 * g).sin();
    (eot, dec)
}

/// The place whose sun rises and sets at these two moments.
fn solve(rise: i64, set: i64) -> (f64, f64) {
    use chrono::Timelike;
    let length = (set - rise).rem_euclid(86_400);
    let noon = chrono::DateTime::from_timestamp(rise + length / 2, 0).expect("time");
    let (eot, dec) = noaa(noon);
    let minutes = f64::from(noon.num_seconds_from_midnight()) / 60.0;
    let lon = ((720.0 - minutes - eot) / 4.0 + 180.0).rem_euclid(360.0) - 180.0;
    let hour = (length as f64 / 2.0 / 240.0).to_radians();
    let horizon = 90.833_f64.to_radians().cos();
    let error = |lat: f64| {
        let lat = lat.to_radians();
        (lat.sin() * dec.sin() + lat.cos() * dec.cos() * hour.cos() - horizon).abs()
    };
    let lat = (-7000..=7000)
        .map(|step| f64::from(step) / 100.0)
        .min_by(|a, b| error(*a).total_cmp(&error(*b)))
        .expect("range");
    (lat, lon)
}

fn km(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (p1, l1) = (a.0.to_radians(), a.1.to_radians());
    let (p2, l2) = (b.0.to_radians(), b.1.to_radians());
    let cos = p1.sin() * p2.sin() + p1.cos() * p2.cos() * (l1 - l2).cos();
    6371.0 * cos.clamp(-1.0, 1.0).acos()
}

/// How close to `place` any two moments named in `text` put it.
fn nearest_solution(text: &str, now: i64, place: (f64, f64)) -> f64 {
    let moments: Vec<i64> = text
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|run| run.parse().ok())
        .filter(|at| (now - 2 * 86_400..=now + 2 * 86_400).contains(at))
        .collect();
    let mut nearest = f64::INFINITY;
    for rise in &moments {
        for set in &moments {
            if (3_600..82_800).contains(&(set - rise).rem_euclid(86_400)) {
                nearest = nearest.min(km(place, solve(*rise, *set)));
            }
        }
    }
    nearest
}

#[test]
fn the_report_does_not_say_where_it_was_written() {
    use crate::solar;
    for (name, lat, lon) in [
        ("north", 52.3712, 4.8913),
        ("south", -33.8651, 151.2093),
        ("tropic", 10.4806, -66.9036),
        ("high", 64.1466, -21.9426),
        ("mid", 35.6895, 139.6917),
    ] {
        for date in ["2026-12-24", "2027-05-01"] {
            let location = crate::config::LocationConfig {
                city: String::from("Gizlikent"),
                latitude: lat,
                longitude: lon,
                timezone: String::from("Europe/Gizli"),
            };
            let utc = solar::Location::from_timezone_name(lat, lon, "UTC").expect("place");
            let date: chrono::NaiveDate = date.parse().expect("date");
            let day = solar::safe_get_sun_events(date, &utc).expect("sun");
            let epoch =
                |at: Option<chrono::DateTime<chrono::FixedOffset>>| at.expect("event").timestamp();
            let (rise, set) = (epoch(day.sunrise), epoch(day.sunset));
            let now = rise + 1_800;
            let status = serde_json::json!({
                "daemon_alive": true, "config_path": "/home/alice/c.toml", "tick_seconds": 60,
                "solar_elevation": 4.2, "now_epoch_s": now,
                "sunrise_epoch_s": rise, "sunset_epoch_s": set,
                "suspend_until_epoch_s": set, "global_override_until_epoch_s": rise + 86_400,
                "global_override_percent": 37, "lunar_phase": "full_moon",
                "location_city": location.city,
                "weather": {"enabled": true, "state": "ready", "day_phase": "day",
                            "fetched_at_epoch_s": now, "temperature": 7.5,
                            "forecast": [{"at_epoch_s": set}],
                            "last_error": "GET ?lat=52.3712&lon=4.8913"},
                "monitors": [{"logical_id": "desk", "enabled": true, "last_applied_percent": 23,
                              "target_percent": 24, "last_applied_at_epoch_s": now,
                              "problem": {"code": "display_off",
                                          "message": "Last known brightness: 23%."},
                              "external_hold": {"observed_percent": 41, "until_epoch_s": set},
                              "writes": {"writes_total": 317, "window_used": 29,
                                         "window_max": 60}}],
                "theme": {"id": "breeze"}
            })
            .to_string();
            let config = format!(
                "[location]\ncity = \"{}\"\nlatitude = {lat}\nlongitude = {lon}\ntimezone = \"{}\"\n",
                location.city, location.timezone
            );
            assert!(
                nearest_solution(&status, now, (lat, lon)) < 100.0,
                "{name}: the solver does not work"
            );
            let report = render_report(
                &ReportInputs {
                    daemon: DaemonProbe::Status(status),
                    config_text: Ok(config),
                    doctor_lines: vec![String::from("[PASS] SR-X: zone Europe/Gizli")],
                    ..inputs()
                },
                &ctx(),
            );
            let found = nearest_solution(&report, now, (lat, lon));
            assert!(found >= 100.0, "{name} {date}: {found:.0} km\n{report}");
            for hidden in [
                "Gizli",
                "elevation",
                "epoch",
                "percent",
                "4.2",
                "23",
                "24",
                "37",
                "41",
                "317",
                "day_phase",
                "lunar",
                "temperature",
                "52.3712",
                "151.2",
            ] {
                let said = report
                    .split(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '_'))
                    .any(|word| word == hidden || (hidden.len() > 4 && word.contains(hidden)));
                assert!(!said, "{name}: `{hidden}` in\n{report}");
            }
            for kept in [
                "\"logical_id\": \"desk\"",
                "\"display_off\"",
                "\"window_max\": 60",
            ] {
                assert!(report.contains(kept), "{kept}: {report}");
            }
        }
    }
}

#[test]
fn turkish_names_with_spaces_case_and_decomposition_are_redacted() {
    let tr_ctx = RedactionContext {
        home: Some(String::from(r"C:\Users\Şükrü Iğdır")),
        username: Some(String::from("Şükrü Iğdır")),
        computer_name: Some(String::from("İZMİR-PC")),
        ..RedactionContext::default()
    };
    let nfd_name = "S\u{0327}u\u{0308}kru\u{0308} Ig\u{0306}di\u{0307}r";
    let samples = [
        r"C:\Users\Şükrü Iğdır\AppData\Local\SunReactor\config.toml",
        r"c:/users/şükrü iğdır/AppData/Local/SunReactor/config.toml",
        r"C:\Users\ŞÜKRÜ IĞDIR\AppData\Local\SunReactor\state",
        &format!(r"C:\Users\{nfd_name}\AppData\Local\SunReactor\config.toml"),
        &format!("user={nfd_name} host=izmir-pc"),
        "user=şükrü iğdır host=IZMIR-PC",
    ];
    for sample in samples {
        let out = redact_text(sample, &tr_ctx);
        let check = out.to_lowercase();
        for forbidden in [
            "şükrü",
            "iğdır",
            "sukru",
            "igdir",
            "i\u{0307}zmir-pc",
            "izmir-pc",
            "s\u{0327}u\u{0308}kru\u{0308}",
        ] {
            assert!(
                !check.contains(forbidden),
                "sample={sample:?} leaked {forbidden:?} in {out:?}"
            );
        }
    }
}
