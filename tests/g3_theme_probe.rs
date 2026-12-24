//! G3 grading probes (throwaway, grade/g3 only).
use std::path::PathBuf;
use sunreactor::ipc::{ResponseEnvelope, ThemeSummary};
use sunreactor::theme::{Registry, UserThemeSource};

fn src(stem: &str, text: String) -> UserThemeSource {
    UserThemeSource {
        stem: stem.into(),
        path: PathBuf::from(format!("/x/{stem}.toml")),
        text: Ok(text),
    }
}

fn themes_bytes(n: usize, name: &str) -> (usize, usize) {
    let sources = (0..n)
        .map(|i| {
            let id = format!("user_theme_{i:03}");
            src(
                &id,
                format!("id='{id}'\nname='{name} {i}'\nextends='nord'\n"),
            )
        })
        .collect();
    let r = Registry::with_user_sources(sources);
    let themes: Vec<ThemeSummary> = r
        .themes()
        .iter()
        .map(|t| ThemeSummary::from_theme(t))
        .collect();
    let count = themes.len();
    (
        count,
        serde_json::to_vec(&ResponseEnvelope::themes(themes))
            .unwrap()
            .len(),
    )
}

#[test]
fn probe_theme_list_frame_size() {
    for n in [0, 100, 200, 256] {
        println!("short names, {n} user themes: {:?}", themes_bytes(n, "My"));
        println!(
            "64-char non-ASCII names, {n}: {:?}",
            themes_bytes(n, &"ş".repeat(56))
        );
    }
    let first_over = (1..=256).find(|n| themes_bytes(*n, "My theme").1 > 65536);
    println!("first n over 64 KiB with ordinary names: {first_over:?}");
}

#[test]
fn probe_extends_and_hostile() {
    // markup in a name is accepted
    let r = Registry::with_user_sources(vec![src(
        "m",
        "id='m'\nname='<img src=\"http://192.0.2.1/x.png\">'\nextends='nord'\n".into(),
    )]);
    println!(
        "markup name: {:?} diag={:?}",
        r.get("m").map(|t| &t.name),
        r.diagnostics()
    );
    // chain depth
    for len in [8, 9, 10] {
        let sources: Vec<_> = (0..len)
            .map(|i| {
                let base = if i + 1 == len {
                    "nord".to_string()
                } else {
                    format!("c{}", i + 1)
                };
                src(
                    &format!("c{i}"),
                    format!("id='c{i}'\nname='c{i}'\nextends='{base}'\n"),
                )
            })
            .collect();
        let r = Registry::with_user_sources(sources);
        println!(
            "chain {len}: c0 ok={} errs={}",
            r.get("c0").is_some(),
            r.diagnostics().len()
        );
    }
    // child of a user file that shadows a built-in
    let r = Registry::with_user_sources(vec![
        src(
            "nord",
            "id='nord'\nname='N2'\nextends='nord'\n[palette]\nbg='#000000'\n".into(),
        ),
        src("kid", "id='kid'\nname='kid'\nextends='nord'\n".into()),
    ]);
    println!(
        "shadow kid bg={:?} diag={:?}",
        r.get("kid").map(|t| t.palette.bg),
        r.diagnostics()
    );
    // a broken shadow of a built-in, extended by another user theme
    let r = Registry::with_user_sources(vec![
        src(
            "nord",
            "id='nord'\nname='N2'\nextends='nord'\n[palette]\nbg='red'\n".into(),
        ),
        src("kid", "id='kid'\nname='kid'\nextends='nord'\n".into()),
    ]);
    println!(
        "broken shadow kid={:?} diag={:?}",
        r.get("kid").map(|t| t.palette.bg),
        r.diagnostics()
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
    );
    // fg == bg is accepted
    let r = Registry::with_user_sources(vec![src(
        "inv",
        "id='inv'\nname='inv'\nextends='nord'\n[palette]\nbg='#000000'\nfg='#000000'\ntext_muted='#010101'\n".into(),
    )]);
    println!("invisible theme accepted={}", r.get("inv").is_some());
    // wire round trip of an exported theme
    for t in Registry::builtin().themes() {
        let again = Registry::with_user_sources(vec![src(&t.id, t.to_toml())]);
        let b = again
            .get(&t.id)
            .unwrap_or_else(|| panic!("{} {:?}", t.id, again.diagnostics()));
        assert_eq!(b.widget, t.widget, "{}", t.id);
        assert_eq!(b.palette, t.palette);
        assert_eq!(b.palette_light, t.palette_light);
        assert_eq!(
            (b.group, b.family, &b.aliases),
            (t.group, t.family, &t.aliases)
        );
    }
}

/// The widget's "All displays" slider sends only a global override.
#[test]
fn probe_all_displays_after_one_display_was_set() {
    let mut state = sunreactor::state::RuntimeState::default();
    state.set_monitor_override("a", 30, None);
    state.set_global_override(80, None);
    let control = state.effective_control(1);
    println!(
        "display a after All=80: {}",
        control.effective_percent_for("a", 55, 15)
    );
    println!(
        "display b after All=80: {}",
        control.effective_percent_for("b", 55, 15)
    );
}

#[test]
fn probe_deeply_nested_and_huge() {
    for text in [
        format!("x={}", "[".repeat(60_000)),
        format!("x={}", "{a=".repeat(20_000)),
        format!("[{}]", "a.".repeat(30_000) + "a"),
        format!("{}=1", "a.".repeat(30_000) + "a"),
        "aliases=[".to_string() + &"'a',".repeat(15_000) + "]",
        "id='z'\n".repeat(8000),
    ] {
        let r = Registry::with_user_sources(vec![src("z", text)]);
        let msg = r
            .diagnostics()
            .iter()
            .map(ToString::to_string)
            .collect::<String>();
        println!("diag len {} {:.90}", msg.len(), msg.replace('\n', " "));
    }
    // 256 children of an 8-deep chain: load time
    let sources: Vec<_> = (0..256)
        .map(|i| {
            let base = if i < 7 {
                format!("t{}", i + 1)
            } else if i == 7 {
                "nord".into()
            } else {
                "t0".into()
            };
            src(
                &format!("t{i}"),
                format!(
                    "id='t{i}'\nname='n'\nextends='{base}'\n#{}",
                    "c".repeat(60_000)
                ),
            )
        })
        .collect();
    let start = std::time::Instant::now();
    let r = Registry::with_user_sources(sources);
    println!(
        "256 x 60 KiB load {:?} themes={} diag={}",
        start.elapsed(),
        r.themes().len(),
        r.diagnostics().len()
    );
}
