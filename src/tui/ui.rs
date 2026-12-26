mod automation;
pub(crate) mod chrome;
pub(crate) mod fonts;
pub(crate) mod kit;
mod light_cycle;
pub(crate) mod location;
pub(crate) mod monitor_selector;
mod monitors;
pub(crate) mod settings;
mod weather;
pub(crate) mod weather_art;
pub(crate) mod weather_model;

use crate::tui::i18n::tr;
pub(crate) use automation::format_time;
use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::Style,
    widgets::Block,
    Frame,
};

use crate::tui::model::ResponsiveMode;
use crate::tui::{theme::Palette, Model, Tab};

const LOGO_MIN_WIDTH: u16 = 76;
// The full masthead is valuable character, but below this height it steals
// the rows that make the workspaces legible. Compact terminals keep the
// dual-tone `✻ SunReactor` identity row instead.
const LOGO_MIN_HEIGHT: u16 = 32;

pub fn ui(f: &mut Frame, app: &mut Model) {
    let size = f.area();
    let palette = app.config.tui.theme.palette();
    let styles = palette.styles();

    f.render_widget(Block::default().style(styles.base), size);

    let mode = ResponsiveMode::from_size(size.width, size.height);
    app.too_small = mode == ResponsiveMode::TooSmall;
    if app.too_small {
        render_too_small(f, size, &palette);
    } else {
        render_screen(f, app, size, &palette);
    }
    app.terminal_caps.adapt(f.buffer_mut(), &palette);
}

fn render_screen(f: &mut Frame, app: &mut Model, size: Rect, palette: &Palette) {
    let styles = palette.styles();

    let show_full_logo =
        app.config.tui.show_logo && size.width >= LOGO_MIN_WIDTH && size.height >= LOGO_MIN_HEIGHT;
    let header_height = if show_full_logo {
        chrome::FULL_HEADER_HEIGHT
    } else {
        1
    };
    // A breathing row above the tabs when the full masthead is shown.
    let header_gap = u16::from(show_full_logo);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(header_height),
            Constraint::Length(header_gap),
            Constraint::Length(2),
            Constraint::Min(0),
            Constraint::Length(1),
        ])
        .split(size);

    chrome::render_header(f, app, chunks[0], &styles);
    chrome::render_tabs(f, app, chunks[2], &styles);

    let body = body_area(chunks[3]);
    match app.active_tab {
        Tab::Monitors => monitors::render_monitors(f, app, body, &styles),
        Tab::Limits => automation::render_automation(f, app, body, &styles),
        Tab::Location => location::render_location(f, app, body, &styles),
        Tab::Weather => weather::render_weather(f, app, body, &styles),
        Tab::Settings => settings::render_settings(f, app, body, &styles),
    }

    chrome::render_footer(f, app, chunks[4], &styles);

    if app.show_help {
        chrome::render_help(f, app, palette);
    }

    if let crate::tui::model::ActiveModal::Forget(ref id) = app.active_modal {
        render_forget_modal(f, palette, id);
    }

    let mut theme_state = None;
    if let crate::tui::model::ActiveModal::ThemeSelect(ref state, _) = app.active_modal {
        theme_state = Some(*state);
    }

    if let Some(mut state) = theme_state {
        render_theme_modal(f, palette, &mut state);
        if let crate::tui::model::ActiveModal::ThemeSelect(ref mut app_state, _) = app.active_modal
        {
            *app_state = state;
        }
    }
}

fn clock_12h(time: &chrono::DateTime<chrono::FixedOffset>, seconds: bool) -> String {
    use chrono::Timelike;
    let digits = time.format(if seconds { "%I:%M:%S" } else { "%I:%M" });
    let period = if time.hour() < 12 { tr("AM") } else { tr("PM") };
    format!("{digits} {period}")
}

/// Workspaces get a one-column gutter and one row of air under the tabs.
fn body_area(area: Rect) -> Rect {
    let top = u16::from(area.height > 12);
    Rect::new(
        area.x + 1,
        area.y + top,
        area.width.saturating_sub(2),
        area.height.saturating_sub(top),
    )
}

fn render_too_small(f: &mut Frame, area: Rect, palette: &Palette) {
    use ratatui::layout::Alignment;
    use ratatui::text::{Line, Span};
    use ratatui::widgets::Paragraph;

    let styles = palette.styles();
    let lines = vec![
        Line::from(vec![
            Span::styled(kit::BRAND_MARK, styles.chrome_title_secondary),
            Span::raw(" "),
            Span::styled("SunReactor", styles.chrome_title),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            tr("Terminal too small"),
            styles.status_warning,
        )),
        Line::from(Span::styled(
            crate::tr_format!("{}×{} · needs 40×12", area.width, area.height),
            styles.text_muted,
        )),
        Line::from(""),
        Line::from(Span::styled(tr("q to quit"), styles.text_muted)),
    ];
    let height = (lines.len() as u16 + 2).min(area.height);
    let inner = kit::centered(area, area.width, height);
    f.render_widget(
        Paragraph::new(lines)
            .alignment(Alignment::Center)
            .block(kit::panel("SunReactor", false, &styles)),
        inner,
    );
}

fn render_forget_modal(f: &mut Frame, palette: &Palette, id: &str) {
    use ratatui::text::Line;
    use ratatui::widgets::{Borders, Clear, Paragraph, Wrap};

    let styles = palette.styles();
    let area = kit::centered(f.area(), 50.min(f.area().width), 6.min(f.area().height));
    f.render_widget(Clear, area);
    let lines = vec![
        Line::from(crate::tr_format!("Forget `{id}`?")),
        Line::from(tr("Its settings are removed (the config is backed up).")),
    ];
    f.render_widget(
        Paragraph::new(lines).wrap(Wrap { trim: true }).block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(ratatui::widgets::BorderType::Rounded)
                .border_style(Style::default().fg(palette.secondary_accent))
                .style(styles.text_primary.bg(palette.bg))
                .title(tr(" Forget · Enter yes · Esc no ")),
        ),
        area,
    );
}

fn render_theme_modal(f: &mut Frame, palette: &Palette, state: &mut ratatui::widgets::ListState) {
    use ratatui::widgets::{Borders, Clear, List, ListItem};

    let area = f.area();
    let width = 50;
    let height = 20;
    let x = area.width.saturating_sub(width) / 2;
    let y = area.height.saturating_sub(height) / 2;
    let modal_area =
        ratatui::layout::Rect::new(x, y, width.min(area.width), height.min(area.height));

    f.render_widget(Clear, modal_area);

    // One heading row above each group; `state` counts themes only.
    let registry = crate::theme::registry();
    let selected = state.selected().unwrap_or(0);
    let mut items: Vec<ListItem> = Vec::new();
    let (mut selected_row, mut heading_row) = (0, None);
    let mut group = None;
    for (index, theme) in registry.grouped().into_iter().enumerate() {
        let first = group != Some(theme.group);
        if first {
            group = Some(theme.group);
            items.push(
                ListItem::new(tr(theme.group.title()))
                    .style(Style::default().fg(palette.text_muted)),
            );
        }
        if index == selected {
            selected_row = items.len();
            heading_row = first.then(|| items.len() - 1);
        }
        items.push(ListItem::new(format!(" {} ", theme.name)));
    }
    let mut view = ratatui::widgets::ListState::default()
        .with_selected(Some(selected_row))
        .with_offset(heading_row.map_or(state.offset(), |row| state.offset().min(row)));

    let list = List::new(items)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(ratatui::widgets::BorderType::Rounded)
                .border_style(Style::default().fg(palette.secondary_accent))
                .style(Style::default().bg(palette.bg))
                .title(tr(" Theme · Enter apply · Esc cancel ")),
        )
        .highlight_style(
            Style::default()
                .bg(palette.accent)
                .fg(palette.bg)
                .add_modifier(ratatui::style::Modifier::BOLD),
        )
        .highlight_symbol(kit::CURSOR);

    f.render_stateful_widget(list, modal_area, &mut view);
    *state.offset_mut() = view.offset();
}

pub(super) fn truncate(value: &str, max: usize) -> String {
    use ratatui::text::Span;

    if Span::raw(value).width() <= max {
        value.to_string()
    } else {
        if max == 0 {
            return String::new();
        }

        let mut truncated = String::new();
        let available = max.saturating_sub(Span::raw("…").width());
        let mut used = 0;
        for grapheme in Span::raw(value).styled_graphemes(Style::default()) {
            used += kit::cell_width(grapheme.symbol);
            if used > available {
                break;
            }
            truncated.push_str(grapheme.symbol);
        }
        truncated.push('…');
        truncated
    }
}
