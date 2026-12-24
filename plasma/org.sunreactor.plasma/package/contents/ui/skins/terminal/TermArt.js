.pragma library

/*
 * Pictures for the weather panel, as { rows, roles } for TermPicture: bigText()
 * and smallText() draw the temperature in block numerals (0-9 . , - ° C F),
 * role o; sparkline() draws the forecast's temperatures.
 * Only glyphs JetBrains Mono covers are used, so no run falls back to another
 * font and every cell keeps the grid's advance.
 */

/*! 5-row numerals on full cells: "█" is ink, " " is paper. */
const DIGITS = {
    "0": ["███", "█ █", "█ █", "█ █", "███"],
    "1": ["██ ", " █ ", " █ ", " █ ", "███"],
    "2": ["███", "  █", "███", "█  ", "███"],
    "3": ["███", "  █", "███", "  █", "███"],
    "4": ["█ █", "█ █", "███", "  █", "  █"],
    "5": ["███", "█  ", "███", "  █", "███"],
    "6": ["███", "█  ", "███", "█ █", "███"],
    "7": ["███", "  █", "  █", "  █", "  █"],
    "8": ["███", "█ █", "███", "█ █", "███"],
    "9": ["███", "█ █", "███", "  █", "███"],
    ".": [" ", " ", " ", " ", "█"],
    ",": ["  ", "  ", "  ", " █", "█ "],
    "-": ["  ", "  ", "██", "  ", "  "],
    "°": ["▄▄", "▀▀", "  ", "  ", "  "],
    "C": ["███", "█  ", "█  ", "█  ", "███"],
    "F": ["███", "█  ", "███", "█  ", "█  "],
};

/*! 3-row numerals, for a row too narrow for the 5-row set (the same glyphs,
    so no fallback font): "█" is ink, " " is paper, glyphs touch. */
const SMALL_DIGITS = {
    "0": ["█▀█", "█ █", "█▄█"],
    "1": [" ▄ ", " █ ", "▄█▄"],
    "2": ["▀▀█", "█▀▀", "█▄▄"],
    "3": ["▀▀█", " ▀█", "▄▄█"],
    "4": ["█ █", "▀▀█", "  █"],
    "5": ["█▀▀", "▀▀█", "▄▄█"],
    "6": ["█▀▀", "█▀█", "█▄█"],
    "7": ["▀▀█", "  █", "  █"],
    "8": ["█▀█", "█▀█", "█▄█"],
    "9": ["█▀█", "▀▀█", "▄▄█"],
    ".": [" ", " ", "▄"],
    ",": [" ", " ", "▟"],
    "-": ["  ", "██", "  "],
    "°": ["°", " ", " "],
    "C": ["█▀▀", "█  ", "█▄▄"],
    "F": ["█▀▀", "█▀▀", "█  "],
};

/*! The characters of a number as `glyphs` has them, or [] when one has no
    glyph: a number is drawn whole or not at all ("13,6" is never "136").
    A locale may write its own minus, and marks the direction of the text. */
function drawable(text, glyphs) {
    const chars = Array.from(String(text).replace(/[\u2066-\u2069\u200e\u200f\u061c]/g, "").replace(/\u2212/g, "-"));
    return chars.every(ch => glyphs[ch] !== undefined) ? chars : [];
}

/*! 3-row numerals of a string, glyphs side by side with no gap: { rows, roles },
    empty when the string cannot be drawn. */
function smallText(text) {
    const rows = ["", "", ""];
    const roles = ["", "", ""];
    for (const ch of drawable(text, SMALL_DIGITS)) {
        const glyph = SMALL_DIGITS[ch];
        const width = Math.max(...glyph.map(row => Array.from(row).length));
        for (let r = 0; r < 3; ++r) {
            const row = (glyph[r] !== undefined ? glyph[r] : "").padEnd(width, " ");
            rows[r] += row;
            roles[r] += Array.from(row).map(c => c === " " ? " " : "o").join("");
        }
    }
    return { rows: rows, roles: roles };
}

/*! Rows of one numeral string, one glyph gap between glyphs; empty when it cannot be drawn. */
function bigText(text) {
    const rows = ["", "", "", "", ""];
    const roles = ["", "", "", "", ""];
    const chars = drawable(text, DIGITS);
    chars.forEach((ch, i) => {
        const glyph = DIGITS[ch];
        const width = Math.max(...glyph.map(row => Array.from(row).length));
        for (let r = 0; r < 5; ++r) {
            rows[r] += Array.from(glyph[r].padEnd(width, " ")).join("");
            roles[r] += Array.from(glyph[r].padEnd(width, " ")).map(c => c === " " ? " " : "o").join("");
        }
        if (i < chars.length - 1) {
            for (let r = 0; r < 5; ++r) {
                rows[r] += " ";
                roles[r] += " ";
            }
        }
    });
    return { rows: rows, roles: roles };
}

/*! Sparkline levels for `count` cells, interpolated between the samples,
    each sample at the centre of its share of the strip. Returns a string of
    ▁..█ (or ▄ when every sample is equal). */
function sparkline(values, count, centres) {
    if (values.length === 0 || count <= 0) {
        return "";
    }
    const lo = Math.min(...values);
    const hi = Math.max(...values);
    const blocks = "▁▂▃▄▅▆▇█";
    let out = "";
    for (let x = 0; x < count; ++x) {
        let v;
        if (values.length === 1 || x <= centres[0]) {
            v = values[0];
        } else if (x >= centres[centres.length - 1]) {
            v = values[values.length - 1];
        } else {
            let j = 0;
            while (j < centres.length - 2 && x > centres[j + 1]) {
                ++j;
            }
            const span = Math.max(1, centres[j + 1] - centres[j]);
            const f = (x - centres[j]) / span;
            v = values[j] + (values[j + 1] - values[j]) * f;
        }
        const level = hi > lo ? Math.round((v - lo) / (hi - lo) * 7) : 3;
        out += blocks[Math.max(0, Math.min(7, level))];
    }
    return out;
}
