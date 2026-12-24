//! What one open panel costs: heap peak, what is left after it is dropped, and
//! the time of a full and of a partial paint.
//!
//! measure [language] status.json day_curve.json

use std::alloc::{GlobalAlloc, Layout, System};
use std::error::Error;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

use sunreactor_panel::{Action, Input, Panel, Response, Settings};

static NOW: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

struct Counting;

// SAFETY: every call goes to the system allocator unchanged; only sizes are counted.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let now = NOW.fetch_add(layout.size(), Relaxed) + layout.size();
        PEAK.fetch_max(now, Relaxed);
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        NOW.fetch_sub(layout.size(), Relaxed);
        System.dealloc(pointer, layout);
    }
}

#[global_allocator]
static HEAP: Counting = Counting;

fn answer(kind: &str, path: &str) -> Result<Response, Box<dyn Error>> {
    let body: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path)?)?;
    Ok(serde_json::from_value(
        serde_json::json!({ "response": kind, kind: body }),
    )?)
}

fn median(mut times: Vec<Duration>) -> f64 {
    times.sort_unstable();
    times[times.len() / 2].as_secs_f64() * 1000.0
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let language = if args.len() == 3 {
        args.remove(0)
    } else {
        String::from("en")
    };
    let [status, curve] = <[String; 2]>::try_from(args).map_err(|_| "status and day_curve")?;

    println!("theme\tscale\tsize\tpeak MiB\topen MiB\tleft KiB\tfull ms\tpartial ms");
    // The first panel also fills the once-only tables (catalogs, themes).
    for round in 0..2 {
        for theme in ["fluent", "handheld"] {
            for scale in [1.0_f32, 2.0] {
                let answers = (answer("status", &status)?, answer("day_curve", &curve)?);
                let before = NOW.load(Relaxed);
                PEAK.store(before, Relaxed);
                let settings = Settings {
                    theme: theme.to_owned(),
                    language: language.clone(),
                    scale,
                    max_height: u32::MAX,
                    ..Settings::default()
                };
                let mut panel = Panel::new(settings.clone());
                let now = Instant::now();
                panel.receive(None, answers.0, now);
                for action in panel.take_actions() {
                    if let Action::Send { id, .. } = action {
                        panel.receive(Some(id), answers.1.clone(), now);
                    }
                }
                drop(answers.1);
                let size = {
                    let frame = panel.render(now);
                    format!("{}x{}", frame.width, frame.height)
                };
                let (open, peak) = (NOW.load(Relaxed), PEAK.load(Relaxed));

                let mut full = Vec::new();
                let mut partial = Vec::new();
                for i in 0..21 {
                    // A change of light paints everything again.
                    let mut other = settings.clone();
                    other.dark = i % 2 == 1;
                    panel.set_settings(other);
                    let start = Instant::now();
                    panel.render(now);
                    full.push(start.elapsed());
                    // A pointer along the plot changes a small part.
                    let x = 60.0 * scale + i as f32 * 4.0;
                    panel.input(
                        Input::PointerMoved {
                            x,
                            y: 150.0 * scale,
                        },
                        now,
                    );
                    let start = Instant::now();
                    panel.render(now);
                    partial.push(start.elapsed());
                }
                drop(panel);
                let left = NOW.load(Relaxed).saturating_sub(before);
                if round == 1 {
                    let mib = |bytes: usize| bytes as f64 / 1_048_576.0;
                    println!(
                        "{theme}\t{scale}\t{size}\t{:.1}\t{:.1}\t{:.1}\t{:.2}\t{:.2}",
                        mib(peak - before),
                        mib(open - before),
                        left as f64 / 1024.0,
                        median(full),
                        median(partial),
                    );
                }
            }
        }
    }
    Ok(())
}
