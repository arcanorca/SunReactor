//! The widget's popup, painted into a pixel buffer. The host (the tray) owns
//! the window, the pipe and the clock; the panel owns layout, input logic and
//! pixels, and decides nothing the daemon has already decided.
//!
//! The loop on the host's side:
//!
//! 1. [`Panel::new`], then hand it every daemon answer ([`Panel::receive`]) and
//!    every event ([`Panel::input`]).
//! 2. [`Panel::take_actions`] after each of those, and carry them out.
//! 3. [`Panel::render`] when something arrived or `next_frame` has passed; show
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

use std::time::{Duration, Instant};

pub use sunreactor::ipc::{ErrorCode, Request, Response};

/// Names one [`Action::Send`].
pub type RequestId = u64;

/// What the host knows and the daemon does not.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// `fluent` or `handheld`; anything else is `fluent`.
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
    /// The system writes the time as 4:20 PM rather than 16:20.
    pub hour12: bool,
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
            hour12: false,
            max_height: 900,
            start_command: String::from("sunreactord"),
            accent: None,
        }
    }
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
}

/// One open panel.
#[derive(Debug)]
pub struct Panel {
    settings: Settings,
    pixels: Vec<u8>,
    width: u32,
    height: u32,
    actions: Vec<Action>,
    dirty: bool,
}

impl Panel {
    #[must_use]
    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            pixels: Vec::new(),
            width: 0,
            height: 0,
            actions: Vec::new(),
            dirty: true,
        }
    }

    pub fn set_settings(&mut self, settings: Settings) {
        self.dirty |= settings != self.settings;
        self.settings = settings;
    }

    /// An answer of the daemon: to an [`Action::Send`] with its id, or to the
    /// host's own `status` with `None`.
    pub fn receive(&mut self, _reply_to: Option<RequestId>, _response: Response, _now: Instant) {}

    /// The daemon cannot be reached: the panel shows the offline card.
    pub fn disconnected(&mut self, _now: Instant) {}

    pub fn input(&mut self, input: Input, _now: Instant) {
        if let Input::Key {
            key: Key::Escape, ..
        } = input
        {
            self.actions.push(Action::Close);
        }
    }

    /// The actions that have come up since the last call.
    pub fn take_actions(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.actions)
    }

    pub fn render(&mut self, _now: Instant) -> Frame<'_> {
        let changed = std::mem::take(&mut self.dirty).then(|| {
            let scaled = |logical: f32| (logical * self.settings.scale).round().max(1.0) as u32;
            self.width = scaled(396.0);
            self.height = scaled(560.0).min(self.settings.max_height);
            let ground: [u8; 4] = if self.settings.dark {
                [0x20, 0x20, 0x20, 0xff]
            } else {
                [0xf3, 0xf3, 0xf3, 0xff]
            };
            self.pixels = ground.repeat(self.width as usize * self.height as usize);
            Rect {
                x: 0,
                y: 0,
                width: self.width,
                height: self.height,
            }
        });
        Frame {
            pixels: &self.pixels,
            width: self.width,
            height: self.height,
            changed,
            next_frame: None,
        }
    }
}
