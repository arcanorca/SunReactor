//! G2 grading: reproductions. Each asserts the right behaviour, so it fails
//! while the defect is there. `cargo test g2_ -- --ignored`.

use super::*;

#[test]
#[ignore = "g2: rendered unit breaks on an apostrophe or `$` in HOME"]
fn g2_unit_survives_odd_home_names() {
    if RealRunner.find("systemd-analyze").is_none() {
        return;
    }
    for name in ["plain", "a$HOME", "ö ü", "o'brien"] {
        let top = tempfile::tempdir().expect("tempdir");
        let home = top.path().join(name);
        let layout = super::super::layout::Layout {
            bin: home.join(".local/bin"),
            config_home: home.join(".config"),
            state_home: home.join(".local/state"),
            cache_home: home.join(".cache"),
            data_home: home.join(".local/share"),
            home: home.clone(),
        };
        fs::create_dir_all(&layout.bin).expect("bin");
        for binary in ["sunreactord", "sunreactorctl"] {
            executable(&layout.bin.join(binary), "#!/bin/sh\n");
        }
        let unit = top.path().join("sunreactord.service");
        fs::write(&unit, service::render_unit(&layout)).expect("unit");
        let out = std::process::Command::new("systemd-analyze")
            .args(["--user", "verify"])
            .arg(&unit)
            .output()
            .expect("verify");
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        let ours: Vec<&str> = said
            .lines()
            .filter(|l| l.contains(top.path().to_str().unwrap()))
            .collect();
        println!("{name}: status {:?} {ours:#?}", out.status.code());
        assert!(out.status.success() && ours.is_empty(), "{name}: {said}");
    }
}

#[test]
#[ignore = "g2: README's manual install copies the unrendered unit template"]
fn g2_readme_manual_unit_is_loadable() {
    let readme = include_str!("../../README.md");
    let copies_template = readme.contains("cp contrib/systemd/sunreactord.service");
    let template = include_str!("../../contrib/systemd/sunreactord.service");
    assert!(
        !(copies_template && template.contains("@BIN_DIR@")),
        "README copies a unit with @BIN_DIR@ placeholders"
    );
}

#[test]
#[ignore = "g2: purge follows a relative XDG directory into the working directory"]
fn g2_purge_refuses_relative_xdg_directories() {
    let mut world = World::new();
    world.set("XDG_DATA_HOME", "g2-relative-data");
    let victim = PathBuf::from("g2-relative-data/sunreactor-backups/keep");
    fs::create_dir_all(victim.parent().unwrap()).expect("dir");
    fs::write(&victim, "x").expect("file");
    let ran = world.setup(&["--uninstall", "--purge"]);
    let kept = victim.is_file();
    let _ = fs::remove_dir_all("g2-relative-data");
    println!("{}", ran.err);
    assert!(kept, "a relative XDG_DATA_HOME was purged under the cwd");
}

#[test]
#[ignore = "g2: stale sweep moves the plugin it just installed"]
fn g2_stale_sweep_keeps_the_installed_plugin() {
    for spelled in [".local/lib/../lib64/qt6/qml", "link"] {
        let mut world = World::new();
        world.fake.tools.borrow_mut().extend([
            "plasmashell",
            "kpackagetool6",
            "cmake",
            "c++",
            "qtpaths6",
        ]);
        let installed = world.at(".local/lib64/qt6/qml");
        fs::create_dir_all(&installed).expect("qml");
        if spelled == "link" {
            std::os::unix::fs::symlink(&installed, world.at("link")).expect("link");
        }
        world.set("QML_IMPORT_PATH", world.at(spelled));
        let source = world.top.path().join("src/plasma");
        fs::create_dir_all(source.join("package")).expect("src");
        fs::write(source.join("CMakeLists.txt"), "").expect("cmake");
        fs::write(source.join("package/metadata.json"), "{}").expect("json");
        let source = source.display().to_string();
        let ran = world.setup(&["--plasma-source", &source]);
        assert!(
            installed.join("org/sunreactor/plasma/qmldir").is_file(),
            "{spelled}: {}",
            ran.err
        );
    }
}

#[test]
#[ignore = "g2: packaged `setup --remove` deletes a unit of the user's own"]
fn g2_packaged_removal_keeps_a_unit_it_did_not_write() {
    let world = World::new();
    let source = world.root().join("usr/bin");
    fs::create_dir_all(&source).expect("dir");
    for binary in ["sunreactord", "sunreactorctl"] {
        executable(&source.join(binary), &format!("{binary} {VERSION}\n"));
    }
    let unit = world.at(UNIT_FILE);
    fs::create_dir_all(unit.parent().unwrap()).expect("dir");
    fs::write(&unit, "[Service]\nExecStart=/usr/bin/sunreactord --mine\n").expect("unit");
    world.setup_from(source, &["--remove"]);
    assert!(unit.is_file(), "the user's own unit is gone");
}

#[test]
#[ignore = "g2: --purge without --uninstall installs"]
fn g2_purge_alone_does_not_install() {
    let world = World::new();
    let ran = world.setup(&["--purge", "--no-plasma"]);
    assert!(
        ran.code != 0 && !world.at(".local/bin/sunreactord").exists(),
        "installed instead: {}",
        ran.err
    );
}
