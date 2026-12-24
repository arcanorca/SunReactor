//! What the daemon promises about theme files, through the public API.
use std::path::PathBuf;

use sunreactor::ipc::{Response, ResponseEnvelope};
use sunreactor::theme::{Registry, ThemeSource, UserThemeSource};

fn user(stem: &str, text: impl Into<String>) -> UserThemeSource {
    UserThemeSource {
        stem: stem.into(),
        path: PathBuf::from(format!("/themes/{stem}.toml")),
        text: Ok(text.into()),
    }
}

fn child(id: &str, base: &str, rest: &str) -> UserThemeSource {
    user(
        id,
        format!("id='{id}'\nname='{id}'\nextends='{base}'\n{rest}"),
    )
}

#[test]
fn an_oversized_theme_list_fits_one_frame_and_loses_only_user_files() {
    let name = "ş".repeat(56);
    let registry = Registry::with_user_sources(
        (0..256)
            .map(|i| {
                let id = format!("user_theme_{i:03}");
                user(&id, format!("id='{id}'\nname='{name}'\nextends='nord'\n"))
            })
            .collect(),
    );
    let envelope = ResponseEnvelope::theme_list(&registry);
    assert!(serde_json::to_vec(&envelope).unwrap().len() <= 64 * 1024);
    let Response::Themes { themes, omitted } = envelope.response else {
        panic!("not a theme list");
    };
    assert!(omitted > 0);
    assert_eq!(themes.len() + omitted, registry.themes().len());
    for builtin in Registry::builtin().themes() {
        assert!(
            themes.iter().any(|theme| theme.id == builtin.id),
            "{}",
            builtin.id
        );
    }
    // Nothing is missing from a list that fits.
    let Response::Themes { omitted, .. } =
        ResponseEnvelope::theme_list(&Registry::builtin()).response
    else {
        panic!("not a theme list");
    };
    assert_eq!(omitted, 0);
}

#[test]
fn what_is_wrong_in_a_base_is_said_for_the_base_file() {
    let registry = Registry::with_user_sources(vec![
        child("nord", "nord", "[palette]\nbg='red'\n"),
        child("kid", "nord", ""),
    ]);
    let messages: Vec<String> = registry
        .diagnostics()
        .iter()
        .map(ToString::to_string)
        .collect();
    let of_kid = messages.iter().find(|m| m.contains("kid.toml")).unwrap();
    assert!(of_kid.contains("`nord`"), "{of_kid}");
    assert!(!of_kid.contains("palette.bg"), "{of_kid}");
    assert!(messages
        .iter()
        .any(|m| m.contains("nord.toml") && m.contains("palette.bg")));
}

#[test]
fn unreadable_text_colours_are_warned_about() {
    let registry = Registry::with_user_sources(vec![
        child("same", "nord", "[palette]\nbg='#000000'\nfg='#000000'\n"),
        child("faint", "nord", "[palette]\nbg='#000000'\nfg='#555555'\n"),
        child("fine", "nord", "[palette]\nbg='#000000'\nfg='#666666'\n"),
    ]);
    for (id, warned) in [("same", true), ("faint", true), ("fine", false)] {
        let (theme, warning) = registry.resolve_or_fallback(id);
        assert_eq!(theme.id, id);
        assert_eq!(warning.is_some(), warned, "{id}: {warning:?}");
    }
    for theme in Registry::builtin().themes() {
        assert_eq!(theme.contrast_warning(), None, "{}", theme.id);
    }
}

#[test]
fn an_exported_theme_reads_back_as_itself() {
    for theme in Registry::builtin().themes() {
        assert_eq!(theme.source, ThemeSource::Builtin);
        let again = Registry::with_user_sources(vec![user(&theme.id, theme.to_toml())]);
        let back = again.get(&theme.id).unwrap();
        assert_eq!(back.widget, theme.widget, "{}", theme.id);
        assert_eq!(back.palette, theme.palette);
        assert_eq!(back.palette_light, theme.palette_light);
        assert_eq!(
            (back.group, back.family, &back.aliases),
            (theme.group, theme.family, &theme.aliases)
        );
    }
}

#[test]
fn hostile_files_are_reported_briefly() {
    for text in [
        format!("x={}", "[".repeat(60_000)),
        format!("x={}", "{a=".repeat(20_000)),
        format!("[{}a]", "a.".repeat(30_000)),
        format!("aliases=[{}]", "'a',".repeat(15_000)),
        "id='z'\n".repeat(8000),
    ] {
        let registry = Registry::with_user_sources(vec![user("z", text)]);
        assert!(registry.get("z").is_none());
        let [diagnostic] = registry.diagnostics() else {
            panic!("one diagnostic expected");
        };
        assert!(diagnostic.to_string().len() < 4096);
    }
}
