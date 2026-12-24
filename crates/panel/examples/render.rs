//! Paints one panel from the daemon answers in files and writes it as a PNG:
//!
//! render --theme handheld --scale 1.0 --out a.png status.json day_curve.json
//!
//! With no status file the panel is offline. `--page weather`, `--light`,
//! `--lang tr`, `--12h`/`--24h`, `--max-height N` (device px) and `--start CMD` set
//! the rest; `--keys tab,enter` presses keys before the picture.

use std::error::Error;
use std::time::Instant;

use sunreactor_panel::{Clock, Input, Key, Panel, Response, Settings};

fn main() -> Result<(), Box<dyn Error>> {
    let mut settings = Settings {
        max_height: u32::MAX,
        ..Settings::default()
    };
    let (mut out, mut weather, mut files) = (String::from("panel.png"), false, Vec::new());
    let mut keys = String::new();
    let mut args = std::env::args().skip(1);
    let mut geometry = false;
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or("an option without its value");
        match arg.as_str() {
            "--theme" => settings.theme = value()?,
            "--scale" => settings.scale = value()?.parse()?,
            "--lang" => settings.language = value()?,
            "--max-height" => settings.max_height = value()?.parse()?,
            "--start" => settings.start_command = value()?,
            "--out" => out = value()?,
            "--page" => weather = value()? == "weather",
            "--light" => settings.dark = false,
            "--geometry" => geometry = true,
            "--24h" => settings.clock = Some(Clock::for_language("tr")),
            "--12h" => settings.clock = Some(Clock::for_language("en")),
            // Comma separated, pressed in turn before the picture: tab,enter,…
            "--keys" => keys = value()?,
            file => files.push(file.to_owned()),
        }
    }

    let now = Instant::now();
    let mut panel = Panel::new(settings);
    let mut status = None;
    let mut curve = None;
    for file in files {
        match envelope(&std::fs::read_to_string(&file)?)? {
            answer @ Response::Status { .. } => status = Some(answer),
            answer => curve = Some(answer),
        }
    }
    match status {
        Some(status) => {
            panel.receive(None, status, now);
            for action in panel.take_actions() {
                if let (sunreactor_panel::Action::Send { id, .. }, Some(curve)) =
                    (action, curve.clone())
                {
                    panel.receive(Some(id), curve, now);
                }
            }
        }
        None => panel.disconnected(now),
    }
    if weather {
        // As a user gets there: the weather tab is the second stop.
        panel.render(now);
        for key in [Key::Tab, Key::Tab] {
            panel.input(Input::Key { key, shift: false }, now);
        }
        panel.input(
            Input::Key {
                key: Key::Enter,
                shift: false,
            },
            now,
        );
        // Without the focus ring the tab keeps.
        panel.input(Input::PointerDown { x: -1.0, y: -1.0 }, now);
        panel.input(Input::PointerUp { x: -1.0, y: -1.0 }, now);
    }

    for name in keys.split(',').filter(|k| !k.is_empty()) {
        panel.render(now);
        let key = match name {
            "tab" => Key::Tab,
            "enter" => Key::Enter,
            "down" => Key::Down,
            "left" => Key::Left,
            "right" => Key::Right,
            "end" => Key::End,
            _ => return Err(format!("no such key: {name}").into()),
        };
        panel.input(Input::Key { key, shift: false }, now);
    }

    let frame = panel.render(now);
    let mut rgba = frame.pixels.to_vec();
    for pixel in rgba.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    let file = std::io::BufWriter::new(std::fs::File::create(&out)?);
    let mut encoder = png::Encoder::new(file, frame.width, frame.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(&rgba)?;
    println!("{out} {}x{}", frame.width, frame.height);
    if geometry {
        for ([x0, y0, x1, y1], text) in panel.geometry() {
            let kind = if text { "text" } else { "shape" };
            println!("{kind} {x0} {y0} {x1} {y1}");
        }
    }
    Ok(())
}

/// An answer, or the bare body the fake daemon dumps (`--dump status`).
fn envelope(text: &str) -> serde_json::Result<Response> {
    let mut value: serde_json::Value = serde_json::from_str(text)?;
    if value.get("response").is_none() {
        let kind = if value.get("monitors").is_some() && value.get("step_minutes").is_none() {
            "status"
        } else {
            "day_curve"
        };
        value = serde_json::json!({ "response": kind, kind: value });
    }
    serde_json::from_value(value)
}
