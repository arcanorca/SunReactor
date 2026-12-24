//! What a theme writes into: paint operations and the areas that answer the
//! pointer and the keyboard. And what it reads: the view of this frame.

use sunreactor::theme::{Palette, Rgb, Theme};

use crate::canvas::{Color, Op, Shape};
use crate::model::Page;
use crate::session::Session;
use crate::text::{wrap, Family, Fonts, Line};
use crate::words::Words;
use crate::Settings;

/// Names a thing that can be pointed at or focused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Id {
    Tab(Page),
    ThemeButton,
    ThemeRow(usize),
    /// A display's curve; `None` is all of them.
    Chip(Option<usize>),
    Plot,
    Percent(Option<String>),
    Min(String),
    Max(String),
    Limits(String),
    Auto(Option<String>),
    /// Ends the hold of a change made outside SunReactor.
    ClearHold(String),
    /// Forgets a saved display that is not connected.
    Forget(String),
    ThemeFollow,
    Mode(crate::model::Choice),
    PauseArrow,
    PauseFor(u64),
    /// A command to copy.
    Copy(String),
    Report,
    Scrollbar,
    /// The open picker or menu itself: a press on it does not close it.
    Overlay,
}

/// How a pointer position along a slider becomes a value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Track {
    pub zero: f32,
    pub travel: f32,
    pub from: u8,
    pub to: u8,
}

impl Track {
    pub fn value_at(self, x: f32) -> u8 {
        let value = ((x - self.zero) / self.travel.max(1.0) * 100.0).round();
        (value.clamp(0.0, 100.0) as u8).clamp(self.from, self.to.max(self.from))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub id: Id,
    pub rect: [i32; 4],
    pub track: Option<Track>,
    /// The slider's value, for the keys.
    pub value: u8,
    pub focusable: bool,
}

/// The state of the popup itself, as far as a theme draws it.
#[derive(Debug, Default)]
pub struct State {
    pub page: Option<Page>,
    /// The display whose curve is shown; `None` is all of them.
    pub chip: Option<Option<usize>>,
    pub expanded: Vec<String>,
    pub focus: Option<Id>,
    /// The focus was moved by the keyboard, so it is drawn.
    pub keyboard: bool,
    pub hover: Option<Id>,
    pub pressed: Option<Id>,
    /// The pointer's place along the plot, 0 to 1.
    pub scrub: Option<f32>,
    pub scroll: f32,
    pub picker: bool,
    pub pause_menu: bool,
    pub copied: Option<String>,
    pub report_asked: bool,
    pub hinting: bool,
    pub hint_on_slider: bool,
}

pub struct View<'a> {
    pub settings: &'a Settings,
    pub words: &'a Words,
    pub session: &'a Session,
    pub state: &'a State,
    pub theme: &'a Theme,
}

impl View<'_> {
    pub fn page(&self) -> Page {
        self.state.page.unwrap_or(Page::Brightness)
    }

    pub fn palette(&self) -> &Palette {
        match &self.theme.palette_light {
            Some(light) if !self.settings.dark => light,
            _ => &self.theme.palette,
        }
    }

    pub fn has(&self, module: &str) -> bool {
        self.theme
            .widget
            .modules
            .iter()
            .any(|m| m.as_str() == module)
    }

    /// Which curve is shown: a chip the user picked, else the first display.
    pub fn chip(&self, curves: usize) -> Option<usize> {
        match self.state.chip {
            Some(None) if curves > 1 => None,
            Some(Some(i)) if i < curves => Some(i),
            _ => Some(0),
        }
    }

    pub fn focused(&self, id: &Id) -> bool {
        self.state.keyboard && self.state.focus.as_ref() == Some(id)
    }

    pub fn hovered(&self, id: &Id) -> bool {
        self.state.hover.as_ref() == Some(id)
    }

    pub fn pressed(&self, id: &Id) -> bool {
        self.state.pressed.as_ref() == Some(id)
    }
}

pub fn color(rgb: Rgb) -> Color {
    Color::hex(&rgb.to_hex()).unwrap_or_default()
}

pub struct Scene<'f> {
    pub fonts: &'f mut Fonts,
    pub ops: Vec<Op>,
    pub hits: Vec<Hit>,
    /// Places that say something when pointed at.
    pub tips: Vec<([i32; 4], String)>,
    pub clip: [i32; 4],
}

impl Scene<'_> {
    fn push(&mut self, x: f32, y: f32, width: f32, height: f32, color: Color, shape: Shape) {
        if width < 0.0 || height < 0.0 || color.3 == 0 {
            return;
        }
        let op = Op {
            x,
            y,
            width,
            height,
            color,
            shape,
            clip: self.clip,
        };
        let [x0, y0, x1, y1] = op.bounds();
        if x0 < x1 && y0 < y1 {
            self.ops.push(op);
        }
    }

    pub fn fill(&mut self, x: f32, y: f32, width: f32, height: f32, color: Color) {
        if width > 0.0 && height > 0.0 {
            self.push(x, y, width, height, color, Shape::Fill);
        }
    }

    pub fn round(&mut self, x: f32, y: f32, width: f32, height: f32, radius: f32, color: Color) {
        let shape = Shape::Round {
            radius,
            stroke: None,
        };
        self.push(x, y, width, height, color, shape);
    }

    /// An outline inside the box.
    #[allow(clippy::too_many_arguments)]
    pub fn frame(
        &mut self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        radius: f32,
        line: f32,
        color: Color,
    ) {
        // Square corners are whole pixels, not a smoothed stroke.
        if radius <= 0.0 {
            self.fill(x, y, width, line, color);
            self.fill(x, y + height - line, width, line, color);
            self.fill(x, y + line, line, height - 2.0 * line, color);
            self.fill(x + width - line, y + line, line, height - 2.0 * line, color);
            return;
        }
        let shape = Shape::Round {
            radius,
            stroke: Some(line),
        };
        self.push(x, y, width, height, color, shape);
    }

    pub fn circle(&mut self, cx: f32, cy: f32, radius: f32, stroke: Option<f32>, color: Color) {
        let shape = Shape::Circle { stroke };
        self.push(
            cx - radius,
            cy - radius,
            2.0 * radius,
            2.0 * radius,
            color,
            shape,
        );
    }

    pub fn path(&mut self, points: Vec<(f32, f32)>, stroke: Option<f32>, color: Color) {
        let [mut x0, mut y0, mut x1, mut y1] = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for &(x, y) in &points {
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
        if points.len() < 2 {
            return;
        }
        let closed = stroke.is_none();
        let shape = Shape::Path {
            points,
            stroke,
            closed,
        };
        self.push(x0, y0, x1 - x0, y1 - y0, color, shape);
    }

    /// A shaped line with its baseline at `baseline`.
    pub fn line(&mut self, line: Line, x: f32, baseline: f32, color: Color, smooth: bool) {
        if line.glyphs.is_empty() {
            return;
        }
        let (width, size) = (line.width, line.size);
        let shape = Shape::Text { line, smooth };
        self.push(x.round(), baseline.round(), width, size, color, shape);
    }

    pub fn shape(&mut self, family: Family, size: f32, text: &str) -> Line {
        self.fonts.shape(family, size, text)
    }

    pub fn width(&mut self, family: Family, size: f32, text: &str) -> f32 {
        self.fonts.shape(family, size, text).width
    }

    pub fn wrap(
        &mut self,
        family: Family,
        size: f32,
        text: &str,
        room: f32,
        most: usize,
    ) -> Vec<Line> {
        // The desktop's text also breaks after a hyphen, unless a number
        // follows it (UAX 14).
        let mut marked = String::with_capacity(text.len());
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            marked.push(c);
            if c == '-' && chars.peek().is_some_and(|n| n.is_alphabetic()) {
                marked.push('\u{200b}');
            }
        }
        let fonts = &mut *self.fonts;
        let lines = wrap(&marked, room, most, &mut |s| {
            fonts.shape(family, size, s).width
        });
        lines
            .iter()
            .map(|line| fonts.elided(family, size, line, room))
            .collect()
    }

    /// A tooltip for a place, as far as the place is in sight.
    pub fn tip(&mut self, [x, y, width, height]: [f32; 4], text: String) {
        let [x0, y0, x1, y1] = self.clip;
        let rect = [
            (x.round() as i32).max(x0),
            (y.round() as i32).max(y0),
            ((x + width).round() as i32).min(x1),
            ((y + height).round() as i32).min(y1),
        ];
        if rect[0] < rect[2] && rect[1] < rect[3] && !text.is_empty() {
            self.tips.push((rect, text));
        }
    }

    pub fn hit(&mut self, id: Id, x: f32, y: f32, width: f32, height: f32) {
        self.area(id, [x, y, width, height], None, 0, true);
    }

    pub fn area(
        &mut self,
        id: Id,
        rect: [f32; 4],
        track: Option<Track>,
        value: u8,
        focusable: bool,
    ) {
        let [x, y, width, height] = rect;
        self.hits.push(Hit {
            id,
            rect: [
                x.round() as i32,
                y.round() as i32,
                (x + width).round() as i32,
                (y + height).round() as i32,
            ],
            track,
            value,
            focusable,
        });
    }
}
