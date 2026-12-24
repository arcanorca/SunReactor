//! The removal rules stand in `setup --remove`, `install.sh` and
//! `uninstall.sh`; on the same installation all of them leave the same files.
#![cfg(target_os = "linux")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const INSTALLED: &[&str] = &[
    ".local/bin/sunreactord",
    ".config/systemd/user/sunreactord.service",
    ".config/autostart/sunreactord.desktop",
    ".config/sunreactor/config.toml",
    ".config/sunreactor/plasma-qml-dir",
    ".config/environment.d/sunreactor-plasma.conf",
    ".config/plasma-workspace/env/sunreactor.sh",
    ".local/state/sunreactor/state.json",
    ".cache/sunreactor/log",
    ".local/share/sunreactor-backups/old/file",
    ".local/share/plasma/plasmoids/org.sunreactor.plasma/metadata.json",
    ".local/share/icons/hicolor/scalable/apps/org.sunreactor.plasma.svg",
    ".local/share/icons/hicolor/scalable/apps/org.sunreactor.plasma-symbolic.svg",
    ".local/lib/libsunreactorplugin.so",
    ".local/lib/qt6/qml/org/sunreactor/plasma/qmldir",
    ".local/lib64/qt6/qml/org/sunreactor/plasma/qmldir",
    "unrelated/file",
];

fn files(dir: &Path, below: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir.join(below)).expect("dir").flatten() {
        let relative = below.join(entry.file_name());
        if entry.file_type().expect("type").is_dir() {
            files(dir, &relative, found);
        } else {
            found.push(relative);
        }
    }
}

/// What `program` leaves of a full installation.
fn left(program: &str, args: &[&str]) -> Vec<PathBuf> {
    let top = tempfile::tempdir().expect("tempdir");
    let home = top.path().join("home");
    for path in INSTALLED {
        let path = home.join(path);
        fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
        fs::write(path, "").expect("file");
    }
    // No user manager, and nothing of this machine's session is asked.
    let stubs = top.path().join("stubs");
    fs::create_dir_all(&stubs).expect("stubs");
    std::os::unix::fs::symlink("/bin/false", stubs.join("systemctl")).expect("stub");
    let output = Command::new(program)
        .args(args)
        .env_clear()
        .env("HOME", &home)
        .env("PATH", format!("{}:/usr/bin:/bin", stubs.display()))
        .current_dir(top.path())
        .output()
        .expect("run");
    assert!(output.status.success(), "{program} {args:?}: {output:?}");
    let mut found = Vec::new();
    files(&home, Path::new(""), &mut found);
    found.sort();
    found
}

#[test]
fn the_scripts_remove_what_setup_removes() {
    let ctl = env!("CARGO_BIN_EXE_sunreactorctl");
    let script = |name: &str| format!("{}/{name}", env!("CARGO_MANIFEST_DIR"));
    let (install, uninstall) = (script("install.sh"), script("uninstall.sh"));
    for purge in [&[][..], &["--purge"][..]] {
        // `uninstall.sh` takes the widget along, `install.sh --uninstall` does not.
        let setup = |widget: &[&str]| left(ctl, &[&["setup", "--remove"], widget, purge].concat());
        assert_eq!(
            left("/bin/sh", &[&[uninstall.as_str()], purge].concat()),
            setup(&["--widget"]),
            "uninstall.sh {purge:?}"
        );
        assert_eq!(
            left(
                "/bin/sh",
                &[&[install.as_str(), "--uninstall"], purge].concat()
            ),
            setup(&[]),
            "install.sh --uninstall {purge:?}"
        );
    }
}
