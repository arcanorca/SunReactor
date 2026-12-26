use crate::tui::i18n::{tr, tr_dynamic};
use ratatui::{
    layout::Rect,
    style::Modifier,
    text::{Line, Span},
    widgets::{Clear, Paragraph, Wrap},
    Frame,
};

use super::super::kit;
use super::detail::{problem_lines, wrapped};
use crate::tui::model::MonitorWorkspaceState;
use crate::tui::theme::SemanticStyles;
use crate::tui::{Model, MonitorPaneFocus, Tab};

/// Shared empty-state presentation for Monitors and Automation, derived from
/// independent daemon, configuration, and discovery evidence.
#[allow(clippy::too_many_lines)] // one pane, top to bottom
pub(crate) fn render_monitor_workspace_state(
    f: &mut Frame,
    app: &Model,
    area: Rect,
    styles: &SemanticStyles,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }

    let setup_focused = app.workspace_focused()
        && (matches!(app.active_tab, Tab::Monitors)
            && matches!(app.monitor_pane_focus, MonitorPaneFocus::List)
            || matches!(app.active_tab, Tab::Limits));
    let action = |label: String| {
        Line::from(vec![
            kit::cursor_span(setup_focused, styles),
            Span::styled(
                label,
                if setup_focused {
                    styles.value_capsule_focused
                } else {
                    styles.data_value
                },
            ),
        ])
    };
    let mut lines = Vec::new();

    let title = match app.monitor_workspace_state() {
        MonitorWorkspaceState::DaemonUnavailable => {
            lines.push(Line::from(Span::styled(
                crate::tr_format!("{} Daemon unavailable", kit::HOLLOW),
                styles.status_error.add_modifier(Modifier::BOLD),
            )));
            lines.extend(wrapped(
                tr("SunReactor is not responding. Start the daemon, then return here."),
                area.width.saturating_sub(4),
                styles.text_muted,
            ));
            if let Some(reason) = &app.daemon_error {
                lines.extend(wrapped(
                    tr_dynamic(reason),
                    area.width.saturating_sub(4),
                    styles.status_warning,
                ));
            }
            if let Some(fix) = app.daemon_fix {
                let fix = tr_dynamic(fix);
                lines.extend(wrapped(
                    &crate::tr_format!("Fix: {fix}"),
                    area.width.saturating_sub(4),
                    styles.text_primary,
                ));
            }
            tr("Monitors")
        }
        MonitorWorkspaceState::Connecting => {
            lines.push(Line::from(Span::styled(
                tr("Connecting to the SunReactor daemon…"),
                styles.text_muted,
            )));
            tr("Monitors")
        }
        MonitorWorkspaceState::Discovering => {
            lines.push(Line::from(Span::styled(
                tr("Looking for compatible monitors…"),
                styles.text_primary.add_modifier(Modifier::BOLD),
            )));
            lines.push(Line::from(Span::styled(
                tr("Hardware discovery runs in the background."),
                styles.text_muted,
            )));
            tr("Monitors")
        }
        MonitorWorkspaceState::DiscoveredButUnconfigured {
            compatible_count,
            importable_count,
            incomplete_ddc_probe,
        } => {
            lines.push(Line::from(Span::styled(
                crate::tr_format!("{compatible_count} compatible monitor(s) found"),
                styles.text_primary.add_modifier(Modifier::BOLD),
            )));
            if let Some(report) = app.monitor_discovery_report() {
                for target in report.viable_targets().into_iter().take(4) {
                    lines.push(kit::detail_line(
                        vec![Span::styled(target.label.clone(), styles.text_primary)],
                        styles,
                    ));
                }
            }
            lines.push(Line::from(""));
            if importable_count > 0 && !incomplete_ddc_probe {
                lines.push(action(crate::tr_format!(
                    " Add {importable_count} monitor(s) "
                )));
                lines.push(Line::from(Span::styled(
                    tr("Saves verified selectors and reloads the daemon."),
                    styles.text_muted,
                )));
            } else {
                lines.push(Line::from(Span::styled(
                    if incomplete_ddc_probe {
                        tr("A DDC capability check was incomplete. Verify all displays before adding them.")
                    } else {
                        tr("No candidate can be added automatically without weakening topology safety.")
                    },
                    styles.status_warning,
                )));
                lines.extend(discovery_reason(app, area.width.saturating_sub(4), styles));
                lines.push(action(String::from(tr(" Scan again "))));
            }
            tr("Set up monitors")
        }
        MonitorWorkspaceState::NoCompatibleHardware => {
            lines.push(Line::from(Span::styled(
                tr("No compatible monitors were discovered"),
                styles.text_primary.add_modifier(Modifier::BOLD),
            )));
            lines.push(Line::from(Span::styled(
                tr("Connect a brightness-capable display, then scan again."),
                styles.text_muted,
            )));
            lines.extend(discovery_reason(app, area.width.saturating_sub(4), styles));
            lines.push(Line::from(""));
            lines.push(action(String::from(tr(" Scan again "))));
            tr("Set up monitors")
        }
        MonitorWorkspaceState::ConfiguredUnavailable => {
            lines.push(Line::from(Span::styled(
                crate::tr_format!(
                    "{} Configured monitors are temporarily unavailable",
                    kit::WARN
                ),
                styles.status_warning.add_modifier(Modifier::BOLD),
            )));
            lines.push(Line::from(Span::styled(
                tr("Check display power and connections. Your configuration has not been changed."),
                styles.text_muted,
            )));
            tr("Monitors")
        }
        MonitorWorkspaceState::Ready => {
            lines.push(Line::from(Span::styled(
                tr("Monitor status is updating…"),
                styles.text_muted,
            )));
            tr("Monitors")
        }
    };

    let block = kit::panel(title, setup_focused, styles);
    f.render_widget(Clear, area);
    f.render_widget(
        Paragraph::new(lines)
            .style(styles.base)
            .wrap(Wrap { trim: true })
            .block(block),
        area,
    );
}

/// Why the last scan could not see the displays, unless the daemon's own
/// notice above already says it.
fn discovery_reason(app: &Model, width: u16, styles: &SemanticStyles) -> Vec<Line<'static>> {
    let daemon_says = app
        .status
        .as_ref()
        .is_some_and(|status| status.display_problem.is_some());
    app.discovery_problem
        .as_ref()
        .filter(|_| !daemon_says)
        .map(|problem| problem_lines(problem, width, styles))
        .unwrap_or_default()
}
