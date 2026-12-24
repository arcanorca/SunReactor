//! A reader that goes away early (`sunreactorctl doctor | head`) is no crash.

use std::process::{Command, Stdio};

#[test]
fn a_closed_pipe_ends_the_programs_quietly() {
    for program in [
        env!("CARGO_BIN_EXE_sunreactorctl"),
        env!("CARGO_BIN_EXE_sunreactord"),
    ] {
        let home = tempfile::tempdir().expect("tempdir");
        let (reader, writer) = std::io::pipe().expect("pipe");
        drop(reader);
        let output = Command::new(program)
            .arg("--help")
            .env("HOME", home.path())
            .stdout(writer)
            .stderr(Stdio::piped())
            .output()
            .expect("run");
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{program}: {said}");
        assert!(said.is_empty(), "{program}: {said}");
    }
}
