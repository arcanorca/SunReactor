//! What the terminal can show. Every widget paints in the theme's 24-bit
//! colours and Unicode glyphs; this one pass over the finished frame adapts
//! them, so no widget needs a fallback of its own.

use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};

use super::theme::Palette;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ColorDepth {
    #[default]
    TrueColor,
    Indexed,
    /// The terminal's own 16 colours on its own background, so the view is
    /// readable on whatever the user chose, light or dark.
    Ansi,
    /// `NO_COLOR`: attributes only.
    Mono,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct TerminalCaps {
    pub depth: ColorDepth,
    pub ascii: bool,
}

impl TerminalCaps {
    pub(crate) fn detect() -> Self {
        Self::from_env(|name| std::env::var(name).ok(), cfg!(windows))
    }

    fn from_env(env: impl Fn(&str) -> Option<String>, windows: bool) -> Self {
        let set = |name: &str| env(name).filter(|value| !value.is_empty());
        let term = set("TERM").unwrap_or_default();
        let truecolor = set("COLORTERM").is_some_and(|v| v == "truecolor" || v == "24bit")
            || term.ends_with("-direct");
        let depth = if set("NO_COLOR").is_some() {
            ColorDepth::Mono
        } else if truecolor || windows {
            ColorDepth::TrueColor
        } else if term.contains("256color") || term.contains("kitty") {
            ColorDepth::Indexed
        } else {
            ColorDepth::Ansi
        };
        // The first of these that is set decides the character set.
        let locale = ["LC_ALL", "LC_CTYPE", "LANG"].into_iter().find_map(set);
        let utf8 = locale.is_some_and(|value| {
            let value = value.to_ascii_lowercase();
            value.contains("utf-8") || value.contains("utf8")
        });
        // The Linux console's font lacks most of these glyphs even in UTF-8.
        let ascii = !windows && (term == "linux" || !utf8);
        Self { depth, ascii }
    }

    pub(crate) fn adapt(self, buffer: &mut Buffer, palette: &Palette) {
        if self == Self::default() {
            return;
        }
        for cell in &mut buffer.content {
            if self.ascii {
                let symbol = cell.symbol();
                if !symbol.is_ascii() {
                    let replacement = ascii_symbol(symbol);
                    cell.set_char(replacement);
                }
            }
            match self.depth {
                ColorDepth::TrueColor => {}
                ColorDepth::Indexed => {
                    cell.fg = indexed(cell.fg);
                    cell.bg = indexed(cell.bg);
                }
                ColorDepth::Ansi | ColorDepth::Mono => {
                    let highlighted = cell.bg != palette.bg && cell.bg != Color::Reset;
                    let colored = self.depth == ColorDepth::Ansi;
                    // Reverse video swaps the two, so the block takes the
                    // colour the background had.
                    let source = if highlighted { cell.bg } else { cell.fg };
                    if !highlighted
                        && (source == palette.text_muted || source == palette.border_inactive)
                    {
                        cell.modifier.insert(Modifier::DIM);
                    }
                    if highlighted {
                        cell.modifier.insert(Modifier::REVERSED);
                        cell.modifier.remove(Modifier::DIM);
                    }
                    cell.fg = if colored { ansi(source) } else { Color::Reset };
                    cell.bg = Color::Reset;
                }
            }
        }
    }
}

/// A single-cell ASCII stand-in for every glyph the view draws; letters with
/// accents in names are transliterated.
fn ascii_symbol(symbol: &str) -> char {
    let Some(first) = symbol.chars().next() else {
        return ' ';
    };
    match first {
        '─' | '━' | '╌' | '═' => '-',
        '│' | '┃' | '║' => '|',
        '\u{2500}'..='\u{257f}' => '+',
        '▁' => '_',
        '▂' | '▃' => '.',
        '▄' | '▅' => '=',
        '\u{2580}'..='\u{259f}' => '#',
        '⠀' => ' ',
        '\u{2801}'..='\u{28ff}' => '.',
        '❯' | '›' | '→' | '▶' | '▸' => '>',
        '‹' | '←' | '◀' | '◂' | '↵' => '<',
        '↑' | '▲' => '^',
        '↓' | '▼' => 'v',
        '●' | '✻' | '◆' | '☀' => '*',
        '○' | '◇' | '°' => 'o',
        '⎿' => '`',
        '✓' => '+',
        '✕' | '×' => 'x',
        '·' | '•' | '∙' => '.',
        '—' | '–' | '−' => '-',
        '…' => '~',
        _ => deunicode::deunicode_char(first)
            .and_then(|text| text.chars().find(char::is_ascii_graphic))
            .unwrap_or('?'),
    }
}

/// The nearest colour of the xterm cube or grey ramp. The first 16 entries are
/// left alone: users redefine them.
fn indexed(color: Color) -> Color {
    const STEPS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    let Color::Rgb(r, g, b) = color else {
        return color;
    };
    let step = |value: u8| {
        (0..6u8)
            .min_by_key(|&i| value.abs_diff(STEPS[usize::from(i)]))
            .unwrap_or(0)
    };
    let distance = |other: [u8; 3]| {
        [r, g, b]
            .iter()
            .zip(other)
            .map(|(&a, b)| u32::from(a.abs_diff(b)).pow(2))
            .sum::<u32>()
    };
    let (cr, cg, cb) = (step(r), step(g), step(b));
    let cube = [cr, cg, cb].map(|i| STEPS[usize::from(i)]);
    let average = (u16::from(r) + u16::from(g) + u16::from(b)) / 3;
    let grey = (average.saturating_sub(3) / 10).min(23) as u8;
    let grey_value = 8 + 10 * grey;
    if distance([grey_value; 3]) < distance(cube) {
        Color::Indexed(232 + grey)
    } else {
        Color::Indexed(16 + 36 * cr + 6 * cg + cb)
    }
}

/// The hue family of a theme colour; neutrals use the terminal's foreground.
fn ansi(color: Color) -> Color {
    let Color::Rgb(r, g, b) = color else {
        return color;
    };
    let max = r.max(g).max(b);
    let chroma = max - r.min(g).min(b);
    if chroma < 60 {
        return Color::Reset;
    }
    let (r, g, b, chroma) = (i32::from(r), i32::from(g), i32::from(b), i32::from(chroma));
    let max = i32::from(max);
    let hue = if max == r {
        (60 * (g - b) / chroma).rem_euclid(360)
    } else if max == g {
        60 * (b - r) / chroma + 120
    } else {
        60 * (r - g) / chroma + 240
    };
    match hue {
        20..=74 => Color::Yellow,
        75..=164 => Color::Green,
        165..=199 => Color::Cyan,
        200..=259 => Color::Blue,
        260..=334 => Color::Magenta,
        _ => Color::Red,
    }
}

#[cfg(test)]
mod tests {
    use ratatui::layout::Rect;

    use super::*;

    fn caps(vars: &[(&str, &str)]) -> TerminalCaps {
        TerminalCaps::from_env(
            |name| {
                vars.iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| (*value).to_owned())
            },
            false,
        )
    }

    #[test]
    fn colour_depth_follows_the_environment() {
        let utf8 = ("LANG", "en_US.UTF-8");
        let depth = |vars: &[(&str, &str)]| caps(vars).depth;
        assert_eq!(
            depth(&[utf8, ("TERM", "xterm-256color")]),
            ColorDepth::Indexed
        );
        assert_eq!(depth(&[utf8, ("TERM", "xterm-kitty")]), ColorDepth::Indexed);
        for value in ["truecolor", "24bit"] {
            assert_eq!(depth(&[utf8, ("COLORTERM", value)]), ColorDepth::TrueColor);
        }
        assert_eq!(
            depth(&[utf8, ("TERM", "xterm-direct")]),
            ColorDepth::TrueColor
        );
        assert_eq!(depth(&[utf8, ("TERM", "xterm")]), ColorDepth::Ansi);
        assert_eq!(depth(&[utf8, ("TERM", "linux")]), ColorDepth::Ansi);
        assert_eq!(
            depth(&[("NO_COLOR", "1"), ("COLORTERM", "truecolor")]),
            ColorDepth::Mono
        );
        // An empty NO_COLOR does not count.
        assert_eq!(
            depth(&[("NO_COLOR", ""), ("COLORTERM", "truecolor")]),
            ColorDepth::TrueColor
        );
        assert_eq!(
            TerminalCaps::from_env(|_| None, true),
            TerminalCaps::default()
        );
    }

    #[test]
    fn ascii_is_used_without_utf8_and_on_the_console() {
        assert!(!caps(&[("LANG", "tr_TR.UTF-8")]).ascii);
        assert!(!caps(&[("LC_ALL", "C.utf8")]).ascii);
        assert!(caps(&[]).ascii);
        assert!(caps(&[("LANG", "C")]).ascii);
        assert!(caps(&[("LC_ALL", "C"), ("LANG", "en_US.UTF-8")]).ascii);
        assert!(!caps(&[("LC_CTYPE", "en_US.UTF-8"), ("LANG", "C")]).ascii);
        assert!(caps(&[("LANG", "en_US.UTF-8"), ("TERM", "linux")]).ascii);
    }

    fn painted(caps: TerminalCaps, fg: Color, bg: Color) -> (Color, Color, Modifier) {
        let palette = crate::config::ThemeId::new("breeze").palette();
        let mut buffer = Buffer::empty(Rect::new(0, 0, 1, 1));
        buffer.content[0].fg = fg;
        buffer.content[0].bg = bg;
        caps.adapt(&mut buffer, &palette);
        let cell = &buffer.content[0];
        (cell.fg, cell.bg, cell.modifier)
    }

    #[test]
    fn sixteen_and_no_colour_keep_highlights_and_the_terminal_background() {
        let palette = crate::config::ThemeId::new("breeze").palette();
        let red = Color::Rgb(220, 50, 50);
        for depth in [ColorDepth::Ansi, ColorDepth::Mono] {
            let caps = TerminalCaps {
                depth,
                ascii: false,
            };
            let expected = if depth == ColorDepth::Ansi {
                Color::Red
            } else {
                Color::Reset
            };
            assert_eq!(
                painted(caps, red, palette.bg),
                (expected, Color::Reset, Modifier::empty())
            );
            assert_eq!(
                painted(caps, palette.bg, red),
                (expected, Color::Reset, Modifier::REVERSED)
            );
            assert_eq!(
                painted(caps, palette.text_muted, palette.bg).2,
                Modifier::DIM
            );
        }
    }

    #[test]
    fn colours_map_to_their_nearest_and_hue() {
        assert_eq!(indexed(Color::Rgb(0, 0, 0)), Color::Indexed(16));
        assert_eq!(indexed(Color::Rgb(255, 255, 255)), Color::Indexed(231));
        assert_eq!(indexed(Color::Rgb(128, 128, 128)), Color::Indexed(244));
        assert_eq!(indexed(Color::Rgb(255, 0, 0)), Color::Indexed(196));
        assert_eq!(indexed(Color::Rgb(95, 135, 175)), Color::Indexed(67));
        for (rgb, expected) in [
            ((220, 50, 50), Color::Red),
            ((230, 180, 30), Color::Yellow),
            ((40, 180, 90), Color::Green),
            ((30, 190, 190), Color::Cyan),
            ((60, 100, 220), Color::Blue),
            ((190, 80, 200), Color::Magenta),
            ((200, 200, 205), Color::Reset),
        ] {
            assert_eq!(ansi(Color::Rgb(rgb.0, rgb.1, rgb.2)), expected, "{rgb:?}");
        }
    }

    #[test]
    fn every_glyph_has_a_one_cell_ascii_form() {
        for (glyph, expected) in [("─", '-'), ("│", '|'), ("╭", '+'), ("❯", '>'), ("İ", 'I')]
        {
            assert_eq!(ascii_symbol(glyph), expected, "{glyph}");
        }
        for code in 0x2500..0x2900 {
            let text = char::from_u32(code).unwrap().to_string();
            assert!(ascii_symbol(&text).is_ascii(), "{text}");
        }
    }
}
