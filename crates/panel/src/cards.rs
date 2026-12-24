//! What the widget draws with the desktop's own controls in every theme: the
//! offline card, the guide shown when no display can be driven, the theme
//! picker and the menu of pause durations.

use sunreactor::ipc::display::blocking_problem;

use crate::canvas::Color;
use crate::model;
use crate::scene::{color, Id, Scene, View};
use crate::text::Family;

/// The colours of one of these cards.
#[derive(Debug, Clone, Copy)]
pub struct Skin {
    pub ground: Color,
    pub card: Color,
    pub border: Color,
    pub ink: Color,
    pub muted: Color,
    pub accent: Color,
    pub radius: f32,
}

/// The desktop's own colours: the panel's `fluent` palette for this light.
pub fn desktop(view: &View<'_>) -> Skin {
    let registry = sunreactor::theme::Registry::builtin();
    let palette = registry
        .get("fluent")
        .map(|theme| match &theme.palette_light {
            Some(light) if !view.settings.dark => *light,
            _ => theme.palette,
        });
    let palette = palette.as_ref().unwrap_or(view.palette());
    let (bg, fg) = (color(palette.bg), color(palette.fg));
    Skin {
        ground: bg,
        card: bg.mix(fg, 0.04),
        border: fg.alpha(0.14),
        ink: fg,
        muted: color(palette.text_muted),
        accent: color(palette.accent),
        radius: (8.0 * view.settings.scale).round(),
    }
}

/// The theme's own colours, as the guide and the menus take them.
pub fn themed(view: &View<'_>) -> Skin {
    let palette = view.palette();
    let (bg, fg) = (color(palette.bg), color(palette.fg));
    Skin {
        ground: bg,
        card: bg.mix(fg, 0.05),
        border: fg.alpha(0.16),
        ink: fg,
        muted: color(palette.text_muted),
        accent: color(palette.accent),
        radius: (8.0 * view.settings.scale).round(),
    }
}

/// A column of wrapped text and command fields inside a card.
struct Column<'a, 's, 'f> {
    s: &'s mut Scene<'f>,
    view: &'a View<'a>,
    skin: Skin,
    x: f32,
    y: f32,
    width: f32,
}

impl Column<'_, '_, '_> {
    fn px(&self, v: f32) -> f32 {
        (v * self.view.settings.scale).round()
    }

    fn gap(&mut self, v: f32) {
        self.y += self.px(v);
    }

    fn text(&mut self, family: Family, size: f32, text: &str, color: Color) {
        self.aligned(family, size, text, color, self.x, self.width);
    }

    /// Lines from `x`, in every language: the widget is not mirrored.
    fn aligned(&mut self, family: Family, size: f32, text: &str, color: Color, x: f32, width: f32) {
        let size = self.px(size);
        let step = (size * 1.38).round();
        for line in self.s.wrap(family, size, text, width, 6) {
            self.s.line(line, x, self.y + size, color, true);
            self.y += step;
        }
    }

    /// A field with a command and a copy button.
    fn command(&mut self, command: &str) {
        let id = Id::Copy(command.to_owned());
        let height = self.px(30.0);
        let button = self.px(30.0);
        let field = self.width - button - self.px(4.0);
        let size = self.px(12.0);
        let skin = self.skin;
        let (top, low) = (self.y + self.px(2.0), self.px(26.0));
        self.s
            .round(self.x, top, field, low, self.px(4.0), skin.ground);
        self.s.frame(
            self.x,
            top,
            field,
            low,
            self.px(4.0),
            self.px(1.0).max(1.0),
            skin.border,
        );
        let inner = field - self.px(20.0);
        let line = self.s.fonts.elided(Family::Mono, size, command, inner);
        let base = self.y + ((height + size * 0.72) / 2.0).round();
        self.s
            .line(line, self.x + self.px(10.0), base, skin.ink, true);

        let bx = self.x + self.width - button;
        let done = self.view.state.copied.as_deref() == Some(command);
        if self.view.hovered(&id) || self.view.pressed(&id) || self.view.focused(&id) {
            self.s.round(
                bx,
                self.y,
                button,
                height,
                self.px(4.0),
                skin.ink.alpha(0.1),
            );
        }
        if self.view.focused(&id) {
            self.s.frame(
                bx,
                self.y,
                button,
                height,
                self.px(4.0),
                self.px(2.0),
                skin.accent,
            );
        }
        let (scale, top) = (self.view.settings.scale, self.y);
        let at = |dx: f32, dy: f32| (bx + (dx * scale).round(), top + (dy * scale).round());
        let thin = self.px(1.0).max(1.0);
        if done {
            let points = vec![at(9.0, 15.0), at(13.0, 19.0), at(21.0, 11.0)];
            self.s.path(points, Some(thin * 1.5), skin.ink);
        } else {
            let (x0, y0) = at(12.0, 8.0);
            let (w, h) = (self.px(10.0), self.px(12.0));
            self.s.frame(x0, y0, w, h, self.px(2.0), thin, skin.ink);
            let points = vec![at(9.0, 11.0), at(9.0, 23.0), at(18.0, 23.0)];
            self.s.path(points, Some(thin), skin.ink);
        }
        let said = self
            .view
            .words
            .tr(if done { "Copied" } else { "Copy command" });
        self.s.tip([bx, self.y, button, height], said);
        self.s.hit(id, bx, self.y, button, height);
        self.y += height;
    }

    /// What the guide says beside its report button, and the button.
    fn report(&mut self, said: &str, text: &str) {
        let size = self.view.settings.scale * 13.0;
        let line = self.s.shape(Family::Ui, size, text);
        let (w, h) = (
            (line.width.ceil() + self.px(32.0)).min(self.width),
            self.px(30.0),
        );
        let (x, top) = (self.x + self.width - w, self.y);
        let room = self.width - w - self.px(4.0);
        let small = self.px(11.0);
        let rows = self.s.wrap(Family::Ui, small, said, room, 6).len() as f32;
        let tall = rows * (small * 1.38).round();
        self.y = top + ((h - tall) / 2.0).max(0.0).round();
        let muted = self.skin.muted;
        self.aligned(Family::Ui, 11.0, said, muted, self.x, room);
        let after = self.y.max(top + h);

        let (id, skin) = (Id::Report, self.skin);
        let fill = if self.view.hovered(&id) || self.view.pressed(&id) {
            skin.card.mix(skin.ink, 0.1)
        } else {
            skin.card.mix(skin.ink, 0.04)
        };
        self.s.round(x, top, w, h, self.px(4.0), fill);
        let edge = if self.view.focused(&id) {
            skin.accent
        } else {
            skin.border
        };
        self.s
            .frame(x, top, w, h, self.px(4.0), self.px(1.0).max(1.0), edge);
        // The sheets of a copy, as on the buttons beside the commands.
        let thin = self.px(1.0).max(1.0);
        let scale = self.view.settings.scale;
        let at = |dx: f32, dy: f32| (x + (dx * scale).round(), top + (dy * scale).round());
        let (x0, y0) = at(11.0, 8.0);
        let (sheet, long) = (self.px(8.0), self.px(11.0));
        self.s
            .frame(x0, y0, sheet, long, self.px(1.0), thin, skin.ink);
        let points = vec![at(8.0, 11.0), at(8.0, 22.0), at(16.0, 22.0)];
        self.s.path(points, Some(thin), skin.ink);
        let base = top + ((h + size * 0.72) / 2.0).round();
        self.s.line(line, x + self.px(26.0), base, skin.ink, true);
        self.s.hit(id, x, top, w, h);
        self.y = after;
    }

    /// The guide's badge, its title and what is wrong.
    fn head(&mut self, title: &str, explanation: &str) {
        let (skin, x, top) = (self.skin, self.x, self.y);
        let side = self.px(40.0);
        self.s
            .round(x, top, side, side, side / 2.0, skin.accent.alpha(0.18));
        let line = self.px(2.0).max(1.0);
        self.s.frame(
            x + self.px(10.0),
            top + self.px(12.0),
            self.px(20.0),
            self.px(13.0),
            self.px(1.0),
            line,
            skin.accent,
        );
        self.s.fill(
            x + self.px(15.0),
            top + self.px(28.0),
            self.px(10.0),
            line,
            skin.accent,
        );
        let (left, room) = (x + self.px(46.0), self.width - self.px(46.0));
        let (big, small) = (self.view.settings.scale * 13.33, self.px(11.0));
        let tall = |s: &mut Scene<'_>, family, size: f32, text| {
            s.wrap(family, size, text, room, 6).len() as f32 * (size * 1.38).round()
        };
        let words = tall(self.s, Family::UiStrong, big.round(), title)
            + self.px(2.0)
            + tall(self.s, Family::Ui, small, explanation);
        self.y = top + ((side - words) / 2.0).max(0.0).floor();
        self.aligned(Family::UiStrong, 13.33, title, skin.ink, left, room);
        self.gap(2.0);
        self.aligned(Family::Ui, 11.0, explanation, skin.muted, left, room);
        self.y = self.y.max(top + side);
    }
}

/// A rounded card around what `body` sets; returns its height.
fn card(
    s: &mut Scene<'_>,
    view: &View<'_>,
    skin: Skin,
    at: [f32; 3],
    body: impl FnOnce(&mut Column<'_, '_, '_>),
) -> f32 {
    let [x, y, width] = at;
    let pad = (8.0 * view.settings.scale).round();
    let below = s.ops.len();
    let mut column = Column {
        s: &mut *s,
        view,
        skin,
        x: x + pad,
        y: y + pad,
        width: width - 2.0 * pad,
    };
    body(&mut column);
    let height = column.y + pad - y;
    let content = s.ops.split_off(below);
    s.round(x, y, width, height, skin.radius, skin.card);
    let line = view.settings.scale.round().max(1.0);
    s.frame(x, y, width, height, skin.radius, line, skin.border);
    s.ops.extend(content);
    height
}

/// The card of a daemon that cannot be spoken to.
pub fn offline(s: &mut Scene<'_>, view: &View<'_>, x: f32, y: f32, width: f32) -> f32 {
    let words = view.words;
    let mismatch = view.session.offline == Some(true);
    let (title, explanation) = if mismatch {
        (
            words.tr("Version mismatch"),
            words.tr("The plasmoid and sunreactord use incompatible protocol versions. Update the plasmoid and daemon."),
        )
    } else {
        (
            words.tr("Not connected"),
            words.tr("The background service is not answering. Start it with:"),
        )
    };
    let skin = desktop(view);
    card(s, view, skin, [x, y, width], |c| {
        // A plug that is out, where the widget has the theme's icon.
        let px = |v: f32| (v * c.view.settings.scale).round();
        let (ix, iy) = (c.x, c.y);
        c.s.circle(
            ix + px(16.0),
            iy + px(16.0),
            px(14.0),
            Some(px(2.0)),
            skin.muted,
        );
        c.s.path(
            vec![(ix + px(7.0), iy + px(25.0)), (ix + px(25.0), iy + px(7.0))],
            Some(px(2.0)),
            skin.muted,
        );
        let left = c.x + px(42.0);
        let room = c.width - px(42.0);
        c.aligned(Family::UiStrong, 14.0, &title, skin.ink, left, room);
        c.aligned(Family::Ui, 12.0, &explanation, skin.ink, left, room);
        c.y = c.y.max(iy + px(32.0));
        if !mismatch {
            c.gap(8.0);
            let label = words.tr("Start background service:");
            c.text(Family::Ui, 12.0, &label, skin.muted);
            c.gap(2.0);
            c.command(&view.settings.start_command);
        }
        c.gap(8.0);
        let label = words.tr("Still stuck? This report helps with a bug report:");
        c.text(Family::Ui, 12.0, &label, skin.muted);
        c.gap(2.0);
        c.command("sunreactorctl doctor --report");
    })
}

/// Whether the guide stands above the brightness page.
pub fn guide_wanted(view: &View<'_>) -> bool {
    view.session.status.as_ref().is_some_and(|status| {
        status.monitors.is_empty()
            || model::all_away(status)
            || blocking_problem(&status.monitors).is_some()
    })
}

/// No display configured, none connected, or none that can be driven.
pub fn guide(s: &mut Scene<'_>, view: &View<'_>, x: f32, y: f32, width: f32) -> f32 {
    let Some(status) = &view.session.status else {
        return 0.0;
    };
    let words = view.words;
    if model::all_away(status) {
        let skin = themed(view);
        let skin = Skin {
            card: skin.ground,
            ..skin
        };
        let line = words.tr("No display is connected. Settings are kept.");
        return card(s, view, skin, [x, y, width], |c| {
            c.text(Family::Ui, 12.0, &line, skin.muted);
        });
    }
    let configured = !status.monitors.is_empty();
    let problem = if configured {
        blocking_problem(&status.monitors)
    } else {
        status.display_problem.as_ref()
    };
    let title = words.tr(if configured {
        "Displays cannot be controlled"
    } else if problem.is_some() {
        "Your displays can't be reached yet"
    } else {
        "No displays configured yet"
    });
    let explanation = match problem {
        Some(problem) => words.problem_text(problem.code, &problem.message),
        None => words.tr("SunReactor adds displays it can control by itself. To check what it sees, choose your city and tune brightness limits, open the setup:"),
    };
    let fix = problem
        .and_then(|p| p.fix.clone())
        .filter(|f| !f.is_empty());
    // The guide lies on the page: only its edge sets it apart.
    let skin = themed(view);
    let skin = Skin {
        card: skin.ground,
        ..skin
    };
    card(s, view, skin, [x, y, width], |c| {
        c.head(&title, &explanation);
        if let Some(fix) = &fix {
            c.gap(6.0);
            let label = words.tr("Run this; SunReactor retries by itself:");
            c.text(Family::Ui, 11.0, &label, skin.ink);
            c.gap(2.0);
            c.command(fix);
        }
        if !configured {
            c.gap(6.0);
            let label = words.tr("Interactive setup (displays, city & schedule):");
            c.text(Family::Ui, 11.0, &label, skin.ink);
            c.gap(2.0);
            c.command("sunreactorctl tui");
        }
        if problem.is_none() {
            c.gap(6.0);
            let label = words.tr("Or auto-detect displays directly:");
            c.text(Family::Ui, 11.0, &label, skin.muted);
            c.gap(2.0);
            c.command("sunreactorctl discover --apply");
        }
        c.gap(6.0);
        let label = words.tr(if view.state.report_asked {
            "Collecting the report…"
        } else {
            "Reporting a problem? Copy a diagnosis to paste into it."
        });
        c.report(&label, &words.tr("Copy report"));
    })
}

/// Whether the saved-displays card should show (only when a saved display is away).
pub fn saved_displays_wanted(view: &View<'_>) -> bool {
    view.session
        .status
        .as_ref()
        .is_some_and(|status| !model::away_monitors(status).is_empty())
}

/// Lists saved displays that are not connected, with a Forget button each.
pub fn saved_displays(s: &mut Scene<'_>, view: &View<'_>, x: f32, y: f32, width: f32) -> f32 {
    let Some(status) = &view.session.status else {
        return 0.0;
    };
    let away = model::away_monitors(status);
    if away.is_empty() {
        return 0.0;
    }
    let words = view.words;
    let skin = themed(view);
    card(s, view, skin, [x, y, width], |c| {
        let heading = words.tr("Saved displays");
        c.text(Family::UiStrong, 12.0, &heading, skin.ink);
        let away_label = words.tr("Not connected");
        let forget_label = words.tr("Forget");
        let size = c.px(12.0);
        let btn_text = c.s.shape(Family::Ui, size, &forget_label);
        let btn_w = btn_text.width.ceil() + c.px(18.0);
        let btn_h = c.px(26.0);
        for monitor in away {
            c.gap(6.0);
            let row_top = c.y;
            let room = (c.width - btn_w - c.px(8.0)).max(c.px(40.0));
            let name_line =
                c.s.fonts
                    .elided(Family::Ui, size, &monitor.logical_id, room);
            let sub_size = c.px(10.5);
            let sub_line = c.s.fonts.elided(Family::Ui, sub_size, &away_label, room);
            c.s.line(name_line, c.x, row_top + size, skin.muted, true);
            c.s.line(sub_line, c.x, row_top + size + c.px(14.0), skin.muted, true);
            let id = Id::Forget(monitor.logical_id.clone());
            let bx = c.x + c.width - btn_w;
            let by = row_top + ((c.px(28.0) - btn_h) / 2.0).max(0.0).round();
            let fill = if c.view.hovered(&id) || c.view.pressed(&id) {
                skin.card.mix(skin.ink, 0.1)
            } else {
                skin.ground
            };
            let edge = if c.view.focused(&id) {
                skin.accent
            } else {
                skin.border
            };
            c.s.round(bx, by, btn_w, btn_h, c.px(4.0), fill);
            c.s.frame(
                bx,
                by,
                btn_w,
                btn_h,
                c.px(4.0),
                c.px(if c.view.focused(&id) { 2.0 } else { 1.0 }).max(1.0),
                edge,
            );
            let label = c.s.shape(Family::Ui, size, &forget_label);
            let lx = bx + ((btn_w - label.width) / 2.0).round();
            let ly = by + ((btn_h + size * 0.72) / 2.0).round();
            c.s.line(label, lx, ly, skin.ink, true);
            c.s.hit(id, bx, by, btn_w, btn_h);
            c.y = row_top + c.px(30.0).max(btn_h);
        }
    })
}

/// The themes this panel paints, as they are listed.
pub const THEMES: [(&str, &str); 2] = [("fluent", "Fluent"), ("handheld", "Handheld")];

/// A list laid over the popup, its top right corner at (`right`, `top`).
struct Menu<'a> {
    right: f32,
    top: f32,
    width: f32,
    /// The row, its text, whether it is the chosen one, and a second line.
    rows: Vec<(Id, String, bool, String)>,
    skin: Skin,
    view: &'a View<'a>,
}

impl Menu<'_> {
    fn draw(self, s: &mut Scene<'_>) {
        let scale = self.view.settings.scale;
        let px = |v: f32| (v * scale).round();
        let row = px(30.0);
        let pad = px(4.0);
        let tall = |caption: &str| if caption.is_empty() { row } else { px(42.0) };
        let height = self.rows.iter().map(|r| tall(&r.3)).sum::<f32>() + 2.0 * pad;
        let (x, y) = (self.right - self.width, self.top);
        let skin = self.skin;
        s.round(x, y, self.width, height, px(8.0), skin.card);
        s.frame(
            x,
            y,
            self.width,
            height,
            px(8.0),
            px(1.0).max(1.0),
            skin.border,
        );
        s.area(Id::Overlay, [x, y, self.width, height], None, 0, false);
        let size = px(13.0);
        let mut next = y + pad;
        for (id, text, checked, caption) in self.rows {
            let (ry, row) = (next, tall(&caption));
            next += row;
            let (rx, rw) = (x + pad, self.width - 2.0 * pad);
            if checked {
                s.round(rx, ry, rw, row, px(4.0), skin.accent.alpha(0.14));
            } else if self.view.hovered(&id) {
                s.round(rx, ry, rw, row, px(4.0), skin.ink.alpha(0.07));
            }
            if self.view.focused(&id) {
                s.frame(rx, ry, rw, row, px(4.0), px(1.0).max(1.0), skin.accent);
            }
            let room = rw - px(34.0);
            let line = s.fonts.elided(Family::Ui, size, &text, room);
            let tx = rx + px(26.0);
            let middle = if caption.is_empty() {
                row / 2.0
            } else {
                px(15.0)
            };
            s.line(
                line,
                tx,
                ry + (middle + size * 0.36).round(),
                skin.ink,
                true,
            );
            if !caption.is_empty() {
                let line = s.fonts.elided(Family::Ui, px(10.0), &caption, room);
                s.line(line, tx, ry + px(33.0), skin.muted, true);
            }
            if checked {
                let cx = rx + px(8.0);
                let points = vec![
                    (cx, ry + row / 2.0),
                    (cx + px(3.0), ry + row / 2.0 + px(3.0)),
                    (cx + px(10.0), ry + row / 2.0 - px(4.0)),
                ];
                s.path(points, Some(px(1.5).max(1.0)), skin.accent);
            }
            s.hit(id, rx, ry, rw, row);
        }
    }
}

pub fn picker(s: &mut Scene<'_>, view: &View<'_>, right: f32, top: f32) {
    let words = view.words;
    let follows = view.settings.theme == "follow";
    let terminal = view
        .session
        .status
        .as_ref()
        .and_then(|status| status.theme.as_ref())
        .map_or(String::new(), |theme| {
            words.with(
                "Placeholder is a theme name",
                "Terminal theme: %1",
                &[&theme.name],
            )
        });
    let follow = (
        Id::ThemeFollow,
        words.tr("Follow SunReactor"),
        follows,
        terminal,
    );
    let themes = THEMES.iter().enumerate().map(|(i, (id, name))| {
        let chosen = !follows && view.theme.id == *id;
        (Id::ThemeRow(i), (*name).to_owned(), chosen, String::new())
    });
    Menu {
        right,
        top,
        width: (220.0 * view.settings.scale).round(),
        rows: std::iter::once(follow).chain(themes).collect(),
        skin: themed(view),
        view,
    }
    .draw(s);
}

/// What the theme button says.
pub fn theme_tip(view: &View<'_>) -> String {
    let name = THEMES
        .iter()
        .find(|(id, _)| view.theme.id == *id)
        .map_or("", |(_, name)| name);
    let msgid = if view.settings.theme == "follow" {
        "Theme: %1 · follows the terminal"
    } else {
        "Theme: %1 · pinned"
    };
    let mut text = view
        .words
        .with("Tooltip; placeholder is a theme name", msgid, &[name]);
    let status = view.session.status.as_ref();
    if let Some(warning) = status.and_then(|s| s.theme_warning.as_deref()) {
        text = format!("{text}\n{warning}");
    }
    text
}

/// What the status lamp says.
pub fn lamp_tip(view: &View<'_>) -> String {
    let Some(status) = &view.session.status else {
        return String::new();
    };
    view.words.tr(match model::choice(status) {
        model::Choice::Paused => "Paused",
        model::Choice::Manual => "Set by hand",
        model::Choice::Automatic if status.desktop_idle_dimmed => "Dimmed while idle",
        model::Choice::Automatic => "Following the sun",
    })
}

pub fn pause_menu(s: &mut Scene<'_>, view: &View<'_>, right: f32, bottom: f32) {
    let rows: Vec<_> = model::pause_options(view.words)
        .into_iter()
        .map(|(minutes, text)| (Id::PauseFor(minutes), text, false, String::new()))
        .collect();
    let height = (30.0 * rows.len() as f32 + 8.0) * view.settings.scale;
    Menu {
        right,
        top: (bottom - height).max(0.0).round(),
        width: (200.0 * view.settings.scale).round(),
        rows,
        skin: themed(view),
        view,
    }
    .draw(s);
}
