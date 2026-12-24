//! The `handheld` theme: the widget's pixel skin for it, art pixel for art
//! pixel (`skins/pixel/*.qml`, `PixelChrome.js`).

use chrono::{Local, TimeZone, Timelike};
use sunreactor::ipc::StatusResponse;

use crate::canvas::Color;
use crate::cards;
use crate::model::{self, Choice, Page};
use crate::pixel::{sprite_frame, Curve, CurveInks, Grid};
use crate::scene::{color, Id, Scene, Track, View};

struct Inks {
    paper: Color,
    ink: Color,
    mid: Color,
    dim: Color,
}

fn inks(view: &View<'_>) -> Inks {
    let shades = &view.theme.widget.shades;
    let shade = |i: usize| shades.get(i).copied().map_or(Color::rgb(0x88_88_88), color);
    Inks {
        paper: shade(3),
        ink: shade(0),
        mid: shade(2),
        dim: shade(1),
    }
}

/// Device pixels per art pixel: the widget's fine grid.
pub fn unit(scale: f32) -> f32 {
    (2.0 * 0.75 * scale).round().max(1.0)
}

pub struct Metrics {
    pub width: f32,
    pub inset: f32,
    pub gutter: f32,
    pub max_height: f32,
    pub min_height: f32,
}

pub fn metrics(scale: f32) -> Metrics {
    Metrics {
        width: (342.0 * scale).floor(),
        inset: (4.0 * scale).round(),
        gutter: 7.0 * unit(scale),
        max_height: (612.0 * scale).round(),
        min_height: (252.0 * scale).round(),
    }
}

/// One panel with its title; `body` draws into its content box and returns how
/// tall it was. Returns the panel's height in art pixels.
fn panel(
    s: &mut Scene<'_>,
    view: &View<'_>,
    grid: Grid,
    w: f32,
    title: &str,
    body: impl FnOnce(&mut Scene<'_>, Grid, f32) -> f32,
) -> f32 {
    let inks = inks(view);
    let title = view.words.upper(title);
    let heading = grid.fit(s, &title, 1.0, (w - 48.0).max(8.0));
    // The frame goes under the content, but its height follows from it.
    let below = s.ops.len();
    let height = 14.0 + body(s, grid.at(7.0, 14.0), w - 14.0) + 6.0;
    let content = s.ops.split_off(below);
    grid.fill(s, 2.0, 6.0, w - 4.0, height - 8.0, inks.paper);
    grid.ring(s, 0.0, 4.0, w, height - 4.0, inks.ink, 2);
    grid.ring(s, 1.0, 5.0, w - 2.0, height - 6.0, inks.ink, 1);
    grid.ring(s, 3.0, 7.0, w - 6.0, height - 10.0, inks.mid, 1);
    if heading.width > 0.0 {
        grid.fill(s, 6.0, 0.0, heading.width + 4.0, 11.0, inks.paper);
    }
    grid.draw(s, &heading, 8.0, Grid::rise(&title).max(1.0), inks.ink);
    s.ops.extend(content);
    height
}

/// A choice in a list (with the cursor) or a framed button. Returns its size.
struct Button<'a> {
    id: Id,
    text: &'a str,
    choice: bool,
    checked: bool,
    caret: bool,
}

impl Button<'_> {
    fn size(&self, s: &mut Scene<'_>, grid: Grid) -> (f32, f32) {
        let text = grid.measure(s, self.text);
        if self.choice {
            (8.0 + text, 10.0)
        } else if self.caret {
            (16.0, 11.0)
        } else {
            (text + 8.0, 11.0)
        }
    }

    fn draw(self, s: &mut Scene<'_>, view: &View<'_>, grid: Grid, x: f32, y: f32) {
        let inks = inks(view);
        let (w, h) = self.size(s, grid);
        let down = view.pressed(&self.id) || (self.checked && !self.choice);
        let framed = !self.choice;
        if framed && down {
            grid.fill(s, x, y, w, h, inks.ink);
        } else if framed {
            grid.ring(s, x, y, w, h, inks.ink, 1);
        }
        let ink = if framed && down { inks.paper } else { inks.ink };
        let top = y + ((h - 7.0) / 2.0).floor();
        let focused = view.focused(&self.id);
        if self.choice && (self.checked || focused || view.pressed(&self.id)) {
            let cursor = if self.checked { inks.ink } else { inks.dim };
            grid.text(s, "▶", x, top, cursor);
        }
        let lead = if self.choice { 8.0 } else { 4.0 };
        let text = grid.label(s, self.text, 1.0);
        grid.draw(s, &text, x + lead, top, ink);
        if self.caret {
            let (cx, cy) = (x + 8.0, y + ((h - 4.0) / 2.0).floor());
            for i in 0..4 {
                let i = i as f32;
                grid.fill(s, cx - 3.0 + i, cy + i, 7.0 - 2.0 * i, 1.0, ink);
            }
        }
        if focused {
            let under = if framed { h - 3.0 } else { h - 1.0 };
            grid.fill(
                s,
                x + lead,
                y + under,
                text.width,
                1.0,
                if framed && down { inks.paper } else { inks.ink },
            );
        }
        let k = grid.k;
        s.hit(self.id, grid.x + x * k, grid.y + y * k, w * k, h * k);
    }
}

struct Slider {
    id: Option<Id>,
    value: Option<u8>,
    from: u8,
    to: u8,
    marks: Option<(u8, u8)>,
}

impl Slider {
    fn draw(self, s: &mut Scene<'_>, view: &View<'_>, grid: Grid, x: f32, y: f32, w: f32) {
        let inks = inks(view);
        let h = 8.0;
        let travel = (w - 4.0).max(1.0);
        let at = |p: u8| 2.0 + (f32::from(p.min(100)) * travel / 100.0).round();
        let touched = self
            .id
            .as_ref()
            .is_some_and(|id| view.focused(id) || view.pressed(id));
        grid.ring(s, x, y, w, h, inks.ink, 2);
        if touched {
            grid.ring(s, x - 2.0, y - 2.0, w + 4.0, h + 4.0, inks.ink, 3);
        }
        if let Some(value) = self.value {
            grid.fill(s, x + 2.0, y + 2.0, at(value) - 2.0, h - 4.0, inks.ink);
        }
        for mark in self.marks.into_iter().flat_map(|(a, b)| [a, b]) {
            grid.fill(s, x + at(mark) - 1.0, y + 1.0, 1.0, h - 2.0, inks.mid);
        }
        if let (Some(id), Some(value)) = (self.id, self.value) {
            let k = grid.k;
            let track = Track {
                zero: grid.x + (x + 2.0) * k,
                travel: travel * k,
                from: self.from,
                to: self.to,
            };
            s.area(
                id,
                [grid.x + x * k, grid.y + y * k, w * k, h * k],
                Some(track),
                value,
                true,
            );
        }
    }
}

fn percent(view: &View<'_>, value: Option<u8>) -> String {
    value.map_or_else(|| view.words.no_percent(), |v| view.words.percent(v.into()))
}

/// A logical length as a whole number of art pixels, in device px; the
/// widget's `snapped`.
fn snapped(scale: f32, v: f32) -> f32 {
    let k = unit(scale);
    (v * scale / k).round().max(1.0) * k
}

/// A logical position as Qt's layouts round it: to the nearest pixel, a half
/// downwards.
fn whole(v: f32) -> f32 {
    (v - 0.01).round()
}

/// The tabs, the lamp and the theme button. Returns where the page begins.
pub fn header(s: &mut Scene<'_>, view: &View<'_>, width: f32) -> f32 {
    let inks = inks(view);
    let scale = view.settings.scale;
    let m = metrics(scale);
    let k = unit(scale);
    let palette = view.palette();
    // The layout is in logical pixels, as Qt's is.
    let device = |logical: f32| (logical * scale).round();
    let button = snapped(scale, 28.0);
    let lamp = (8.0 * scale).round();
    let tabs_width = width - 2.0 * m.inset - device(whole(8.0 + 4.0 + button / scale));
    let art = (tabs_width / k).floor();
    let top = (4.0 * scale).round();
    let grid = Grid {
        k,
        x: m.inset,
        y: top,
    };

    let hint = view
        .session
        .status
        .as_ref()
        .and_then(|st| temperature(view, st))
        .map(|t| t.1);
    let entries: Vec<(Page, String, Option<String>)> = Page::ALL
        .iter()
        .map(|&page| {
            let hint = hint.clone().filter(|_| page == Page::Weather);
            (page, view.words.upper(&page.title(view.words)), hint)
        })
        .collect();
    let mut all = -4.0;
    for (_, text, hint) in &entries {
        let chars = text.chars().count() + hint.as_ref().map_or(0, |h| h.chars().count() + 1);
        all += chars as f32 * 8.0 + 12.0;
    }
    let hints = all <= art;
    let captions: Vec<(Page, String)> = entries
        .into_iter()
        .map(|(page, text, hint)| match hint.filter(|_| hints) {
            Some(hint) => (page, format!("{text} {}", view.words.upper(&hint))),
            None => (page, text),
        })
        .collect();

    // As a Flow lays them out.
    let mut placed = Vec::new();
    let (mut x, mut y) = (0.0, 0.0);
    for (page, caption) in captions {
        let w = grid.measure(s, &caption) + 8.0;
        if x > 0.0 && x + w > art {
            (x, y) = (0.0, y + 20.0);
        }
        placed.push((page, caption, x, y, w));
        x += w + 4.0;
    }
    let height = y + 16.0;
    let tabs_high = height * k / scale;
    let row_high = tabs_high.max(button / scale);
    let grid = Grid {
        y: device(4.0 + ((row_high - tabs_high) / 2.0).round()),
        ..grid
    };
    grid.fill(s, 0.0, 0.0, art, height, inks.paper);
    grid.fill(s, 0.0, height - 1.0, art, 1.0, inks.ink);
    for (page, caption, x, y, w) in placed {
        let id = Id::Tab(page);
        if view.page() == page {
            grid.text(s, "▶", x, y + 4.0, inks.ink);
        }
        let label = grid.label(s, &caption, 1.0);
        grid.draw(s, &label, x + 8.0, y + 4.0, inks.ink);
        if view.focused(&id) {
            grid.fill(s, x + 8.0, y + 12.0, label.width, 1.0, inks.ink);
        }
        s.hit(id, grid.x + x * k, grid.y + y * k, w * k, 16.0 * k);
    }

    let lamp_color = match view.session.status.as_ref().map(model::choice) {
        Some(Choice::Paused) => color(palette.text_muted),
        Some(Choice::Manual) => color(palette.warning),
        _ => color(palette.success),
    };
    s.fill(
        m.inset + tabs_width,
        device(4.0 + ((row_high - lamp / scale) / 2.0).round()),
        lamp,
        lamp,
        lamp_color,
    );
    let at = device(4.0 + ((row_high - lamp / scale) / 2.0).round());
    s.tip(
        [m.inset + tabs_width, at, lamp, lamp],
        cards::lamp_tip(view),
    );
    theme_button(
        s,
        view,
        width - m.inset - button,
        device(4.0 + ((row_high - button / scale) / 2.0).round()),
    );
    device(whole(4.0 + row_high + 8.0))
}

fn theme_button(s: &mut Scene<'_>, view: &View<'_>, x: f32, y: f32) {
    let palette = view.palette();
    let shades = &view.theme.widget.shades;
    let scale = view.settings.scale;
    let px = |v: f32| snapped(scale, v);
    let line_width = scale.floor().max(1.0);
    let (boxed, inset) = (px(24.0), px((px(28.0) - px(24.0)) / 2.0 / scale));
    let id = Id::ThemeButton;
    let active = view.focused(&id) || view.hovered(&id) || view.state.picker;
    let fg = color(palette.fg);
    if view.state.picker || view.pressed(&id) {
        s.fill(x + inset, y + inset, boxed, boxed, fg.alpha(0.25));
    } else if view.hovered(&id) {
        s.fill(x + inset, y + inset, boxed, boxed, fg.alpha(0.08));
    }
    let line = if active {
        fg
    } else {
        color(palette.border_inactive)
    };
    s.frame(x + inset, y + inset, boxed, boxed, 0.0, line_width, line);
    let cell = px(6.5);
    let at = px((px(28.0) - 2.0 * cell) / 2.0 / scale);
    s.frame(
        x + at - 1.0,
        y + at - 1.0,
        2.0 * cell + 2.0,
        2.0 * cell + 2.0,
        0.0,
        1.0,
        color(palette.text_muted),
    );
    for (i, shade) in [0, 3, 1, 2].into_iter().enumerate() {
        let c = shades.get(shade).copied().map_or(fg, color);
        s.fill(
            x + at + (i % 2) as f32 * cell,
            y + at + (i / 2) as f32 * cell,
            cell,
            cell,
            c,
        );
    }
    let badge = px(10.0);
    let bx = x + px(28.0) - badge;
    s.fill(bx, y, badge, badge, color(palette.bg));
    s.frame(
        bx,
        y,
        badge,
        badge,
        0.0,
        1.0,
        color(palette.border_inactive),
    );
    let dot = px(4.0);
    let off = ((badge - dot) / 2.0).round();
    s.fill(bx + off, y + off, dot, dot, fg);
    s.tip([x, y, px(28.0), px(28.0)], cards::theme_tip(view));
    s.hit(id, x, y, px(28.0), px(28.0));
}

fn temperature(view: &View<'_>, status: &StatusResponse) -> Option<(String, String)> {
    let weather = status.weather.as_ref().filter(|w| w.enabled)?;
    let fahrenheit = matches!(
        status.temperature_unit,
        Some(sunreactor::config::TemperatureUnit::Fahrenheit)
    );
    weather
        .temperature
        .map(|t| view.words.temperature(t, fahrenheit))
}

type Module = fn(&mut Scene<'_>, &View<'_>, Grid, f32) -> Option<f32>;

/// The modules of the shown page, `width` device pixels wide from (`x`, `top`).
/// Returns their height.
pub fn page(s: &mut Scene<'_>, view: &View<'_>, x: f32, top: f32, width: f32) -> f32 {
    let k = unit(view.settings.scale);
    let art = (width / k).floor();
    let gap = (8.0 * view.settings.scale).round();
    let modules: &[(&str, Module)] = match view.page() {
        Page::Brightness => &[
            ("curve", curve),
            ("displays", displays),
            ("automation", automation),
        ],
        Page::Weather => &[
            ("weather", weather),
            ("forecast", forecast),
            ("suntimes", suntimes),
        ],
    };
    // Positions in logical pixels, from the page's own.
    let scale = view.settings.scale;
    let from = (top / scale).round();
    let at = |logical: f32| ((from + logical) * scale).round() - (from * scale).round();
    let mut y = 0.0;
    for (name, draw) in modules {
        if !view.has(name) {
            continue;
        }
        let grid = Grid {
            k,
            x,
            y: top + at(y),
        };
        if let Some(height) = draw(s, view, grid, art) {
            y += (height * k / scale).ceil() + 8.0;
        }
    }
    let mut height = at((y - 8.0).max(0.0));
    if view.page() == Page::Weather {
        height += gap + (10.0 * view.settings.scale).round();
    }
    height
}

fn curve(s: &mut Scene<'_>, view: &View<'_>, grid: Grid, w: f32) -> Option<f32> {
    let curves = model::curves(view.session);
    if curves.is_empty() {
        return None;
    }
    let status = view.session.status.as_ref()?;
    let inks = inks(view);
    let words = view.words;
    let title = words.ctx("Title of the day curve panel", "Today");
    let chip = view.chip(curves.len());
    Some(panel(s, view, grid, w, &title, |s, grid, w| {
        let mut y = 0.0;
        if curves.len() > 1 {
            let mut x = 0.0;
            let all = (None, words.ctx("Show the curves of every display", "All"));
            let chips = curves
                .iter()
                .enumerate()
                .map(|(i, c)| (Some(i), model::short_name(&c.monitor_id)))
                .chain(std::iter::once(all));
            for (value, text) in chips {
                let button = Button {
                    id: Id::Chip(value),
                    text: &text,
                    choice: true,
                    checked: chip == value,
                    caret: false,
                };
                let (bw, _) = button.size(s, grid);
                if x > 0.0 && x + bw > w {
                    (x, y) = (0.0, y + 18.0);
                }
                button.draw(s, view, grid, x, y);
                x += bw + 8.0;
            }
            y += 14.0;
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
        let value = scrub
            .filter(|_| chip.is_some())
            .map_or(target, |t| model::value_at(&shown.samples, t, false));
        let big = value.map_or_else(|| words.no_percent(), |v| words.percent(v.round() as i32));
        let hero = grid.label(s, &big, 2.0);
        grid.draw(s, &hero, 0.0, y, inks.ink);
        let applied = chip.and_then(|_| {
            status
                .monitors
                .iter()
                .find(|m| m.logical_id == shown.monitor_id)?
                .last_applied_percent
        });
        let facts = hero.width + 8.0;
        let heading = match scrub {
            Some(t) => words.time_tight(t as u64),
            None if chip.is_none() => words.ctx("Show the curves of every display", "All"),
            None => words.ctx("The curve's brightness right now", "Now"),
        };
        let label = grid.fit(s, &heading, 1.0, w - facts);
        grid.draw(s, &label, facts, y, inks.ink);
        let second = if scrub.is_some() {
            None
        } else if cost >= 1.0 {
            Some(words.with(
                "Brightness the weather takes away",
                "Weather −%1%",
                &[&words.number(cost.round() as i64)],
            ))
        } else {
            applied.map(|a| {
                words.with(
                    "Brightness the display has right now",
                    "Set %1%",
                    &[&words.number(a)],
                )
            })
        };
        if let Some(second) = second {
            let label = grid.fit(s, &second, 1.0, w - facts);
            grid.draw(s, &label, facts, y + 10.0, inks.dim);
        }
        y += 18.0 + 4.0;

        let plot = grid.at(0.0, y);
        let overlays = [inks.ink, inks.ink, inks.dim, inks.ink];
        Curve {
            samples: if chip.is_some() { &shown.samples } else { &[] },
            overlays: if chip.is_some() {
                Vec::new()
            } else {
                curves
                    .iter()
                    .enumerate()
                    .map(|(i, c)| (c.samples.as_slice(), overlays[i % 4]))
                    .collect()
            },
            t0,
            t1,
            now,
            applied,
            limits: chip.map(|_| (shown.min_pct, shown.max_pct)),
        }
        .draw(
            s,
            plot,
            w as usize,
            32,
            &CurveInks {
                paper: inks.paper,
                line: inks.ink,
                area: inks.mid,
                cost: inks.dim,
                band: inks.dim,
            },
        );
        let x_at = |t: f64| ((t - t0) / (t1 - t0).max(1.0) * f64::from(w)).floor() as f32;
        if let Some(t) = scrub {
            plot.fill(s, x_at(t).clamp(0.0, w - 1.0), 0.0, 1.0, 32.0, inks.ink);
        }
        s.area(
            Id::Plot,
            [plot.x, plot.y, w * grid.k, 32.0 * grid.k],
            None,
            0,
            false,
        );
        y += 32.0 + 4.0;
        for hour in [0, 6, 12, 18, 24] {
            let label = grid.label(s, &words.hour_mark(hour), 1.0);
            let x = x_at(t0 + f64::from(hour) * 3600.0) - (label.width / 2.0).floor();
            if x >= 0.0 && x + label.width <= w {
                grid.draw(s, &label, x, y, inks.dim);
            }
        }
        y + 8.0
    }))
}

fn displays(s: &mut Scene<'_>, view: &View<'_>, grid: Grid, w: f32) -> Option<f32> {
    let rows = model::rows(view.session, view.words, &view.state.expanded);
    if rows.is_empty() {
        return None;
    }
    let inks = inks(view);
    let words = view.words;
    let title = words.ctx("Title of the displays panel", "Displays");
    Some(panel(s, view, grid, w, &title, |s, grid, w| {
        let full = percent(view, Some(100));
        let value_width = grid.measure(s, &full).max(32.0);
        let mut y = 0.0;
        for (i, row) in rows.iter().enumerate() {
            if i > 0 {
                y += 4.0;
            }
            // The actions beside the name: the tag, "Auto" and the limits.
            let auto = words.ctx("Return to automatic solar tracking", "Auto");
            let range = row.limits.map(|(min, max)| {
                words.with(
                    "Range limits, compact",
                    "%1–%2",
                    &[&words.number(min), &words.number(max)],
                )
            });
            let mut actions: Vec<(Option<Button<'_>>, f32, f32)> = Vec::new();
            if !row.hint.is_empty() {
                let width = grid.measure(s, &row.hint);
                actions.push((None, width, 8.0));
            }
            if row.manual {
                let button = Button {
                    id: Id::Auto(row.id.clone()),
                    text: &auto,
                    choice: false,
                    checked: false,
                    caret: false,
                };
                let (bw, bh) = button.size(s, grid);
                actions.push((Some(button), bw, bh));
            }
            if let (Some(id), Some(range), false) = (&row.id, &range, row.hidden) {
                let button = Button {
                    id: Id::Limits(id.clone()),
                    text: range,
                    choice: false,
                    checked: row.expanded,
                    caret: false,
                };
                let (bw, bh) = button.size(s, grid);
                actions.push((Some(button), bw, bh));
            }
            let across = actions.iter().map(|a| a.1 + 6.0).sum::<f32>() - 6.0;
            let across = across.max(0.0);
            let tall = actions.iter().fold(0.0_f32, |h, a| h.max(a.2));
            let natural = grid.measure(s, &row.name);
            let wrapped = across > 0.0 && natural + 8.0 + across > w;
            let room = if wrapped || across == 0.0 {
                w
            } else {
                w - across - 8.0
            };
            let name = grid.lines(s, &row.name, room, 2);
            let name_height = name.len() as f32 * 10.0 - 2.0;
            let head = if wrapped {
                name_height + 2.0 + tall
            } else {
                name_height.max(tall)
            };
            let top = if wrapped {
                0.0
            } else {
                ((head - name_height) / 2.0).floor()
            };
            let row_ink = if row.waiting { inks.dim } else { inks.ink };
            for (line, label) in name.iter().enumerate() {
                grid.draw(s, label, 0.0, y + top + line as f32 * 10.0, row_ink);
            }
            let mut x = w - across;
            for (button, bw, _) in actions {
                match button {
                    Some(button) => button.draw(s, view, grid, x, y + head - tall),
                    None => {
                        let at = y + head - tall + ((tall - 7.0) / 2.0).floor();
                        grid.text(s, &row.hint, x, at, row_ink);
                        let rect = [
                            grid.x + x * grid.k,
                            grid.y + at * grid.k,
                            bw * grid.k,
                            8.0 * grid.k,
                        ];
                        s.tip(rect, row.notice.clone());
                    }
                }
                x += bw + 6.0;
            }
            y += head;

            if !row.reason.is_empty() {
                y += 2.0;
                let lines = grid.lines(s, &row.reason, w, 4);
                for (line, label) in lines.iter().enumerate() {
                    grid.draw(s, label, 0.0, y + line as f32 * 10.0, row_ink);
                }
                y += lines.len() as f32 * 10.0 - 2.0;
            }
            if !row.fix.is_empty() {
                y += 2.0;
                let lines = grid.lines(s, &row.fix, w, 8);
                for (line, label) in lines.iter().enumerate() {
                    grid.draw(s, label, 0.0, y + line as f32 * 10.0, inks.ink);
                }
                y += lines.len() as f32 * 10.0;
                let done = view.state.copied.as_deref() == Some(row.fix.as_str());
                let text = words.tr(if done { "Copied" } else { "Copy command" });
                Button {
                    id: Id::Copy(row.fix.clone()),
                    text: &text,
                    choice: false,
                    checked: false,
                    caret: false,
                }
                .draw(s, view, grid, 0.0, y);
                y += 11.0;
            }
            if !row.hidden {
                y += 2.0;
                let control = row.id.clone();
                Slider {
                    id: row.controllable.then_some(Id::Percent(control)),
                    value: row.percent,
                    from: 0,
                    to: 100,
                    marks: row.limits,
                }
                .draw(s, view, grid, 0.0, y, w - value_width - 8.0);
                let text = row
                    .percent
                    .map_or_else(|| String::from("--"), |p| words.percent(p.into()));
                let label = grid.label(s, &text, 1.0);
                grid.draw(s, &label, w - label.width, y, row_ink);
                y += 8.0;
            }
            if let (true, Some(id), Some((min, max))) = (row.expanded, &row.id, row.limits) {
                for night in [true, false] {
                    y += 2.0;
                    let text = if night {
                        words.ctx("Night minimum boundary, compact", "Night")
                    } else {
                        words.ctx("Day maximum boundary, compact", "Day")
                    };
                    let slider_y = y + 4.0;
                    let label = grid.fit(s, &text, 1.0, 44.0);
                    grid.draw(s, &label, 0.0, slider_y, inks.dim);
                    let value = if night { min } else { max };
                    Slider {
                        id: Some(if night {
                            Id::Min(id.clone())
                        } else {
                            Id::Max(id.clone())
                        }),
                        value: Some(value),
                        from: if night { 0 } else { min },
                        to: if night { max } else { 100 },
                        marks: None,
                    }
                    .draw(
                        s,
                        view,
                        grid,
                        48.0,
                        slider_y,
                        w - 48.0 - value_width - 8.0,
                    );
                    let text = words.percent(value.into());
                    let label = grid.label(s, &text, 1.0);
                    grid.draw(s, &label, w - label.width, slider_y, inks.ink);
                    y += 12.0;
                }
            }
        }
        y
    }))
}

fn automation(s: &mut Scene<'_>, view: &View<'_>, grid: Grid, w: f32) -> Option<f32> {
    let status = view.session.status.as_ref()?;
    let inks = inks(view);
    let words = view.words;
    let title = words.ctx("Title of the automation panel", "Mode");
    Some(panel(s, view, grid, w, &title, |s, grid, w| {
        let chosen = model::choice(status);
        let mut y = 0.0;
        for choice in Choice::ALL {
            let text = choice.label(words);
            let button = Button {
                id: Id::Mode(choice),
                text: &text,
                choice: true,
                checked: chosen == choice,
                caret: false,
            };
            let (bw, _) = button.size(s, grid);
            button.draw(s, view, grid, 0.0, y);
            if choice == Choice::Paused {
                Button {
                    id: Id::PauseArrow,
                    text: "",
                    choice: false,
                    checked: false,
                    caret: true,
                }
                .draw(s, view, grid, bw + 6.0, y - 1.0);
            }
            // A row is 10 high (11 with the arrow), 1 apart.
            y += 11.0;
        }
        y += 4.0;
        let text = model::mode_text(
            view.session,
            words,
            view.state.hinting,
            view.state.hint_on_slider,
        );
        let mut first = true;
        for line in text.lines() {
            let lines = grid.lines(s, line, w, 3);
            if !std::mem::take(&mut first) {
                y += 2.0;
            }
            for (i, label) in lines.iter().enumerate() {
                grid.draw(s, label, 0.0, y + i as f32 * 10.0, inks.ink);
            }
            y += lines.len() as f32 * 10.0 - 2.0;
        }
        y
    }))
}

fn weather_colors(view: &View<'_>, frame: usize) -> [Color; 10] {
    let shades = &view.theme.widget.shades;
    let shade = |i: usize| shades.get(i).copied().map_or(Color::rgb(0x88_88_88), color);
    let mut tones = [0, 3, 2, 1, 0, 3, 0, 0, 0, 0];
    // Clear days and snow keep a light core; lightning stays dark.
    match frame {
        0 | 9 => tones[1] = 0,
        8 => tones[5] = 0,
        _ => {}
    }
    let mut colors = tones.map(shade);
    colors[0] = Color::CLEAR;
    colors
}

fn weather(s: &mut Scene<'_>, view: &View<'_>, grid: Grid, w: f32) -> Option<f32> {
    let status = view.session.status.as_ref()?;
    let weather = status.weather.as_ref().filter(|w| w.enabled)?;
    let inks = inks(view);
    let words = view.words;
    let title = words.ctx("Title of the weather panel", "Weather");
    Some(panel(s, view, grid, w, &title, |s, grid, w| {
        let reading = model::has_reading(status);
        let frame = if reading {
            sprite_frame(
                model::condition_name(weather.condition),
                model::night(status),
            )
        } else {
            12
        };
        let colors = weather_colors(view, frame);
        grid.sprite(s, frame, 0.0, 0.0, &colors);
        let degrees =
            temperature(view, status).map_or_else(|| String::from("--"), |t| format!("{}°", t.0));
        let temp = grid.label(s, &degrees, 2.0);
        let x = 16.0 + 8.0;
        grid.draw(s, &temp, x, 0.0, inks.ink);
        let condition = if reading {
            model::condition_label(words, weather.condition)
        } else {
            words.tr("No weather reading")
        };
        let room = w - x - temp.width - 8.0;
        let beside = room >= 96.0
            && condition
                .split(' ')
                .all(|word| grid.measure(s, word) <= room);
        let left = if beside { x + temp.width + 8.0 } else { 0.0 };
        let top = if beside { 0.0 } else { 16.0 + 4.0 };
        let room = w - left;
        let mut y = top;
        for label in grid.lines(s, &condition, room, 2) {
            grid.draw(s, &label, left, y, inks.ink);
            y += 10.0;
        }
        if let Some(city) = &status.location_city {
            let label = grid.fit(s, city, 1.0, room);
            grid.draw(s, &label, left, y, inks.dim);
            y += 10.0;
        }
        let mut y = (y - 2.0).max(16.0);
        let effect = model::effect(words, status);
        if !effect.is_empty() {
            y += 4.0;
            let lines = grid.lines(s, &effect, w, 3);
            for (i, label) in lines.iter().enumerate() {
                grid.draw(s, label, 0.0, y + i as f32 * 10.0, inks.ink);
            }
            y += lines.len() as f32 * 10.0 - 2.0;
        }
        y
    }))
}

fn forecast(s: &mut Scene<'_>, view: &View<'_>, grid: Grid, w: f32) -> Option<f32> {
    let status = view.session.status.as_ref()?;
    let weather = status.weather.as_ref().filter(|w| w.enabled)?;
    if weather.forecast.is_empty() {
        return None;
    }
    let inks = inks(view);
    let words = view.words;
    let title = words.ctx("Title of the forecast panel", "Forecast");
    Some(panel(s, view, grid, w, &title, |s, grid, w| {
        let slots = ((w / 32.0).floor() as usize).clamp(1, 5);
        let slot = (w / slots as f32).floor();
        for (i, point) in model::upcoming(status, slots).into_iter().enumerate() {
            let left = i as f32 * slot;
            let time = short_time(view, point.dt_epoch_s);
            let label = grid.label(s, &time, 1.0);
            let centred = |width: f32| left + ((slot - width) / 2.0).floor();
            grid.draw(s, &label, centred(label.width), 0.0, inks.dim);
            let night = point.day_phase == Some(sunreactor::weather::WeatherDayPhase::Night);
            let frame = sprite_frame(model::condition_name(point.condition), night);
            let colors = weather_colors(view, frame);
            grid.sprite(s, frame, centred(16.0), 12.0, &colors);
            let fahrenheit = matches!(
                status.temperature_unit,
                Some(sunreactor::config::TemperatureUnit::Fahrenheit)
            );
            let mut degrees = f64::from(point.temperature);
            if fahrenheit {
                degrees = degrees * 9.0 / 5.0 + 32.0;
            }
            let number = words.number(degrees.round() as i64);
            let text = words.with("Temperature in degrees, compact", "%1°", &[&number]);
            let label = grid.label(s, &text, 1.0);
            grid.draw(s, &label, centred(label.width), 32.0, inks.ink);
        }
        40.0
    }))
}

/// A full hour without its minutes.
fn short_time(view: &View<'_>, epoch: u64) -> String {
    let at = i64::try_from(epoch)
        .ok()
        .and_then(|t| Local.timestamp_opt(t, 0).single());
    match at {
        Some(at) if at.minute() == 0 && view.words.twelve_hours() => {
            let (pm, hour) = at.hour12();
            let half = if pm { "PM" } else { "AM" };
            format!("{hour}{half}")
        }
        Some(at) if at.minute() == 0 => view.words.hour_mark(at.hour()),
        _ => view.words.time_tight(epoch),
    }
}

fn suntimes(s: &mut Scene<'_>, view: &View<'_>, grid: Grid, w: f32) -> Option<f32> {
    let status = view.session.status.as_ref()?;
    let (rise, set) = (status.sunrise_epoch_s?, status.sunset_epoch_s?);
    let inks = inks(view);
    let words = view.words;
    let noon = view
        .session
        .curve
        .as_ref()
        .and_then(|c| c.sun.solar_noon)
        .and_then(|t| u64::try_from(t).ok())
        .unwrap_or(0);
    let entries = [
        (words.ctx("Sunrise, compact", "Rise"), rise),
        (words.ctx("Solar noon, compact", "Noon"), noon),
        (words.ctx("Sunset, compact", "Set"), set),
    ];
    let title = words.ctx("Title of the sun times panel", "Sun");
    Some(panel(s, view, grid, w, &title, |s, grid, w| {
        let next = entries
            .iter()
            .map(|e| e.1)
            .find(|&t| t > status.now_epoch_s);
        let stacked = entries
            .iter()
            .any(|e| words.time_tight(e.1).chars().count() as f32 * 8.0 + 4.0 > w / 3.0);
        let third = (w / 3.0).floor();
        for (i, (label, epoch)) in entries.iter().enumerate() {
            let (x, y, width) = if stacked {
                (0.0, i as f32 * 10.0, w)
            } else {
                (i as f32 * third, 0.0, third)
            };
            let name = grid.label(s, label, 1.0);
            let time = grid.label(s, &words.time_tight(*epoch), 1.0);
            let centred = |width_of: f32| x + ((width - width_of) / 2.0).floor();
            let name_x = if stacked { x } else { centred(name.width) };
            grid.draw(s, &name, name_x, y, inks.dim);
            let time_x = if stacked {
                x + width - time.width - 2.0
            } else {
                centred(time.width)
            };
            let time_y = if stacked { y } else { 10.0 };
            let is_next = next == Some(*epoch);
            if is_next {
                grid.fill(
                    s,
                    time_x - 2.0,
                    time_y - 1.0,
                    time.width + 4.0,
                    9.0,
                    inks.ink,
                );
            }
            let ink = if is_next { inks.paper } else { inks.ink };
            grid.draw(s, &time, time_x, time_y, ink);
        }
        let mut y = if stacked { 30.0 } else { 20.0 } + 4.0;
        let progress = if set > rise {
            (status.now_epoch_s as f64 - rise as f64) / (set - rise) as f64
        } else {
            0.0
        };
        Slider {
            id: None,
            value: Some((progress.clamp(0.0, 1.0) * 100.0).round() as u8),
            from: 0,
            to: 100,
            marks: None,
        }
        .draw(s, view, grid, 0.0, y, w);
        y += 8.0;
        y
    }))
}

/// The scrollbar of a page that does not fit, `height` device pixels from
/// (`x`, `top`).
pub fn scrollbar(s: &mut Scene<'_>, view: &View<'_>, x: f32, top: f32, height: f32, content: f32) {
    let inks = inks(view);
    let k = unit(view.settings.scale);
    let grid = Grid { k, x, y: top };
    let h = (height / k).floor();
    grid.fill(s, 0.0, 0.0, 7.0, h, inks.paper);
    for y in 0..h as usize {
        if y % 2 == 0 {
            grid.fill(s, 3.0, y as f32, 1.0, 1.0, inks.dim);
        }
    }
    let thumb = (h * height / content).floor().max(8.0);
    let room = content - height;
    let at = ((h - thumb) * view.state.scroll / room.max(1.0)).round();
    grid.fill(s, 1.0, at, 5.0, thumb, inks.ink);
    let track = Track {
        zero: top + thumb * k / 2.0,
        travel: ((h - thumb) * k).max(1.0),
        from: 0,
        to: 100,
    };
    s.area(
        Id::Scrollbar,
        [x, top, 7.0 * k, height],
        Some(track),
        0,
        false,
    );
}
