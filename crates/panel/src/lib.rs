//! The widget's popup, painted into a pixel buffer. The host (the tray) owns
//! the window, the pipe and the clock; the panel owns layout, input logic and
//! pixels, and decides nothing the daemon has already decided.
//!
//! The loop on the host's side:
//!
//! 1. [`Panel::new`], then hand it every daemon answer ([`Panel::receive`]) and
//!    every event ([`Panel::input`]).
//! 2. [`Panel::take_actions`] after each of those, and carry them out.
//! 3. [`Panel::render`] when something arrived, after input, or `next_frame` has passed; show
//!    `changed` in a window of `width` x `height`.
//! 4. Drop the panel when the window closes: it holds all of its memory.
//!
//! The host sends `status` itself, every few seconds while the panel is open,
//! and hands the answers in with no id. Everything else the panel needs it asks
//! for with [`Action::Send`], whose `id` comes back with the answer: the host
//! may send several at once and answer in any order. Retrying is the panel's
//! work: a `busy` refusal is asked again for up to 30 s (a later request of the
//! same kind replaces it), a `rejected` one puts the control back. The host
//! sends each action once; if it cannot deliver it, it calls
//! [`Panel::disconnected`].

mod canvas;
mod cards;
mod fluent;
mod handheld;
mod model;
mod pixel;
mod popup;
mod scene;
mod session;
mod text;
mod weather_glyphs;
mod words;

use std::time::Duration;

pub use sunreactor::ipc::{ErrorCode, Request, Response};

pub use popup::Panel;
pub use words::Clock;

/// Names one [`Action::Send`].
pub type RequestId = u64;

/// What the host knows and the daemon does not.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// `fluent`, `handheld`, or `follow` for the daemon's own theme when the
    /// panel has it. Anything else is `fluent`.
    pub theme: String,
    /// A catalog name of the widget's `po/` (`tr`, `pt_BR`, `zh_CN`); `en`
    /// or an unknown one is English.
    pub language: String,
    /// The system's dark mode. Themes with one palette ignore it.
    pub dark: bool,
    /// Nothing moves by itself: no transitions, no animation frames.
    pub reduced_motion: bool,
    /// Device pixels per logical pixel (DPI / 96).
    pub scale: f32,
    /// How the system writes the time; `None` is the language's usual way.
    pub clock: Option<Clock>,
    /// The tallest the window may be, in device pixels; a page that needs
    /// more scrolls.
    pub max_height: u32,
    /// What the offline card tells the user to run.
    pub start_command: String,
    /// The system's accent colour as red, green, blue. `fluent` takes it, with
    /// text on it kept readable; `None` is the theme's own.
    pub accent: Option<[u8; 3]>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: String::from("fluent"),
            language: String::from("en"),
            dark: true,
            reduced_motion: false,
            scale: 1.0,
            clock: None,
            max_height: 900,
            start_command: String::from("sunreactord"),
            accent: None,
        }
    }
}

/// A tooltip and the place it belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tooltip {
    pub text: String,
    pub anchor: Rect,
}

/// Positions are device pixels from the panel's top left corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Input {
    PointerMoved {
        x: f32,
        y: f32,
    },
    PointerDown {
        x: f32,
        y: f32,
    },
    PointerUp {
        x: f32,
        y: f32,
    },
    PointerLeft,
    /// `steps` are wheel notches, positive away from the user; a touchpad may
    /// send fractions.
    Wheel {
        x: f32,
        y: f32,
        steps: f32,
    },
    Key {
        key: Key,
        shift: bool,
    },
    /// The window gained or lost the keyboard.
    Focus(bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Tab,
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    Enter,
    Space,
    Escape,
}

/// What the panel wants done outside itself.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Send to the daemon and hand the answer to [`Panel::receive`] with
    /// this `id`.
    Send {
        id: RequestId,
        request: Request,
    },
    /// The user picked a theme: keep it for the next time.
    ThemeChosen(String),
    CopyText(String),
    /// Run `sunreactorctl doctor --report` and put it on the clipboard.
    CopyDoctorReport,
    OpenTerminalInterface,
    /// Escape with nothing left to close.
    Close,
}

/// A part of the frame, in device pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug)]
pub struct Frame<'a> {
    /// `width * height * 4` bytes, rows top down, premultiplied BGRA (what a
    /// 32-bit DIB holds).
    pub pixels: &'a [u8],
    /// The size the window should have; it can change with any frame.
    pub width: u32,
    pub height: u32,
    /// What differs from the previous frame; `None` when nothing does.
    pub changed: Option<Rect>,
    /// Call [`Panel::render`] again after this long even if nothing happens.
    pub next_frame: Option<Duration>,
    /// What the place under the pointer says, for a tooltip of the system.
    /// It can change without any pixel changing.
    pub tooltip: Option<Tooltip>,
}
