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
