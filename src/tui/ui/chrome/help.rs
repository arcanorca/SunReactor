use ratatui::{
    style::Modifier,
    text::{Line, Span},
    widgets::{Clear, Paragraph},
    Frame,
};

use super::super::kit;
use super::super::monitors::wrapped;
use crate::tui::theme::Palette;
use crate::tui::Model;

/// Keys that work everywhere or in several places, too many for the footer.
const OTHER_KEYS: &[(&str, &str)] = &[
    ("F1", "Help, the same as ?"),
    ("Ctrl+C", "Quit, saving a pending change"),
    ("Ctrl+Z", "Suspend to the shell (fg returns)"),
    ("PgUp PgDn", "Jump in a list; Home / End go to its ends"),
    ("[ ]", "Previous / next monitor"),
    ("s", "Suspend writes (Monitors, Automation, Settings)"),
    ("r", "Resume writes (Monitors, Settings)"),
    ("Space", "Suspend or resume (Automation)"),
];

pub(crate) fn render_help(f: &mut Frame, app: &mut Model, palette: &Palette) {
    let screen = f.area();
    let styles = palette.styles();
    let width = screen.width.saturating_sub(4).clamp(30, 72);
    let height = screen.height.saturating_sub(2).clamp(8, 26);
    let area = kit::centered(screen, width, height);

    f.render_widget(Clear, area);

    let context = crate::tui::command::commands_for_workspace(app);
    let key_width = 16;
    let inner_width = area.width.saturating_sub(4);
    let mut lines = Vec::new();

    let command_lines = |keys: &'static str, action: &'static str| {
        let room = inner_width.saturating_sub(key_width as u16);
        wrapped(action, room, styles.text_primary)
            .into_iter()
            .enumerate()
            .map(|(row, mut line)| {
                let key = if row == 0 { keys } else { "" };
                line.spans[0] = Span::styled(
                    kit::pad_to(key, key_width),
                    styles.key_hint.add_modifier(Modifier::BOLD),
                );
                line
            })
            .collect::<Vec<_>>()
    };

    lines.push(kit::heading(context.context.title(), inner_width, &styles));
    if context.current_commands.is_empty() {
        lines.push(Line::from(Span::styled(
            "Nothing to adjust here.",
            styles.text_muted,
        )));
    } else {
        for command in context.current_commands {
            lines.extend(command_lines(command.keys, command.action));
        }
    }

    if !context.global_commands.is_empty() {
        lines.push(Line::from(""));
        lines.push(kit::heading("Everywhere", inner_width, &styles));
        for command in context.global_commands {
            lines.extend(command_lines(command.keys, command.action));
        }
    }

    lines.push(Line::from(""));
    lines.push(kit::heading("Symbols", inner_width, &styles));
    for item in crate::tui::command::OFFICIAL_SYMBOLS {
        lines.push(Line::from(vec![
            Span::styled(kit::pad_to(item.symbol, key_width), styles.focus_marker),
            Span::styled(item.meaning, styles.text_muted),
        ]));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled("Effects  ", styles.data_label),
        Span::styled(app.config.tui.effects.label(), styles.text_primary),
    ]));
    if !context.global_commands.is_empty() {
        lines.push(Line::from(""));
        lines.push(kit::heading("More keys", inner_width, &styles));
        for (keys, action) in OTHER_KEYS {
            lines.extend(command_lines(keys, action));
        }
    }

    let inner_height = area.height.saturating_sub(2);
    let max_scroll = lines.len().saturating_sub(usize::from(inner_height));
    app.help_scroll = app.help_scroll.min(max_scroll);
    let scroll = app.help_scroll;
    let title = if max_scroll > 0 {
        format!("Help · {}/{}", scroll + 1, max_scroll + 1)
    } else {
        String::from("Help")
    };
    let block = kit::with_meta(
        kit::panel(&title, true, &styles),
        vec![
            Span::styled("Esc", styles.key_hint),
            Span::styled(" close", styles.key_hint_desc),
        ],
    );

    f.render_widget(
        Paragraph::new(lines)
            .scroll((scroll as u16, 0))
            .style(styles.base)
            .block(block),
        area,
    );
}
