//! Theme registry tests. No test here reads the user's real config dir.

use std::path::PathBuf;

use super::*;

type LegacyRow = (
    &'static str,
    &'static str,
    &'static str,
    bool,
    [(u8, u8, u8); 10],
);

/// Frozen copy of the pre-registry `tui::theme::Theme` table, generated
/// mechanically from `Theme::palette()`, `Theme::name()` and
/// `Theme::glyph_style()` before those match arms were deleted.
///
/// `(id, legacy serde name, display name, pixel glyphs, palette in
/// Palette::KEYS order)`.
const LEGACY_THEMES: [LegacyRow; 35] = [
    (
        "amber",
        "amber",
        "Amber",
        false,
        [
            (15, 10, 5),
            (255, 210, 150),
            (255, 176, 0),
            (220, 140, 0),
            (255, 176, 0),
            (120, 80, 20),
            (180, 120, 50),
            (170, 220, 100),
            (255, 176, 0),
            (255, 60, 60),
        ],
    ),
    (
        "amiga",
        "amiga",
        "Amiga",
        true,
        [
            (0, 85, 170),
            (255, 255, 255),
            (255, 136, 0),
            (170, 170, 170),
            (255, 136, 0),
            (0, 0, 0),
            (204, 204, 204), // 4.5:1 on the blue
            (255, 255, 255),
            (255, 136, 0),
            (255, 136, 0),
        ],
    ),
    (
        "ayudark",
        "ayudark",
        "Ayu Dark",
        false,
        [
            (15, 20, 25),
            (230, 225, 207),
            (255, 180, 84),
            (54, 163, 217),
            (255, 180, 84),
            (62, 75, 89),
            (92, 103, 115),
            (145, 181, 92),
            (255, 180, 84),
            (240, 113, 120),
        ],
    ),
    (
        "ayumirage",
        "ayumirage",
        "Ayu Mirage",
        false,
        [
            (33, 39, 51),
            (217, 215, 206),
            (255, 204, 102),
            (92, 207, 230),
            (255, 204, 102),
            (92, 103, 115),
            (112, 116, 143),
            (186, 230, 126),
            (255, 204, 102),
            (242, 135, 121),
        ],
    ),
    (
        "braun",
        "braun",
        "Braun",
        false,
        [
            (22, 22, 22),
            (242, 242, 240),
            (255, 85, 0),
            (240, 176, 30),
            (255, 85, 0),
            (64, 64, 64),
            (138, 135, 129),
            (36, 138, 61),
            (217, 119, 6),
            (220, 38, 38),
        ],
    ),
    (
        "casiodigital",
        "casiodigital",
        "Casio Digital",
        false,
        [
            (18, 24, 20),
            (224, 248, 220),
            (0, 136, 255),
            (136, 166, 132),
            (157, 240, 154),
            (42, 56, 46),
            (96, 122, 94),
            (157, 240, 154),
            (242, 208, 107),
            (255, 82, 82),
        ],
    ),
    (
        "catppuccinmocha",
        "catppuccinmocha",
        "Catppuccin Mocha",
        false,
        [
            (30, 30, 46),
            (205, 214, 244),
            (137, 180, 250),
            (203, 166, 247),
            (137, 180, 250),
            (100, 105, 125),
            (166, 173, 200),
            (166, 227, 161),
            (249, 226, 175),
            (243, 139, 168),
        ],
    ),
    (
        "classicmacintosh",
        "classicmacintosh",
        "Classic Macintosh",
        false,
        [
            (18, 18, 18),
            (242, 242, 236),
            (0, 157, 220),
            (150, 61, 151),
            (242, 242, 236),
            (62, 62, 62),
            (136, 136, 130),
            (97, 187, 70),
            (253, 184, 39),
            (224, 58, 62),
        ],
    ),
    (
        "commodore64",
        "commodore64",
        "Commodore 64",
        true,
        [
            (58, 58, 154),
            (180, 180, 255), // 4.5:1 on the blue
            (255, 255, 255),
            (112, 164, 178),
            (180, 180, 255),
            (108, 94, 181),
            (184, 184, 184), // 4.5:1 on the blue
            (255, 255, 255),
            (255, 255, 255),
            (154, 103, 89),
        ],
    ),
    (
        "cyberpunk",
        "cyberpunk",
        "Cyberpunk",
        true,
        [
            (9, 6, 34),
            (249, 241, 165),
            (252, 238, 10),
            (0, 255, 255),
            (252, 238, 10),
            (255, 0, 60),
            (180, 160, 220),
            (0, 255, 153),
            (255, 204, 0),
            (255, 0, 60),
        ],
    ),
    (
        "dracula",
        "dracula",
        "Dracula",
        false,
        [
            (40, 42, 54),
            (248, 248, 242),
            (255, 121, 198),
            (189, 147, 249),
            (255, 121, 198),
            (98, 114, 164),
            (191, 191, 191),
            (80, 250, 123),
            (241, 250, 140),
            (255, 85, 85),
        ],
    ),
    (
        "everforest",
        "everforest",
        "Everforest",
        false,
        [
            (45, 53, 59),
            (211, 198, 170),
            (167, 192, 128),
            (127, 187, 161),
            (167, 192, 128),
            (100, 115, 120),
            (160, 175, 165),
            (167, 192, 128),
            (219, 188, 127),
            (230, 126, 128),
        ],
    ),
    (
        "grayscale",
        "grayscale",
        "Grayscale",
        false,
        [
            (20, 20, 20),
            (230, 230, 230),
            (255, 255, 255),
            (180, 180, 180),
            (255, 255, 255),
            (100, 100, 100),
            (130, 130, 130),
            (255, 255, 255),
            (200, 200, 200),
            (100, 100, 100),
        ],
    ),
    (
        "gruvbox",
        "gruvbox",
        "Gruvbox",
        false,
        [
            (40, 40, 40),
            (235, 219, 178),
            (215, 153, 33),
            (204, 36, 29),
            (215, 153, 33),
            (102, 92, 84),
            (168, 153, 132),
            (152, 151, 26),
            (215, 153, 33),
            (204, 36, 29),
        ],
    ),
    (
        "hackergreen",
        "hackergreen",
        "Hacker Green",
        true,
        [
            (0, 0, 0),
            (51, 255, 0),
            (0, 255, 0),
            (0, 200, 0),
            (51, 255, 0),
            (0, 100, 0),
            (0, 150, 0),
            (51, 255, 0),
            (200, 255, 0),
            (255, 50, 50),
        ],
    ),
    (
        "handheld",
        "handheld",
        "Handheld",
        true,
        [
            (20, 28, 18),
            (155, 188, 15),
            (139, 29, 66),
            (139, 172, 15),
            (155, 188, 15),
            (40, 56, 36),
            (139, 172, 15), // the mid green was 3.4:1 on the dark shade
            (139, 172, 15),
            (200, 166, 70),
            (154, 34, 87),
        ],
    ),
    (
        "kanagawa",
        "kanagawa",
        "Kanagawa",
        false,
        [
            (31, 31, 40),
            (220, 215, 186),
            (126, 156, 216),
            (149, 127, 178),
            (126, 156, 216),
            (84, 84, 109),
            (114, 113, 105),
            (118, 148, 106),
            (192, 163, 110),
            (195, 64, 67),
        ],
    ),
    (
        "materialocean",
        "materialocean",
        "Material Ocean",
        false,
        [
            (15, 17, 26),
            (143, 147, 162),
            (130, 170, 255),
            (199, 146, 234),
            (130, 170, 255),
            (70, 85, 100),
            (120, 130, 150),
            (195, 232, 141),
            (255, 203, 107),
            (240, 113, 120),
        ],
    ),
    (
        "monokai",
        "monokai",
        "Monokai",
        false,
        [
            (39, 40, 34),
            (248, 248, 242),
            (166, 226, 46),
            (102, 217, 239),
            (166, 226, 46),
            (117, 113, 94),
            (117, 113, 94),
            (166, 226, 46),
            (253, 151, 31),
            (249, 38, 114),
        ],
    ),
    (
        "nightowl",
        "nightowl",
        "Night Owl",
        false,
        [
            (1, 22, 39),
            (214, 222, 235),
            (130, 170, 255),
            (199, 146, 234),
            (130, 170, 255),
            (45, 80, 120),
            (130, 160, 190),
            (34, 218, 110),
            (255, 203, 139),
            (239, 83, 80),
        ],
    ),
    (
        "nixie",
        "nixie",
        "Nixie",
        false,
        [
            (11, 10, 9),
            (255, 183, 101),
            (255, 122, 24),
            (226, 78, 5),
            (255, 122, 24),
            (57, 51, 44),
            (140, 133, 122),
            (73, 209, 122),
            (255, 176, 32),
            (255, 68, 51),
        ],
    ),
    (
        "nord",
        "nord",
        "Nord",
        false,
        [
            (46, 52, 64),
            (216, 222, 233),
            (136, 192, 208),
            (129, 161, 193),
            (136, 192, 208),
            (100, 115, 135),
            (143, 188, 187),
            (163, 190, 140),
            (235, 203, 139),
            (191, 97, 106),
        ],
    ),
    (
        "nothing",
        "nothing",
        "Nothing",
        false,
        [
            (0, 0, 0),
            (255, 255, 255),
            (215, 25, 33),
            (179, 179, 179),
            (255, 255, 255),
            (58, 58, 58),
            (138, 138, 138),
            (230, 230, 230),
            (245, 196, 0),
            (215, 25, 33),
        ],
    ),
    (
        "onedark",
        "onedark",
        "One Dark",
        false,
        [
            (40, 44, 52),
            (171, 178, 191),
            (97, 175, 239),
            (198, 120, 221),
            (97, 175, 239),
            (105, 115, 135),
            (112, 120, 135),
            (152, 195, 121),
            (229, 192, 123),
            (224, 108, 117),
        ],
    ),
    (
        "oscilloscope",
        "oscilloscope",
        "Oscilloscope",
        false,
        [
            (5, 9, 6),
            (120, 255, 120),
            (57, 255, 20),
            (0, 221, 85),
            (57, 255, 20),
            (20, 53, 27),
            (46, 139, 62),
            (120, 255, 120),
            (246, 163, 84),
            (255, 97, 94),
        ],
    ),
    (
        "phosphorblue",
        "phosphorblue",
        "Phosphor Blue",
        false,
        [
            (0, 0, 0),
            (0, 255, 255),
            (0, 255, 255),
            (0, 200, 255),
            (0, 255, 255),
            (0, 100, 150),
            (0, 150, 200),
            (0, 255, 150),
            (200, 255, 0),
            (255, 50, 50),
        ],
    ),
    (
        "rosepine",
        "rosepine",
        "Rosé Pine",
        false,
        [
            (25, 23, 36),
            (224, 222, 244),
            (235, 188, 186),
            (196, 167, 231),
            (235, 188, 186),
            (82, 79, 103),
            (144, 140, 170),
            (156, 207, 216),
            (246, 193, 119),
            (235, 111, 146),
        ],
    ),
    (
        "solarizeddark",
        "solarizeddark",
        "Solarized Dark",
        false,
        [
            (0, 43, 54),
            (131, 148, 150),
            (38, 139, 210),
            (42, 161, 152),
            (38, 139, 210),
            (88, 110, 117),
            (88, 110, 117),
            (133, 153, 0),
            (181, 137, 0),
            (220, 50, 47),
        ],
    ),
    (
        "synthwave84",
        "synthwave84",
        "Synthwave '84",
        true,
        [
            (38, 35, 53),
            (255, 255, 255),
            (255, 126, 219),
            (54, 249, 246),
            (255, 126, 219),
            (97, 77, 133),
            (132, 139, 189),
            (114, 241, 184),
            (254, 218, 51),
            (254, 68, 80),
        ],
    ),
    (
        "terminal",
        "terminal",
        "Terminal",
        false,
        [
            (26, 26, 26),
            (80, 200, 120),
            (140, 255, 170),
            (60, 180, 100),
            (80, 200, 120),
            (40, 100, 60),
            (60, 150, 90),
            (80, 200, 120),
            (200, 200, 0),
            (255, 80, 80),
        ],
    ),
    (
        "thinkpad",
        "thinkpad",
        "ThinkPad",
        false,
        [
            (18, 18, 18),
            (230, 230, 230),
            (228, 32, 34),
            (69, 137, 255),
            (228, 32, 34),
            (61, 61, 61),
            (141, 141, 141),
            (66, 190, 101),
            (241, 194, 27),
            (250, 77, 86),
        ],
    ),
    (
        "tokyonight",
        "tokyonight",
        "Tokyo Night",
        false,
        [
            (26, 27, 38),
            (192, 202, 245),
            (122, 162, 247),
            (187, 154, 247),
            (122, 162, 247),
            (65, 72, 104),
            (86, 95, 137),
            (158, 206, 106),
            (224, 175, 104),
            (247, 118, 142),
        ],
    ),
    (
        "unixworkstation",
        "unixworkstation",
        "UNIX Workstation",
        false,
        [
            (24, 29, 38),
            (241, 245, 249),
            (0, 240, 255),
            (56, 232, 255),
            (0, 240, 255),
            (74, 86, 110),
            (100, 116, 139),
            (0, 230, 118),
            (255, 176, 32),
            (255, 51, 68),
        ],
    ),
    (
        "vfd_hifi",
        "vfdhifi",
        "VFD Hi-Fi",
        false,
        [
            (11, 14, 17),
            (0, 240, 168),
            (102, 255, 212),
            (27, 178, 137),
            (0, 240, 168),
            (24, 40, 36),
            (82, 122, 112),
            (0, 240, 168),
            (255, 176, 0),
            (255, 59, 48),
        ],
    ),
    (
        "zenburn",
        "zenburn",
        "Zenburn",
        false,
        [
            (63, 63, 63),
            (220, 220, 204),
            (140, 208, 211),
            (192, 190, 208),
            (140, 208, 211),
            (95, 127, 95),
            (127, 159, 127),
            (127, 159, 127),
            (240, 223, 175),
            (204, 147, 147),
        ],
    ),
];

/// Legacy `#[serde(alias = ...)]` spellings of the old `config::Theme` enum.
const LEGACY_ALIASES: [(&str, &str); 23] = [
    ("din", "braun"),
    ("workbench", "amiga"),
    ("vfd", "vfd_hifi"),
    ("vfd_hifi", "vfd_hifi"),
    ("hifi", "vfd_hifi"),
    ("gameboy", "handheld"),
    ("dmg", "handheld"),
    ("dmg01", "handheld"),
    ("unix", "unixworkstation"),
    ("workstation", "unixworkstation"),
    ("motif", "unixworkstation"),
    ("irix", "unixworkstation"),
    ("tubes", "nixie"),
    ("nixie_tubes", "nixie"),
    ("scope", "oscilloscope"),
    ("crt", "oscilloscope"),
    ("glyph", "nothing"),
    ("casio", "casiodigital"),
    ("digitalwatch", "casiodigital"),
    ("digital_watch", "casiodigital"),
    ("macintosh128k", "classicmacintosh"),
    ("mac128k", "classicmacintosh"),
    ("c64", "commodore64"),
];

fn user(stem: &str, text: &str) -> UserThemeSource {
    UserThemeSource {
        stem: stem.to_owned(),
        path: PathBuf::from(format!("/virtual/themes/{stem}.toml")),
        text: Ok(text.to_owned()),
    }
}

fn errors_for<'a>(registry: &'a Registry, stem: &str) -> &'a [ThemeError] {
    registry
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.stem == stem)
        .map_or(&[], |diagnostic| diagnostic.errors.as_slice())
}

const MINIMAL: &str = r##"
id = "mine"
name = "Mine"
family = "terminal"

[palette]
bg = "#000000"
fg = "#ffffff"
accent = "#ff0000"
secondary_accent = "#00ff00"
border_active = "#0000ff"
border_inactive = "#111111"
text_muted = "#888888"
success = "#00ff00"
warning = "#ffff00"
error = "#ff0000"
"##;

#[test]
fn builtins_load_cleanly_and_sorted() {
    let registry = Registry::builtin();
    assert!(
        registry.diagnostics().is_empty(),
        "{:?}",
        registry.diagnostics()
    );
    assert_eq!(registry.themes().len(), 53);
    let ids: Vec<&str> = registry.themes().iter().map(|t| t.id.as_str()).collect();
    let mut sorted = ids.clone();
    sorted.sort_unstable();
    assert_eq!(ids, sorted);
    let added = [
        "adwaita",
        "arc",
        "breeze",
        "cosmic",
        "elementary",
        "fluent",
        "macos",
        "material",
        "mint",
        "nds",
        "oxygen",
        "ps3",
        "dreamcast",
        "sweet",
        "wii",
        "winxp",
        "xbox360",
        "yaru",
    ];
    assert_eq!(
        ids.iter()
            .copied()
            .filter(|id| !added.contains(id))
            .collect::<Vec<_>>(),
        LEGACY_THEMES.iter().map(|row| row.0).collect::<Vec<_>>(),
        "registry order must match the legacy Theme::ALL order"
    );
    assert!(registry.get(DEFAULT_THEME_ID).is_some());
}

#[test]
fn builtin_palettes_match_frozen_legacy_table() {
    let registry = Registry::builtin();
    for (id, _, name, pixel, colours) in LEGACY_THEMES {
        let theme = registry.get(id).unwrap_or_else(|| panic!("missing {id}"));
        assert_eq!(theme.name, name, "{id} name");
        let expected_glyph = if pixel {
            GlyphStyle::Pixel
        } else {
            GlyphStyle::Rounded
        };
        assert_eq!(theme.tui.glyph_style, expected_glyph, "{id} glyph style");
        for ((key, actual), (r, g, b)) in theme.palette.entries().into_iter().zip(colours) {
            assert_eq!(actual, Rgb::new(r, g, b), "{id} palette.{key}");
        }
    }
}

#[test]
fn builtin_families_follow_design_classification() {
    const DESKTOP: [&str; 11] = [
        "adwaita",
        "arc",
        "breeze",
        "cosmic",
        "elementary",
        "fluent",
        "material",
        "mint",
        "oxygen",
        "sweet",
        "yaru",
    ];
    let pixel = ["handheld", "commodore64", "amiga", "classicmacintosh"];
    let instrument = [
        "braun",
        "vfd_hifi",
        "nixie",
        "oscilloscope",
        "thinkpad",
        "unixworkstation",
        "phosphorblue",
        "amber",
        "grayscale",
        "nothing",
        "casiodigital",
        "cyberpunk",
        "synthwave84",
        "ps3",
        "dreamcast",
        "winxp",
        "macos",
        "wii",
        "nds",
        "xbox360",
    ];
    let registry = Registry::builtin();
    for theme in registry.themes() {
        let expected = if DESKTOP.contains(&theme.id.as_str()) {
            Family::Desktop
        } else if pixel.contains(&theme.id.as_str()) {
            Family::Pixel
        } else if instrument.contains(&theme.id.as_str()) {
            Family::Instrument
        } else {
            Family::Terminal
        };
        assert_eq!(theme.family, expected, "{}", theme.id);
    }
    assert_eq!(
        registry
            .themes()
            .iter()
            .filter(|t| t.family == Family::Terminal)
            .count(),
        18
    );
}

#[test]
fn every_legacy_config_value_still_resolves() {
    let registry = Registry::builtin();
    for (id, serde_name, ..) in LEGACY_THEMES {
        assert_eq!(registry.canonical_id(serde_name), Some(id), "{serde_name}");
        assert_eq!(registry.canonical_id(id), Some(id));
    }
    for (alias, id) in LEGACY_ALIASES {
        assert_eq!(registry.canonical_id(alias), Some(id), "{alias}");
    }
}

#[test]
fn resolution_is_case_and_separator_tolerant() {
    let registry = Registry::builtin();
    assert_eq!(registry.canonical_id("  Dracula "), Some("dracula"));
    assert_eq!(registry.canonical_id("VFD-HiFi"), Some("vfd_hifi"));
    assert_eq!(
        registry.canonical_id("catppuccin_mocha"),
        Some("catppuccinmocha")
    );
    assert_eq!(registry.canonical_id("Tokyo Night"), Some("tokyonight"));
    assert_eq!(registry.canonical_id("Nii"), Some("wii"));
    assert_eq!(registry.canonical_id("Nintendo Wii"), Some("wii"));
    assert_eq!(
        registry.get("wii").map(|theme| theme.name.as_str()),
        Some("Nintendo Wii")
    );
    assert_eq!(registry.canonical_id("NDS"), Some("nds"));
    assert_eq!(
        registry.get("nds").map(|theme| theme.name.as_str()),
        Some("Nintendo DS")
    );
    assert!(registry.resolve("").is_err());
}

#[test]
fn unknown_names_suggest_nearest_matches() {
    let registry = Registry::builtin();
    let error = registry.resolve("dracla").unwrap_err();
    assert_eq!(
        error.suggestions.first().map(String::as_str),
        Some("dracula")
    );
    assert!(
        error.to_string().contains("did you mean `dracula`"),
        "{error}"
    );

    let error = registry.resolve("gameboi").unwrap_err();
    assert_eq!(
        error.suggestions.first().map(String::as_str),
        Some("handheld")
    );

    let error = registry.resolve("solarized").unwrap_err();
    assert!(error.suggestions.contains(&String::from("solarizeddark")));
    assert!(error.suggestions.len() <= 3);

    assert!(registry
        .resolve("qqqqqqqqqqqq")
        .unwrap_err()
        .suggestions
        .is_empty());
}

#[test]
fn family_defaults_fill_widget_tokens() {
    let registry = Registry::builtin();
    let handheld = registry.get("handheld").unwrap();
    assert_eq!(handheld.widget.renderer, Renderer::Pixel);
    assert_eq!(handheld.widget.font, Font::Bitmap8);
    assert_eq!(handheld.widget.dither, Dither::Bayer4);
    assert_eq!(handheld.widget.density, Density::Compact);
    assert_eq!(handheld.widget.radius, 0);
    assert_eq!(handheld.widget.pixel_scale, 0);
    assert_eq!(handheld.widget.modules, Module::ALL.to_vec());

    let braun = registry.get("braun").unwrap();
    assert_eq!(braun.widget.renderer, Renderer::Vector);
    assert_eq!(braun.widget.font, Font::Sans);
    assert_eq!(braun.widget.radius, 4);
    assert_eq!(braun.widget.density, Density::Comfortable);

    let nothing = registry.get("nothing").unwrap();
    assert_eq!(nothing.family, Family::Instrument);
    assert_eq!(nothing.widget.renderer, Renderer::Vector);
    assert_eq!(nothing.widget.font, Font::Mono);
    assert_eq!(nothing.widget.radius, 24);
    assert_eq!(nothing.widget.border, Border::Line);
    assert_eq!(nothing.widget.density, Density::Compact);
    assert!(nothing.widget.glow.abs() < f64::EPSILON);

    let nord = registry.get("nord").unwrap();
    assert_eq!(nord.widget.renderer, Renderer::Terminal);
    assert_eq!(nord.widget.font, Font::Mono);
    assert_eq!(nord.widget.border, Border::Line);

    for theme in registry.themes() {
        let shades = &theme.widget.shades;
        assert_eq!(shades.len(), 4, "{}", theme.id);
        assert!(
            shades
                .windows(2)
                .all(|w| w[0].luminance() <= w[1].luminance()),
            "{} shades must run dark to light",
            theme.id
        );
        assert!(shades.contains(&theme.palette.bg) && shades.contains(&theme.palette.fg));
    }
}

#[test]
fn user_theme_shadows_builtin_and_aliases_follow_the_id() {
    let text = MINIMAL.replace("id = \"mine\"", "id = \"amiga\"");
    let registry = Registry::with_user_sources(vec![user("amiga", &text)]);
    assert!(
        registry.diagnostics().is_empty(),
        "{:?}",
        registry.diagnostics()
    );
    assert_eq!(registry.themes().len(), 53);
    let amiga = registry.get("amiga").unwrap();
    assert_eq!(amiga.name, "Mine");
    assert!(matches!(amiga.source, ThemeSource::User(_)));
    // The built-in alias still points at the id, now the user's theme.
    assert_eq!(registry.resolve("workbench").unwrap().name, "Mine");
}

#[test]
fn user_theme_extends_builtin_and_overrides_only_what_it_sets() {
    let registry = Registry::with_user_sources(vec![user(
        "dusk",
        r##"
id = "dusk"
name = "Dusk"
extends = "dracula"
family = "pixel"

[palette]
accent = "#123456"
"##,
    )]);
    assert!(
        registry.diagnostics().is_empty(),
        "{:?}",
        registry.diagnostics()
    );
    let dusk = registry.get("dusk").unwrap();
    let dracula = registry.get("dracula").unwrap();
    assert_eq!(dusk.palette.accent, Rgb::new(0x12, 0x34, 0x56));
    assert_eq!(dusk.palette.bg, dracula.palette.bg);
    assert_eq!(dusk.palette.error, dracula.palette.error);
    assert_eq!(dusk.extends.as_deref(), Some("dracula"));
    // Widget defaults come from the child's family, not the base's.
    assert_eq!(dusk.family, Family::Pixel);
    assert_eq!(dusk.widget.renderer, Renderer::Pixel);
    assert!(dusk.aliases.is_empty());
    assert_eq!(registry.themes().len(), 54);
}

#[test]
fn extends_inherits_name_and_own_id_means_builtin() {
    let registry = Registry::with_user_sources(vec![user(
        "nord",
        "id = \"nord\"\nextends = \"nord\"\n[palette]\nbg = \"#000000\"\n",
    )]);
    assert!(
        registry.diagnostics().is_empty(),
        "{:?}",
        registry.diagnostics()
    );
    let nord = registry.get("nord").unwrap();
    assert_eq!(nord.name, "Nord");
    assert_eq!(nord.palette.bg, Rgb::new(0, 0, 0));
    assert_eq!(
        nord.palette.fg,
        Registry::builtin().get("nord").unwrap().palette.fg
    );
}

#[test]
fn extends_chains_through_user_themes_and_detects_cycles() {
    let registry = Registry::with_user_sources(vec![
        user(
            "a",
            "id = \"a\"\nname = \"A\"\nextends = \"b\"\n[palette]\nbg = \"#010101\"\n",
        ),
        user(
            "b",
            "id = \"b\"\nname = \"B\"\nextends = \"gruvbox\"\n[palette]\nfg = \"#020202\"\n",
        ),
        user("x", "id = \"x\"\nname = \"X\"\nextends = \"y\"\n"),
        user("y", "id = \"y\"\nname = \"Y\"\nextends = \"x\"\n"),
    ]);
    let a = registry.get("a").unwrap();
    assert_eq!(a.palette.bg, Rgb::new(1, 1, 1));
    assert_eq!(a.palette.fg, Rgb::new(2, 2, 2));
    assert_eq!(a.family, Family::Terminal);
    assert!(registry.get("x").is_none());
    assert!(matches!(
        errors_for(&registry, "x"),
        [ThemeError::ExtendsCycle { .. }]
    ));
}

#[test]
fn a_chain_of_eight_user_themes_loads_and_a_ninth_is_refused() {
    // t0 extends t1 and so on; the last one extends a built-in.
    let chain = |length: usize| {
        let sources = (0..length)
            .map(|index| {
                let base = if index + 1 == length {
                    String::from("nord")
                } else {
                    format!("t{}", index + 1)
                };
                let id = format!("t{index}");
                user(
                    &id,
                    &format!("id=\"{id}\"\nname=\"{id}\"\nextends=\"{base}\"\n"),
                )
            })
            .collect();
        Registry::with_user_sources(sources)
    };
    assert!(chain(8).get("t0").is_some());
    assert!(matches!(
        errors_for(&chain(9), "t0"),
        [ThemeError::ExtendsCycle { .. }]
    ));
}

#[test]
fn a_mistyped_base_is_matched_against_the_other_user_themes() {
    let registry = Registry::with_user_sources(vec![
        user("harbour", "id=\"harbour\"\nname=\"H\"\nextends=\"nord\"\n"),
        user("harbor", "id=\"harbor\"\nname=\"T\"\nextends=\"harbuor\"\n"),
    ]);
    match errors_for(&registry, "harbor") {
        [ThemeError::UnknownExtends { suggestions, .. }] => {
            assert_eq!(suggestions, &["harbour"]);
        }
        other => panic!("unexpected {other:?}"),
    }
}

/// `theme validate` judges the one file, among the others as they are.
#[test]
fn validating_a_file_sees_its_neighbours_but_reports_only_itself() {
    let scratch = Scratch::new("validate");
    let write = |name: &str, text: &str| {
        let path = scratch.0.join(name);
        std::fs::write(&path, text).expect("write");
        path
    };
    write(
        "base.toml",
        "id=\"base\"\nname=\"Base\"\nextends=\"nord\"\n",
    );
    let broken = write("broken.toml", "id=\"broken\"\n");
    let child = write("child.toml", "id=\"child\"\nname=\"C\"\nextends=\"base\"\n");

    let theme = validate_file(&child, Some(&scratch.0)).expect("its base is a neighbour");
    assert_eq!(theme.id, "child");
    let error = validate_file(&broken, Some(&scratch.0)).expect_err("broken");
    assert_eq!(error.stem, "broken");
}

#[test]
fn a_typo_is_reported_on_one_line_with_its_line_number() {
    let registry = Registry::with_user_sources(vec![user("typo", "id = \"typo\"\nname = = 3\n")]);
    let errors = errors_for(&registry, "typo");
    let [error @ ThemeError::Parse { .. }] = errors else {
        panic!("{errors:?}");
    };
    let message = error.to_string();
    assert!(
        message.starts_with("invalid TOML: line 2: ") && message.contains("; expected"),
        "{message}"
    );
    assert!(
        !message.contains('\n') && !message.contains("\\u{"),
        "{message}"
    );
}

/// A base the user wrote and broke is not quietly replaced by the built-in.
#[test]
fn extending_a_broken_user_theme_says_so() {
    let child = |base: &str| format!("id=\"child\"\nname=\"C\"\nextends=\"{base}\"\n");
    // `nord` shadows a built-in, `mine` does not.
    for base in ["nord", "mine"] {
        let registry =
            Registry::with_user_sources(vec![user(base, "not toml"), user("child", &child(base))]);
        assert!(registry.get("child").is_none());
        assert_eq!(
            errors_for(&registry, "child"),
            [ThemeError::BrokenBase { base: base.into() }]
        );
        let message = ThemeError::BrokenBase { base: base.into() }.to_string();
        assert!(
            message.contains(base) && message.contains("fix that file"),
            "{message}"
        );
    }
    // Extending one's own id still means the built-in.
    let own = Registry::with_user_sources(vec![user("nord", "id=\"nord\"\nextends=\"nord\"\n")]);
    assert_eq!(own.diagnostics(), []);
}

#[test]
fn invisible_characters_are_refused_in_names_and_spelled_out_in_messages() {
    for hidden in [
        '\u{202e}',
        '\u{2066}',
        '\u{200f}',
        '\u{200b}',
        '\u{feff}',
        '\u{2028}',
        '\u{e0041}',
    ] {
        let complaint = complaint(&format!("name=\"a{hidden}b\""));
        assert!(complaint.contains("name"), "{hidden:?}: {complaint}");
        assert!(!complaint.contains(hidden), "{hidden:?}: {complaint}");
        assert!(
            complaint.contains(&hidden.escape_unicode().to_string()),
            "{complaint}"
        );
    }
    // Persian and Indic words and emoji are spelled with the joiners.
    for name in ["می\u{200c}خانه", "क\u{94d}\u{200d}ष", "👩\u{200d}🚀"] {
        assert_eq!(complaint(&format!("name=\"{name}\"")), "", "{name}");
    }
}

#[test]
fn an_upper_case_extension_is_reported_and_not_loaded() {
    let scratch = Scratch::new("case");
    let path = scratch.0.join("loud.TOML");
    std::fs::write(&path, "id=\"loud\"\nname=\"L\"\nextends=\"nord\"\n").expect("write");

    let registry = Registry::load_dir(&scratch.0);
    assert!(registry.get("loud").is_none());
    let message = registry.diagnostics()[0].to_string();
    assert!(
        message.contains("loud.TOML") && message.contains("lower case"),
        "{message}"
    );
    let error = validate_file(&path, Some(&scratch.0)).expect_err("not loaded either");
    assert!(error.to_string().contains("lower case"), "{error}");
}

#[test]
fn an_overfull_directory_is_not_read_to_its_end() {
    let scratch = Scratch::new("entries");
    let add = |range: std::ops::Range<usize>| {
        for index in range {
            std::fs::write(scratch.0.join(format!("{index}.txt")), "").expect("write");
        }
    };
    add(0..4096);
    assert_eq!(Registry::load_dir(&scratch.0).diagnostics(), []);
    add(4096..4097);
    let message = Registry::load_dir(&scratch.0).diagnostics()[0].to_string();
    assert!(message.contains("more than 4096 entries"), "{message}");
}

#[test]
fn unknown_extends_reports_suggestions() {
    let registry = Registry::with_user_sources(vec![user(
        "t",
        "id = \"t\"\nname = \"T\"\nextends = \"draculla\"\n",
    )]);
    match errors_for(&registry, "t") {
        [ThemeError::UnknownExtends {
            extends,
            suggestions,
        }] => {
            assert_eq!(extends, "draculla");
            assert_eq!(suggestions.first().map(String::as_str), Some("dracula"));
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn invalid_files_report_every_structured_error() {
    let text = MINIMAL
        .replace("id = \"mine\"", "id = \"other\"")
        .replace("family = \"terminal\"", "family = \"retro\"")
        .replace("fg = \"#ffffff\"", "fg = \"white\"")
        .replace("error = \"#ff0000\"\n", "");
    let text = format!("{text}\n[widget]\nradius = 99\nmodules = [\"telemetry\", \"nope\"]\n");
    let registry = Registry::with_user_sources(vec![user("mine", &text)]);
    assert!(registry.get("mine").is_none() && registry.get("other").is_none());
    let errors = errors_for(&registry, "mine");
    assert!(errors.contains(&ThemeError::IdMismatch {
        id: String::from("other"),
        file_stem: String::from("mine"),
    }));
    assert!(errors.contains(&ThemeError::UnknownFamily {
        value: String::from("retro"),
    }));
    assert!(errors.contains(&ThemeError::BadHex {
        field: String::from("palette.fg"),
        value: String::from("white"),
    }));
    assert!(errors.contains(&ThemeError::MissingPaletteKey {
        key: "palette.error".to_owned()
    }));
    assert!(errors
        .iter()
        .any(|e| matches!(e, ThemeError::InvalidValue { field, .. } if field == "widget.radius")));
    assert!(errors.iter().any(|e| matches!(
        e,
        ThemeError::InvalidValue { field, value, .. }
            if field == "widget.modules" && value == "nope"
    )));
    let rendered = registry.diagnostics()[0].to_string();
    assert!(rendered.contains("/virtual/themes/mine.toml"), "{rendered}");
}

#[test]
fn unknown_keys_and_bad_types_are_parse_errors() {
    let registry = Registry::with_user_sources(vec![
        user(
            "k",
            &format!("{}\nsparkle = true\n", MINIMAL.replace("\"mine\"", "\"k\"")),
        ),
        user(
            "p",
            &MINIMAL
                .replace("\"mine\"", "\"p\"")
                .replace("[palette]", "[palette]\nhover = \"#000000\""),
        ),
        user("s", "id = 5\n"),
    ]);
    for stem in ["k", "p", "s"] {
        assert!(
            matches!(errors_for(&registry, stem), [ThemeError::Parse { .. }]),
            "{stem}: {:?}",
            errors_for(&registry, stem)
        );
    }
    assert!(registry.diagnostics().iter().all(|d| d.path.is_some()));
}

#[test]
fn hex_parsing_is_strict() {
    assert_eq!(Rgb::parse_hex("#A0b1C2"), Some(Rgb::new(0xa0, 0xb1, 0xc2)));
    for bad in [
        "a0b1c2", "#a0b1c", "#a0b1c2d", "#g0b1c2", "", "#", "#+1b1c2",
    ] {
        assert_eq!(Rgb::parse_hex(bad), None, "{bad}");
    }
    assert_eq!(Rgb::new(1, 2, 255).to_hex(), "#0102ff");
}

#[test]
fn alias_conflicts_are_rejected() {
    let text = MINIMAL.replace("family", "aliases = [\"gameboy\"]\nfamily");
    let registry = Registry::with_user_sources(vec![user("mine", &text)]);
    assert!(matches!(
        errors_for(&registry, "mine"),
        [ThemeError::AliasConflict { alias, owner }] if alias == "gameboy" && owner == "handheld"
    ));
    assert_eq!(registry.canonical_id("gameboy"), Some("handheld"));

    // A user id equal to a built-in alias takes the name over.
    let text = MINIMAL.replace("\"mine\"", "\"gameboy\"");
    let registry = Registry::with_user_sources(vec![user("gameboy", &text)]);
    assert_eq!(registry.canonical_id("gameboy"), Some("gameboy"));
    assert_eq!(registry.canonical_id("dmg"), Some("handheld"));
}

#[test]
fn invalid_user_file_is_named_in_unknown_theme_errors() {
    let registry = Registry::with_user_sources(vec![user("mine", "id = \"mine\"\n")]);
    let error = registry.resolve("mine").unwrap_err();
    assert!(error.invalid_file.is_some());
    assert!(
        error.to_string().contains("name: required key is missing"),
        "{error}"
    );
}

#[test]
fn export_round_trips_every_builtin() {
    let builtin = Registry::builtin();
    for theme in builtin.themes() {
        let text = theme.to_toml();
        let registry = Registry::with_user_sources(vec![user(&theme.id, &text)]);
        assert!(
            registry.diagnostics().is_empty(),
            "{}: {:?}\n{text}",
            theme.id,
            registry.diagnostics()
        );
        let reloaded = registry.get(&theme.id).unwrap();
        assert_eq!(reloaded.name, theme.name);
        assert_eq!(reloaded.aliases, theme.aliases);
        assert_eq!(reloaded.family, theme.family);
        assert_eq!(reloaded.palette, theme.palette);
        assert_eq!(reloaded.tui, theme.tui);
        assert_eq!(reloaded.widget, theme.widget);
    }
}

#[test]
fn fixture_user_theme_loads_from_directory() {
    let dir = PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/themes"
    ));
    let registry = Registry::load_dir(&dir);
    assert!(
        registry.diagnostics().is_empty(),
        "{:?}",
        registry.diagnostics()
    );
    let theme = registry.resolve("gbp_night").unwrap();
    assert_eq!(theme.id, "pocket_night");
    assert_eq!(theme.family, Family::Pixel);
    assert_eq!(
        theme.palette.fg,
        Registry::builtin().get("handheld").unwrap().palette.fg
    );
    assert_eq!(theme.palette.accent, Rgb::new(0xc2, 0x3b, 0x5f));
    assert_eq!(theme.tui.glyph_style, GlyphStyle::Pixel);
    assert!((theme.widget.glow - 0.25).abs() < f64::EPSILON);
    assert_eq!(theme.widget.modules.len(), 4);

    let validated = validate_file(&dir.join("pocket_night.toml"), None).unwrap();
    assert_eq!(validated.palette, theme.palette);
}

#[test]
fn load_dir_skips_bad_files_and_tolerates_missing_dir() {
    let missing = Registry::load_dir(std::path::Path::new("/nonexistent/sunreactor/themes"));
    assert!(missing.diagnostics().is_empty());
    assert_eq!(missing.themes().len(), 53);

    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("Bad-Name.toml"), MINIMAL).unwrap();
    std::fs::write(dir.path().join("broken.toml"), "id = [").unwrap();
    std::fs::write(dir.path().join("notes.txt"), "ignored").unwrap();
    std::fs::write(dir.path().join("mine.toml"), MINIMAL).unwrap();
    let huge = format!("{MINIMAL}\n#{}\n", "x".repeat(70 * 1024));
    std::fs::write(dir.path().join("huge.toml"), huge).unwrap();

    let registry = Registry::load_dir(dir.path());
    assert_eq!(registry.themes().len(), 54);
    assert!(registry.get("mine").is_some());
    let stems: Vec<&str> = registry
        .diagnostics()
        .iter()
        .map(|d| d.stem.as_str())
        .collect();
    assert_eq!(stems.len(), 3, "{stems:?}");
    assert!(stems.contains(&"Bad-Name") && stems.contains(&"broken") && stems.contains(&"huge"));
    assert!(matches!(
        errors_for(&registry, "huge"),
        [ThemeError::TooLarge { .. }]
    ));
}

#[test]
fn fallback_resolution_never_fails_and_explains_why() {
    let registry = Registry::with_user_sources(vec![
        user(
            "nord",
            "id = \"nord\"\nname = \"Broken Nord\"\nfamily = \"terminal\"\n",
        ),
        user("mine", "id = \"mine\"\n[palette]\nbg = \"nope\"\n"),
        user("good", &MINIMAL.replace("\"mine\"", "\"good\"")),
    ]);

    // Valid user theme next to the broken ones loads normally.
    let (theme, warning) = registry.resolve_or_fallback("good");
    assert_eq!(theme.id, "good");
    assert!(warning.is_none());

    // Broken file shadowing a built-in: the built-in is used, file named.
    let (theme, warning) = registry.resolve_or_fallback("nord");
    assert_eq!(theme.id, "nord");
    assert_eq!(theme.source, ThemeSource::Builtin);
    let warning = warning.expect("broken nord.toml is reported");
    assert!(warning.contains("/virtual/themes/nord.toml"), "{warning}");
    assert!(
        warning.contains("using the built-in `nord` theme"),
        "{warning}"
    );

    // Broken user-only theme: default theme, file and reason named.
    let (theme, warning) = registry.resolve_or_fallback("mine");
    assert_eq!(theme.id, DEFAULT_THEME_ID);
    let warning = warning.expect("broken mine.toml is reported");
    assert!(warning.contains("/virtual/themes/mine.toml"), "{warning}");
    assert!(warning.contains("palette.bg"), "{warning}");

    // Typo: default theme with a suggestion.
    let (theme, warning) = registry.resolve_or_fallback("draculla");
    assert_eq!(theme.id, DEFAULT_THEME_ID);
    assert!(warning.unwrap().contains("did you mean `dracula`"));
}

#[test]
fn levenshtein_basics() {
    use super::registry::levenshtein_for_tests as lev;
    assert_eq!(lev("xxnord", "nord"), 2);
    assert_eq!(lev("nord", "nord"), 0);
    assert_eq!(lev("nrod", "nord"), 2);
    assert_eq!(lev("", "abc"), 3);
    assert_eq!(lev("dracla", "dracula"), 1);
}

#[test]
fn light_palettes_and_groups_come_from_theme_data() {
    let registry = Registry::builtin();
    let with_light: Vec<&str> = registry
        .themes()
        .iter()
        .filter(|theme| theme.palette_light.is_some())
        .map(|theme| theme.id.as_str())
        .collect();
    assert_eq!(
        with_light,
        [
            "adwaita",
            "arc",
            "braun",
            "breeze",
            "cosmic",
            "dreamcast",
            "elementary",
            "fluent",
            "macos",
            "material",
            "mint",
            "nothing",
            "oxygen",
            "sweet",
            "xbox360",
            "yaru"
        ]
    );
    let luminance = |c: Rgb| u32::from(c.r) * 2 + u32::from(c.g) * 7 + u32::from(c.b);
    for theme in registry.themes() {
        let Some(light) = &theme.palette_light else {
            continue;
        };
        assert!(
            luminance(light.bg) > luminance(light.fg),
            "{}: palette_light must be the light one",
            theme.id
        );
        assert!(
            luminance(theme.palette.bg) < luminance(theme.palette.fg),
            "{}: palette must be the dark one",
            theme.id
        );
    }

    let grouped: Vec<Group> = registry.grouped().iter().map(|t| t.group).collect();
    let mut ordered = grouped.clone();
    ordered.sort_by_key(|group| *group as u8);
    assert_eq!(grouped, ordered);
    assert_eq!(registry.grouped()[0].group, Group::Desktop);
    assert_eq!(registry.get("nord").unwrap().group, Group::Editor);
    assert_eq!(registry.get("amber").unwrap().group, Group::Retro);
    assert_eq!(registry.get("braun").unwrap().group, Group::Hardware);
    assert_eq!(registry.get("cyberpunk").unwrap().group, Group::Scifi);
    assert_eq!(registry.get("hackergreen").unwrap().group, Group::Scifi);
    assert_eq!(registry.get("synthwave84").unwrap().group, Group::Retro);
}

/// A scratch directory that is removed again.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("sr-theme-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch dir");
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_fifo_among_the_themes_is_turned_away_without_waiting_for_a_writer() {
    let scratch = Scratch::new("fifo");
    let made = std::process::Command::new("mkfifo")
        .arg(scratch.0.join("pipe.toml"))
        .status()
        .expect("mkfifo");
    assert!(made.success());

    let (send, receive) = std::sync::mpsc::channel();
    let dir = scratch.0.clone();
    std::thread::spawn(move || send.send(Registry::load_dir(&dir).diagnostics().to_vec()));
    let diagnostics = receive
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("loading must not wait on the FIFO");
    assert!(diagnostics[0].to_string().contains("not a regular file"));
}

fn diagnostic_for(text: String) -> String {
    let registry = Registry::with_user_sources(vec![UserThemeSource {
        stem: String::from("x"),
        path: PathBuf::from("x.toml"),
        text: Ok(text),
    }]);
    registry.diagnostics()[0].to_string()
}

#[test]
fn a_hostile_file_cannot_flood_or_drive_the_terminal() {
    let escape = diagnostic_for(String::from(
        "id = \"x\"\nname = \"x\"\nfamily = \"\\u001b]0;owned\\u0007\"",
    ));
    assert!(escape.contains("\\u{1b}]0;owned\\u{7}"), "{escape}");
    assert!(!escape.chars().any(|ch| ch.is_control() && ch != '\n'));

    let modules = vec!["\"q\""; 15_000].join(",");
    let many = diagnostic_for(format!(
        "id=\"x\"\nname=\"x\"\nfamily=\"pixel\"\n[widget]\nmodules=[{modules}]"
    ));
    assert!(many.len() < 4_000, "{} bytes", many.len());
    assert!(many.ends_with("more"), "{many}");

    let long = diagnostic_for(format!("{} = 1", "k".repeat(60_000)));
    assert!(long.len() < 1_000, "{} bytes", long.len());
    assert!(long.contains('…'));

    let unknown = Registry::builtin()
        .resolve(&"breeze".repeat(100_000))
        .expect_err("no such theme");
    assert_eq!(unknown.suggestions, Vec::<String>::new());
    assert!(unknown.to_string().len() < 300);
}

/// Parsing stops at the TOML parser's nesting limit instead of running out of
/// stack.
#[test]
fn deeply_nested_files_are_refused() {
    let depth = 30_000;
    for text in [
        format!("x = {}", "[".repeat(depth)),
        format!("x = {}", "{a=".repeat(depth)),
        format!("{}a = 1", "a.".repeat(depth)),
        format!("[{}a]", "a.".repeat(depth)),
    ] {
        assert!(diagnostic_for(text).contains("recursion limit"));
    }
}

#[test]
fn a_theme_file_may_be_exactly_the_size_limit() {
    let scratch = Scratch::new("size");
    let path = scratch.0.join("full.toml");
    // What matters is at the very end: a short read loses it.
    let theme = "\nid=\"full\"\nname=\"Full\"\nextends=\"nord\"";
    let limit = 64 * 1024;
    let write = |size: usize| {
        let padding = "#".repeat(size - theme.len());
        std::fs::write(&path, format!("{padding}{theme}")).expect("write");
    };
    write(limit);
    assert_eq!(validate_file(&path, None).expect("fits").name, "Full");
    write(limit + 1);
    let error = validate_file(&path, None).expect_err("one byte over");
    assert!(error.to_string().contains("65537 bytes"), "{error}");
}

/// A file whose size the file system does not tell is still read to the limit
/// and no further.
#[cfg(target_os = "linux")]
#[test]
fn a_file_that_hides_its_size_is_refused_at_the_limit() {
    let error = super::registry::read_theme_file(std::path::Path::new("/proc/kallsyms"))
        .expect_err("megabytes behind a size of zero");
    assert!(
        matches!(error, ThemeError::TooLarge { bytes: 65_537, .. }),
        "{error}"
    );
}

/// A user theme `x` over nord with `lines` added: what is wrong with it, or "".
fn complaint(lines: &str) -> String {
    let registry = Registry::with_user_sources(vec![user(
        "x",
        &format!("id=\"x\"\nextends=\"nord\"\n{lines}\n"),
    )]);
    registry
        .diagnostics()
        .first()
        .map(ToString::to_string)
        .unwrap_or_default()
}

#[test]
fn each_field_rule_holds_at_its_boundary() {
    let name = |value: &str| complaint(&format!("name=\"{value}\""));
    assert_eq!(name(&"n".repeat(64)), "");
    for bad in ["", "   ", &"n".repeat(65), "a\\u0007b"] {
        assert!(name(bad).contains("name"), "{bad:?}");
    }

    let aliases = |list: Vec<String>| {
        let quoted: Vec<String> = list.iter().map(|alias| format!("\"{alias}\"")).collect();
        complaint(&format!("name=\"x\"\naliases=[{}]", quoted.join(",")))
    };
    let numbered = |count: usize| (0..count).map(|n| format!("x_{n}")).collect();
    assert_eq!(aliases(numbered(16)), "");
    assert!(aliases(numbered(17)).contains("at most 16"));
    assert!(aliases(vec!["x".into()]).contains("aliases"));
    assert!(aliases(vec!["y".into(), "y".into()]).contains("aliases"));

    let widget = |line: &str| complaint(&format!("name=\"x\"\n[widget]\n{line}"));
    assert_eq!(widget("glow=1.0"), "");
    assert!(widget("glow=1.5").contains("glow"));
    assert!(widget("glow=nan").contains("glow"));
    assert!(widget("modules=[\"curve\",\"curve\"]").contains("at most once"));

    let id = diagnostic_for(String::from("id=\"Bad\"\nname=\"x\"\nextends=\"nord\""));
    assert!(id.contains("must match [a-z0-9_]+"), "{id}");
}

#[test]
fn ids_are_lower_case_words_of_bounded_length() {
    use super::file::is_valid_id;
    assert!(is_valid_id("a_1"));
    assert!(is_valid_id(&"a".repeat(48)));
    for bad in ["", "A", "a-b", "a b", "é", &"a".repeat(49)] {
        assert!(!is_valid_id(bad), "{bad:?}");
    }
}

#[test]
fn widget_settings_are_inherited_through_extends() {
    let registry = Registry::with_user_sources(vec![
        user(
            "base",
            "id=\"base\"\nname=\"B\"\nextends=\"nord\"\n[widget]\nrenderer=\"vector\"\n\
             font=\"display\"\npixel_scale=3\nshades=[\"#000000\",\"#ffffff\"]\n\
             density=\"comfortable\"\nborder=\"bevel\"\nradius=7\ndither=\"bayer2\"\n\
             glow=0.5\nmodules=[\"curve\"]\n",
        ),
        user("child", "id=\"child\"\nname=\"C\"\nextends=\"base\"\n"),
        user(
            "own",
            "id=\"own\"\nname=\"O\"\nextends=\"base\"\n[widget]\nradius=2\n",
        ),
    ]);
    let base = &registry.get("base").expect("loads").widget;
    assert_ne!(base, &registry.get("nord").expect("built in").widget);
    assert_eq!(&registry.get("child").expect("loads").widget, base);

    // A [widget] table of its own overrides only what it names.
    let own = &registry.get("own").expect("loads").widget;
    let mut expected = base.clone();
    expected.radius = 2;
    assert_eq!(own, &expected);
}

#[test]
fn colours_and_labels_read_as_documented() {
    assert_eq!(Rgb::new(10, 11, 255).to_string(), "#0a0bff");
    // Rec. 601 weights; the shade ramp is ordered by this.
    for (colour, expected) in [
        (Rgb::new(255, 0, 0), 76.245),
        (Rgb::new(0, 255, 0), 149.685),
        (Rgb::new(0, 0, 255), 29.07),
        (Rgb::new(255, 255, 255), 255.0),
    ] {
        assert!((colour.luminance() - expected).abs() < 1e-9, "{colour}");
    }
    let titles: Vec<&str> = Group::ALL.iter().map(|group| group.title()).collect();
    assert_eq!(
        titles,
        ["Desktop", "Editor palettes", "Hardware", "Sci-Fi", "Retro"]
    );
    assert_eq!(ThemeSource::Builtin.label(), "builtin");
    assert_eq!(ThemeSource::User(PathBuf::from("x")).label(), "user");
}

#[test]
fn suggestions_are_few_distinct_and_only_for_name_sized_input() {
    let builtin = Registry::builtin();
    // Matched by its name and by an alias, still offered once.
    assert_eq!(builtin.suggestions("handheld_gameboy"), ["handheld"]);
    let dark = builtin.suggestions("dark");
    assert_eq!(dark.len(), 3, "{dark:?}");
    assert!(dark[0] != dark[1] && dark[1] != dark[2] && dark[0] != dark[2]);
    // A long name may be further off: a third of its letters.
    assert_eq!(builtin.suggestions("oscillosxxxx"), ["oscilloscope"]);
    let padded = |length: usize| format!("dracula{}", "x".repeat(length - 7));
    assert_eq!(builtin.suggestions(&padded(96)), ["dracula"]);
    assert_eq!(builtin.suggestions(&padded(97)), Vec::<String>::new());
}

#[test]
fn the_theme_directory_reports_what_it_leaves_out() {
    let scratch = Scratch::new("many");
    let theme = |id: &str| format!("id = \"{id}\"\nname = \"{id}\"\nextends = \"dracula\"\n");
    let add = |range: std::ops::Range<usize>| {
        for index in range {
            let id = format!("t{index:03}");
            std::fs::write(scratch.0.join(format!("{id}.toml")), theme(&id)).expect("write");
        }
    };
    add(0..256);
    assert_eq!(Registry::load_dir(&scratch.0).diagnostics(), []);
    add(256..300);

    let registry = Registry::load_dir(&scratch.0);
    assert!(registry.get("t255").is_some() && registry.get("t256").is_none());
    let message = registry.diagnostics()[0].to_string();
    assert!(
        message.contains("`300` is invalid; expected at most 256"),
        "{message}"
    );

    // A file outside the full directory is still the one that gets checked.
    let other = Scratch::new("extra");
    let path = other.0.join("zz.toml");
    std::fs::write(&path, theme("zz")).expect("write");
    assert_eq!(
        validate_file(&path, Some(&scratch.0)).expect("valid").id,
        "zz"
    );

    // Something that is not a directory is not an empty theme directory.
    let registry = Registry::load_dir(&path);
    assert!(registry.diagnostics()[0]
        .to_string()
        .contains("cannot read file"));
    assert_eq!(
        Registry::load_dir(&scratch.0.join("absent")).diagnostics(),
        []
    );
}

#[test]
fn theme_file_with_utf8_bom_loads_and_nfd_name_is_normalized() {
    let scratch = Scratch::new("unicode");
    let path = scratch.0.join("tr_test.toml");
    let nfd = "S\u{0327}u\u{0308}kru\u{0308}";
    std::fs::write(
        &path,
        format!("\u{feff}id = \"tr_test\"\nname = \"{nfd}\"\nextends = \"dracula\"\n"),
    )
    .expect("write");
    let theme = validate_file(&path, None).expect("theme with BOM and NFD name should load");
    assert_eq!(theme.name, "Şükrü");
}
