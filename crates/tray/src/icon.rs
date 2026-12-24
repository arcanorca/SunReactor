//! Tray icon rendering from the project's own symbolic icon SVG (`build.rs`),
//! adapting to light/dark taskbars, per-monitor DPI, and communicating daemon
//! state by shape as well as colour.

use sunreactor::ipc::StatusResponse;
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform,
};

include!(concat!(env!("OUT_DIR"), "/symbol_icon.rs"));

/// Visual state represented in the notification area icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconState {
    /// Following the solar curve automatically.
    Automatic,
    /// Manual override active (distinct circular knob badge).
    Manual,
    /// Automation paused/suspended (distinct double-bar pause badge).
    Paused,
    /// Daemon not reachable (diagonal slash across the dimmed symbol + break dot).
    Offline,
}

impl IconState {
    /// Maps the latest daemon status (or `None` when unreachable) to an icon state.
    #[must_use]
    pub fn from_status(status: Option<&StatusResponse>) -> Self {
        let Some(status) = status else {
            return Self::Offline;
        };
        if status.suspended {
            Self::Paused
        } else if status.manual_override_active {
            Self::Manual
        } else {
            Self::Automatic
        }
    }
}

/// Computes the crisp square icon size for a given monitor DPI when Windows
/// metrics are unavailable (mirrors Windows `SM_CXSMICON`: 16 px at 96 DPI).
#[must_use]
pub fn dpi_icon_size(dpi: u32) -> u32 {
    let dpi = dpi.max(96);
    ((16.0 * dpi as f32) / 96.0).round().max(16.0) as u32
}

/// Renders the notification-area icon as premultiplied BGRA pixels (`size * size * 4`).
///
/// `dark_taskbar`: `true` draws light foreground ink on a dark taskbar; `false`
/// draws dark ink on a light taskbar. State badges use explicit shapes and
/// transparent cutouts so they remain legible regardless of colour vision or
/// taskbar wallpaper.
#[must_use]
pub fn render_icon_bgra(state: IconState, size: u32, dark_taskbar: bool) -> Vec<u8> {
    let size = size.clamp(16, 128);
    let mut pixmap = Pixmap::new(size, size).expect("valid icon size");
    let scale = size as f32 / SYMBOL_VIEWBOX;
    let xf = Transform::from_scale(scale, scale);

    let (fg_r, fg_g, fg_b) = if dark_taskbar {
        (244u8, 246u8, 250u8)
    } else {
        (30u8, 34u8, 40u8)
    };
    let alpha = if state == IconState::Offline {
        155u8
    } else {
        255u8
    };
    let fg = Color::from_rgba8(fg_r, fg_g, fg_b, alpha);

    let mut fill_paint = Paint::default();
    fill_paint.set_color(fg);
    fill_paint.anti_alias = true;

    let mut stroke_paint = Paint::default();
    stroke_paint.set_color(fg);
    stroke_paint.anti_alias = true;

    for sym in SYMBOL_PATHS {
        let Some(path) = build_path(sym.ops) else {
            continue;
        };
        if sym.filled {
            let rule = if sym.even_odd {
                FillRule::EvenOdd
            } else {
                FillRule::Winding
            };
            pixmap.fill_path(&path, &fill_paint, rule, xf, None);
        }
        if sym.stroked {
            let stroke = Stroke {
                width: sym.stroke_width,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            pixmap.stroke_path(&path, &stroke_paint, &stroke, xf, None);
        }
    }

    draw_state_shape(&mut pixmap, state, dark_taskbar, xf);

    // tiny-skia Pixmap stores premultiplied RGBA; convert to premultiplied BGRA.
    let mut bgra = pixmap.take();
    for px in bgra.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    bgra
}

fn build_path(ops: &[PathOp]) -> Option<tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    for &op in ops {
        match op {
            PathOp::Move(x, y) => pb.move_to(x, y),
            PathOp::Line(x, y) => pb.line_to(x, y),
            PathOp::Quad(x1, y1, x, y) => pb.quad_to(x1, y1, x, y),
            PathOp::Cubic(x1, y1, x2, y2, x, y) => pb.cubic_to(x1, y1, x2, y2, x, y),
            PathOp::Close => pb.close(),
        }
    }
    pb.finish()
}

fn draw_state_shape(pixmap: &mut Pixmap, state: IconState, dark_taskbar: bool, xf: Transform) {
    let clear_paint = Paint {
        blend_mode: tiny_skia::BlendMode::Clear,
        anti_alias: true,
        ..Paint::default()
    };

    let mut badge_paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };

    match state {
        IconState::Automatic => {}
        IconState::Manual => {
            // Distinct filled ring/slider-knob shape at bottom-right.
            let (r, g, b) = if dark_taskbar {
                (96u8, 205u8, 255u8)
            } else {
                (0u8, 103u8, 192u8)
            };
            badge_paint.set_color(Color::from_rgba8(r, g, b, 255));
            if let Some(cut) = circle_path(16.8, 16.8, 5.1) {
                pixmap.fill_path(&cut, &clear_paint, FillRule::Winding, xf, None);
            }
            if let Some(outer) = circle_path(16.8, 16.8, 4.0) {
                pixmap.fill_path(&outer, &badge_paint, FillRule::Winding, xf, None);
            }
            if let Some(inner) = circle_path(16.8, 16.8, 1.55) {
                pixmap.fill_path(&inner, &clear_paint, FillRule::Winding, xf, None);
            }
        }
        IconState::Paused => {
            // Distinct two vertical pause bars in a cleared rounded square at bottom-right.
            let (r, g, b) = if dark_taskbar {
                (255u8, 195u8, 65u8)
            } else {
                (176u8, 110u8, 0u8)
            };
            badge_paint.set_color(Color::from_rgba8(r, g, b, 255));
            if let Some(cut) = rect_path(11.8, 11.8, 9.8, 9.8) {
                pixmap.fill_path(&cut, &clear_paint, FillRule::Winding, xf, None);
            }
            if let Some(left) = rect_path(13.2, 13.0, 2.7, 7.6) {
                pixmap.fill_path(&left, &badge_paint, FillRule::Winding, xf, None);
            }
            if let Some(right) = rect_path(17.5, 13.0, 2.7, 7.6) {
                pixmap.fill_path(&right, &badge_paint, FillRule::Winding, xf, None);
            }
        }
        IconState::Offline => {
            // Bold diagonal slash cutting through the symbol so disconnected state
            // is unmistakable even in monochrome.
            let (r, g, b) = if dark_taskbar {
                (255u8, 115u8, 115u8)
            } else {
                (196u8, 43u8, 28u8)
            };
            badge_paint.set_color(Color::from_rgba8(r, g, b, 255));
            let mut pb = PathBuilder::new();
            pb.move_to(2.8, 19.2);
            pb.line_to(19.2, 2.8);
            if let Some(slash) = pb.finish() {
                let clear_stroke = Stroke {
                    width: 4.2,
                    line_cap: LineCap::Round,
                    ..Stroke::default()
                };
                pixmap.stroke_path(&slash, &clear_paint, &clear_stroke, xf, None);
                let line_stroke = Stroke {
                    width: 2.2,
                    line_cap: LineCap::Round,
                    ..Stroke::default()
                };
                pixmap.stroke_path(&slash, &badge_paint, &line_stroke, xf, None);
            }
        }
    }
}

fn circle_path(cx: f32, cy: f32, r: f32) -> Option<tiny_skia::Path> {
    PathBuilder::from_circle(cx, cy, r)
}

fn rect_path(x: f32, y: f32, w: f32, h: f32) -> Option<tiny_skia::Path> {
    tiny_skia::Rect::from_xywh(x, y, w, h).map(PathBuilder::from_rect)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sunreactor::ipc::StatusResponse;

    fn sample_status(suspended: bool, manual_override_active: bool) -> StatusResponse {
        serde_json::from_value(serde_json::json!({
            "daemon_alive": true,
            "config_path": "C:\\config.toml",
            "tick_seconds": 60,
            "dry_run": false,
            "suspended": suspended,
            "desktop_idle_dimmed": false,
            "suspend_until_epoch_s": null,
            "manual_override_active": manual_override_active,
            "per_monitor_override_until_epoch_s": null,
            "global_override_percent": null,
            "global_override_until_epoch_s": null,
            "configured_monitors": 1,
            "stateful_monitors": 1,
            "weather": null,
            "monitors": [],
            "solar_elevation": 20.0,
            "now_epoch_s": 1000,
            "sunrise_epoch_s": null,
            "sunset_epoch_s": null
        }))
        .expect("status json")
    }

    fn alpha_mask(bgra: &[u8]) -> Vec<bool> {
        bgra.chunks_exact(4).map(|p| p[3] > 64).collect()
    }

    fn mask_diff(a: &[bool], b: &[bool]) -> usize {
        a.iter().zip(b).filter(|(x, y)| x != y).count()
    }

    #[test]
    fn status_maps_to_expected_icon_state() {
        assert_eq!(IconState::from_status(None), IconState::Offline);
        assert_eq!(
            IconState::from_status(Some(&sample_status(false, false))),
            IconState::Automatic
        );
        assert_eq!(
            IconState::from_status(Some(&sample_status(false, true))),
            IconState::Manual
        );
        assert_eq!(
            IconState::from_status(Some(&sample_status(true, false))),
            IconState::Paused
        );
        // Pause takes precedence over manual override.
        assert_eq!(
            IconState::from_status(Some(&sample_status(true, true))),
            IconState::Paused
        );
    }

    #[test]
    fn dpi_icon_size_scales_cleanly() {
        assert_eq!(dpi_icon_size(96), 16);
        assert_eq!(dpi_icon_size(120), 20);
        assert_eq!(dpi_icon_size(144), 24);
        assert_eq!(dpi_icon_size(192), 32);
    }

    #[test]
    fn icon_states_differ_by_shape_not_only_colour() {
        let size = 32;
        let auto = alpha_mask(&render_icon_bgra(IconState::Automatic, size, true));
        let manual = alpha_mask(&render_icon_bgra(IconState::Manual, size, true));
        let paused = alpha_mask(&render_icon_bgra(IconState::Paused, size, true));
        let offline = alpha_mask(&render_icon_bgra(IconState::Offline, size, true));

        assert!(auto.iter().any(|&v| v), "automatic icon must not be blank");
        for (name, a, b) in [
            ("auto vs manual", &auto, &manual),
            ("auto vs paused", &auto, &paused),
            ("auto vs offline", &auto, &offline),
            ("manual vs paused", &manual, &paused),
            ("manual vs offline", &manual, &offline),
            ("paused vs offline", &paused, &offline),
        ] {
            assert!(
                mask_diff(a, b) >= 12,
                "{name} must have distinct alpha silhouette (diff={})",
                mask_diff(a, b)
            );
        }
    }

    #[test]
    fn dark_and_light_taskbar_use_contrasting_luminance() {
        fn avg_luma(bgra: &[u8]) -> f32 {
            let mut sum = 0.0f32;
            let mut weight = 0.0f32;
            for px in bgra.chunks_exact(4) {
                let a = px[3] as f32 / 255.0;
                if a > 0.5 {
                    let b = px[0] as f32 / a;
                    let g = px[1] as f32 / a;
                    let r = px[2] as f32 / a;
                    sum += (0.299 * r + 0.587 * g + 0.114 * b) * a;
                    weight += a;
                }
            }
            sum / weight.max(1.0)
        }
        let on_dark = avg_luma(&render_icon_bgra(IconState::Automatic, 24, true));
        let on_light = avg_luma(&render_icon_bgra(IconState::Automatic, 24, false));
        assert!(
            on_dark > 200.0,
            "expected bright ink on dark taskbar, got {on_dark}"
        );
        assert!(
            on_light < 80.0,
            "expected dark ink on light taskbar, got {on_light}"
        );
    }
}
