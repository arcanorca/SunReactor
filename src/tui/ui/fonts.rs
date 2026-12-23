//! Small display fonts shared by the automation and weather workspaces.

/// Three-row rounded glyphs for large numbers: digits and a minus sign.
const ROUNDED_DIGITS: [[&str; 3]; 10] = [
    ["╭─╮", "│ │", "╰─╯"],
    ["╶╮ ", " │ ", "╶┴╴"],
    ["╭─╮", "╭─╯", "╰─╴"],
    ["╶─╮", " ─┤", "╶─╯"],
    ["╷ ╷", "╰─┤", "  ╵"],
    ["╭─╴", "╰─╮", "╶─╯"],
    ["╭─╴", "├─╮", "╰─╯"],
    ["╶─╮", "  │", "  ╵"],
    ["╭─╮", "├─┤", "╰─╯"],
    ["╭─╮", "╰─┤", "╶─╯"],
];

/// Renders `text` in the three-row rounded number font, with one cell between
/// glyphs. Characters other than digits and `-` are skipped.
pub(crate) fn rounded_number_rows(text: &str) -> [String; 3] {
    let mut rows: [String; 3] = Default::default();
    let glyphs = text.chars().filter_map(|character| match character {
        '-' => Some(["   ", "╶─╴", "   "]),
        digit => digit
            .to_digit(10)
            .map(|digit| ROUNDED_DIGITS[digit as usize]),
    });
    for (index, glyph) in glyphs.enumerate() {
        for (row, line) in rows.iter_mut().enumerate() {
            if index > 0 {
                line.push(' ');
            }
            line.push_str(glyph[row]);
        }
    }
    rows
}

/// Three-row pixel art block glyphs for weather temperature displays.
const WEATHER_PIXEL_DIGITS: [[&str; 3]; 10] = [
    ["▄▀▀▄", "█  █", " ▀▀ "], // 0
    [" ▄█ ", "  █ ", " ▀▀▀"], // 1
    ["█▀▀▄", " ▄▀ ", "▀▀▀▀"], // 2
    ["▀▀▀█", " ▀▀█", " ▀▀ "], // 3
    ["█  █", "▀▀▀█", "   ▀"], // 4
    ["█▀▀▀", "▀▀▀▄", " ▀▀ "], // 5
    ["▄▀▀▀", "█▀▀▄", " ▀▀ "], // 6
    ["▀▀▀█", "  █ ", "  ▀ "], // 7
    ["▄▀▀▄", "█▀▀█", " ▀▀ "], // 8
    ["▄▀▀▄", " ▀▀█", " ▀▀ "], // 9
];

/// Renders `text` in the three-row weather pixel block font, with one cell between
/// glyphs. Characters other than digits and `-` are skipped.
pub(crate) fn weather_pixel_font_rows(text: &str) -> [String; 3] {
    let mut rows: [String; 3] = Default::default();
    let glyphs = text.chars().filter_map(|character| match character {
        '-' => Some(["    ", "▀▀▀▀", "    "]),
        digit => digit
            .to_digit(10)
            .map(|digit| WEATHER_PIXEL_DIGITS[digit as usize]),
    });
    for (index, glyph) in glyphs.enumerate() {
        for (row, line) in rows.iter_mut().enumerate() {
            if index > 0 {
                line.push(' ');
            }
            line.push_str(glyph[row]);
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::{rounded_number_rows, weather_pixel_font_rows};

    #[test]
    fn rounded_number_font_skips_unsupported_characters() {
        assert_eq!(
            rounded_number_rows("1x-"),
            ["╶╮     ", " │  ╶─╴", "╶┴╴    "]
        );
    }

    #[test]
    fn weather_pixel_font_skips_unsupported_characters() {
        assert_eq!(
            weather_pixel_font_rows("1x-"),
            [" ▄█      ", "  █  ▀▀▀▀", " ▀▀▀     "]
        );
    }

    #[test]
    fn weather_pixel_font_preserves_digit_geometry() {
        let single = weather_pixel_font_rows("7");
        assert_eq!(single, ["▀▀▀█", "  █ ", "  ▀ "]);
        let pair = weather_pixel_font_rows("23");
        assert!(pair.iter().all(|row| row.chars().count() == 9));
        let negative = weather_pixel_font_rows("-4");
        assert_eq!(negative[1], "▀▀▀▀ ▀▀▀█");
    }
}
