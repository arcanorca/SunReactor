//! G2 grading: what the report promises to redact. `cargo test g2_ -- --ignored`.

use super::*;

fn ctx() -> RedactionContext {
    RedactionContext {
        home: Some(String::from("/home/alice")),
        username: Some(String::from("alice")),
    }
}

#[test]
#[ignore = "g2: coordinates and city leak from other valid TOML spellings"]
fn g2_every_toml_spelling_of_the_location_is_redacted() {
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
#[ignore = "g2: a config error quotes the secret line into the report"]
fn g2_a_config_error_does_not_quote_secrets() {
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
#[ignore = "g2: monitor serials reach the report through notes and edid"]
fn g2_serials_do_not_reach_the_report() {
    let edid = redact_config("edid = \"00ffffffffffff0010ac\"", &ctx());
    let report =
        crate::discovery::discover_with_runner(&Twins, std::path::Path::new("/nonexistent"));
    let view = redact_config(&discovery_view(&report).to_string(), &ctx());
    assert!(!view.contains("SN12345"), "{view}");
    assert!(!edid.contains("00ffffff"), "{edid}");
}

/// Two monitors whose EDIDs carry the same serial number.
struct Twins;

impl crate::process::ProcessRunner for Twins {
    fn run(
        &self,
        program: &str,
        args: &[String],
        _timeout: std::time::Duration,
    ) -> Result<crate::process::CommandOutput, crate::process::CommandError> {
        let stdout = if program == "ddcutil" && args.last().is_some_and(|a| a == "detect") {
            (1..=2)
                .map(|n| {
                    format!("Display {n}\n   I2C bus: /dev/i2c-{n}\n   Monitor: DEL:U27:SN12345\n")
                })
                .collect()
        } else {
            String::from("Feature: 10 (Brightness)\n")
        };
        Ok(crate::process::CommandOutput {
            stdout,
            stderr: String::new(),
            exit_code: Some(0),
        })
    }
}
