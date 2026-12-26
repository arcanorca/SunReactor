pub(crate) fn now_epoch_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

use crate::tui::i18n::{tr, tr_dynamic};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use ratatui::{
    layout::Rect,
    style::Modifier,
    text::{Line, Span},
    widgets::{Clear, Paragraph},
    Frame,
};

use super::super::kit::{self, FieldKind, FieldState};
use super::super::truncate;
use super::layout::display_name;
use crate::ipc::{DisplayProblem, DisplayState, MonitorStatus, ProblemCode};
use crate::tui::model::OperationalMode;
use crate::tui::motion::TransientKind;
use crate::tui::theme::SemanticStyles;
use crate::tui::{InputMode, Model, MonitorPaneFocus};

const LABEL_WIDTH: usize = 12;

/// A glyph, a short label, and a style for a monitor's availability.
pub(crate) fn monitor_state(
    monitor: Option<&MonitorStatus>,
    now_epoch_s: u64,
    styles: &SemanticStyles,
) -> (&'static str, String, ratatui::style::Style) {
    let Some(monitor) = monitor else {
        return (
            kit::HOLLOW,
            String::from(tr("Waiting for daemon")),
            styles.text_muted,
        );
    };
    // Where each word comes from the daemon's verdict; this only says it.
    let remaining = |until: Option<u64>| until.and_then(|until| until.checked_sub(now_epoch_s));
    let warn = |label: String| (kit::WARN, label, styles.status_warning);
    let quiet = |label: &str| (kit::HOLLOW, String::from(label), styles.text_muted);
    match (monitor.display_state(now_epoch_s), &monitor.problem) {
        (DisplayState::Off, _) => quiet(tr("Disabled")),
        (DisplayState::Waiting, _) if monitor.connected == Some(false) => {
            quiet(tr("Not connected"))
        }
        (DisplayState::Waiting, Some(problem)) => quiet(problem_tag(problem.code)),
        (_, Some(problem)) => warn(String::from(problem_tag(problem.code))),
        (DisplayState::Unavailable, None) => warn(
            match remaining(monitor.backoff_until_epoch_s).filter(|seconds| *seconds > 0) {
                Some(seconds) => crate::tr_format!("Retrying in {seconds}s"),
                None => String::from(tr("Unavailable")),
            },
        ),
        (DisplayState::Contested, None) => warn(
            match remaining(monitor.contested_until_epoch_s).filter(|seconds| *seconds > 0) {
                Some(seconds) => {
                    crate::tr_format!("Contested · {}m", seconds.saturating_add(59) / 60)
                }
                None => String::from(tr("Contested")),
            },
        ),
        (DisplayState::Deferred, None) => warn(
            match remaining(monitor.manual_deferred_until_epoch_s).filter(|seconds| *seconds > 0) {
                Some(seconds) => crate::tr_format!("Manual cap · {seconds}s"),
                None => String::from(tr("Write budget deferred")),
            },
        ),
        (DisplayState::Duplicate, None) => quiet(tr("Duplicate of another display")),
        (DisplayState::Ambiguous, None) => (
            kit::WARN,
            String::from(tr("Needs selector review")),
            styles.status_error,
        ),
        (DisplayState::Retargeted, None) => warn(String::from(tr("Connector changed"))),
        _ => match monitor.topology.as_deref() {
            Some("present") | None => (kit::DOT, String::from(tr("Ready")), styles.status_success),
            Some(_) => quiet(tr("Checking")),
        },
    }
}

/// The short header label for a problem; the sentence is shown in the pane.
fn problem_tag(code: ProblemCode) -> &'static str {
    match code {
        ProblemCode::DdcutilMissing => tr("No ddcutil"),
        ProblemCode::I2cDevMissing => tr("No i2c-dev"),
        ProblemCode::I2cPermissionDenied => tr("No access"),
        ProblemCode::DisplayNotFound => tr("Not found"),
        ProblemCode::DdcNotResponding => tr("No DDC/CI"),
        ProblemCode::DdcTimeout => tr("Timeout"),
        ProblemCode::BacklightNotWritable => tr("Read-only"),
        ProblemCode::WriteFailed => tr("Write failed"),
        ProblemCode::ConfigInvalid => tr("Config error"),
        ProblemCode::DisplayOff => tr("Display off"),
        ProblemCode::DisplayNotAnswering => tr("Waiting"),
        ProblemCode::DisplayWaking => tr("Waking"),
        ProblemCode::PhysicalMonitorAmbiguous => tr("Mirrored"),
        ProblemCode::DisplayAmbiguous => tr("Which one?"),
        ProblemCode::BusSelectorOnly => tr("Bus only"),
        ProblemCode::DuplicateDisplay => tr("Duplicate"),
        ProblemCode::Contested => tr("Contested"),
        ProblemCode::ReadbackStale => tr("Unchecked"),
        ProblemCode::Unknown => tr("Unavailable"),
    }
}

/// Word-wraps `text` behind the data-line indent. A word longer than the row
/// is split, so a fix command is never cut off.
pub(crate) fn wrapped(text: &str, width: u16, style: ratatui::style::Style) -> Vec<Line<'static>> {
    let room = usize::from(width).saturating_sub(2).max(8);
    let mut rows = vec![String::new()];
    for word in text.split_whitespace() {
        let row = rows.last_mut().expect("starts with one row");
        if !row.is_empty() && kit::cell_width(row) + 1 + kit::cell_width(word) > room {
            rows.push(String::new());
        } else if !row.is_empty() {
            row.push(' ');
        }
        let mut used = kit::cell_width(rows.last().expect("never empty"));
        for grapheme in Span::raw(word).styled_graphemes(style) {
            let cells = kit::cell_width(grapheme.symbol);
            if used + cells > room {
                rows.push(String::new());
                used = 0;
            }
            rows.last_mut()
                .expect("never empty")
                .push_str(grapheme.symbol);
            used += cells;
        }
    }
    rows.into_iter()
        .map(|row| Line::from(vec![Span::raw(kit::BLANK_CURSOR), Span::styled(row, style)]))
        .collect()
}

/// The daemon's reason and its fix command.
pub(crate) fn problem_lines(
    problem: &DisplayProblem,
    width: u16,
    styles: &SemanticStyles,
) -> Vec<Line<'static>> {
    let style = if problem.code.is_waiting() {
        styles.text_muted
    } else {
        styles.status_warning
    };
    // Waiting reports append a numeric readback to a stable diagnostic.
    let message = problem
        .message
        .rsplit_once(" Last known brightness: ")
        .and_then(|(reason, value)| Some((reason, value.strip_suffix("%.")?.parse::<u8>().ok()?)))
        .map(|(reason, percent)| {
            let mut text = tr_dynamic(reason).to_owned();
            text.push_str(&crate::tr_format!(" Last known brightness: {percent}%."));
            text
        });
    let mut lines = wrapped(
        message
            .as_deref()
            .unwrap_or_else(|| tr_dynamic(&problem.message)),
        width,
        style,
    );
    if let Some(fix) = &problem.fix {
        let fix = tr_dynamic(fix);
        lines.extend(wrapped(
            &crate::tr_format!("Fix: {fix}"),
            width,
            styles.text_primary,
        ));
    }
    lines
}

/// Fits the three sections into `height` rows. The brightness value, the
/// problem and the range controls stay; the rest is cut from the bottom.
/// Returns the lines and the row where the range section starts.
fn stack_sections(
    mut brightness: Vec<Line<'static>>,
    problem_rows: usize,
    range: Vec<Line<'static>>,
    automation: Vec<Line<'static>>,
    height: usize,
    range_focused: bool,
) -> (Vec<Line<'static>>, Option<usize>) {
    // Heading, problem and the applied value: what must not be lost.
    let essential = (problem_rows + 2).min(brightness.len());
    let room = height.saturating_sub(range.len() + 1);
    // While the range is being changed it outranks the problem text.
    let keep = if range_focused {
        room.max(1)
    } else {
        room.max(essential)
    }
    .min(brightness.len());
    // Cutting is for the range; where it cannot fit anyway, keep the rows.
    if keep + 1 + range.len() <= height {
        brightness.truncate(keep);
    }
    let mut lines = brightness;
    let mut range_row = None;
    if lines.len() + 1 + range.len() <= height {
        lines.push(Line::from(""));
        range_row = Some(lines.len());
        lines.extend(range);
        if lines.len() + 1 + automation.len() <= height {
            lines.push(Line::from(""));
            lines.extend(automation);
        }
    }
    (lines, range_row)
}

/// `Path` and its value, wrapped under its own column.
fn path_lines(path: &str, width: u16, styles: &SemanticStyles) -> Vec<Line<'static>> {
    let column = kit::BLANK_CURSOR.chars().count() + LABEL_WIDTH + 4;
    let room = width.saturating_sub(column as u16);
    wrapped(path, room, styles.text_muted)
        .into_iter()
        .enumerate()
        .map(|(row, mut line)| {
            let value = line.spans.split_off(1);
            if row == 0 {
                return kit::data_line(tr("Path"), LABEL_WIDTH, value, styles);
            }
            let mut spans = vec![Span::raw(" ".repeat(column))];
            spans.extend(value);
            Line::from(spans)
        })
        .collect()
}

/// Returns only a physically meaningful applied brightness value. Runtime
/// state bounds normal writes, but a malformed or older IPC peer must not make
/// an impossible percentage look plausible.
pub(crate) fn valid_applied_percent(last_applied: Option<u8>) -> Option<u8> {
    last_applied.filter(|value| *value <= 100)
}

/// The configured range and gamma (`transition_gamma`), or `None` when the daemon reports a
/// monitor this configuration does not describe. Callers must not invent
/// placeholder limits for such a monitor.
pub(crate) fn monitor_limits(app: &Model, logical_id: &str) -> Option<(u8, u8, f64)> {
    app.config
        .monitors
        .iter()
        .find(|monitor| monitor.logical_id == logical_id)
        .map(|monitor| (monitor.min_pct, monitor.max_pct, monitor.transition_gamma))
}

#[allow(clippy::too_many_lines)] // one pane, top to bottom
pub(crate) fn render_monitor_detail(
    f: &mut Frame,
    app: &mut Model,
    monitor: &MonitorStatus,
    area: Rect,
    styles: &SemanticStyles,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let detail_focused =
        matches!(app.monitor_pane_focus, MonitorPaneFocus::Detail) && app.workspace_focused();
    let (glyph, state_text, state_style) =
        monitor_state(Some(monitor), now_epoch_seconds(), styles);
    let name = display_name(app, &monitor.logical_id);
    let block = kit::with_meta(
        kit::panel(
            &truncate(&name, usize::from(area.width.saturating_sub(30))),
            detail_focused,
            styles,
        ),
        vec![
            Span::styled(
                monitor
                    .backend
                    .map_or_else(|| tr("Unknown"), |backend| tr(backend.display_label())),
                styles.text_muted,
            ),
            Span::styled(kit::SEPARATOR, styles.border_normal),
            Span::styled(format!("{glyph} {state_text}"), state_style),
        ],
    );
    let inner = block.inner(area);
    // Reset the whole pane so shorter live values cannot leave stale cells.
    f.render_widget(Clear, area);
    f.render_widget(block.style(styles.base), area);
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    let limits = monitor_limits(app, &monitor.logical_id);
    let applied = valid_applied_percent(monitor.last_applied_percent);
    let editing = matches!(app.input_mode, InputMode::Editing);
    let width = inner.width;

    // ── Brightness ────────────────────────────────────────────────────────
    let mut brightness = vec![kit::heading(tr("Brightness"), width, styles)];
    if let Some(problem) = &monitor.problem {
        brightness.extend(problem_lines(problem, width, styles));
    }
    if app.can_forget(&monitor.logical_id) {
        brightness.extend(wrapped(
            tr("f  Forget this display"),
            width,
            styles.text_muted,
        ));
    }
    let problem_rows = brightness.len() - 1;
    brightness.push(kit::data_line(
        tr("Applied"),
        LABEL_WIDTH,
        applied.map_or_else(
            || vec![Span::styled(tr("Unknown"), styles.text_muted)],
            |value| {
                let mut value = vec![
                    Span::styled(format!("{} ", kit::DOT), styles.data_value),
                    Span::styled(format!("{value}%"), styles.data_value),
                ];
                if let Some(hold) = monitor.external_hold.filter(|hold| hold.remaining_s > 0) {
                    value.push(Span::styled(
                        crate::tr_format!(
                            "  external · {}m",
                            hold.remaining_s.saturating_add(59) / 60
                        ),
                        styles.status_warning,
                    ));
                }
                value
            },
        ),
        styles,
    ));
    let target = app
        .monitor_targets_now
        .iter()
        .find(|target| target.logical_id == monitor.logical_id);
    if let Some(target) = target {
        let mut value = vec![Span::styled(
            format!("{}%", target.weather_percent),
            styles.text_primary,
        )];
        if app.monitor_policy_preview_pending() {
            value.push(Span::styled(tr("  updating…"), styles.text_muted));
        } else if target.weather_percent != target.solar_percent {
            value.push(Span::styled(
                crate::tr_format!("  {}% before weather", target.solar_percent),
                styles.text_muted,
            ));
        }
        brightness.push(kit::data_line(tr("Target"), LABEL_WIDTH, value, styles));
    }
    brightness.push(kit::data_line(
        tr("Mode"),
        LABEL_WIDTH,
        vec![mode_span(app, monitor, styles)],
        styles,
    ));
    if let Some(path) = &monitor.control_path {
        brightness.extend(path_lines(path, width, styles));
    }
    if let Some(note) = &monitor.control_path_note {
        brightness.extend(wrapped(tr_dynamic(note), width, styles.status_warning));
    }

    // ── Range ─────────────────────────────────────────────────────────────
    let min_focused = detail_focused && app.monitor_control_index == 0;
    let max_focused = detail_focused && app.monitor_control_index == 1;
    let edit_text = app
        .active_input_ref()
        .map(|input| input.value().to_owned())
        .unwrap_or_default();
    let mut range = vec![kit::heading(tr("Brightness range"), width, styles)];
    if let Some((min_pct, max_pct, _)) = limits {
        range.push(range_track(
            app,
            min_pct,
            max_pct,
            applied,
            (min_focused, max_focused),
            width,
            styles,
        ));
        range.push(kit::field_line(
            tr("Minimum"),
            LABEL_WIDTH,
            &format!("{min_pct}%"),
            FieldKind::Adjustable,
            FieldState::new(min_focused, min_focused && editing),
            Some(&edit_text),
            styles,
        ));
        range.push(kit::field_line(
            tr("Maximum"),
            LABEL_WIDTH,
            &format!("{max_pct}%"),
            FieldKind::Adjustable,
            FieldState::new(max_focused, max_focused && editing),
            Some(&edit_text),
            styles,
        ));
    } else {
        range.push(kit::data_line(
            tr("Range"),
            LABEL_WIDTH,
            vec![Span::styled(
                tr("Not in configuration"),
                styles.status_warning,
            )],
            styles,
        ));
    }

    // ── Automation ────────────────────────────────────────────────────────
    let mut automation = vec![kit::heading(tr("Automation"), width, styles)];
    let now_local = app.current_local_time();
    if let Some(next) = app.next_automation_milestone(&now_local) {
        let when = if next.is_tomorrow {
            crate::tr_format!("tomorrow {}", next.time_str)
        } else {
            next.time_str.clone()
        };
        automation.push(kit::data_line(
            tr("Next"),
            LABEL_WIDTH,
            vec![
                Span::styled(tr(next.milestone_label), styles.text_primary),
                Span::styled(crate::tr_format!(" at {when} → "), styles.text_muted),
                Span::styled(format!("{}%", next.target_percent), styles.text_primary),
            ],
            styles,
        ));
    }
    if let Some((_, _, gamma)) = limits {
        automation.push(kit::data_line(
            tr("Gamma"),
            LABEL_WIDTH,
            vec![Span::styled(format!("{gamma:.2}"), styles.text_primary)],
            styles,
        ));
    }

    let (lines, range_row) = stack_sections(
        brightness,
        problem_rows,
        range,
        automation,
        usize::from(inner.height),
        detail_focused,
    );
    f.render_widget(Paragraph::new(lines), inner);

    if detail_focused && editing {
        if let (Some(start), Some(input)) = (range_row, app.active_input_ref()) {
            let offset = 2 + app.monitor_control_index.min(1) as u16;
            let row = Rect::new(inner.x, inner.y + start as u16 + offset, inner.width, 1);
            if row.y < inner.y + inner.height {
                kit::place_field_cursor(f, row, LABEL_WIDTH, input.visual_cursor());
            }
        }
    }
}

fn mode_span(app: &Model, monitor: &MonitorStatus, styles: &SemanticStyles) -> Span<'static> {
    if !monitor.enabled {
        return Span::styled(tr("Disabled"), styles.text_muted);
    }
    if let Some(value) = monitor.override_percent {
        return Span::styled(
            crate::tr_format!("Manual override · {value}%"),
            styles.status_warning.add_modifier(Modifier::BOLD),
        );
    }
    match app.operational_mode() {
        OperationalMode::Automatic => Span::styled(tr("Automatic"), styles.status_success),
        OperationalMode::Override => Span::styled(
            tr("Manual override"),
            styles.status_warning.add_modifier(Modifier::BOLD),
        ),
        OperationalMode::Suspended => Span::styled(
            tr("Suspended · writes paused"),
            styles.status_warning.add_modifier(Modifier::BOLD),
        ),
        OperationalMode::IdleDimmed => Span::styled(tr("Idle dimmed"), styles.status_warning),
        OperationalMode::Offline => Span::styled(tr("Daemon offline"), styles.status_error),
    }
}

/// One absolute 0–100 instrument: the allowed band between two handles, and
/// the applied brightness as `●` when it is known.
fn range_track(
    app: &Model,
    min_pct: u8,
    max_pct: u8,
    applied: Option<u8>,
    focus: (bool, bool),
    width: u16,
    styles: &SemanticStyles,
) -> Line<'static> {
    let track = usize::from(width).saturating_sub(2 + 2 + 4);
    if track < 10 {
        return Line::from("");
    }
    let position = |percent: u8| (usize::from(percent) * (track - 1) + 50) / 100;
    let min_index = position(min_pct);
    let max_index = position(max_pct).max(min_index);

    let now = Instant::now();
    let settling = |min: bool| {
        app.motion
            .active_transient
            .as_ref()
            .is_some_and(|transient| {
                matches!(transient.kind, TransientKind::RangeCommit { min: m } if m == min)
                    && transient.phase(now).is_some()
            })
    };

    let mut cells: Vec<(String, ratatui::style::Style)> = (0..track)
        .map(|index| {
            if index > min_index && index < max_index {
                (String::from("━"), styles.gauge_fill)
            } else {
                (String::from("─"), styles.gauge_track)
            }
        })
        .collect();
    if let Some(applied) = applied {
        cells[position(applied)] = (kit::DOT.to_owned(), styles.data_value);
    }
    let handle = |focused: bool, settle: bool| {
        if focused {
            (String::from("█"), styles.focus_marker)
        } else if settle {
            (String::from("┃"), styles.status_success)
        } else {
            (String::from("┃"), styles.data_value)
        }
    };
    cells[min_index] = handle(focus.0, settling(true));
    cells[max_index] = if max_index == min_index {
        handle(focus.0 || focus.1, settling(true) || settling(false))
    } else {
        handle(focus.1, settling(false))
    };

    let mut spans = vec![
        Span::raw(kit::BLANK_CURSOR),
        Span::styled("0 ", styles.text_muted),
    ];
    spans.extend(
        cells
            .into_iter()
            .map(|(symbol, style)| Span::styled(symbol, style)),
    );
    spans.push(Span::styled(" 100", styles.text_muted));
    Line::from(spans)
}
