//! The language override belongs to the two frontends. The daemon and its
//! machine-readable interface remain independent of an interactive session.
use std::{
    collections::HashMap,
    fmt::{Arguments, Write as _},
    fs,
    io::{self, Write as _},
    path::Path,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex, OnceLock,
    },
    time::{Duration, Instant},
};

include!(concat!(env!("OUT_DIR"), "/tui_languages.rs"));
type Catalog = HashMap<String, String>;
static SELECTION: AtomicUsize = AtomicUsize::new(0);
static ACTIVE: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn choices() -> &'static [(&'static str, &'static str)] {
    LANGUAGES
}

pub(crate) fn selected() -> &'static str {
    LANGUAGES[SELECTION.load(Ordering::Relaxed)].0
}

fn index(code: &str) -> Option<usize> {
    LANGUAGES.iter().position(|&(id, _)| id == code)
}

fn resolve(locale: &str) -> Option<usize> {
    let (locale, modifier) = locale.split_once('@').unwrap_or((locale, ""));
    let base = locale
        .split('.')
        .next()?
        .replace('-', "_")
        .to_ascii_lowercase();
    let lang = base.split('_').next()?;
    let code = match (lang, base.as_str(), modifier) {
        ("c" | "posix", _, _) => "en_US",
        ("en", "en_gb", _) => "en_GB",
        ("en", _, _) => "en_US",
        ("zh", "zh_tw" | "zh_hk" | "zh_mo" | "zh_hant" | "zh_hant_tw", _) => "zh_TW",
        ("zh", _, _) => "zh_CN",
        ("pt", "pt_br", _) => "pt_BR",
        ("sr", _, "ijekavianlatin") => "sr@ijekavianlatin",
        ("sr", _, "ijekavian") => "sr@ijekavian",
        ("sr", _, "latin") | ("sr", "sr_latn" | "sr_latn_rs", _) => "sr@latin",
        ("ca", _, "valencia") => "ca@valencia",
        ("no", _, _) => "nb",
        ("system", _, _) => return None,
        _ => lang,
    };
    index(code)
}

fn system_language(get: impl Fn(&str) -> Option<String>) -> usize {
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(|key| get(key).filter(|value| !value.is_empty()));
    let english = index("en_US").unwrap();
    if matches!(locale.as_deref(), Some("C" | "POSIX")) {
        return english;
    }
    get("LANGUAGE")
        .and_then(|list| list.split(':').find_map(resolve))
        .or_else(|| locale.as_deref().and_then(resolve))
        .unwrap_or(english)
}

fn activate(selection: usize) -> bool {
    let active = if selection == 0 {
        system_language(|name| std::env::var(name).ok())
    } else {
        selection
    };
    let changed = SELECTION.swap(selection, Ordering::Relaxed) != selection;
    ACTIVE.swap(active, Ordering::Relaxed) != active || changed
}

fn read_choice(dir: &Path) -> usize {
    fs::read_to_string(dir.join("language"))
        .ok()
        .and_then(|text| index(text.trim()))
        .unwrap_or(0)
}

fn save(dir: &Path, code: &str) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    writeln!(file, "{code}")?;
    file.persist(dir.join("language"))?;
    Ok(())
}

pub(crate) fn set_language(code: &str) -> io::Result<()> {
    let selection = index(code).ok_or(io::ErrorKind::InvalidInput)?;
    // Random-key model tests must never touch the user's preferences.
    if !cfg!(test) {
        let dir = crate::paths::config_dir().map_err(io::Error::other)?;
        save(&dir, code)?;
        activate(selection);
    }
    Ok(())
}

pub(crate) fn refresh() -> bool {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut last = LAST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if cfg!(test) || last.is_some_and(|time| time.elapsed() < Duration::from_millis(500)) {
        return false;
    }
    *last = Some(Instant::now());
    activate(crate::paths::config_dir().map_or(0, |dir| read_choice(&dir)))
}

fn catalog(language: usize) -> &'static Catalog {
    static CACHE: OnceLock<Vec<OnceLock<Catalog>>> = OnceLock::new();
    let tables = CACHE.get_or_init(|| CATALOGS.iter().map(|_| OnceLock::new()).collect());
    tables[language].get_or_init(|| {
        serde_json::from_str(CATALOGS[language]).expect("invalid bundled TUI translation")
    })
}

// Tests render several languages without changing the language of parallel tests.
#[cfg(test)]
thread_local! {
    static TEST_LANGUAGE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(crate) fn tr_dynamic(source: &str) -> &str {
    #[cfg(test)]
    let active = TEST_LANGUAGE.get();
    #[cfg(not(test))]
    let active = ACTIVE.load(Ordering::Relaxed);
    catalog(active).get(source).map_or(source, String::as_str)
}

pub(crate) fn tr(source: &'static str) -> &'static str {
    tr_dynamic(source)
}

/// Only substitute fields in the template, never inside user-provided values.
pub(crate) fn format_message(source: &'static str, fields: &[(&str, Arguments<'_>)]) -> String {
    let template = tr(source);
    let mut output = String::with_capacity(template.len());
    let mut anonymous = fields
        .iter()
        .filter(|(key, _)| key.starts_with("{}") || key.starts_with("{:"));
    let mut rest = template;
    while let Some((prefix, tail)) = rest.split_once('{') {
        let Some((field, suffix)) = tail.split_once('}') else {
            break;
        };
        let value = if field.is_empty() || field.starts_with(':') {
            anonymous.next()
        } else {
            fields
                .iter()
                .find(|(name, _)| name[1..name.len() - 1] == *field)
        };
        output.push_str(prefix);
        if let Some((_, args)) = value {
            let _ = output.write_fmt(*args);
        }
        rest = suffix;
    }
    output.push_str(rest);
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_renders_every_tab_at_both_widths() {
        use crate::tui::{test_support::two_monitor_model, ui, Tab};
        use ratatui::{backend::TestBackend, Terminal};
        let mut app = two_monitor_model();
        for (i, &(code, _)) in choices().iter().enumerate().skip(1) {
            assert_eq!(resolve(code), Some(i), "{code}");
            TEST_LANGUAGE.set(i);
            if code != "en_US" {
                assert!(catalog(i).contains_key("Language"), "{code}");
            }
            if code == "tr" {
                assert_eq!(tr("Language"), "Dil");
                let percent = 31;
                assert_eq!(
                    crate::tr_format!(" Last known brightness: {percent}%."),
                    " Son bilinen parlaklık: %31."
                );
            }
            for (cols, rows) in [(50, 13), (115, 32)] {
                let mut terminal = Terminal::new(TestBackend::new(cols, rows)).unwrap();
                for tab in Tab::ALL {
                    app.active_tab = tab;
                    terminal.draw(|frame| ui::ui(frame, &mut app)).unwrap();
                }
            }
        }
        TEST_LANGUAGE.set(0);
    }

    #[test]
    fn locale_aliases_and_message_priority() {
        for (locale, expected) in [
            ("tr_TR.UTF-8", "tr"),
            ("pt-BR", "pt_BR"),
            ("pt_PT", "pt"),
            ("ca_ES.UTF-8@valencia", "ca@valencia"),
            ("sr_RS@latin", "sr@latin"),
            ("zh-Hant", "zh_TW"),
            ("en_AU", "en_US"),
            ("C.UTF-8", "en_US"),
        ] {
            assert_eq!(resolve(locale), index(expected));
        }
        let env = |key: &str| match key {
            "LANGUAGE" => Some("xx:tr:de".into()),
            "LANG" => Some("en_US.UTF-8".into()),
            _ => None,
        };
        assert_eq!(system_language(env), index("tr").unwrap());
        assert_eq!(
            system_language(|key| if key == "LC_ALL" {
                Some("C".into())
            } else {
                env(key)
            }),
            index("en_US").unwrap()
        );
    }

    #[test]
    fn both_clients_share_a_single_atomic_preference() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read_choice(dir.path()), 0);
        save(dir.path(), "tr").unwrap();
        assert_eq!(read_choice(dir.path()), index("tr").unwrap());
        fs::write(dir.path().join("language"), "zh_TW\n").unwrap();
        assert_eq!(read_choice(dir.path()), index("zh_TW").unwrap());
        save(dir.path(), "system").unwrap();
        assert_eq!(read_choice(dir.path()), 0);
        assert!(set_language("../invalid").is_err());
    }

    #[test]
    fn message_values_are_not_interpreted_as_fields() {
        let name = "a {name}";
        assert_eq!(
            crate::tr_format!("{name} = {:.1} / {:02}", 2.345, 5),
            "a {name} = 2.3 / 05"
        );
    }
}
