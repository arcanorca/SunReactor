use crate::config::MonitorMilestoneAdjustment;

use super::Model;

pub(crate) fn adjust_selected_monitor_milestone(app: &mut Model, delta_minutes: i16) {
    set_milestone_offset(app, |offset| offset.saturating_add(delta_minutes));
}

pub(crate) fn reset_selected_monitor_milestone(app: &mut Model) {
    set_milestone_offset(app, |_| 0);
}

/// Changes the selected milestone's offset; zero removes the adjustment.
fn set_milestone_offset(app: &mut Model, change: impl Fn(i16) -> i16) {
    let Some(selected) = app
        .selected_monitor_schedule()
        .and_then(|schedule| schedule.milestones.get(app.selected_monitor_milestone))
    else {
        return;
    };
    let milestone = selected.milestone;
    let Some(index) = app.selected_config_monitor_index() else {
        return;
    };
    let adjustments = &mut app.config.monitors[index].milestone_adjustments;
    let position = adjustments
        .iter()
        .position(|adjustment| adjustment.milestone == milestone);
    let current = position.map_or(0, |found| adjustments[found].minutes_offset);
    let next = change(current).clamp(-720, 720);
    match position {
        Some(found) if next == 0 => {
            adjustments.remove(found);
        }
        Some(found) => adjustments[found].minutes_offset = next,
        None if next != 0 => adjustments.push(MonitorMilestoneAdjustment {
            milestone,
            minutes_offset: next,
        }),
        None => return,
    }
    app.reapply_milestone_offsets();
}
