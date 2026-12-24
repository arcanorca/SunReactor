//! Pure popup placement math for all four taskbar edges, any DPI, and
//! work-area clamping on the monitor owning the notification icon.

/// Logical margin (at 96 DPI) between the panel and the taskbar/screen edge.
const LOGICAL_GAP: f32 = 8.0;
/// Logical ceiling (at 96 DPI) for the popup height.
const MAX_LOGICAL_HEIGHT: f32 = 720.0;

/// Maximum popup height in device pixels for `work_area` at `dpi`: the monitor's
/// work area minus top and bottom gaps, capped at 720 logical pixels.
#[must_use]
pub fn max_panel_height(work_area: ScreenRect, dpi: u32) -> u32 {
    let scale = dpi.max(96) as f32 / 96.0;
    let gap = (LOGICAL_GAP * scale).round() as i32;
    let cap = (MAX_LOGICAL_HEIGHT * scale).round() as u32;
    let available = work_area.height().saturating_sub(gap * 2).max(1) as u32;
    available.min(cap)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl ScreenRect {
    #[must_use]
    pub const fn width(self) -> i32 {
        self.right.saturating_sub(self.left)
    }

    #[must_use]
    pub const fn height(self) -> i32 {
        self.bottom.saturating_sub(self.top)
    }

    #[must_use]
    pub const fn center_x(self) -> i32 {
        self.left + self.width() / 2
    }

    #[must_use]
    pub const fn center_y(self) -> i32 {
        self.top + self.height() / 2
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskbarEdge {
    Bottom,
    Top,
    Left,
    Right,
}

/// Determines which edge of `monitor` the taskbar occupies based on the icon
/// anchor and the remaining work area (`rcWork`).
#[must_use]
pub fn detect_taskbar_edge(
    icon_rect: ScreenRect,
    work_area: ScreenRect,
    monitor: ScreenRect,
) -> TaskbarEdge {
    // Prefer the side where the taskbar carved space out of the monitor rect.
    let top_bar = work_area.top - monitor.top;
    let bottom_bar = monitor.bottom - work_area.bottom;
    let left_bar = work_area.left - monitor.left;
    let right_bar = monitor.right - work_area.right;

    let max_bar = top_bar.max(bottom_bar).max(left_bar).max(right_bar);
    if max_bar > 0 {
        if bottom_bar == max_bar {
            return TaskbarEdge::Bottom;
        }
        if top_bar == max_bar {
            return TaskbarEdge::Top;
        }
        if right_bar == max_bar {
            return TaskbarEdge::Right;
        }
        return TaskbarEdge::Left;
    }

    // Auto-hidden taskbar (work_area == monitor): infer from nearest edge to icon.
    let d_bottom = (monitor.bottom - icon_rect.bottom).abs();
    let d_top = (icon_rect.top - monitor.top).abs();
    let d_left = (icon_rect.left - monitor.left).abs();
    let d_right = (monitor.right - icon_rect.right).abs();
    let min_d = d_bottom.min(d_top).min(d_left).min(d_right);
    if d_bottom == min_d {
        TaskbarEdge::Bottom
    } else if d_top == min_d {
        TaskbarEdge::Top
    } else if d_right == min_d {
        TaskbarEdge::Right
    } else {
        TaskbarEdge::Left
    }
}

/// Computes the top-left corner `(x, y)` in screen pixels for a panel of size
/// `(panel_w, panel_h)` opened beside `icon_rect`, staying inside `work_area`.
#[must_use]
pub fn place_panel(
    icon_rect: ScreenRect,
    work_area: ScreenRect,
    monitor: ScreenRect,
    panel_w: u32,
    panel_h: u32,
    dpi: u32,
) -> (i32, i32) {
    let scale = dpi.max(96) as f32 / 96.0;
    let gap = (LOGICAL_GAP * scale).round() as i32;
    let pw = panel_w as i32;
    let ph = panel_h as i32;
    let edge = detect_taskbar_edge(icon_rect, work_area, monitor);

    let (raw_x, raw_y) = match edge {
        TaskbarEdge::Bottom => (icon_rect.center_x() - pw / 2, work_area.bottom - ph - gap),
        TaskbarEdge::Top => (icon_rect.center_x() - pw / 2, work_area.top + gap),
        TaskbarEdge::Right => (work_area.right - pw - gap, icon_rect.center_y() - ph / 2),
        TaskbarEdge::Left => (work_area.left + gap, icon_rect.center_y() - ph / 2),
    };

    // Clamp cleanly into work_area minus gap (or flush if panel fills work_area).
    let x_min = work_area.left + gap;
    let x_max = (work_area.right - pw - gap).max(work_area.left);
    let y_min = work_area.top + gap;
    let y_max = (work_area.bottom - ph - gap).max(work_area.top);

    let x = if x_min <= x_max {
        raw_x.clamp(x_min, x_max)
    } else {
        work_area.left
    };
    let y = if y_min <= y_max {
        raw_y.clamp(y_min, y_max)
    } else {
        work_area.top
    };
    (x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MON: ScreenRect = ScreenRect {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };

    #[test]
    fn places_panel_for_all_four_edges_and_clamps_to_work_area() {
        for dpi in [96u32, 120, 144, 192] {
            let scale = dpi as f32 / 96.0;
            let gap = (LOGICAL_GAP * scale).round() as i32;
            let bar = (48.0 * scale).round() as i32;
            let pw = (320.0 * scale).round() as u32;
            let ph = (400.0 * scale).round() as u32;

            // Bottom taskbar
            let work = ScreenRect {
                bottom: MON.bottom - bar,
                ..MON
            };
            let icon = ScreenRect {
                left: 1750,
                top: work.bottom + 8,
                right: 1774,
                bottom: work.bottom + 32,
            };
            let (x, y) = place_panel(icon, work, MON, pw, ph, dpi);
            assert_eq!(detect_taskbar_edge(icon, work, MON), TaskbarEdge::Bottom);
            assert_eq!(y, work.bottom - ph as i32 - gap);
            assert!(x >= work.left && x + pw as i32 <= work.right);

            // Top taskbar
            let work = ScreenRect { top: bar, ..MON };
            let icon = ScreenRect {
                left: 1750,
                top: 8,
                right: 1774,
                bottom: 32,
            };
            let (x, y) = place_panel(icon, work, MON, pw, ph, dpi);
            assert_eq!(detect_taskbar_edge(icon, work, MON), TaskbarEdge::Top);
            assert_eq!(y, work.top + gap);
            assert!(x >= work.left && x + pw as i32 <= work.right);

            // Right taskbar
            let work = ScreenRect {
                right: MON.right - bar,
                ..MON
            };
            let icon = ScreenRect {
                left: work.right + 8,
                top: 900,
                right: work.right + 32,
                bottom: 924,
            };
            let (x, y) = place_panel(icon, work, MON, pw, ph, dpi);
            assert_eq!(detect_taskbar_edge(icon, work, MON), TaskbarEdge::Right);
            assert_eq!(x, work.right - pw as i32 - gap);
            assert!(y >= work.top && y + ph as i32 <= work.bottom);

            // Left taskbar
            let work = ScreenRect { left: bar, ..MON };
            let icon = ScreenRect {
                left: 8,
                top: 900,
                right: 32,
                bottom: 924,
            };
            let (x, y) = place_panel(icon, work, MON, pw, ph, dpi);
            assert_eq!(detect_taskbar_edge(icon, work, MON), TaskbarEdge::Left);
            assert_eq!(x, work.left + gap);
            assert!(y >= work.top && y + ph as i32 <= work.bottom);
        }
    }

    #[test]
    fn autohide_taskbar_infers_nearest_edge() {
        let icon = ScreenRect {
            left: 1800,
            top: 1052,
            right: 1824,
            bottom: 1076,
        };
        assert_eq!(detect_taskbar_edge(icon, MON, MON), TaskbarEdge::Bottom);
        let icon_top = ScreenRect {
            left: 900,
            top: 2,
            right: 924,
            bottom: 26,
        };
        assert_eq!(detect_taskbar_edge(icon_top, MON, MON), TaskbarEdge::Top);
    }

    #[test]
    fn secondary_monitor_negative_coordinates_stay_on_that_monitor() {
        let mon = ScreenRect {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1080,
        };
        let work = ScreenRect {
            bottom: 1032,
            ..mon
        };
        let icon = ScreenRect {
            left: -60,
            top: 1040,
            right: -36,
            bottom: 1064,
        };
        let (x, y) = place_panel(icon, work, mon, 360, 420, 96);
        assert!(x >= mon.left && x + 360 <= mon.right);
        assert_eq!(y, work.bottom - 420 - 8);
    }

    #[test]
    fn max_height_respects_100_150_dpi_monitors_and_1366x768_laptop() {
        // Monitor 1: 1920x1080 at 100% (96 DPI), 48 px taskbar -> work height 1032.
        let mon_100_work = ScreenRect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1032,
        };
        assert_eq!(max_panel_height(mon_100_work, 96), 720);

        // Monitor 2: 2560x1440 at 150% (144 DPI), 72 px taskbar -> work height 1368.
        let mon_150_work = ScreenRect {
            left: 1920,
            top: 0,
            right: 4480,
            bottom: 1368,
        };
        assert_eq!(max_panel_height(mon_150_work, 144), 1080);

        // Compact 1366x768 laptop at 100%: 48 px taskbar -> work height 720, minus 2*8 gaps = 704.
        let laptop_work = ScreenRect {
            left: 0,
            top: 0,
            right: 1366,
            bottom: 720,
        };
        assert_eq!(max_panel_height(laptop_work, 96), 704);
        let icon = ScreenRect {
            left: 1200,
            top: 728,
            right: 1224,
            bottom: 752,
        };
        let mon_laptop = ScreenRect {
            left: 0,
            top: 0,
            right: 1366,
            bottom: 768,
        };
        let max_h = max_panel_height(laptop_work, 96);
        let (_x, y) = place_panel(icon, laptop_work, mon_laptop, 360, max_h, 96);
        assert_eq!(y, laptop_work.top + 8);
        assert_eq!(y + max_h as i32, laptop_work.bottom - 8);
    }
}
