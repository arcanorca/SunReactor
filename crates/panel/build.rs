//! Turns the widget's own tables into the panel's: the tile face of
//! `plugin/glyphtables.cpp`, the weather sprites and the `po/` catalogs. The
//! widget stays the one source; nothing is retyped.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::{env, fs};

use unicode_normalization::UnicodeNormalization;

const MAX_ROWS: usize = 12;

#[derive(Clone, Default)]
struct Glyph {
    width: usize,
    rows: usize,
    bits: [u16; MAX_ROWS],
    mark: [u16; 2],
}

fn main() {
    let widget = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plasma/org.sunreactor.plasma");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    glyphs(&widget, &out);
    sprites(&widget, &out);
    catalogs(&widget, &out);
}

fn read(path: &Path) -> String {
    println!("cargo:rerun-if-changed={}", path.display());
    fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// `{U'x', "..#.|.#.."},` rows of one `GlyphSource` array.
fn face(source: &str, name: &str) -> BTreeMap<char, Glyph> {
    let start = source
        .find(&format!("GlyphSource {name}[] = {{"))
        .unwrap_or_else(|| panic!("no {name} table"));
    let body = &source[start..];
    let body = &body[..body.find("\n};").expect("table ends")];
    let mut face = BTreeMap::new();
    for line in body.lines() {
        let Some(rest) = line.trim().strip_prefix('{') else {
            continue;
        };
        // `U'x'` or a code point written out, `0x25B6`.
        let (code, rest) = rest.split_once(", \"").expect("glyph line");
        let code = match code.strip_prefix("0x") {
            Some(hex) => char::from_u32(u32::from_str_radix(hex, 16).expect("hex")),
            None => code
                .strip_prefix("U'")
                .and_then(|c| c.strip_suffix('\''))
                .and_then(|c| c.strip_prefix('\\').unwrap_or(c).chars().next()),
        }
        .expect("glyph code");
        let art = rest.split_once('"').expect("art ends").0;
        let mut glyph = Glyph::default();
        for (y, row) in art.split('|').take(MAX_ROWS).enumerate() {
            let width = row.len();
            glyph.width = glyph.width.max(width);
            for (x, cell) in row.bytes().enumerate() {
                if cell == b'#' {
                    glyph.bits[y] |= 1 << (width - 1 - x);
                }
            }
            glyph.rows = y + 1;
        }
        face.insert(code, glyph);
    }
    if let Some(space) = face.get(&' ').cloned() {
        face.insert('\u{a0}', space);
    }
    face
}

/// The composition of `withAccents` in the same file.
fn with_accents(face: &mut BTreeMap<char, Glyph>, cap_rows: usize, x_top: usize) {
    const MARKS: [(char, &str, &str); 11] = [
        ('\u{300}', ".#..", "..#."),
        ('\u{301}', "..#.", ".#.."),
        ('\u{302}', ".##.", "#..#"),
        ('\u{303}', ".#.#", "#.#."),
        ('\u{308}', "#..#", "...."),
        ('\u{30a}', ".##.", ".##."),
        ('\u{30c}', "#..#", ".##."),
        ('\u{306}', "#..#", ".##."),
        ('\u{307}', ".##.", "...."),
        ('\u{327}', "..#.", ".##."),
        ('\u{328}', ".#..", ".##."),
    ];
    for code in 0xc0..=0x17e_u32 {
        let Some(c) = char::from_u32(code) else {
            continue;
        };
        let parts: Vec<char> = std::iter::once(c).nfd().collect();
        if parts.len() != 2 || face.contains_key(&c) {
            continue;
        }
        let base = if parts[0] == 'i' { '\u{131}' } else { parts[0] };
        let (Some(mut g), Some(mark)) = (
            face.get(&base).cloned(),
            MARKS.iter().find(|m| m.0 == parts[1]),
        ) else {
            continue;
        };
        let ink = g.bits.iter().fold(0_u16, |all, b| all | b);
        let lit = |column: usize| ink & (1 << (g.width - 1 - column)) != 0;
        let left = (0..g.width).take_while(|&x| !lit(x)).count();
        let right = g.width - (left..g.width).rev().take_while(|&x| !lit(x)).count();
        let narrow = right - left == 3;
        let shift = left + (right - left).saturating_sub(4) / 2;
        let width = g.width;
        let row = |art: &str| {
            let mut bits = 0_u16;
            for (x, cell) in art.bytes().enumerate() {
                let column = shift + if narrow { x - x / 2 } else { x };
                if cell == b'#' && column < width {
                    bits |= 1 << (width - 1 - column);
                }
            }
            bits
        };
        if mark.0 == '\u{327}' || mark.0 == '\u{328}' {
            g.bits[cap_rows] |= row(mark.2);
            g.rows = g.rows.max(cap_rows + 1);
        } else if parts[0].is_uppercase() {
            g.mark = [row(mark.1), row(mark.2)];
        } else {
            let top = x_top.saturating_sub(2);
            g.bits[top] = row(mark.1);
            g.bits[top + 1] = row(mark.2);
        }
        face.insert(c, g);
    }
}

fn glyphs(widget: &Path, out: &Path) {
    let source = read(&widget.join("plugin/glyphtables.cpp"));
    let mut tile = face(&source, "kTile");
    with_accents(&mut tile, 7, 2);
    let mut code = String::from("pub static TILE: &[(char, Glyph)] = &[\n");
    for (c, g) in &tile {
        let _ = writeln!(
            code,
            "({c:?}, Glyph {{ width: {}, rows: {}, bits: {:?}, mark: {:?} }}),",
            g.width, g.rows, g.bits, g.mark
        );
    }
    code.push_str("];\n");
    fs::write(out.join("glyphs.rs"), code).expect("write glyphs");
}

/// The indexed atlases as one palette index per pixel.
fn sprites(widget: &Path, out: &Path) {
    let path = widget.join("package/contents/icons/pixel/weather16.png");
    println!("cargo:rerun-if-changed={}", path.display());
    let file = fs::File::open(&path).expect("weather16.png");
    let mut reader = png::Decoder::new(std::io::BufReader::new(file))
        .read_info()
        .expect("png header");
    let mut buffer = vec![0; reader.output_buffer_size().expect("png size")];
    let info = reader.next_frame(&mut buffer).expect("png frame");
    assert_eq!(info.color_type, png::ColorType::Indexed, "indexed atlas");
    let depth = info.bit_depth as usize;
    let (width, height) = (info.width as usize, info.height as usize);
    let mut indices = Vec::with_capacity(width * height);
    for y in 0..height {
        let row = &buffer[y * info.line_size..];
        for x in 0..width {
            let byte = row[x * depth / 8];
            let shift = 8 - depth - (x * depth) % 8;
            indices.push(if depth == 8 {
                byte
            } else {
                (byte >> shift) & ((1 << depth) - 1)
            });
        }
    }
    fs::write(out.join("weather16.bin"), indices).expect("write atlas");
    fs::write(
        out.join("sprites.rs"),
        format!("pub const WEATHER_ATLAS_WIDTH: usize = {width};\n"),
    )
    .expect("write sprites");
}

/// Every string literal of the panel's sources: what it can ever ask for.
fn literals(dir: &Path, into: &mut BTreeSet<String>) {
    println!("cargo:rerun-if-changed={}", dir.display());
    for entry in fs::read_dir(dir).expect("src").flatten() {
        let path = entry.path();
        if path.is_dir() {
            literals(&path, into);
            continue;
        }
        let source = read(&path);
        let mut chars = source.chars();
        while let Some(c) = chars.next() {
            if c != '"' {
                continue;
            }
            let mut text = String::new();
            while let Some(c) = chars.next() {
                match c {
                    '"' => break,
                    '\\' => match chars.next() {
                        Some('n') => text.push('\n'),
                        // A backslash at the end of a line continues it.
                        Some('\n') => {
                            let rest = chars.as_str().trim_start();
                            chars = rest.chars();
                        }
                        Some(other) => text.push(other),
                        None => break,
                    },
                    other => text.push(other),
                }
            }
            into.insert(text);
        }
    }
}

fn quoted(line: &str) -> String {
    let inner = &line[line.find('"').map_or(0, |i| i + 1)..line.rfind('"').unwrap_or(0)];
    let mut text = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            text.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => text.push('\n'),
            Some('t') => text.push('\t'),
            Some(other) => text.push(other),
            None => {}
        }
    }
    text
}

/// `(context, msgid, msgstr)` of a catalog; plurals and fuzzy entries are left out.
fn entries(po: &str) -> Vec<(String, String, String)> {
    let mut list = Vec::new();
    for block in po.split("\n\n") {
        let mut fields = [String::new(), String::new(), String::new()];
        let mut at = None;
        let mut skip = false;
        for line in block.lines() {
            if line.starts_with("#,") && line.contains("fuzzy") || line.starts_with("msgid_plural")
            {
                skip = true;
            }
            at = if line.starts_with("msgctxt ") {
                Some(0)
            } else if line.starts_with("msgid ") {
                Some(1)
            } else if line.starts_with("msgstr ") {
                Some(2)
            } else if line.starts_with('"') {
                at
            } else {
                None
            };
            if let Some(i) = at {
                fields[i].push_str(&quoted(line));
            }
        }
        let [context, id, text] = fields;
        if !skip && !id.is_empty() && !text.is_empty() {
            list.push((context, id, text));
        }
    }
    list
}

fn catalogs(widget: &Path, out: &Path) {
    let mut wanted = BTreeSet::new();
    literals(Path::new("src"), &mut wanted);
    let po = widget.join("po");
    println!("cargo:rerun-if-changed={}", po.display());
    let mut languages: Vec<PathBuf> = fs::read_dir(&po)
        .expect("po")
        .flatten()
        .map(|e| e.path())
        .collect();
    languages.sort();
    let mut code = String::from("pub static CATALOGS: &[(&str, &[(&str, &str)])] = &[\n");
    for dir in languages.iter().filter(|d| d.is_dir()) {
        let language = dir.file_name().and_then(|n| n.to_str()).expect("language");
        let source = read(&dir.join("plasma_applet_org.sunreactor.plasma.po"));
        let table: BTreeMap<String, String> = entries(&source)
            .into_iter()
            .filter(|(_, id, _)| wanted.contains(id))
            .map(|(context, id, text)| (format!("{context}\u{4}{id}"), text))
            .collect();
        let _ = writeln!(code, "({language:?}, &[");
        for (key, text) in table {
            let _ = writeln!(code, "({key:?}, {text:?}),");
        }
        code.push_str("]),\n");
    }
    code.push_str("];\n");
    fs::write(out.join("catalogs.rs"), code).expect("write catalogs");
}
