//! What a frame is made of: a list of operations in device pixels, and the
//! painting of it. Two frames are compared operation by operation, so only
//! what differs is painted again.

use tiny_skia::{
    FillRule, Mask, Paint, Path, PathBuilder, PathSegment, PixmapMut, Rect as SkRect, Stroke,
    Transform,
};

use crate::text::{Fonts, Line};
use crate::Rect;

/// Straight (not premultiplied) red, green, blue, alpha.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Color(pub u8, pub u8, pub u8, pub u8);

impl Color {
    pub const CLEAR: Self = Self(0, 0, 0, 0);

    pub const fn rgb(value: u32) -> Self {
        Self((value >> 16) as u8, (value >> 8) as u8, value as u8, 255)
    }

    /// `#rrggbb`.
    pub fn hex(text: &str) -> Option<Self> {
        let digits = text.strip_prefix('#').filter(|d| d.len() == 6)?;
        u32::from_str_radix(digits, 16).ok().map(Self::rgb)
    }

    pub fn alpha(self, alpha: f32) -> Self {
        Self(
            self.0,
            self.1,
            self.2,
            (f32::from(self.3) * alpha).round() as u8,
        )
    }

    pub fn mix(self, other: Self, t: f32) -> Self {
        let m = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8;
        Self(
            m(self.0, other.0),
            m(self.1, other.1),
            m(self.2, other.2),
            m(self.3, other.3),
        )
    }

    fn luminance(self) -> f32 {
        let linear = |v: u8| {
            let v = f32::from(v) / 255.0;
            if v <= 0.040_45 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(self.0) + 0.7152 * linear(self.1) + 0.0722 * linear(self.2)
    }

    /// The contrast ratio of the two, 1 to 21.
    pub fn contrast(self, other: Self) -> f32 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// The pixmap holds BGRA, so red and blue change places on the way in.
    fn paint(self, anti_alias: bool) -> Paint<'static> {
        let mut paint = Paint::default();
        paint.set_color_rgba8(self.2, self.1, self.0, self.3);
        paint.anti_alias = anti_alias;
        paint
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    /// Whole pixels, no smoothing: everything a pixel theme draws.
    Fill,
    /// A smoothed rectangle with round corners, filled or outlined.
    Round {
        radius: f32,
        stroke: Option<f32>,
    },
    /// A polyline or polygon; points are relative to nothing.
    Path {
        points: Vec<(f32, f32)>,
        stroke: Option<f32>,
        closed: bool,
    },
    Circle {
        stroke: Option<f32>,
    },
    Text {
        line: Line,
        smooth: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Op {
    /// The box of the shape; for text, where its baseline starts (`x`, `y`)
    /// and how far it reaches.
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub color: Color,
    pub shape: Shape,
    /// Nothing outside this is painted: `x0, y0, x1, y1`.
    pub clip: [i32; 4],
}

impl Op {
    /// The pixels the operation can touch.
    pub fn bounds(&self) -> [i32; 4] {
        let (mut x0, mut y0, mut x1, mut y1) =
            (self.x, self.y, self.x + self.width, self.y + self.height);
        if let Shape::Text { line, .. } = &self.shape {
            // Marks and tails reach past the advance box.
            let spare = line.size * 0.5;
            (x0, x1) = (self.x - spare, self.x + line.width + spare);
            (y0, y1) = (self.y - line.size * 1.4, self.y + line.size * 0.7);
        }
        let spread = match &self.shape {
            Shape::Fill => 0.0,
            Shape::Round { stroke, .. } | Shape::Circle { stroke } => stroke.unwrap_or(0.0) + 1.0,
            Shape::Path { stroke, .. } => stroke.unwrap_or(0.0) + 2.0,
            Shape::Text { .. } => 0.0,
        };
        [
            ((x0 - spread).floor() as i32).max(self.clip[0]),
            ((y0 - spread).floor() as i32).max(self.clip[1]),
            ((x1 + spread).ceil() as i32).min(self.clip[2]),
            ((y1 + spread).ceil() as i32).min(self.clip[3]),
        ]
    }
}

fn union(a: Option<[i32; 4]>, b: [i32; 4]) -> Option<[i32; 4]> {
    if b[0] >= b[2] || b[1] >= b[3] {
        return a;
    }
    Some(a.map_or(b, |a| {
        [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ]
    }))
}

/// What differs between two frames of one size.
pub fn changed(old: &[Op], new: &[Op], width: u32, height: u32) -> Option<Rect> {
    let same_start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let same_end = old[same_start..]
        .iter()
        .rev()
        .zip(new[same_start..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let all = old[same_start..old.len() - same_end]
        .iter()
        .chain(&new[same_start..new.len() - same_end])
        .fold(None, |all, op| union(all, op.bounds()))?;
    let x = all[0].clamp(0, width as i32) as u32;
    let y = all[1].clamp(0, height as i32) as u32;
    let x1 = all[2].clamp(0, width as i32) as u32;
    let y1 = all[3].clamp(0, height as i32) as u32;
    (x1 > x && y1 > y).then_some(Rect {
        x,
        y,
        width: x1 - x,
        height: y1 - y,
    })
}

fn fill(pixels: &mut [u8], stride: usize, area: [i32; 4], color: Color) {
    let [x0, y0, x1, y1] = area;
    if x0 >= x1 || y0 >= y1 || color.3 == 0 {
        return;
    }
    let (x0, x1) = (x0 as usize, x1 as usize);
    let a = u32::from(color.3);
    let source = [color.2, color.1, color.0].map(|c| (u32::from(c) * a + 127) / 255);
    for row in pixels
        .chunks_exact_mut(stride)
        .take(y1 as usize)
        .skip(y0 as usize)
    {
        for pixel in row[x0 * 4..x1 * 4].chunks_exact_mut(4) {
            if a == 255 {
                pixel.copy_from_slice(&[color.2, color.1, color.0, 255]);
                continue;
            }
            for (at, value) in source.iter().chain([&a]).enumerate() {
                let under = u32::from(pixel[at]) * (255 - a);
                pixel[at] = (value + (under + 127) / 255).min(255) as u8;
            }
        }
    }
}

fn rounded(x: f32, y: f32, width: f32, height: f32, radius: f32) -> Option<Path> {
    let rect = SkRect::from_xywh(x, y, width, height)?;
    let r = radius.min(width / 2.0).min(height / 2.0).max(0.0);
    if r <= 0.0 {
        return Some(PathBuilder::from_rect(rect));
    }
    // A quarter circle as one cubic.
    let k = r * 0.447_715;
    let (x1, y1) = (x + width, y + height);
    let mut p = PathBuilder::new();
    p.move_to(x + r, y);
    p.line_to(x1 - r, y);
    p.cubic_to(x1 - k, y, x1, y + k, x1, y + r);
    p.line_to(x1, y1 - r);
    p.cubic_to(x1, y1 - k, x1 - k, y1, x1 - r, y1);
    p.line_to(x + r, y1);
    p.cubic_to(x + k, y1, x, y1 - k, x, y1 - r);
    p.line_to(x, y + r);
    p.cubic_to(x, y + k, x + k, y, x + r, y);
    p.close();
    p.finish()
}

/// Paints the part `area` (`x0, y0, x1, y1`) of the frame anew.
pub fn paint(
    pixels: &mut [u8],
    width: u32,
    height: u32,
    ground: Color,
    ops: &[Op],
    area: [i32; 4],
    fonts: &mut Fonts,
) {
    let stride = width as usize * 4;
    fill(pixels, stride, area, ground);
    let mut mask: Option<(Mask, [i32; 4])> = None;
    for op in ops {
        let bounds = op.bounds();
        let inside = [
            bounds[0].max(area[0]),
            bounds[1].max(area[1]),
            bounds[2].min(area[2]),
            bounds[3].min(area[3]),
        ];
        if inside[0] >= inside[2] || inside[1] >= inside[3] {
            continue;
        }
        if op.shape == Shape::Fill {
            let own = [
                (op.x.round() as i32).max(inside[0]),
                (op.y.round() as i32).max(inside[1]),
                ((op.x + op.width).round() as i32).min(inside[2]),
                ((op.y + op.height).round() as i32).min(inside[3]),
            ];
            fill(pixels, stride, own, op.color);
            continue;
        }
        // The clip the operation needs: nothing when it lies inside it.
        let clip = [
            op.clip[0].max(area[0]),
            op.clip[1].max(area[1]),
            op.clip[2].min(area[2]),
            op.clip[3].min(area[3]),
        ];
        let full =
            clip[0] <= 0 && clip[1] <= 0 && clip[2] >= width as i32 && clip[3] >= height as i32;
        if !full && mask.as_ref().is_none_or(|m| m.1 != clip) {
            mask = clip_mask(width, height, clip).map(|m| (m, clip));
        }
        let mask = if full {
            None
        } else {
            mask.as_ref().map(|m| &m.0)
        };
        let Some(mut pixmap) = PixmapMut::from_bytes(pixels, width, height) else {
            return;
        };
        draw(&mut pixmap, op, mask, fonts);
    }
}

fn clip_mask(width: u32, height: u32, clip: [i32; 4]) -> Option<Mask> {
    let mut mask = Mask::new(width, height)?;
    let rect = SkRect::from_ltrb(
        clip[0] as f32,
        clip[1] as f32,
        clip[2] as f32,
        clip[3] as f32,
    )?;
    mask.fill_path(
        &PathBuilder::from_rect(rect),
        FillRule::Winding,
        false,
        Transform::identity(),
    );
    Some(mask)
}

fn draw(pixmap: &mut PixmapMut<'_>, op: &Op, mask: Option<&Mask>, fonts: &mut Fonts) {
    let none = Transform::identity();
    let outline = |pixmap: &mut PixmapMut<'_>, path: &Path, stroke: Option<f32>| {
        let paint = op.color.paint(true);
        match stroke {
            Some(width) => {
                let stroke = Stroke {
                    width,
                    line_join: tiny_skia::LineJoin::Round,
                    line_cap: tiny_skia::LineCap::Round,
                    ..Stroke::default()
                };
                pixmap.stroke_path(path, &paint, &stroke, none, mask);
            }
            None => pixmap.fill_path(path, &paint, FillRule::Winding, none, mask),
        }
    };
    match &op.shape {
        Shape::Fill => {}
        Shape::Round { radius, stroke } => {
            // An outline stays inside the box.
            let inset = stroke.unwrap_or(0.0) / 2.0;
            if let Some(path) = rounded(
                op.x + inset,
                op.y + inset,
                op.width - 2.0 * inset,
                op.height - 2.0 * inset,
                *radius - inset,
            ) {
                outline(pixmap, &path, *stroke);
            }
        }
        Shape::Circle { stroke } => {
            let inset = stroke.unwrap_or(0.0) / 2.0;
            if let Some(path) = PathBuilder::from_circle(
                op.x + op.width / 2.0,
                op.y + op.height / 2.0,
                op.width / 2.0 - inset,
            ) {
                outline(pixmap, &path, *stroke);
            }
        }
        Shape::Path {
            points,
            stroke,
            closed,
        } => {
            let mut p = PathBuilder::new();
            for (i, &(x, y)) in points.iter().enumerate() {
                if i == 0 {
                    p.move_to(x, y);
                } else {
                    p.line_to(x, y);
                }
            }
            if *closed {
                p.close();
            }
            if let Some(path) = p.finish() {
                outline(pixmap, &path, *stroke);
            }
        }
        Shape::Text { line, smooth } => {
            let paint = op.color.paint(*smooth);
            for glyph in &line.glyphs {
                let Some(path) = fonts.outline(glyph.face, glyph.id, line.size) else {
                    continue;
                };
                let at = Transform::from_translate(op.x + glyph.x, op.y + glyph.y);
                pixmap.fill_path(path, &paint, FillRule::Winding, at, mask);
            }
        }
    }
}

/// The segments of a font outline, y turned downwards.
pub fn flip(path: &Path) -> Option<Path> {
    let mut p = PathBuilder::new();
    for segment in path.segments() {
        match segment {
            PathSegment::MoveTo(a) => p.move_to(a.x, -a.y),
            PathSegment::LineTo(a) => p.line_to(a.x, -a.y),
            PathSegment::QuadTo(a, b) => p.quad_to(a.x, -a.y, b.x, -b.y),
            PathSegment::CubicTo(a, b, c) => p.cubic_to(a.x, -a.y, b.x, -b.y, c.x, -c.y),
            PathSegment::Close => p.close(),
        }
    }
    p.finish()
}
