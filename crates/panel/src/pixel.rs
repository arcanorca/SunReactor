//! Art-pixel drawing: the widget's glyphs, dithers, rectangles and curve, on a
//! grid where one art pixel is `k` device pixels.

use std::collections::HashMap;
use std::sync::LazyLock;

use sunreactor::ipc::DayCurveSample;

use crate::canvas::Color;
use crate::model::value_at;
use crate::scene::Scene;
use crate::text::{wrap, Family};

pub struct Glyph {
    pub width: usize,
    pub rows: usize,
    pub bits: [u16; 12],
    pub mark: [u16; 2],
}

mod tile {
    use super::Glyph;
    include!(concat!(env!("OUT_DIR"), "/glyphs.rs"));
}

include!(concat!(env!("OUT_DIR"), "/sprites.rs"));
static WEATHER_ATLAS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/weather16.bin"));

static GLYPHS: LazyLock<HashMap<char, &'static Glyph>> =
    LazyLock::new(|| tile::TILE.iter().map(|(c, g)| (*c, g)).collect());

/// Text as the pixel themes set it: the built-in face when it has every
/// character, else a pixel font.
pub struct Label {
    text: String,
    pub width: f32,
    builtin: bool,
    pitch: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct Grid {
    /// Device pixels per art pixel.
    pub k: f32,
    /// Where art (0, 0) is, in device pixels.
    pub x: f32,
    pub y: f32,
}

fn advance(c: char) -> f32 {
    GLYPHS.get(&c).map_or(3.0, |g| g.width as f32)
}

fn covered(text: &str) -> bool {
    text.chars().all(|c| GLYPHS.contains_key(&c))
}

impl Grid {
    pub fn at(self, x: f32, y: f32) -> Self {
        Self {
            x: self.x + x * self.k,
            y: self.y + y * self.k,
            ..self
        }
    }

    pub fn fill(self, s: &mut Scene<'_>, x: f32, y: f32, w: f32, h: f32, c: Color) {
        let k = self.k;
        s.fill(self.x + x * k, self.y + y * k, w * k, h * k, c);
    }

    /// A one-pixel outline whose corners are stepped `cut` pixels deep.
    #[allow(clippy::too_many_arguments)]
    pub fn ring(self, s: &mut Scene<'_>, x: f32, y: f32, w: f32, h: f32, c: Color, cut: u8) {
        let k = f32::from(cut);
        self.fill(s, x + k, y, w - 2.0 * k, 1.0, c);
        self.fill(s, x + k, y + h - 1.0, w - 2.0 * k, 1.0, c);
        let side = k.max(1.0);
        self.fill(s, x, y + side, 1.0, h - 2.0 * side, c);
        self.fill(s, x + w - 1.0, y + side, 1.0, h - 2.0 * side, c);
        for i in 1..cut {
            let i = f32::from(i);
            self.fill(s, x + i, y + k - i, 1.0, 1.0, c);
            self.fill(s, x + w - 1.0 - i, y + k - i, 1.0, 1.0, c);
            self.fill(s, x + i, y + h - 1.0 - k + i, 1.0, 1.0, c);
            self.fill(s, x + w - 1.0 - i, y + h - 1.0 - k + i, 1.0, 1.0, c);
        }
    }

    pub fn label(self, s: &mut Scene<'_>, text: &str, pitch: f32) -> Label {
        let text = text.replace(['\u{2009}', '\u{202f}'], " ");
        // The glyphs are drawn left to right one by one, so marks that steer
        // the direction have nothing to do there; a font's text keeps them.
        let plain = text.replace(['\u{200e}', '\u{200f}', '\u{2066}', '\u{2069}'], "");
        let builtin = covered(plain.trim());
        let text = if builtin { plain } else { text };
        let text = text.trim().to_owned();
        let width = if builtin {
            text.chars().map(advance).sum::<f32>() * pitch
        } else {
            (s.width(Family::Pixel, 8.0 * pitch, &text)).ceil()
        };
        Label {
            text,
            width,
            builtin,
            pitch,
        }
    }

    pub fn measure(self, s: &mut Scene<'_>, text: &str) -> f32 {
        self.label(s, text, 1.0).width
    }

    /// The label, shortened with an ellipsis to `most` art pixels.
    pub fn fit(self, s: &mut Scene<'_>, text: &str, pitch: f32, most: f32) -> Label {
        let mut label = self.label(s, text, pitch);
        if label.width <= most {
            return label;
        }
        let mut cut = label.text.clone();
        while cut.pop().is_some() {
            label = self.label(s, &format!("{}…", cut.trim_end()), pitch);
            if label.width <= most {
                break;
            }
        }
        label
    }

    /// At most `lines` lines no wider than `most`.
    pub fn lines(self, s: &mut Scene<'_>, text: &str, most: f32, lines: usize) -> Vec<Label> {
        let broken = wrap(text, most, lines, &mut |t| self.measure(s, t));
        broken.iter().map(|t| self.fit(s, t, 1.0, most)).collect()
    }

    /// Draws a label whose box begins at art (`x`, `y`).
    pub fn draw(self, s: &mut Scene<'_>, label: &Label, x: f32, y: f32, c: Color) {
        let p = label.pitch;
        if !label.builtin {
            // On the baseline of the face's own box.
            let line = s.shape(Family::Pixel, 8.0 * p * self.k, &label.text);
            s.line(
                line,
                self.x + x * self.k,
                self.y + (y + 7.0 * p) * self.k,
                c,
                false,
            );
            return;
        }
        let mut pen = x;
        for ch in label.text.chars() {
            if let Some(glyph) = GLYPHS.get(&ch) {
                self.glyph(s, glyph, pen, y, p, c);
            }
            pen += advance(ch) * p;
        }
    }

    pub fn text(self, s: &mut Scene<'_>, text: &str, x: f32, y: f32, c: Color) -> f32 {
        let label = self.label(s, text, 1.0);
        self.draw(s, &label, x, y, c);
        label.width
    }

    fn glyph(self, s: &mut Scene<'_>, g: &Glyph, x: f32, y: f32, p: f32, c: Color) {
        let marks = g.mark.iter().enumerate().map(|(i, &b)| (i as f32 - 2.0, b));
        let rows = g.bits[..g.rows.max(7)]
            .iter()
            .enumerate()
            .map(|(i, &b)| (i as f32, b));
        for (row, bits) in marks.chain(rows) {
            let lit = |at: usize| at < g.width && bits & (1 << (g.width - 1 - at)) != 0;
            let mut at = 0;
            while at < g.width {
                let start = at;
                while lit(at) {
                    at += 1;
                }
                if at > start {
                    self.fill(
                        s,
                        x + start as f32 * p,
                        y + row * p,
                        (at - start) as f32 * p,
                        p,
                        c,
                    );
                }
                at += 1;
            }
        }
    }

    /// Rows of rows the glyphs of `text` stand above their box.
    pub fn rise(text: &str) -> f32 {
        let marked = text
            .chars()
            .filter_map(|c| GLYPHS.get(&c))
            .any(|g| g.mark != [0, 0]);
        if marked {
            2.0
        } else {
            0.0
        }
    }

    /// Frame `frame` of the weather sprites, 16 by 16, in `colors`.
    pub fn sprite(self, s: &mut Scene<'_>, frame: usize, x: f32, y: f32, colors: &[Color]) {
        let across = WEATHER_ATLAS_WIDTH / 16;
        let (left, top) = (frame % across * 16, frame / across * 16);
        for row in 0..16 {
            let at = (top + row) * WEATHER_ATLAS_WIDTH + left;
            let Some(pixels) = WEATHER_ATLAS.get(at..at + 16) else {
                return;
            };
            self.row(
                s,
                x,
                y + row as f32,
                pixels
                    .iter()
                    .map(|&i| colors.get(usize::from(i)).copied().unwrap_or_default()),
            );
        }
    }

    /// One row of art, runs of a colour in one rectangle.
    pub fn row(self, s: &mut Scene<'_>, x: f32, y: f32, pixels: impl Iterator<Item = Color>) {
        let mut run = (0, 0, Color::CLEAR);
        for (i, c) in pixels.chain(std::iter::once(Color::CLEAR)).enumerate() {
            if c == run.2 && c != Color::CLEAR {
                run.1 += 1;
                continue;
            }
            if run.2 != Color::CLEAR {
                self.fill(s, x + run.0 as f32, y, run.1 as f32, 1.0, run.2);
            }
            run = (i, 1, c);
        }
    }
}

/// The weather sprite of a condition.
pub fn sprite_frame(condition: &str, night: bool) -> usize {
    match condition {
        "clear" => usize::from(night),
        "partly_cloudy" => 2 + usize::from(night),
        "cloudy" => 4,
        "drizzle" => 5,
        "rain" => 6,
        "heavy_rain" => 7,
        "thunderstorm" => 8,
        "snow" => 9,
        "mist" | "atmospheric" => 10,
        "fog" => 11,
        _ => 12,
    }
}

/// The colours of the day curve's marks.
pub struct CurveInks {
    pub paper: Color,
    pub line: Color,
    pub area: Color,
    pub cost: Color,
    pub band: Color,
}

pub struct Curve<'a> {
    pub samples: &'a [DayCurveSample],
    pub overlays: Vec<(&'a [DayCurveSample], Color)>,
    pub t0: f64,
    pub t1: f64,
    pub now: f64,
    pub applied: Option<u8>,
    pub limits: Option<(u8, u8)>,
}

impl Curve<'_> {
    /// `PixelCurve::render`, for the marks the pixel themes of the panel set.
    pub fn draw(&self, s: &mut Scene<'_>, grid: Grid, w: usize, h: usize, inks: &CurveInks) {
        if w <= 1 || h <= 2 || self.t1 <= self.t0 {
            return;
        }
        let mut art = vec![inks.paper; w * h];
        let mut plot = |x: i64, y: i64, c: Color| {
            if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h {
                art[y as usize * w + x as usize] = c;
            }
        };
        let span = self.t1 - self.t0;
        let y_at =
            |pct: f64| ((1.0 - pct.clamp(0.0, 100.0) / 100.0) * (h as f64 - 1.0)).round() as i64;
        let x_at = |t: f64| ((t - self.t0) / span * w as f64).floor() as i64;
        let time = |x: usize| self.t0 + (x as f64 + 0.5) / w as f64 * span;
        if let Some((min, max)) = self.limits {
            for pct in [min, max] {
                let y = y_at(f64::from(pct));
                for x in (0..w).filter(|x| x % 4 < 2) {
                    plot(x as i64, y, inks.band);
                }
            }
        }
        if span > 3600.0 {
            for hour in (3..24).step_by(3) {
                let x = x_at(self.t0 + f64::from(hour) * 3600.0);
                if x > 0 && (x as usize) < w {
                    for i in 0..if hour % 6 == 0 { 2 } else { 1 } {
                        plot(x, h as i64 - 1 - i, inks.line);
                    }
                }
            }
        }
        let column = |samples: &[DayCurveSample], clear: bool| -> Vec<Option<i64>> {
            (0..w)
                .map(|x| value_at(samples, time(x), clear).map(y_at))
                .collect()
        };
        let ys = column(self.samples, false);
        let clear = column(self.samples, true);
        for x in 0..w {
            let Some(y) = ys[x] else { continue };
            let px = x as i64;
            for yy in y + 1..h as i64 {
                if (px + yy) & 1 == 0 {
                    plot(px, yy, inks.area);
                }
            }
            if let Some(top) = clear[x].filter(|&top| top < y) {
                for yy in top..y {
                    if (px + yy).rem_euclid(4) == 0 || yy == top {
                        plot(px, yy, inks.cost);
                    }
                }
            }
        }
        let mut line = |col: &[Option<i64>], c: Color| {
            let mut prev = None;
            for (x, &y) in col.iter().enumerate() {
                if let Some(y) = y {
                    let from = prev.unwrap_or(y);
                    for yy in from.min(y)..=from.max(y) {
                        plot(x as i64, yy, c);
                    }
                }
                prev = y;
            }
        };
        for (samples, c) in &self.overlays {
            line(&column(samples, false), *c);
        }
        line(&ys, inks.line);
        let x = x_at(self.now);
        if self.now > 0.0 && x >= 0 && (x as usize) < w {
            for y in (0..h as i64).step_by(2) {
                plot(x, y, inks.line);
            }
            if let Some(applied) = self.applied {
                let y = y_at(f64::from(applied));
                for i in -2..=2 {
                    plot(x + i, y - 2, inks.line);
                    plot(x + i, y + 2, inks.line);
                    plot(x - 2, y + i, inks.line);
                    plot(x + 2, y + i, inks.line);
                }
            }
            if let Some(target) = value_at(self.samples, self.now, false) {
                let y = y_at(target);
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        plot(x + dx, y + dy, inks.line);
                    }
                }
            }
        }
        for (y, row) in art.chunks_exact(w).enumerate() {
            grid.row(s, 0.0, y as f32, row.iter().copied());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_face_comes_from_the_widgets_table() {
        assert!(covered("BRIGHTNESS 39% ▶ İş"));
        assert_eq!(advance('A'), 8.0);
        assert_eq!(Grid::rise("İ"), 2.0);
    }
}
