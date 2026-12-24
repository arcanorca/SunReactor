//! The popup: it puts the header and the page of a theme into one window,
//! scrolls, and turns pointer and keys into what they mean.

use std::sync::Arc;
use std::time::{Duration, Instant};

use sunreactor::theme::{Registry, Rgb, Theme};

use crate::canvas::{self, Color, Op, Shape};
use crate::model::{self, Choice, Page};
use crate::scene::{color, Hit, Id, Scene, State, View};
use crate::session::{Control, Session};
use crate::text::Fonts;
use crate::words::Words;
use crate::{
    cards, fluent, handheld, Action, Frame, Input, Key, Rect, Request, RequestId, Response,
    Settings, Tooltip,
};

const COPIED_FOR: Duration = Duration::from_millis(1500);
const HINT_FOR: Duration = Duration::from_secs(6);
/// The widget's `overrideDurationMinutes` and `defaultSuspendMinutes`.
const OVERRIDE_MINUTES: u64 = 60;
const SUSPEND_MINUTES: u64 = 60;
const WHEEL_STEP: f32 = 5.0;

/// One laying out of the popup.
struct Layout {
    ops: Vec<Op>,
    hits: Vec<Hit>,
    tips: Vec<([i32; 4], String)>,
    width: f32,
    height: f32,
}

type Header = fn(&mut Scene<'_>, &View<'_>, f32) -> f32;
type Modules = fn(&mut Scene<'_>, &View<'_>, f32, f32, f32) -> f32;
type Scrollbar = fn(&mut Scene<'_>, &View<'_>, f32, f32, f32, f32);

/// One open panel.
#[derive(Debug)]
pub struct Panel {
    settings: Settings,
    theme: Arc<Theme>,
    words: Words,
    fonts: Fonts,
    session: Session,
    state: State,
    actions: Vec<Action>,
    /// Something changed since the last frame.
    dirty: bool,
    pixels: Vec<u8>,
    width: u32,
    height: u32,
    ops: Vec<Op>,
    hits: Vec<Hit>,
    tips: Vec<([i32; 4], String)>,
    ground: Color,
    /// How far the page can be scrolled, and the part of the window it has.
    reach: f32,
    page_top: f32,
    pointer: Option<(f32, f32)>,
    copied_at: Option<Instant>,
    hinted_at: Option<Instant>,
    /// Set when the focus moved to something that may be out of sight.
    reveal: bool,
}

/// The theme to paint: the chosen one, or with `follow` the daemon's when the
/// panel has it.
fn theme_of(settings: &Settings, daemon: Option<&str>) -> Arc<Theme> {
    let registry = Registry::builtin();
    let wanted = if settings.theme == "follow" {
        daemon.unwrap_or_default()
    } else {
        &settings.theme
    };
    let id = if wanted == "handheld" {
        "handheld"
    } else {
        "fluent"
    };
    let theme = registry
        .get(id)
        .or_else(|| registry.themes().first())
        .expect("a built-in theme")
        .clone();
    match settings.accent {
        Some([r, g, b]) if id == "fluent" => {
            let mut theme = (*theme).clone();
            let accent = Rgb::parse_hex(&format!("#{r:02x}{g:02x}{b:02x}"));
            if let Some(accent) = accent {
                theme.palette.accent = accent;
                if let Some(light) = &mut theme.palette_light {
                    light.accent = accent;
                }
            }
            Arc::new(theme)
        }
        _ => theme,
    }
}

impl Panel {
    #[must_use]
    pub fn new(settings: Settings) -> Self {
        Self {
            theme: theme_of(&settings, None),
            words: Words::new(&settings.language, settings.clock.clone()),
            fonts: Fonts::new(&settings.language),
            session: Session::default(),
            state: State::default(),
            actions: Vec::new(),
            dirty: true,
            pixels: Vec::new(),
            width: 0,
            height: 0,
            ops: Vec::new(),
            hits: Vec::new(),
            tips: Vec::new(),
            ground: Color::CLEAR,
            reach: 0.0,
            page_top: 0.0,
            pointer: None,
            copied_at: None,
            hinted_at: None,
            reveal: false,
            settings,
        }
    }

    pub fn set_settings(&mut self, settings: Settings) {
        if settings == self.settings {
            return;
        }
        if settings.language != self.settings.language {
            self.fonts = Fonts::new(&settings.language);
        }
        self.words = Words::new(&settings.language, settings.clock.clone());
        self.settings = settings;
        self.theme = theme_of(&self.settings, self.daemon_theme());
        self.ops.clear();
        self.width = 0;
        self.dirty = true;
    }

    /// An answer of the daemon: to an [`Action::Send`] with its id, or to the
    /// host's own `status` with `None`.
    pub fn receive(&mut self, reply_to: Option<RequestId>, response: Response, now: Instant) {
        self.session.receive(reply_to, response, now);
        self.collect();
        let theme = theme_of(&self.settings, self.daemon_theme());
        if theme.id != self.theme.id {
            self.theme = theme;
            self.state.scroll = 0.0;
            self.ops.clear();
            self.width = 0;
        }
        self.dirty = true;
    }

    /// The daemon cannot be reached: the panel shows the offline card.
    pub fn disconnected(&mut self, now: Instant) {
        self.session.disconnected(now);
        self.state.pause_menu = false;
        self.dirty = true;
    }

    /// The boxes of what was last painted and of what can be pointed at, and
    /// whether each is a line of text: what `tools/positions.py` holds against the widget's items.
    #[doc(hidden)]
    #[must_use]
    pub fn geometry(&self) -> Vec<([f32; 4], bool)> {
        let boxed = |op: &Op| match &op.shape {
            // As Qt sizes a label: from the ascender down.
            Shape::Text { .. } => {
                let top = op.y - (op.height * 1.069).floor();
                let bottom = top + (op.height * 1.362).round();
                ([op.x, top, op.x + op.width, bottom], true)
            }
            _ => ([op.x, op.y, op.x + op.width, op.y + op.height], false),
        };
        let hits = self.hits.iter().map(|hit| {
            let [x0, y0, x1, y1] = hit.rect.map(|v| v as f32);
            ([x0, y0, x1, y1], false)
        });
        self.ops.iter().map(boxed).chain(hits).collect()
    }

    /// The actions that have come up since the last call.
    pub fn take_actions(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.actions)
    }

    fn daemon_theme(&self) -> Option<&str> {
        let theme = self.session.status.as_ref()?.theme.as_ref()?;
        theme.id.as_deref()
    }

    fn collect(&mut self) {
        let sends = self.session.take_outbox();
        self.actions.extend(sends);
    }

    /// Lays the whole popup out: its operations, hit areas and height.
    fn layout(&mut self) -> Layout {
        let view = View {
            settings: &self.settings,
            words: &self.words,
            session: &self.session,
            state: &self.state,
            theme: &self.theme,
        };
        let scale = self.settings.scale;
        // Two themes, each with its header, page and scrollbar.
        let (metrics, header, page, scrollbar): (handheld::Metrics, Header, Modules, Scrollbar) =
            if view.theme.id == "handheld" {
                (
                    handheld::metrics(scale),
                    handheld::header,
                    handheld::page,
                    handheld::scrollbar,
                )
            } else {
                (
                    fluent::metrics(scale),
                    fluent::header,
                    fluent::page,
                    fluent::scrollbar,
                )
            };
        let width = metrics.width;
        let max = metrics
            .max_height
            .min(self.settings.max_height as f32)
            .max(1.0);
        let mut s = Scene {
            fonts: &mut self.fonts,
            ops: Vec::new(),
            hits: Vec::new(),
            tips: Vec::new(),
            clip: [0, 0, width as i32, max as i32],
        };
        let inset = metrics.inset;
        let offline = view.session.offline.is_some() || view.session.status.is_none();
        let mut page_top = 0.0;
        let height;
        let mut reach = 0.0;
        if offline {
            // Nothing is said before the first answer.
            let card = if view.session.offline.is_some() {
                let margin = (8.0 * scale).round();
                cards::offline(&mut s, &view, inset, margin, width - 2.0 * inset) + 2.0 * margin
            } else {
                0.0
            };
            height = card.max(metrics.min_height).min(max);
        } else {
            page_top = header(&mut s, &view, width);
            if let Some((failure, _)) = &view.session.failure {
                page_top = failure_line(&mut s, &view, failure, inset, page_top, width);
            }
            // Twice when the page does not fit: the scrollbar takes room.
            let below = (s.ops.len(), s.hits.len(), s.tips.len());
            let mut gutter = 0.0;
            loop {
                s.ops.truncate(below.0);
                s.hits.truncate(below.1);
                s.tips.truncate(below.2);
                s.clip = [0, page_top as i32, width as i32, max as i32];
                let across = width - 2.0 * inset - gutter;
                let mut y = page_top - self.state.scroll;
                if view.page() == Page::Brightness && cards::guide_wanted(&view) {
                    let gap = (8.0 * scale).round();
                    y += (4.0 * scale).round();
                    y += cards::guide(&mut s, &view, inset, y, across) + gap;
                }
                y += page(&mut s, &view, inset, y, across);
                if view.page() == Page::Brightness && cards::saved_displays_wanted(&view) {
                    let gap = (8.0 * scale).round();
                    y += cards::saved_displays(&mut s, &view, inset, y, across) + gap;
                }
                let content = y - (page_top - self.state.scroll);
                if gutter == 0.0 && page_top + content > max {
                    gutter = metrics.gutter;
                    continue;
                }
                let total = page_top + content;
                height = total.max(metrics.min_height).min(max).round();
                if gutter > 0.0 {
                    reach = (content - (height - page_top)).max(0.0);
                    scrollbar(
                        &mut s,
                        &view,
                        width - gutter,
                        page_top,
                        height - page_top,
                        content,
                    );
                }
                break;
            }
        }
        s.clip = [0, 0, width as i32, height as i32];
        // The popup's own edge, under everything.
        let edge = color(view.palette().border_inactive);
        let above = s.ops.len();
        s.frame(0.0, 0.0, width, height, 0.0, 1.0, edge);
        let edges = s.ops.split_off(above);
        s.ops.splice(0..0, edges);
        // Nothing under an open list says anything.
        if view.state.picker || view.state.pause_menu {
            s.tips.clear();
        }
        if view.state.picker {
            cards::picker(&mut s, &view, width - inset, page_top);
        }
        if view.state.pause_menu {
            let anchor = s.hits.iter().find(|h| h.id == Id::PauseArrow);
            let (right, bottom) = anchor.map_or((width - inset, height), |h| {
                (
                    (h.rect[2] as f32).max(width / 2.0 + inset),
                    (h.rect[1] as f32).min(height),
                )
            });
            cards::pause_menu(&mut s, &view, right, bottom);
        }
        self.ground = color(view.palette().bg);
        self.page_top = page_top;
        self.reach = reach;
        Layout {
            ops: s.ops,
            hits: s.hits,
            tips: s.tips,
            width,
            height,
        }
    }

    pub fn render(&mut self, now: Instant) -> Frame<'_> {
        self.tick(now);
        let changed = if std::mem::take(&mut self.dirty) {
            self.redraw()
        } else {
            None
        };
        let next_frame = self
            .next_due()
            .map(|due| due.saturating_duration_since(now));
        Frame {
            pixels: &self.pixels,
            width: self.width,
            height: self.height,
            changed,
            next_frame,
            tooltip: self.tooltip(),
        }
    }

    fn redraw(&mut self) -> Option<Rect> {
        let mut laid = self.layout();
        // A shorter page or a moved focus may move the scroll.
        let mut scroll = self.state.scroll.min(self.reach);
        if std::mem::take(&mut self.reveal) {
            let focused = laid
                .hits
                .iter()
                .find(|h| Some(&h.id) == self.state.focus.as_ref());
            if let Some(hit) = focused.filter(|h| h.rect[3] as f32 > self.page_top) {
                let (top, bottom) = (hit.rect[1] as f32, hit.rect[3] as f32);
                if top < self.page_top {
                    scroll -= self.page_top - top + 4.0;
                } else if bottom > laid.height {
                    scroll += bottom - laid.height + 4.0;
                }
                scroll = scroll.clamp(0.0, self.reach);
            }
        }
        if scroll != self.state.scroll {
            self.state.scroll = scroll.round();
            laid = self.layout();
        }
        let Layout {
            ops,
            hits,
            tips,
            width,
            height,
        } = laid;
        let (width, height) = (width as u32, height as u32);
        let resized = (width, height) != (self.width, self.height);
        let area = if resized {
            self.width = width;
            self.height = height;
            self.pixels = vec![0; width as usize * height as usize * 4];
            Some(Rect {
                x: 0,
                y: 0,
                width,
                height,
            })
        } else {
            canvas::changed(&self.ops, &ops, width, height)
        };
        if let Some(rect) = area {
            let area = [
                rect.x as i32,
                rect.y as i32,
                (rect.x + rect.width) as i32,
                (rect.y + rect.height) as i32,
            ];
            canvas::paint(
                &mut self.pixels,
                width,
                height,
                self.ground,
                &ops,
                area,
                &mut self.fonts,
            );
        }
        self.ops = ops;
        self.hits = hits;
        self.tips = tips;
        area
    }

    fn tooltip(&self) -> Option<Tooltip> {
        let (x, y) = self.pointer?;
        if self.state.pressed.is_some() {
            return None;
        }
        let (x, y) = (x.floor() as i32, y.floor() as i32);
        let (rect, text) = self
            .tips
            .iter()
            .rev()
            .find(|(r, _)| x >= r[0] && x < r[2] && y >= r[1] && y < r[3])?;
        Some(Tooltip {
            text: text.clone(),
            anchor: Rect {
                x: rect[0].max(0) as u32,
                y: rect[1].max(0) as u32,
                width: (rect[2] - rect[0].max(0)) as u32,
                height: (rect[3] - rect[1].max(0)) as u32,
            },
        })
    }

    fn next_due(&self) -> Option<Instant> {
        [
            self.session.next_due(),
            self.copied_at.map(|at| at + COPIED_FOR),
            self.hinted_at.map(|at| at + HINT_FOR),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    fn tick(&mut self, now: Instant) {
        if self.next_due().is_none_or(|due| due > now) {
            return;
        }
        self.session.tick(now);
        self.collect();
        if self.copied_at.is_some_and(|at| now >= at + COPIED_FOR) {
            self.copied_at = None;
            self.state.copied = None;
        }
        if self.hinted_at.is_some_and(|at| now >= at + HINT_FOR) {
            self.stop_hinting();
        }
        self.dirty = true;
    }

    fn stop_hinting(&mut self) {
        self.hinted_at = None;
        self.state.hinting = false;
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<&Hit> {
        let (x, y) = (x.floor() as i32, y.floor() as i32);
        self.hits
            .iter()
            .rev()
            .find(|h| x >= h.rect[0] && x < h.rect[2] && y >= h.rect[1] && y < h.rect[3])
            // What has scrolled under the header is out of reach.
            .filter(|h| {
                (y as f32) >= self.page_top
                    || h.rect[1] < self.page_top as i32
                    || h.id == Id::Overlay
            })
    }

    pub fn input(&mut self, input: Input, now: Instant) {
        match input {
            Input::PointerMoved { x, y } => self.moved(x, y, now),
            Input::PointerDown { x, y } => self.down(x, y, now),
            Input::PointerUp { x, y } => self.up(x, y, now),
            Input::PointerLeft => {
                self.pointer = None;
                self.dirty |= self.state.hover.take().is_some();
                self.dirty |= self.state.scrub.take().is_some();
            }
            Input::Wheel { x, y, steps } => self.wheel(x, y, steps, now),
            Input::Key { key, shift } => self.key(key, shift, now),
            Input::Focus(true) => {}
            Input::Focus(false) => {
                self.session.flush(now);
                self.state.pressed = None;
                self.state.picker = false;
                self.state.pause_menu = false;
                self.dirty = true;
            }
        }
        self.collect();
    }

    fn moved(&mut self, x: f32, y: f32, now: Instant) {
        self.pointer = Some((x, y));
        if let Some(pressed) = self.state.pressed.clone() {
            self.drag(&pressed, x, y, now);
        }
        let hit = self.hit_at(x, y);
        let hover = hit.map(|h| h.id.clone());
        let scrub = hit.filter(|h| h.id == Id::Plot).map(|h| {
            let width = (h.rect[2] - h.rect[0]).max(1) as f32;
            ((x - h.rect[0] as f32 + 0.5) / width).clamp(0.0, 1.0)
        });
        if hover != self.state.hover || scrub != self.state.scrub {
            self.state.hover = hover;
            self.state.scrub = scrub;
            self.dirty = true;
        }
    }

    fn drag(&mut self, id: &Id, x: f32, y: f32, now: Instant) {
        let Some(hit) = self.hits.iter().find(|h| h.id == *id) else {
            return;
        };
        let Some(track) = hit.track else {
            return;
        };
        if *id == Id::Scrollbar {
            let at = ((y - track.zero) / track.travel).clamp(0.0, 1.0);
            self.scroll_to(at * self.reach);
        } else {
            let value = track.value_at(x);
            if value != hit.value {
                self.set_value(&id.clone(), value, now);
            }
        }
    }

    fn down(&mut self, x: f32, y: f32, now: Instant) {
        let hit = self.hit_at(x, y).map(|h| h.id.clone());
        let in_overlay = matches!(
            hit,
            Some(Id::Overlay | Id::ThemeFollow | Id::ThemeRow(_) | Id::PauseFor(_))
        );
        if (self.state.picker || self.state.pause_menu) && !in_overlay {
            // A press outside only closes; the button that opened it closes too.
            self.state.picker = false;
            self.state.pause_menu = false;
            self.dirty = true;
            return;
        }
        self.state.keyboard = false;
        self.state.pressed = hit.clone();
        self.state.focus = hit.clone().or(self.state.focus.take());
        if let Some(id) = hit {
            self.drag(&id, x, y, now);
        }
        self.dirty = true;
    }

    fn up(&mut self, x: f32, y: f32, now: Instant) {
        let Some(pressed) = self.state.pressed.take() else {
            return;
        };
        self.dirty = true;
        let over = self.hit_at(x, y);
        let dragged = self
            .hits
            .iter()
            .any(|h| h.id == pressed && h.track.is_some());
        if dragged {
            self.session.flush(now);
        } else if over.is_some_and(|h| h.id == pressed) {
            self.activate(pressed, now);
        }
    }

    fn wheel(&mut self, x: f32, y: f32, steps: f32, now: Instant) {
        let over = self
            .hit_at(x, y)
            .filter(|h| h.track.is_some() && h.id != Id::Scrollbar)
            .map(|h| (h.id.clone(), h.value, h.track));
        match over {
            Some((id, value, Some(track))) => {
                let step = (steps * WHEEL_STEP).round() as i32;
                self.nudge(&id, value, track.from, track.to, step, now);
            }
            _ => {
                let notch = (48.0 * self.settings.scale).round();
                self.scroll_to(self.state.scroll - steps * notch);
            }
        }
    }

    fn scroll_to(&mut self, scroll: f32) {
        let scroll = scroll.clamp(0.0, self.reach).round();
        if scroll != self.state.scroll {
            self.state.scroll = scroll;
            self.dirty = true;
        }
    }

    fn nudge(&mut self, id: &Id, value: u8, from: u8, to: u8, step: i32, now: Instant) {
        let next = (i32::from(value) + step).clamp(i32::from(from), i32::from(to.max(from))) as u8;
        if next != value {
            self.set_value(id, next, now);
        }
    }

    /// The limits of a display as the popup shows them.
    fn limits(&self, id: &str) -> Option<(u8, u8)> {
        self.session
            .asked(&Control::Limits(id.to_owned()))
            .or_else(|| {
                let status = self.session.status.as_ref()?;
                let m = status.monitors.iter().find(|m| m.logical_id == id)?;
                Some((m.min_pct?, m.max_pct?))
            })
    }

    fn set_value(&mut self, id: &Id, value: u8, now: Instant) {
        let (control, asked, request) = match id {
            Id::Percent(monitor) => (
                Control::Percent(monitor.clone()),
                (value, 0),
                Request::SetOverride {
                    monitor_id: monitor.clone(),
                    percent: value,
                    minutes: Some(OVERRIDE_MINUTES),
                },
            ),
            Id::Min(monitor) | Id::Max(monitor) => {
                let Some((min, max)) = self.limits(monitor) else {
                    return;
                };
                let (min, max) = if matches!(id, Id::Min(_)) {
                    (value.min(max), max)
                } else {
                    (min, value.max(min))
                };
                (
                    Control::Limits(monitor.clone()),
                    (min, max),
                    Request::SetMonitorLimits {
                        monitor_id: monitor.clone(),
                        min_pct: min,
                        max_pct: max,
                    },
                )
            }
            _ => return,
        };
        self.stop_hinting();
        self.session.ask(control, asked, now);
        self.session.send_when_rested(request, now);
        self.dirty = true;
    }

    fn pick_mode(&mut self, choice: Choice, now: Instant) {
        let Some(status) = &self.session.status else {
            return;
        };
        let current = model::choice(status);
        let suspended = status.suspended;
        match choice {
            Choice::Automatic if current != Choice::Automatic => {
                self.session.clear_asked();
                if suspended {
                    self.session.send(Request::Resume, now);
                }
                self.session.send(
                    Request::ClearOverride {
                        monitor_id: None,
                        global: false,
                    },
                    now,
                );
            }
            Choice::Manual => {
                if suspended {
                    self.session.send(Request::Resume, now);
                }
                // The first slider takes the keyboard.
                let slider = self.hits.iter().find(|h| matches!(h.id, Id::Percent(_)));
                self.state.hint_on_slider = slider.is_some();
                if let Some(slider) = slider {
                    self.state.focus = Some(slider.id.clone());
                    self.state.keyboard = true;
                    self.reveal = true;
                }
                if current != Choice::Manual {
                    self.state.hinting = true;
                    self.hinted_at = Some(now);
                }
            }
            Choice::Paused if current != Choice::Paused => {
                self.suspend(SUSPEND_MINUTES, now);
            }
            _ => {}
        }
    }

    fn suspend(&mut self, minutes: u64, now: Instant) {
        self.session.send(
            Request::Suspend {
                minutes: (minutes > 0).then_some(minutes),
            },
            now,
        );
    }

    fn show_page(&mut self, page: Page) {
        self.state.page = Some(page);
        self.state.scroll = 0.0;
        self.state.scrub = None;
    }

    fn activate(&mut self, id: Id, now: Instant) {
        match id {
            Id::Tab(page) => self.show_page(page),
            Id::ThemeButton => self.state.picker = !self.state.picker,
            Id::ThemeFollow => self.choose_theme("follow"),
            Id::ThemeRow(i) => {
                if let Some((theme, _)) = cards::THEMES.get(i) {
                    self.choose_theme(theme);
                }
            }
            Id::ClearHold(monitor) => {
                self.session.send(
                    Request::ClearExternalHold {
                        monitor: Some(monitor),
                    },
                    now,
                );
            }
            Id::Forget(monitor_id) => {
                self.session.send(Request::Forget { monitor_id }, now);
            }
            Id::Chip(chip) => self.state.chip = Some(chip),
            Id::Limits(monitor) => {
                let at = self.state.expanded.iter().position(|m| *m == monitor);
                match at {
                    Some(at) => {
                        self.state.expanded.remove(at);
                    }
                    None => self.state.expanded.push(monitor),
                }
            }
            Id::Auto(monitor) => {
                self.session.clear_asked();
                self.session.send(
                    Request::ClearOverride {
                        monitor_id: monitor,
                        global: false,
                    },
                    now,
                );
            }
            Id::Mode(choice) => self.pick_mode(choice, now),
            Id::PauseArrow => self.state.pause_menu = !self.state.pause_menu,
            Id::PauseFor(minutes) => {
                self.state.pause_menu = false;
                self.suspend(minutes, now);
            }
            Id::Copy(text) => {
                self.actions.push(Action::CopyText(text.clone()));
                self.state.copied = Some(text);
                self.copied_at = Some(now);
            }
            Id::Report => {
                self.state.report_asked = true;
                self.actions.push(Action::CopyDoctorReport);
            }
            Id::Plot | Id::Percent(_) | Id::Min(_) | Id::Max(_) | Id::Scrollbar | Id::Overlay => {}
        }
        self.dirty = true;
    }

    fn choose_theme(&mut self, theme: &str) {
        self.state.picker = false;
        let mut settings = self.settings.clone();
        settings.theme = theme.to_owned();
        self.set_settings(settings);
        self.actions.push(Action::ThemeChosen(theme.to_owned()));
    }

    fn focus(&mut self, id: Id) {
        self.state.focus = Some(id);
        self.state.keyboard = true;
        self.reveal = true;
        self.dirty = true;
    }

    /// What Tab goes through: the open menu, else everything.
    fn ring(&self) -> Vec<Id> {
        self.hits
            .iter()
            .filter(|h| h.focusable)
            .filter(|h| match h.id {
                Id::ThemeFollow | Id::ThemeRow(_) => self.state.picker,
                Id::PauseFor(_) => self.state.pause_menu,
                _ => !self.state.picker && !self.state.pause_menu,
            })
            .map(|h| h.id.clone())
            .collect()
    }

    fn step_focus(&mut self, by: isize) {
        let ring = self.ring();
        if ring.is_empty() {
            return;
        }
        let count = ring.len() as isize;
        let at = ring
            .iter()
            .position(|id| Some(id) == self.state.focus.as_ref())
            .map_or(if by > 0 { -1 } else { count }, |i| i as isize);
        let next = (at + by).rem_euclid(count) as usize;
        self.focus(ring[next].clone());
    }

    fn key(&mut self, key: Key, shift: bool, now: Instant) {
        // The keys show where the focus is.
        self.state.keyboard = true;
        self.dirty = true;
        let focused = self
            .hits
            .iter()
            .find(|h| Some(&h.id) == self.state.focus.as_ref())
            .map(|h| (h.id.clone(), h.value, h.track));
        if let Some((id, value, Some(track))) = &focused {
            let step = match key {
                Key::Left | Key::Down => Some(-1),
                Key::Right | Key::Up => Some(1),
                Key::PageDown => Some(-10),
                Key::PageUp => Some(10),
                Key::Home => Some(-100),
                Key::End => Some(100),
                _ => None,
            };
            if let Some(step) = step {
                self.nudge(id, *value, track.from, track.to, step, now);
                return;
            }
        }
        let focused = focused.map(|f| f.0);
        match key {
            Key::Escape => {
                if self.state.picker || self.state.pause_menu {
                    self.state.picker = false;
                    self.state.pause_menu = false;
                } else {
                    self.session.flush(now);
                    self.actions.push(Action::Close);
                }
            }
            Key::Tab => self.step_focus(if shift { -1 } else { 1 }),
            Key::Left | Key::Right => match focused {
                Some(Id::Tab(page)) => {
                    self.show_page(page.other());
                    self.focus(Id::Tab(page.other()));
                }
                _ => self.step_focus(if key == Key::Left { -1 } else { 1 }),
            },
            Key::Up => self.step_focus(-1),
            Key::Down => match focused {
                Some(Id::Mode(Choice::Paused)) => {
                    self.state.pause_menu = true;
                }
                _ => self.step_focus(1),
            },
            Key::Enter | Key::Space => {
                if let Some(id) = focused {
                    self.activate(id, now);
                }
            }
            Key::PageUp => self.scroll_to(self.state.scroll - self.height as f32 / 2.0),
            Key::PageDown => self.scroll_to(self.state.scroll + self.height as f32 / 2.0),
            Key::Home => self.scroll_to(0.0),
            Key::End => self.scroll_to(self.reach),
        }
    }

    /// The pointer's last place, for a host that resizes under it.
    #[must_use]
    pub fn pointer(&self) -> Option<(f32, f32)> {
        self.pointer
    }
}

/// Why the last change did not happen.
fn failure_line(
    s: &mut Scene<'_>,
    view: &View<'_>,
    failure: &crate::session::Failure,
    x: f32,
    y: f32,
    width: f32,
) -> f32 {
    use crate::session::Failure;
    let words = view.words;
    let text = match failure {
        Failure::Busy => words.ctx(
            "Command error",
            "The daemon stayed busy; the change was not applied",
        ),
        Failure::Offline => words.ctx(
            "Command error",
            "The change was not sent: the background service is offline",
        ),
        Failure::Refused(reason) => words.with(
            "Command error; %1 is the daemon's reason",
            "SunReactor refused the change: %1",
            &[reason],
        ),
    };
    let size = (11.0 * view.settings.scale).round();
    let step = (size * 1.4).round();
    let mut y = y;
    let ink = color(view.palette().warning);
    for line in s.wrap(crate::text::Family::Ui, size, &text, width - 2.0 * x, 4) {
        s.line(line, x, y + size, ink, true);
        y += step;
    }
    y + (4.0 * view.settings.scale).round()
}
