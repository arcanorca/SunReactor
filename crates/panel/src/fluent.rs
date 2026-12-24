//! The `fluent` theme: the widget's native skin with its Windows 11 controls
//! (FluentStyle.qml and the files beside it), light and dark. Lengths here are
//! logical pixels, as in QML, and become device pixels at the edge.

use sunreactor::ipc::protocol::StatusResponse;

use crate::canvas::Color;
use crate::cards;
use crate::handheld::Metrics;
use crate::model::{self, Choice, Page};
use crate::scene::{color, Id, Scene, Track, View};
use crate::text::{Family, Line};
use crate::weather_glyphs::GLYPHS;

const WIDTH: f32 = 396.0;
const INSET: f32 = 4.0;
/// Between modules and between a card's lines.
const SPACING: f32 = 8.0;
const CARD_PAD: f32 = 8.0;
const RADIUS: f32 = 4.0;
const BUTTON: f32 = 32.0;
const BODY: f32 = 13.33;
const SMALL: f32 = 10.0;
const HEADER: f32 = 16.0;

pub fn metrics(scale: f32) -> Metrics {
    Metrics {
        width: (WIDTH * scale).round(),
        inset: (INSET * scale).round(),
        gutter: (19.0 * scale).round(),
        max_height: (612.0 * scale).round(),
        min_height: (252.0 * scale).round(),
    }
}

/// The colours FluentStyle names, for this light.
#[derive(Clone, Copy)]
struct Inks {
    bg: Color,
    fg: Color,
    muted: Color,
    accent: Color,
    accent2: Color,
    warning: Color,
    line: Color,
    surface: Color,
    hover: Color,
    stroke: Color,
    edge: Color,
    separator: Color,
    track: Color,
    card: Color,
    card_border: Color,
    knob: Color,
    on_accent: Color,
}

fn inks(view: &View<'_>) -> Inks {
    let p = view.palette();
    let hex = |light: u32, dark: u32| rgb(if view.settings.dark { dark } else { light });
    let accent = color(p.accent);
    let (black, white) = (rgb(0x000000), rgb(0xffffff));
    Inks {
        bg: color(p.bg),
        fg: color(p.fg),
        muted: color(p.text_muted),
        accent,
        accent2: color(p.secondary_accent),
        warning: color(p.warning),
        line: color(p.border_active),
        surface: hex(0xfbfbfb, 0x2d2d2d),
        hover: hex(0xf6f6f6, 0x323232),
        stroke: hex(0xe5e5e5, 0x3a3a3a),
        edge: hex(0xcccccc, 0x404040),
        separator: hex(0xececec, 0x3c3c3c),
        track: hex(0x868686, 0x9a9a9a),
        card: hex(0xfbfbfb, 0x2b2b2b),
        card_border: hex(0xe5e5e5, 0x1d1d1d),
        knob: hex(0xffffff, 0x454545),
        // Black or white, whichever reads better; one of them passes 4.5:1
        // on any accent the system may have.
        on_accent: if black.contrast(accent) >= white.contrast(accent) {
            black
        } else {
            white
        },
    }
}

fn rgb(value: u32) -> Color {
    let [_, r, g, b] = value.to_be_bytes();
    Color(r, g, b, 255)
}

/// How a text sits at its x.
#[derive(Clone, Copy, PartialEq)]
enum Align {
    Left,
    Centre,
    Right,
}

struct Ui<'a, 's, 'f> {
    s: &'s mut Scene<'f>,
    view: &'a View<'a>,
    inks: Inks,
}

impl Ui<'_, '_, '_> {
    fn px(&self, v: f32) -> f32 {
        (v * self.view.settings.scale).round()
    }

    /// The height of a line of text of `size`.
    fn high(size: f32) -> f32 {
        // As Qt, which sets a point size at a whole pixel size and rounds up.
        (size.floor() * 1.362).ceil()
    }

    fn shape(&mut self, family: Family, size: f32, text: &str) -> Line {
        let size = self.px(size);
        self.s.shape(family, size, text)
    }

    /// Logical width of `text`.
    fn measure(&mut self, family: Family, size: f32, text: &str) -> f32 {
        self.shape(family, size, text).width / self.view.settings.scale
    }

    /// One line, elided into `room`, its box starting at `top`.
    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        family: Family,
        size: f32,
        text: &str,
        x: f32,
        top: f32,
        room: f32,
        align: Align,
        color: Color,
    ) {
        let (device, most) = (self.px(size), self.px(room));
        let line = self.s.fonts.elided(family, device, text, most);
        let at = match align {
            Align::Left => self.px(x),
            Align::Centre => self.px(x) + ((most - line.width) / 2.0).round(),
            Align::Right => self.px(x) + most - line.width,
        };
        let base = self.px(top + (size * 1.069).floor());
        self.s.line(line, at, base, color, true);
    }

    /// Wrapped lines; returns their height.
    #[allow(clippy::too_many_arguments)]
    fn lines(
        &mut self,
        family: Family,
        size: f32,
        text: &str,
        [x, top, room]: [f32; 3],
        most: usize,
        align: Align,
        color: Color,
    ) -> f32 {
        let (device, width) = (self.px(size), self.px(room));
        let lines = self.s.wrap(family, device, text, width, most);
        let mut y = 0.0;
        for line in lines {
            let at = match align {
                Align::Left => self.px(x),
                Align::Centre => self.px(x) + ((width - line.width) / 2.0).round(),
                Align::Right => self.px(x) + width - line.width,
            };
            let base = self.px(top + y + (size * 1.069).floor());
            self.s.line(line, at, base, color, true);
            y += Self::high(size);
        }
        y
    }

    fn fill(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color) {
        let (x0, y0) = (self.px(x), self.px(y));
        let (w, h) = (self.px(x + w) - x0, self.px(y + h) - y0);
        self.s.fill(x0, y0, w, h, color);
    }

    fn round(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, color: Color) {
        self.s.round(
            self.px(x),
            self.px(y),
            self.px(w),
            self.px(h),
            self.px(r),
            color,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn frame(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, line: f32, color: Color) {
        let line = self.px(line).max(1.0);
        self.s.frame(
            self.px(x),
            self.px(y),
            self.px(w),
            self.px(h),
            self.px(r),
            line,
            color,
        );
    }

    fn circle(&mut self, x: f32, y: f32, r: f32, stroke: Option<f32>, color: Color) {
        let scale = self.view.settings.scale;
        self.s.circle(
            x * scale,
            y * scale,
            r * scale,
            stroke.map(|w| (w * scale).max(1.0)),
            color,
        );
    }

    /// A polyline, or with no stroke a filled polygon.
    fn path(&mut self, points: &[(f32, f32)], stroke: Option<f32>, color: Color) {
        let scale = self.view.settings.scale;
        let points = points.iter().map(|p| (p.0 * scale, p.1 * scale)).collect();
        self.s
            .path(points, stroke.map(|w| (w * scale).max(1.0)), color);
    }

    fn tip(&mut self, [x, y, w, h]: [f32; 4], text: String) {
        let rect = [self.px(x), self.px(y), self.px(w), self.px(h)];
        self.s.tip(rect, text);
    }

    fn area(&mut self, id: Id, [x, y, w, h]: [f32; 4], track: Option<Track>, value: u8, tab: bool) {
        let rect = [self.px(x), self.px(y), self.px(w), self.px(h)];
        self.s.area(id, rect, track, value, tab);
    }

    fn ring(&mut self, id: &Id, [x, y, w, h]: [f32; 4]) {
        if self.view.focused(id) {
            let fg = self.inks.fg;
            self.frame(x - 2.0, y - 2.0, w + 4.0, h + 4.0, RADIUS + 2.0, 2.0, fg);
        }
    }

    /// The face of a button; returns the ink of what is on it. A `flat` one
    /// shows only under the pointer.
    fn face(&mut self, id: &Id, rect: [f32; 4], checked: bool, flat: bool) -> Color {
        let [x, y, w, h] = rect;
        let inks = self.inks;
        let (hovered, down) = (self.view.hovered(id), self.view.pressed(id));
        if checked {
            let strength = if down {
                0.8
            } else if hovered {
                0.9
            } else {
                1.0
            };
            self.round(x, y, w, h, RADIUS, inks.accent.alpha(strength));
        } else if !flat || hovered || down {
            let fill = if hovered || down {
                inks.hover
            } else {
                inks.surface
            };
            if down {
                self.round(x, y, w, h, RADIUS, fill);
            } else {
                // A darker line under the face.
                self.round(x, y, w, h, RADIUS, inks.edge);
                self.round(x, y, w, h - 1.0, RADIUS, fill);
            }
            self.frame(
                x,
                y,
                w,
                h - if down { 0.0 } else { 1.0 },
                RADIUS,
                1.0,
                inks.stroke,
            );
        }
        self.ring(id, rect);
        if checked {
            inks.on_accent
        } else {
            inks.fg
        }
    }

    /// A button with a centred text.
    fn button(&mut self, id: Id, text: &str, rect: [f32; 4], checked: bool, flat: bool) {
        let [x, y, w, h] = rect;
        let ink = self.face(&id, rect, checked, flat);
        let top = y + ((h - Self::high(BODY)) / 2.0).round();
        self.text(
            Family::Ui,
            BODY,
            text,
            x + 4.0,
            top,
            w - 8.0,
            Align::Centre,
            ink,
        );
        self.area(id, rect, None, 0, true);
    }

    /// The widget's outlined copy button under a remedy.
    fn copy(&mut self, id: Id, text: &str, rect: [f32; 4]) {
        let [x, y, w, h] = rect;
        let ink = self.inks.fg;
        if self.view.hovered(&id) {
            self.round(x, y, w, h, 3.0, ink.alpha(0.14));
        }
        self.frame(x, y, w, h, 3.0, 1.0, ink.alpha(0.55));
        self.text(Family::Ui, 12.0, text, x, y + 4.0, w, Align::Centre, ink);
        self.ring(&id, rect);
        self.area(id, rect, None, 0, true);
    }

    /// A slider 20 high; `None` as the id is one nothing can be dragged on.
    fn slider(
        &mut self,
        id: Option<Id>,
        value: Option<u8>,
        [from, to]: [u8; 2],
        [x, y, w]: [f32; 3],
    ) {
        let inks = self.inks;
        let enabled = id.is_some() && value.is_some();
        let shade = |c: Color| if enabled { c } else { c.alpha(0.5) };
        let position = f32::from(value.unwrap_or(0).min(100)) / 100.0;
        self.round(x, y + 8.0, w, 4.0, 2.0, shade(inks.track));
        if position > 0.0 {
            let done = (position * (w - 20.0) + 10.0).round();
            self.round(x, y + 8.0, done, 4.0, 2.0, shade(inks.accent));
        }
        let Some(id) = id.filter(|_| value.is_some()) else {
            return;
        };
        let cx = x + (position * (w - 20.0)).round() + 10.0;
        let cy = y + 10.0;
        self.circle(cx, cy, 10.0, None, inks.knob);
        self.circle(cx, cy, 9.5, Some(1.0), inks.edge);
        let dot = if self.view.pressed(&id) {
            5.0
        } else if self.view.hovered(&id) {
            7.0
        } else {
            6.0
        };
        self.circle(cx, cy, dot, None, inks.accent);
        if self.view.focused(&id) {
            self.circle(cx, cy, 12.0, Some(2.0), inks.fg);
        }
        let track = Track {
            zero: self.px(x + 10.0),
            travel: self.px(w - 20.0),
            from,
            to,
        };
        self.area(id, [x, y, w, 20.0], Some(track), value.unwrap_or(0), true);
    }

    /// The card under what `body` draws from (`x`, `y`); `body` returns the
    /// height it took.
    fn card(&mut self, y: f32, width: f32, body: impl FnOnce(&mut Self, [f32; 3]) -> f32) -> f32 {
        let below = self.s.ops.len();
        let inner = [INSET + CARD_PAD, y + CARD_PAD, width - 2.0 * CARD_PAD];
        let height = body(self, inner) + 2.0 * CARD_PAD;
        let content = self.s.ops.split_off(below);
        let inks = self.inks;
        self.round(INSET, y, width, height, RADIUS, inks.card);
        self.frame(INSET, y, width, height, RADIUS, 1.0, inks.card_border);
        self.s.ops.extend(content);
        height
    }

    /// A command in a framed field; returns the field's height.
    fn command(&mut self, command: &str, [x, y, w]: [f32; 3]) -> f32 {
        let (size, step) = (self.px(12.0), 17.0);
        let most = self.px(w - 2.0 * INSET);
        let mut lines = vec![String::new()];
        for c in command.chars() {
            let line = lines.last_mut().expect("a line");
            line.push(c);
            if self.s.width(Family::Mono, size, line) > most && line.len() > c.len_utf8() {
                line.pop();
                lines.push(c.to_string());
            }
        }
        let high = lines.len() as f32 * step + 8.0;
        let inks = self.inks;
        self.frame(x, y, w, high, RADIUS, 1.0, inks.track);
        for (i, line) in lines.iter().enumerate() {
            let top = y + INSET + i as f32 * step;
            self.text(
                Family::Mono,
                12.0,
                line,
                x + INSET,
                top,
                w,
                Align::Left,
                inks.fg,
            );
        }
        high
    }

    /// A weather icon `size` logical px across.
    fn glyph(&mut self, condition: &str, night: bool, [x, y]: [f32; 2], size: f32) {
        let ink = self.inks.fg;
        let condition = if condition == "atmospheric" {
            "mist"
        } else {
            condition
        };
        let found = GLYPHS.iter().find(|g| g.0 == condition && g.1 == night);
        let Some((_, _, pieces)) = found else {
            return;
        };
        let unit = size / 24.0;
        let device = self.px(size);
        let stroke = (1.75 * device / 24.0).round().max(2.0) / self.view.settings.scale;
        for &(filled, points) in *pieces {
            let points: Vec<(f32, f32)> = points
                .iter()
                .map(|p| (x + p.0 * unit, y + p.1 * unit))
                .collect();
            self.path(&points, (!filled).then_some(stroke), ink);
        }
    }
}

/// The desktop's "brightness" icon: a sun with half its disc filled.
fn sun_icon(ui: &mut Ui<'_, '_, '_>, x: f32, y: f32, color: Color) {
    let (cx, cy) = (x + 16.0, y + 16.0);
    ui.circle(cx, cy, 6.0, Some(1.5), color);
    let half: Vec<(f32, f32)> = (0..=12)
        .map(|i| {
            let a = std::f32::consts::FRAC_PI_2 - std::f32::consts::PI * i as f32 / 12.0;
            (cx + 3.5 * a.cos(), cy + 3.5 * a.sin())
        })
        .collect();
    ui.path(&half, None, color);
    for i in 0..8 {
        let a = std::f32::consts::FRAC_PI_4 * i as f32;
        let (sin, cos) = a.sin_cos();
        ui.path(
            &[
                (cx + 9.0 * cos, cy + 9.0 * sin),
                (cx + 12.0 * cos, cy + 12.0 * sin),
            ],
            Some(1.5),
            color,
        );
    }
}

/// A monitor with the contrast mark on it.
fn display_icon(ui: &mut Ui<'_, '_, '_>, x: f32, y: f32, color: Color) {
    ui.frame(x + 2.0, y + 4.0, 28.0, 20.0, 1.0, 2.0, color);
    ui.fill(x + 3.0, y + 19.0, 26.0, 4.0, color);
    ui.fill(x + 13.0, y + 24.0, 6.0, 3.0, color);
    ui.fill(x + 8.0, y + 27.0, 16.0, 2.0, color);
    ui.circle(x + 16.0, y + 12.0, 4.5, Some(1.5), color);
    ui.fill(x + 16.0, y + 8.0, 4.0, 8.0, color);
}

/// Two sliders: the limits of a display.
fn sliders_icon(ui: &mut Ui<'_, '_, '_>, x: f32, y: f32, color: Color) {
    for (row, knob) in [(y + 3.0, x + 10.0), (y + 13.0, x + 3.0)] {
        ui.path(&[(x, row), (x + 16.0, row)], Some(1.5), color);
        ui.circle(knob, row, 2.5, None, color);
    }
}

fn chevron(ui: &mut Ui<'_, '_, '_>, cx: f32, cy: f32, up: bool, color: Color) {
    let d = if up { -1.0 } else { 1.0 };
    ui.path(
        &[
            (cx - 8.0, cy - 4.0 * d),
            (cx, cy + 4.0 * d),
            (cx + 8.0, cy - 4.0 * d),
        ],
        Some(1.5),
        color,
    );
}

/// The paint brush of the theme button.
fn brush_icon(ui: &mut Ui<'_, '_, '_>, cx: f32, cy: f32, color: Color) {
    ui.path(
        &[(cx + 8.0, cy - 9.0), (cx - 1.0, cy + 1.0)],
        Some(2.5),
        color,
    );
    ui.circle(cx - 4.0, cy + 4.0, 3.5, None, color);
    ui.path(
        &[
            (cx - 4.0, cy + 7.0),
            (cx - 9.0, cy + 8.0),
            (cx - 6.0, cy + 3.0),
        ],
        None,
        color,
    );
    ui.circle(cx + 5.0, cy + 6.0, 2.0, None, color);
}

/// The temperature as the tab says it, and as the card does.
fn temperature(view: &View<'_>, status: &StatusResponse) -> Option<(String, String)> {
    let weather = status.weather.as_ref().filter(|w| w.enabled)?;
    let fahrenheit = fahrenheit(status);
    weather
        .temperature
        .map(|t| view.words.temperature(t, fahrenheit))
}

fn fahrenheit(status: &StatusResponse) -> bool {
    matches!(
        status.temperature_unit,
        Some(sunreactor::config::TemperatureUnit::Fahrenheit)
    )
}

/// The tabs and the theme button. Returns where the page begins.
pub fn header(s: &mut Scene<'_>, view: &View<'_>, _width: f32) -> f32 {
    let mut ui = Ui {
        inks: inks(view),
        s,
        view,
    };
    let inks = ui.inks;
    let (top, high) = (INSET, 38.0);
    let lamp = match view.session.status.as_ref().map(model::choice) {
        Some(Choice::Paused) => Some(inks.muted),
        Some(Choice::Manual) => Some(inks.warning),
        _ => None,
    };
    let beside = if lamp.is_some() { 12.0 } else { 0.0 };
    let across = WIDTH - 2.0 * INSET - 28.0 - beside;
    let half = across / 2.0;
    let hint = view
        .session
        .status
        .as_ref()
        .and_then(|st| temperature(view, st))
        .map(|t| t.1);
    for (i, page) in Page::ALL.into_iter().enumerate() {
        let id = Id::Tab(page);
        let x = INSET + i as f32 * half;
        let mut text = page.title(view.words);
        if let (Page::Weather, Some(hint)) = (page, &hint) {
            text = format!("{text}  {hint}");
        }
        if view.hovered(&id) {
            ui.round(x, top, half, high, RADIUS, inks.fg.alpha(0.05));
        }
        ui.text(
            Family::Ui,
            BODY,
            &text,
            x,
            top + 10.0,
            half,
            Align::Centre,
            inks.fg,
        );
        if view.page() == page {
            let at = x + ((half - 16.0) / 2.0).round();
            ui.round(at, top + high - 3.0, 16.0, 3.0, 1.5, inks.accent);
        }
        ui.ring(&id, [x + 2.0, top + 2.0, half - 4.0, high - 4.0]);
        ui.area(id, [x, top, half, high], None, 0, true);
    }
    if let Some(lamp) = lamp {
        ui.circle(INSET + across + 4.0, top + 19.0, 4.0, None, lamp);
        ui.tip(
            [INSET + across, top + 15.0, 8.0, 8.0],
            cards::lamp_tip(view),
        );
    }
    let id = Id::ThemeButton;
    let (x, y) = (INSET + across + beside, top + 5.0);
    // The hover ground is smaller than what takes the click.
    let ground = [x + 2.0, y + 2.0, 24.0, 24.0];
    ui.face(&id, ground, false, !view.state.picker);
    brush_icon(&mut ui, x + 14.0, y + 14.0, inks.fg);
    let tip = cards::theme_tip(view);
    let rect = [ui.px(x), ui.px(y), ui.px(28.0), ui.px(28.0)];
    ui.s.tip(rect, tip);
    ui.area(id, [x, y, 28.0, 28.0], None, 0, true);
    ui.px(top + high + SPACING)
}

/// The modules of the shown page from the device position `top`. Returns
/// their height in device pixels.
pub fn page(s: &mut Scene<'_>, view: &View<'_>, _x: f32, top: f32, width: f32) -> f32 {
    let mut ui = Ui {
        inks: inks(view),
        s,
        view,
    };
    let scale = view.settings.scale;
    let from = top / scale;
    let width = width / scale;
    type Module = fn(&mut Ui<'_, '_, '_>, f32, f32) -> Option<f32>;
    let modules: [(&str, Module); 3] = match view.page() {
        Page::Brightness => [
            ("curve", curve),
            ("displays", displays),
            ("automation", automation),
        ],
        Page::Weather => [
            ("weather", weather),
            ("forecast", forecast),
            ("suntimes", suntimes),
        ],
    };
    let mut y = from;
    for (name, draw) in modules {
        if !view.has(name) {
            continue;
        }
        if let Some(height) = draw(&mut ui, y, width) {
            y += height + SPACING;
        }
    }
    ui.px(y - from)
}

fn curve(ui: &mut Ui<'_, '_, '_>, top: f32, w: f32) -> Option<f32> {
    let view = ui.view;
    let curves = model::curves(view.session);
    if curves.is_empty() {
        return None;
    }
    let status = view.session.status.as_ref()?;
    let (words, inks) = (view.words, ui.inks);
    let chip = view.chip(curves.len());
    let mut y = top;

    if curves.len() > 1 {
        let all = (None, words.ctx("Show the curves of every display", "All"));
        let chips = curves
            .iter()
            .enumerate()
            .map(|(i, c)| (Some(i), c.monitor_id.clone()))
            .chain(std::iter::once(all));
        let mut x = 0.0;
        for (value, text) in chips {
            let wide = (ui.measure(Family::Ui, BODY, &text).ceil() + 22.0).min(w);
            if x > 0.0 && x + wide > w {
                (x, y) = (0.0, y + BUTTON + INSET);
            }
            let rect = [INSET + x, y, wide, BUTTON];
            ui.button(Id::Chip(value), &text, rect, chip == value, true);
            x += wide + INSET;
        }
        y += BUTTON + SPACING;
    }

    let shown = &curves[chip.unwrap_or(0)];
    let first = &curves[0].samples;
    let (t0, t1) = (first[0].t as f64, first[first.len() - 1].t as f64);
    let now = status.now_epoch_s as f64;
    let scrub = view.state.scrub.map(|f| t0 + f64::from(f) * (t1 - t0));
    let target = chip.and_then(|_| model::value_at(&shown.samples, now, false));
    let cost = chip
        .and_then(|_| model::value_at(&shown.samples, now, true))
        .zip(target)
        .map_or(0.0, |(clear, target)| clear - target);
    let heading = match (scrub, target) {
        (Some(t), _) => {
            let pct = model::value_at(&shown.samples, t, false).unwrap_or(0.0);
            words.with(
                "Time of day, then the brightness the curve targets then",
                "%1 · %2%",
                &[&words.time(t as u64), &words.number(pct.round() as i64)],
            )
        }
        (None, Some(target)) => words.with(
            "Brightness the curve targets now",
            "Now %1%",
            &[&words.number(target.round() as i64)],
        ),
        (None, None) => words.tr("Today"),
    };
    let weather = (cost >= 1.0).then(|| {
        words.with(
            "Brightness the weather is taking away right now",
            "Weather −%1%",
            &[&words.number(cost.round() as i64)],
        )
    });
    let taken = weather
        .as_ref()
        .map_or(0.0, |t| ui.measure(Family::Ui, BODY, t) + SPACING);
    ui.text(
        Family::Ui,
        BODY,
        &heading,
        INSET,
        y,
        w - taken,
        Align::Left,
        inks.fg,
    );
    if let Some(weather) = weather {
        ui.text(
            Family::Ui,
            BODY,
            &weather,
            INSET,
            y,
            w,
            Align::Right,
            inks.muted,
        );
    }
    y += Ui::high(BODY) + SPACING;

    let high = 81.0;
    let pad = SPACING;
    let x_at = |t: f64| INSET + ((t - t0) / (t1 - t0).max(1.0)) as f32 * w;
    let y_at = |pct: f32| y + pad + (1.0 - pct.clamp(0.0, 100.0) / 100.0) * (high - 2.0 * pad);
    let hair = 1.0;
    ui.fill(INSET, y_at(0.0), w, hair, inks.separator);
    ui.fill(INSET, y_at(100.0), w, hair, inks.separator.alpha(0.5));
    if chip.is_some() {
        let (min, max) = (f32::from(shown.min_pct), f32::from(shown.max_pct));
        ui.fill(
            INSET,
            y_at(max),
            w,
            y_at(min) - y_at(max),
            inks.fg.alpha(0.05),
        );
    }
    if let Some(sun) = view.session.curve.as_ref().map(|c| &c.sun) {
        for t in [sun.sunrise, sun.solar_noon, sun.sunset]
            .into_iter()
            .flatten()
            .filter(|&t| t > 0)
        {
            let x = x_at(t as f64).round();
            ui.fill(x, y + pad, hair, high - 2.0 * pad, inks.accent2.alpha(0.45));
        }
    }
    let line = |samples: &[sunreactor::ipc::protocol::DayCurveSample], clear: bool| {
        samples
            .iter()
            .map(|s| {
                let pct = if clear { s.pct_no_weather } else { s.pct };
                (x_at(s.t as f64), y_at(f32::from(pct)))
            })
            .collect::<Vec<_>>()
    };
    if chip.is_some() {
        let mut lost = line(&shown.samples, true);
        lost.extend(line(&shown.samples, false).into_iter().rev());
        ui.path(&lost, None, inks.warning.alpha(0.30));
        ui.path(&line(&shown.samples, false), Some(2.0), inks.accent);
    } else {
        for (i, c) in curves.iter().enumerate() {
            let ink = match i {
                0 => inks.accent,
                1 => inks.accent2,
                _ => inks.muted,
            };
            ui.path(&line(&c.samples, false), Some(2.0), ink);
        }
    }
    let inside = now >= t0 && now <= t1;
    if inside {
        let x = x_at(now).round();
        ui.fill(x, y + pad, hair, high - 2.0 * pad, inks.fg.alpha(0.6));
    }
    let applied = chip.and_then(|_| {
        status
            .monitors
            .iter()
            .find(|m| m.logical_id == shown.monitor_id)?
            .last_applied_percent
    });
    if let Some(applied) = applied.filter(|_| inside) {
        ui.circle(
            x_at(now),
            y_at(f32::from(applied)),
            11.25,
            Some(1.5),
            inks.fg,
        );
    }
    if let Some(target) = target {
        ui.circle(x_at(now), y_at(target as f32), 8.0, None, inks.accent);
    }
    if let Some(t) = scrub {
        ui.fill(x_at(t).round(), y + pad, hair, high - 2.0 * pad, inks.line);
    }
    ui.area(Id::Plot, [INSET, y, w, high], None, 0, false);
    y += high + SPACING;

    for hour in [0_u32, 6, 12, 18, 24] {
        // The desktop skin writes these in plain digits in every language.
        let text = format!("{hour:02}");
        let wide = ui.measure(Family::Ui, SMALL, &text);
        let x = (x_at(t0 + f64::from(hour) * 3600.0) - wide / 2.0).clamp(INSET, INSET + w - wide);
        ui.text(
            Family::Ui,
            SMALL,
            &text,
            x,
            y,
            wide + 1.0,
            Align::Left,
            inks.muted,
        );
    }
    Some(y + Ui::high(SMALL) - top)
}

fn displays(ui: &mut Ui<'_, '_, '_>, top: f32, w: f32) -> Option<f32> {
    let view = ui.view;
    let rows = model::rows(view.session, view.words, &view.state.expanded);
    if rows.is_empty() {
        return None;
    }
    Some(ui.card(top, w, |ui, [cx, cy, cw]| {
        let inks = ui.inks;
        let mut y = cy;
        for (i, row) in rows.iter().enumerate() {
            let all = row.id.is_none();
            // Above the list, and between its displays.
            if i > 0 {
                let after_all = rows[i - 1].id.is_none();
                if after_all {
                    y += SPACING;
                    ui.fill(INSET, y, w, 1.0, inks.separator);
                    y += 1.0 + SPACING;
                } else {
                    y += SPACING;
                    ui.fill(INSET, y - 4.0, w, 1.0, inks.separator);
                }
            }
            y += 6.0 + display_row(ui, row, all, [cx + 6.0, y + 6.0, cw - 12.0]) + 6.0;
        }
        y - cy
    }))
}

/// One display, or all of them; returns the height inside its padding.
fn display_row(
    ui: &mut Ui<'_, '_, '_>,
    row: &model::Row,
    all: bool,
    [left, y, width]: [f32; 3],
) -> f32 {
    let view = ui.view;
    let (words, inks) = (view.words, ui.inks);
    let primary_ink = if row.waiting { inks.muted } else { inks.fg };
    if all {
        sun_icon(ui, left, y, primary_ink);
    } else {
        display_icon(ui, left, y, primary_ink);
    }
    let x = left + 32.0 + 18.0;
    let w = width - 32.0 - 18.0;
    let right = x + w;

    // The controls beside the name, from the right.
    let value = row.percent.map_or_else(
        || words.ctx("No value is known yet", "—"),
        |p| words.percent(p.into()),
    );
    let value_width = ui.measure(Family::Ui, BODY, &value).ceil();
    let range = row.limits.map(|(min, max)| {
        words.with(
            "Range limits",
            "%1%–%2%",
            &[&words.number(min), &words.number(max)],
        )
    });
    let range_width = range
        .as_ref()
        .map_or(0.0, |t| ui.measure(Family::Ui, BODY, t).ceil() + 48.0);
    let hint = Some(&row.state_text).filter(|t| !t.is_empty() && (all || !row.manual));
    let hint_width = hint.map_or(0.0, |t| ui.measure(Family::Ui, SMALL, t).ceil());
    let auto_width = if row.manual && !all { 38.0 } else { 0.0 };
    // A change made outside SunReactor, and the button that ends it.
    let hold = row.hold.map(|seconds| {
        let minutes = seconds.div_ceil(60);
        let short = if seconds < 60 {
            String::from("<1m")
        } else {
            format!("{minutes}m")
        };
        let long = if seconds < 60 {
            String::from("<1 min")
        } else {
            format!("{minutes} min")
        };
        (
            words.with("External brightness hold badge", "Held · %1", &[&short]),
            words.with(
                "External brightness hold tooltip",
                "Brightness was changed outside SunReactor; auto resumes in %1",
                &[&long],
            ),
        )
    });
    let hold_width = if hold.is_some() { 94.0 } else { 0.0 };
    let parts = [hold_width, auto_width, hint_width, range_width, value_width];
    let controls = parts.iter().filter(|p| **p > 0.0).sum::<f32>()
        + SPACING * (parts.iter().filter(|p| **p > 0.0).count() as f32 - 1.0);
    let tall = if (row.manual && !all) || range.is_some() {
        BUTTON
    } else {
        Ui::high(BODY)
    };

    let name_width = ui.measure(Family::Ui, BODY, &row.name);
    let stacked = w - controls < name_width.min(w / 2.0);
    let room = if stacked { w } else { w - controls - SPACING };
    let (device, most) = (ui.px(BODY), ui.px(room));
    let count = ui.s.wrap(Family::Ui, device, &row.name, most, 3).len() as f32;
    let name_height = count * Ui::high(BODY);
    let header = if stacked {
        name_height + SPACING + tall
    } else {
        name_height.max(tall)
    };
    let name_top = if stacked {
        y
    } else {
        y + ((header - name_height) / 2.0).round()
    };
    ui.lines(
        Family::Ui,
        BODY,
        &row.name,
        [x, name_top, room],
        3,
        Align::Left,
        primary_ink,
    );

    let middle = if stacked {
        y + name_height + SPACING + tall / 2.0
    } else {
        y + header / 2.0
    };
    let text_top = |size: f32| (middle - Ui::high(size) / 2.0).round();
    let mut at = right - value_width;
    ui.text(
        Family::Ui,
        BODY,
        &value,
        at,
        text_top(BODY),
        value_width,
        Align::Right,
        primary_ink,
    );
    if let (Some(id), Some(range)) = (&row.id, &range) {
        at -= range_width + SPACING;
        let id = Id::Limits(id.clone());
        let rect = [at, (middle - BUTTON / 2.0).round(), range_width, BUTTON];
        let ink = ui.face(&id, rect, row.expanded, true);
        if row.expanded {
            chevron(ui, at + 16.0, middle, true, ink);
        } else {
            sliders_icon(ui, at + 13.0, middle - 8.0, ink);
        }
        ui.text(
            Family::Ui,
            BODY,
            range,
            at + 37.0,
            text_top(BODY),
            range_width - 37.0,
            Align::Left,
            ink,
        );
        ui.area(id, rect, None, 0, true);
    }
    if let Some(hint) = hint {
        at -= hint_width + SPACING;
        let ink = if row.waiting || (row.reason.is_empty() && row.hint.is_empty()) {
            inks.muted
        } else {
            inks.warning
        };
        ui.text(
            Family::Ui,
            SMALL,
            hint,
            at,
            text_top(SMALL),
            hint_width,
            Align::Left,
            ink,
        );
        ui.tip(
            [at, text_top(SMALL), hint_width, Ui::high(SMALL)],
            row.notice.clone(),
        );
    }
    if row.manual && !all {
        at -= auto_width + SPACING;
        let id = Id::Auto(row.id.clone());
        let rect = [at, (middle - BUTTON / 2.0).round(), auto_width, BUTTON];
        let ink = ui.face(&id, rect, false, false);
        // An arrow back.
        let (ax, ay) = (at + auto_width / 2.0, middle);
        ui.path(
            &[
                (ax - 7.0, ay - 2.0),
                (ax + 3.0, ay - 2.0),
                (ax + 7.0, ay + 2.0),
                (ax + 3.0, ay + 6.0),
            ],
            Some(1.5),
            ink,
        );
        ui.path(
            &[
                (ax - 3.0, ay - 6.0),
                (ax - 7.0, ay - 2.0),
                (ax - 3.0, ay + 2.0),
            ],
            Some(1.5),
            ink,
        );
        ui.tip(rect, words.tr("Return this display to automatic"));
        ui.area(id, rect, None, 0, true);
    }
    if let (Some(monitor), Some((badge, said))) = (&row.id, hold) {
        at -= hold_width + SPACING;
        ui.text(
            Family::Ui,
            SMALL,
            &badge,
            at,
            text_top(SMALL),
            hold_width - 22.0,
            Align::Left,
            inks.warning,
        );
        let id = Id::ClearHold(monitor.clone());
        let rect = [at + hold_width - 18.0, middle - 9.0, 18.0, 18.0];
        ui.face(&id, rect, false, true);
        let cx = rect[0] + 9.0;
        for d in [-4.0, 4.0] {
            ui.path(
                &[(cx - 4.0, middle - d), (cx + 4.0, middle + d)],
                Some(1.5),
                inks.fg,
            );
        }
        ui.tip([at, middle - 9.0, hold_width, 18.0], said);
        ui.area(id, rect, None, 0, true);
    }
    let mut end = y + header;

    {
        end += SPACING;
        ui.slider(
            row.controllable.then(|| Id::Percent(row.id.clone())),
            row.percent,
            [0, 100],
            [x, end, w],
        );
        end += 20.0;
    }
    if let (true, Some(id), Some((min, max))) = (row.expanded, &row.id, row.limits) {
        end += SPACING;
        let labels = [
            words.ctx("Night minimum boundary", "Night minimum"),
            words.ctx("Day maximum boundary", "Day maximum"),
        ];
        let widest = labels
            .iter()
            .map(|t| ui.measure(Family::Ui, SMALL, t).ceil())
            .fold(0.0, f32::max)
            .min(w / 2.0);
        for (night, label) in [true, false].into_iter().zip(labels) {
            if night {
                // A crescent.
                ui.circle(x + 8.0, end + 10.0, 6.0, None, inks.fg);
                ui.circle(x + 11.0, end + 7.0, 5.0, None, inks.card);
            } else {
                ui.circle(x + 8.0, end + 10.0, 4.0, None, inks.fg);
                ui.circle(x + 8.0, end + 10.0, 7.0, Some(1.0), inks.fg);
            }
            let top = end + 2.0;
            ui.text(
                Family::Ui,
                SMALL,
                &label,
                x + 24.0,
                top,
                widest,
                Align::Left,
                inks.muted,
            );
            let value = if night { min } else { max };
            let (id, range) = if night {
                (Id::Min(id.clone()), [0, max])
            } else {
                (Id::Max(id.clone()), [min, 100])
            };
            let from = x + 24.0 + widest + SPACING;
            ui.slider(
                Some(id),
                Some(value),
                range,
                [from, end, right - 36.0 - SPACING - from],
            );
            ui.text(
                Family::Ui,
                SMALL,
                &words.percent(value.into()),
                right - 36.0,
                top,
                36.0,
                Align::Right,
                inks.fg,
            );
            end += 20.0;
        }
    }
    if !row.reason.is_empty() {
        end += SPACING;
        end += ui.lines(
            Family::Ui,
            12.0,
            &row.reason,
            [x, end, w],
            4,
            Align::Left,
            primary_ink,
        );
    }
    if !row.fix.is_empty() {
        // The command in its field, broken wherever it has to be.
        end += INSET;
        end += ui.command(&row.fix, [x, end, w]);
    }
    if !row.fix.is_empty() {
        end += INSET;
        let done = view.state.copied.as_deref() == Some(row.fix.as_str());
        let text = words.tr(if done { "Copied" } else { "Copy command" });
        let wide = ui.measure(Family::Ui, 12.0, &text).ceil() + 16.0;
        let rect = [x, end, wide, 25.0];
        ui.copy(Id::Copy(row.fix.clone()), &text, rect);
        end += 25.0;
    }
    (end - y).max(32.0)
}

fn automation(ui: &mut Ui<'_, '_, '_>, top: f32, w: f32) -> Option<f32> {
    let view = ui.view;
    let status = view.session.status.as_ref()?;
    let (words, inks) = (view.words, ui.inks);
    let chosen = model::choice(status);
    let labels: Vec<(Choice, String)> = Choice::ALL.map(|c| (c, c.label(words))).into();
    // The room is shared in proportion to what each would take by itself.
    let wants: Vec<f32> = labels
        .iter()
        .map(|(_, t)| ui.measure(Family::Ui, BODY, t).ceil() + 22.0)
        .collect();
    let arrow = 44.0;
    let room = w - arrow - 3.0 * SPACING;
    let total: f32 = wants.iter().sum();
    let mut x = INSET;
    for ((choice, text), want) in labels.into_iter().zip(wants) {
        let wide = (want * room / total).round();
        let rect = [x, top, wide, BUTTON];
        ui.button(Id::Mode(choice), &text, rect, chosen == choice, false);
        x += wide + SPACING;
    }
    let id = Id::PauseArrow;
    let rect = [INSET + w - arrow, top, arrow, BUTTON];
    let ink = ui.face(&id, rect, false, !view.state.pause_menu);
    chevron(ui, rect[0] + arrow / 2.0, top + BUTTON / 2.0, false, ink);
    ui.area(id, rect, None, 0, true);
    let mut y = top + BUTTON + SPACING;

    let text = model::mode_text(
        view.session,
        words,
        view.state.hinting,
        view.state.hint_on_slider,
    );
    let primary = if view.state.hinting {
        inks.warning
    } else {
        inks.fg
    };
    if !text.primary.is_empty() {
        y += ui.lines(
            Family::Ui,
            BODY,
            &text.primary,
            [INSET, y, w],
            2,
            Align::Left,
            primary,
        );
    }
    for line in [&text.schedule, &text.note] {
        if !line.is_empty() {
            y += 2.0;
            y += ui.lines(
                Family::Ui,
                SMALL,
                line,
                [INSET, y, w],
                2,
                Align::Left,
                inks.muted,
            );
        }
    }
    Some(y - top)
}

fn weather(ui: &mut Ui<'_, '_, '_>, top: f32, w: f32) -> Option<f32> {
    let view = ui.view;
    let status = view.session.status.as_ref()?;
    let report = status.weather.as_ref().filter(|w| w.enabled)?;
    let words = view.words;
    Some(ui.card(top, w, |ui, [x, top, w]| {
        let inks = ui.inks;
        let mut y = top;
        if let Some(city) = status.location_city.as_ref().filter(|c| !c.is_empty()) {
            ui.text(Family::Ui, HEADER, city, x, y, w, Align::Centre, inks.fg);
            y += Ui::high(HEADER) + 5.0;
        }

        // Temperature, the icon, wind.
        let fahrenheit = fahrenheit(status);
        let details = report.details;
        let third = ((w - 64.0 - 2.0 * SPACING) / 2.0).floor();
        let now = temperature(view, status).map(|t| t.1);
        let feels = details.feels_like.map_or_else(
            || words.tr("Temperature"),
            |t| {
                words.with(
                    "Apparent temperature, compact",
                    "Feels like %1°",
                    &[&words.number(rounded(t, fahrenheit))],
                )
            },
        );
        let wind = details.wind_speed_mps.map(|speed| {
            words.with(
                "Wind speed in metres per second",
                "%1 m/s",
                &[&format!("{speed:.1}")],
            )
        });
        let readings = [
            (now, feels, x),
            (
                wind,
                words.ctx("Weather details: wind speed", "Wind"),
                x + w - third,
            ),
        ];
        for (value, name, at) in readings {
            let Some(value) = value else {
                continue;
            };
            let value_top = y + 14.0;
            ui.text(
                Family::UiStrong,
                HEADER,
                &value,
                at,
                value_top,
                third,
                Align::Centre,
                inks.fg,
            );
            ui.text(
                Family::Ui,
                SMALL,
                &name,
                at,
                value_top + Ui::high(HEADER),
                third,
                Align::Centre,
                inks.muted,
            );
        }
        let condition = if model::has_reading(status) {
            model::condition_name(report.condition)
        } else {
            "unknown"
        };
        let night = model::has_reading(status) && model::night(status);
        ui.glyph(condition, night, [x + ((w - 64.0) / 2.0).round(), y], 64.0);
        y += 64.0 + 5.0;

        let label = model::condition_label(words, report.condition);
        y += ui.lines(
            Family::Ui,
            BODY,
            &label,
            [x, y, w],
            2,
            Align::Centre,
            inks.fg,
        );
        let effect = model::effect(words, status);
        if !effect.is_empty() {
            y += 6.0;
            y += ui.lines(
                Family::Ui,
                SMALL,
                &effect,
                [x, y, w],
                3,
                Align::Centre,
                inks.muted,
            );
        }

        let mut extras = Vec::new();
        if let Some(humidity) = details.humidity_percent {
            extras.push((
                words.ctx("Weather details: relative humidity", "Humidity"),
                words.percent(humidity.into()),
            ));
        }
        if let Some(air) = details.air_quality.map(|a| a.us_aqi) {
            extras.push((
                words.ctx("Weather details: US EPA air quality index", "Air quality"),
                air.to_string(),
            ));
        }
        if !extras.is_empty() {
            y += 4.0 + SPACING;
            let wide = ((w - SPACING * (extras.len() as f32 - 1.0)) / extras.len() as f32).floor();
            for (i, (name, value)) in extras.iter().enumerate() {
                let text = words.with(
                    "Weather reading: its name, then its value",
                    "%1 %2",
                    &[name, value],
                );
                ui.text(
                    Family::Ui,
                    SMALL,
                    &text,
                    x + i as f32 * (wide + SPACING),
                    y,
                    wide,
                    Align::Centre,
                    inks.muted,
                );
            }
            y += Ui::high(SMALL);
        }
        y - top
    }))
}

/// A temperature in whole degrees of the chosen unit.
fn rounded(celsius: f32, fahrenheit: bool) -> i64 {
    let value = if fahrenheit {
        celsius * 1.8 + 32.0
    } else {
        celsius
    };
    value.round() as i64
}

fn forecast(ui: &mut Ui<'_, '_, '_>, top: f32, w: f32) -> Option<f32> {
    let view = ui.view;
    let status = view.session.status.as_ref()?;
    status.weather.as_ref().filter(|w| w.enabled)?;
    let points = model::upcoming(status, 5);
    if points.is_empty() {
        return None;
    }
    let words = view.words;
    Some(ui.card(top, w, |ui, [x, y, w]| {
        let inks = ui.inks;
        let slots = points.len() as f32;
        let wide = (w - SPACING * (slots - 1.0)) / slots;
        let icon = y + Ui::high(SMALL);
        for (i, point) in points.iter().enumerate() {
            let at = x + i as f32 * (wide + SPACING);
            ui.text(
                Family::Ui,
                SMALL,
                &words.time(point.dt_epoch_s),
                at,
                y,
                wide,
                Align::Centre,
                inks.muted,
            );
            ui.glyph(
                model::condition_name(point.condition),
                point.day_phase == Some(sunreactor::weather::WeatherDayPhase::Night),
                [at + ((wide - 32.0) / 2.0).round(), icon],
                32.0,
            );
            let degrees = words.with(
                "Temperature in degrees, compact",
                "%1°",
                &[&words.number(rounded(point.temperature, fahrenheit(status)))],
            );
            ui.text(
                Family::Ui,
                BODY,
                &degrees,
                at,
                icon + 32.0,
                wide,
                Align::Centre,
                inks.fg,
            );
        }
        Ui::high(SMALL) + 32.0 + Ui::high(BODY)
    }))
}

fn suntimes(ui: &mut Ui<'_, '_, '_>, top: f32, w: f32) -> Option<f32> {
    let view = ui.view;
    let status = view.session.status.as_ref()?;
    let (rise, set) = (status.sunrise_epoch_s?, status.sunset_epoch_s?);
    let words = view.words;
    let noon = view
        .session
        .curve
        .as_ref()
        .and_then(|c| c.sun.solar_noon)
        .and_then(|t| u64::try_from(t).ok())
        .unwrap_or(0);
    let entries = [
        (words.tr("Sunrise"), rise),
        (words.tr("Solar noon"), noon),
        (words.tr("Sunset"), set),
    ];
    Some(ui.card(top, w, |ui, [x, y, w]| {
        let inks = ui.inks;
        let next = entries
            .iter()
            .map(|e| e.1)
            .find(|&t| t > status.now_epoch_s);
        let wide = ((w - 2.0 * 18.0) / 3.0).floor();
        for (i, (label, epoch)) in entries.iter().enumerate() {
            let at = x + i as f32 * (wide + 18.0);
            ui.text(
                Family::Ui,
                SMALL,
                label,
                at,
                y,
                wide,
                Align::Centre,
                inks.muted,
            );
            let family = if next == Some(*epoch) {
                Family::UiStrong
            } else {
                Family::Ui
            };
            ui.text(
                family,
                BODY,
                &words.time(*epoch),
                at,
                y + Ui::high(SMALL),
                wide,
                Align::Centre,
                inks.fg,
            );
        }
        let track = y + Ui::high(SMALL) + Ui::high(BODY) + SPACING;
        let progress = if set > rise {
            ((status.now_epoch_s as f64 - rise as f64) / (set - rise) as f64).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let daylight = status.now_epoch_s >= rise && status.now_epoch_s < set;
        ui.round(x, track + 7.0, w, 2.0, 1.0, inks.separator);
        let done = if daylight { inks.accent } else { inks.stroke };
        ui.round(x, track + 7.0, w * progress, 2.0, 1.0, done);
        let at = x + (progress * (w - 16.0)).round();
        ui.circle(at + 8.0, track + 8.0, 7.0, None, inks.card);
        ui.glyph("clear", !daylight, [at, track], 16.0);
        track + 16.0 - y
    }))
}

/// The scrollbar of a page that does not fit, `height` device pixels from
/// (`x`, `top`).
pub fn scrollbar(s: &mut Scene<'_>, view: &View<'_>, x: f32, top: f32, height: f32, content: f32) {
    let inks = inks(view);
    let scale = view.settings.scale;
    let px = |v: f32| (v * scale).round();
    let lane = height - 2.0 * px(6.0);
    let thumb = (lane * height / content).round().max(px(24.0));
    let room = content - height;
    let at = px(6.0) + ((lane - thumb) * view.state.scroll / room.max(1.0)).round();
    let ink = inks.bg.mix(inks.fg, 0.35);
    // The line that sets the scrollbar apart from the page.
    s.fill(
        x + px(1.0),
        top,
        px(1.0).max(1.0),
        height,
        inks.bg.mix(inks.fg, 0.15),
    );
    s.round(x + px(7.0), top + at, px(6.0), thumb, px(3.0), ink);
    let track = Track {
        zero: top + px(6.0) + thumb / 2.0,
        travel: (lane - thumb).max(1.0),
        from: 0,
        to: 100,
    };
    s.area(
        Id::Scrollbar,
        [x, top, px(19.0), height],
        Some(track),
        0,
        false,
    );
}
