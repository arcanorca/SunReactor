//! Fonts and lines of text: shaping, direction, fallback, eliding, wrapping.
//! Fonts are read when a character first needs them and go with the panel.

use std::collections::HashMap;

use harfrust::{Direction, ShapeOptions, ShaperData, UnicodeBuffer};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, MetadataProvider};
use tiny_skia::{Path, PathBuilder};
use unicode_bidi::BidiInfo;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    pub face: u16,
    pub id: u32,
    pub x: f32,
    pub y: f32,
}

/// One line, its glyphs placed from the left end of its baseline.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Line {
    pub glyphs: Vec<Placed>,
    pub width: f32,
    pub size: f32,
}

/// Which family a line is set in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Family {
    /// The pixel themes' fallback for what their own glyphs do not cover.
    Pixel,
    /// The system's interface font.
    Ui,
    UiStrong,
    /// For commands.
    Mono,
}

enum Data {
    Embedded(&'static [u8]),
    Mapped(memmap2::Mmap),
}

impl std::ops::Deref for Data {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match self {
            Data::Embedded(data) => data,
            Data::Mapped(map) => map,
        }
    }
}

struct Face {
    data: Data,
    index: u32,
    upem: f32,
    shaper: ShaperData,
}

impl Face {
    fn read(data: Data, index: u32) -> Option<Self> {
        let font = FontRef::from_index(&data, index).ok()?;
        let upem = f32::from(
            font.metrics(Size::unscaled(), LocationRef::default())
                .units_per_em,
        );
        let shaper = ShaperData::new(&harfrust::FontRef::from_index(&data, index).ok()?);
        Some(Self {
            upem,
            shaper,
            data,
            index,
        })
    }

    fn font(&self) -> Option<FontRef<'_>> {
        FontRef::from_index(&self.data, self.index).ok()
    }

    fn covers(&self, c: char) -> bool {
        self.font().is_some_and(|f| f.charmap().map(c).is_some())
    }
}

/// Where the system keeps the fonts that are found by name, best first. The
/// CJK ones depend on the language.
fn system_files(family: Family, language: &str) -> Vec<(&'static str, u32)> {
    if cfg!(windows) {
        let first = match family {
            Family::UiStrong => "seguisb.ttf",
            Family::Mono => "consola.ttf",
            _ => "segoeui.ttf",
        };
        let mut cjk = [
            ("msyh.ttc", 0),
            ("msjh.ttc", 0),
            ("YuGothM.ttc", 0),
            ("malgun.ttf", 0),
        ];
        match language {
            "ja" => cjk.swap(0, 2),
            "zh_TW" => cjk.swap(0, 1),
            "ko" => cjk.swap(0, 3),
            _ => {}
        }
        let mut all = vec![(first, 0)];
        all.extend([("Nirmala.ttc", 0), ("Nirmala.ttf", 0), ("LeelawUI.ttf", 0)]);
        all.extend(cjk);
        return all;
    }
    // Elsewhere the panel only runs in tests and comparisons, beside the widget.
    let cjk = match language {
        "zh_TW" => 3,
        "ko" => 1,
        "ja" => 0,
        _ => 2,
    };
    let first = match family {
        Family::UiStrong => "noto/NotoSans-Bold.ttf",
        Family::Mono => "noto/NotoSansMono-Regular.ttf",
        _ => "noto/NotoSans-Regular.ttf",
    };
    vec![
        (first, 0),
        ("noto/NotoSansArabic-Regular.ttf", 0),
        ("noto/NotoSansHebrew-Regular.ttf", 0),
        ("noto/NotoSansDevanagari-Regular.ttf", 0),
        ("noto/NotoSansThai-Regular.ttf", 0),
        // Arrows, which the interface font lacks; before the large CJK file.
        ("noto/NotoSansMath-Regular.ttf", 0),
        ("noto-cjk/NotoSansCJK-Regular.ttc", cjk),
    ]
}

/// Maps the file, so that only the glyphs in use take memory: the CJK fonts
/// are tens of megabytes.
fn system_font(name: &str) -> Option<memmap2::Mmap> {
    let dir = if cfg!(windows) {
        let root = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
        std::path::PathBuf::from(root).join("Fonts")
    } else {
        "/usr/share/fonts".into()
    };
    let file = std::fs::File::open(dir.join(name)).ok()?;
    // SAFETY: the system's fonts are replaced, not rewritten, while in use.
    unsafe { memmap2::Mmap::map(&file) }.ok()
}

macro_rules! embedded {
    ($name:literal) => {
        include_bytes!(concat!(
            "../../../plasma/org.sunreactor.plasma/package/contents/fonts/",
            $name
        ))
        .as_slice()
    };
}

/// The pixel fonts for scripts the pixel themes' own glyphs lack, in the
/// order the widget tries them for the language.
fn pixel_fonts(language: &str) -> [&'static [u8]; PIXEL_FONTS] {
    let mut cjk = [
        embedded!("pixel-zh-cn.ttf"),
        embedded!("pixel-zh-tw.ttf"),
        embedded!("pixel-ja.ttf"),
    ];
    match language {
        "ja" => cjk.rotate_right(1),
        "zh_TW" => cjk.swap(0, 1),
        _ => {}
    }
    [cjk[0], cjk[1], cjk[2], embedded!("pixel-ko-vi.ttf")]
}

const PIXEL_FONTS: usize = 4;

/// Where a face comes from.
enum Source {
    Embedded(&'static [u8]),
    System(&'static str, u32),
}

/// The fonts of a family, best first. The pixel themes go on to the system's
/// for scripts their own fonts lack. Every family ends in an embedded font, so
/// that text is drawn even where no wanted font is installed.
fn sources(family: Family, language: &str) -> Vec<Source> {
    let system = if family == Family::Pixel {
        Family::Ui
    } else {
        family
    };
    let system = system_files(system, language)
        .into_iter()
        .map(|(name, index)| Source::System(name, index));
    let last = Source::Embedded(embedded!("PressStart2P.ttf"));
    let pixel = pixel_fonts(language).map(Source::Embedded);
    if family == Family::Pixel {
        pixel.into_iter().chain(system).chain([last]).collect()
    } else {
        system.chain(pixel).chain([last]).collect()
    }
}

#[derive(Default)]
pub struct Fonts {
    language: String,
    faces: Vec<Face>,
    /// The faces of a family in fallback order, as far as they have been read,
    /// and how many of its sources have been tried.
    chains: HashMap<Family, (Vec<u16>, usize)>,
    outlines: HashMap<(u16, u32, u32), Option<Path>>,
}

impl std::fmt::Debug for Fonts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Fonts({} faces)", self.faces.len())
    }
}

struct Pen(PathBuilder);

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, -y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, -y);
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.0.quad_to(cx, -cy, x, -y);
    }
    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        self.0.cubic_to(ax, -ay, bx, -by, x, -y);
    }
    fn close(&mut self) {
        self.0.close();
    }
}

impl Fonts {
    pub fn new(language: &str) -> Self {
        Self {
            language: language.to_owned(),
            ..Self::default()
        }
    }

    /// Reads the next source of the family, if one is left.
    fn extend(&mut self, family: Family) -> bool {
        let tried = self.chains.entry(family).or_default().1;
        let face = match sources(family, &self.language).get(tried) {
            None => return false,
            Some(&Source::Embedded(data)) => Face::read(Data::Embedded(data), 0),
            Some(&Source::System(name, index)) => {
                system_font(name).and_then(|data| Face::read(Data::Mapped(data), index))
            }
        };
        let chain = self.chains.entry(family).or_default();
        chain.1 += 1;
        if let Some(face) = face {
            chain.0.push(self.faces.len() as u16);
            self.faces.push(face);
        }
        true
    }

    /// The pixel font that has all of `text`: the widget does not mix them
    /// within a label.
    fn pixel_face(&mut self, text: &str) -> Option<u16> {
        while self.chains.entry(Family::Pixel).or_default().1 < PIXEL_FONTS {
            self.extend(Family::Pixel);
        }
        let wanted = |c: char| {
            !c.is_whitespace()
                && !c.is_control()
                && !matches!(c, '\u{200e}' | '\u{200f}' | '\u{2066}'..='\u{2069}')
        };
        self.chains[&Family::Pixel]
            .0
            .iter()
            .copied()
            .take(PIXEL_FONTS)
            .find(|&face| {
                let face = &self.faces[usize::from(face)];
                text.chars().filter(|&c| wanted(c)).all(|c| face.covers(c))
            })
    }

    /// The first face of the family that draws `c`, else its first one.
    fn face_for(&mut self, family: Family, c: char) -> Option<u16> {
        // Past the pixel fonts: a label they cannot set whole is the system's.
        let mut at = if family == Family::Pixel {
            PIXEL_FONTS
        } else {
            0
        };
        loop {
            let next = self
                .chains
                .get(&family)
                .and_then(|chain| chain.0.get(at).copied());
            match next {
                Some(face) if self.faces[usize::from(face)].covers(c) => return Some(face),
                Some(_) => at += 1,
                None if self.extend(family) => {}
                None => return self.chains.get(&family).and_then(|c| c.0.first().copied()),
            }
        }
    }

    /// `text` in visual order, at `size` device pixels per em.
    pub fn shape(&mut self, family: Family, size: f32, text: &str) -> Line {
        let mut line = Line {
            size,
            ..Line::default()
        };
        let whole = (family == Family::Pixel)
            .then(|| self.pixel_face(text))
            .flatten();
        let bidi = BidiInfo::new(text, None);
        for paragraph in &bidi.paragraphs {
            let (levels, runs) = bidi.visual_runs(paragraph, paragraph.range.clone());
            for run in runs {
                let rtl = levels[run.start].is_rtl();
                let mut parts: Vec<(u16, std::ops::Range<usize>)> = Vec::new();
                for (at, c) in text[run.clone()].char_indices() {
                    let at = run.start + at;
                    // Spaces and marks stay with the face before them.
                    let face = match parts.last() {
                        _ if whole.is_some() => whole,
                        Some(last) if c.is_whitespace() || c.is_control() => Some(last.0),
                        _ => self.face_for(family, c),
                    };
                    let Some(face) = face else {
                        continue;
                    };
                    match parts.last_mut() {
                        Some(last) if last.0 == face => last.1.end = at + c.len_utf8(),
                        _ => parts.push((face, at..at + c.len_utf8())),
                    }
                }
                if rtl {
                    parts.reverse();
                }
                for (face, range) in parts {
                    self.run(&mut line, face, &text[range], rtl);
                }
            }
        }
        line
    }

    fn run(&mut self, line: &mut Line, index: u16, text: &str, rtl: bool) {
        let face = &self.faces[usize::from(index)];
        let Ok(font) = harfrust::FontRef::from_index(&face.data, face.index) else {
            return;
        };
        let shaper = face.shaper.shaper(&font).build();
        let mut buffer = UnicodeBuffer::new();
        buffer.push_str(text);
        buffer.set_direction(if rtl {
            Direction::RightToLeft
        } else {
            Direction::LeftToRight
        });
        buffer.guess_segment_properties();
        let shaped = shaper.shape(buffer, ShapeOptions::default());
        let unit = line.size / face.upem;
        for (info, position) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
            // Whole pixels, as the widget's hinted native text advances.
            line.glyphs.push(Placed {
                face: index,
                id: info.glyph_id,
                x: line.width + position.x_offset as f32 * unit,
                y: -(position.y_offset as f32) * unit,
            });
            line.width += (position.x_advance as f32 * unit).round();
        }
    }

    /// The line, shortened with an ellipsis until it fits.
    pub fn elided(&mut self, family: Family, size: f32, text: &str, most: f32) -> Line {
        let line = self.shape(family, size, text);
        if line.width <= most {
            return line;
        }
        let mut cut: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
        while let Some(at) = cut.pop() {
            let shorter = format!("{}…", text[..at].trim_end());
            let line = self.shape(family, size, &shorter);
            if line.width <= most || at == 0 {
                return line;
            }
        }
        line
    }

    pub fn outline(&mut self, face: u16, glyph: u32, size: f32) -> Option<&Path> {
        let faces = &self.faces;
        self.outlines
            .entry((face, glyph, size.to_bits()))
            .or_insert_with(|| {
                let font = faces.get(usize::from(face))?.font()?;
                let outline = font.outline_glyphs().get(skrifa::GlyphId::new(glyph))?;
                let mut pen = Pen(PathBuilder::new());
                outline
                    .draw(
                        DrawSettings::unhinted(Size::new(size), LocationRef::default()),
                        &mut pen,
                    )
                    .ok()?;
                pen.0.finish()
            })
            .as_ref()
    }
}

/// Greedy lines no wider than `room` by `width`, at most `most` of them; the
/// last one keeps the rest (the caller elides it). Scripts written without
/// spaces break between any two characters.
pub fn wrap(text: &str, room: f32, most: usize, width: &mut dyn FnMut(&str) -> f32) -> Vec<String> {
    let unspaced = |c: char| matches!(c, '\u{2e80}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ff60}');
    let mut pieces: Vec<(bool, String)> = Vec::new();
    for (i, word) in text.split(' ').filter(|w| !w.is_empty()).enumerate() {
        let mut piece = String::new();
        let mut spaced = i > 0;
        for c in word.chars() {
            // A zero width space is a place to break that shows nothing.
            if c == '\u{200b}' {
                pieces.push((spaced, std::mem::take(&mut piece)));
                spaced = false;
                continue;
            }
            if unspaced(c) && !piece.is_empty() {
                pieces.push((spaced, std::mem::take(&mut piece)));
                spaced = false;
            }
            piece.push(c);
            if unspaced(c) {
                pieces.push((spaced, std::mem::take(&mut piece)));
                spaced = false;
            }
        }
        if !piece.is_empty() {
            pieces.push((spaced, piece));
        }
    }

    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    for (spaced, piece) in pieces {
        let joiner = if spaced && !current.is_empty() {
            " "
        } else {
            ""
        };
        let longer = format!("{current}{joiner}{piece}");
        if width(&longer) <= room || lines.len() + 1 >= most.max(1) {
            current = longer;
            continue;
        }
        if !current.is_empty() {
            lines.push(std::mem::take(&mut current));
        }
        // A word wider than the line is cut where it must be.
        let mut rest = piece;
        while width(&rest) > room && lines.len() + 1 < most {
            let mut end = rest.len();
            while end > 0 && (!rest.is_char_boundary(end) || width(&rest[..end]) > room) {
                end -= 1;
            }
            if end == 0 {
                break;
            }
            lines.push(rest[..end].to_owned());
            rest = rest[end..].to_owned();
        }
        current = rest;
    }
    if !current.is_empty() || lines.is_empty() {
        lines.push(current);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(text: &str) -> f32 {
        text.chars().count() as f32
    }

    #[test]
    fn wraps_words_and_cuts_what_is_too_long() {
        assert_eq!(
            wrap("one two three", 7.0, 3, &mut count),
            ["one two", "three"]
        );
        assert_eq!(wrap("abcdefgh", 3.0, 3, &mut count), ["abc", "def", "gh"]);
        assert_eq!(
            wrap("one two three", 3.0, 2, &mut count),
            ["one", "two three"]
        );
        assert_eq!(
            wrap("日本語です", 2.0, 3, &mut count),
            ["日本", "語で", "す"]
        );
    }

    #[test]
    fn right_to_left_is_laid_out_from_the_left_end() {
        let mut fonts = Fonts::new("he");
        let line = fonts.shape(Family::Pixel, 8.0, "ab");
        assert_eq!(line.glyphs.len(), 2);
        assert!(line.glyphs[0].x < line.glyphs[1].x);
    }
}
