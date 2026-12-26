use crate::tui::i18n::tr;
use std::error::Error;
use std::io::{self, Stdout};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use crossterm::{
    cursor::Show,
    event::{
        self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEventKind,
        KeyModifiers, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags,
        PushKeyboardEnhancementFlags,
    },
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{backend::CrosstermBackend, Terminal};

use super::model::ActionKind;
use super::terminal_link::{self, TerminalLink, Unsaved};
use super::worker::{IpcCommand, IpcEvent};
use super::{ui, update, DaemonConnection, Model};

type Screen = Terminal<CrosstermBackend<Stdout>>;

/// Shared with the panic hook, which cannot borrow the guard.
static KEYBOARD_ENHANCED: AtomicBool = AtomicBool::new(false);

fn enter_terminal() -> io::Result<()> {
    // Asked once: the query waits for a reply, too slow to repeat on resume.
    static SUPPORTED: OnceLock<bool> = OnceLock::new();
    enable_raw_mode()?;
    execute!(io::stdout(), EnterAlternateScreen, EnableBracketedPaste)?;
    // Terminals speaking the kitty keyboard protocol can report Ctrl+Tab and
    // Ctrl+Shift+Tab; others keep their usual keys.
    let enhanced = *SUPPORTED.get_or_init(|| {
        matches!(
            crossterm::terminal::supports_keyboard_enhancement(),
            Ok(true)
        )
    }) && execute!(
        io::stdout(),
        PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
    )
    .is_ok();
    KEYBOARD_ENHANCED.store(enhanced, Ordering::SeqCst);
    Ok(())
}

/// Best effort and safe to repeat: the terminal may already be gone.
fn restore_terminal() {
    if KEYBOARD_ENHANCED.swap(false, Ordering::SeqCst) {
        let _ = execute!(io::stdout(), PopKeyboardEnhancementFlags);
    }
    let _ = disable_raw_mode();
    let _ = execute!(
        io::stdout(),
        DisableBracketedPaste,
        LeaveAlternateScreen,
        Show
    );
}

struct TerminalGuard;

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        restore_terminal();
    }
}

/// Signals the loop answers between frames, so the terminal is always handed
/// back in a usable state.
#[derive(Default)]
struct Signals {
    quit: Arc<AtomicBool>,
    suspend: Arc<AtomicBool>,
    resumed: Arc<AtomicBool>,
}

impl Signals {
    #[cfg_attr(not(unix), allow(clippy::unnecessary_wraps))]
    fn register() -> io::Result<Self> {
        let signals = Self::default();
        #[cfg(unix)]
        {
            use signal_hook::consts::{SIGCONT, SIGHUP, SIGINT, SIGTERM, SIGTSTP};
            for signal in [SIGTERM, SIGHUP, SIGINT] {
                signal_hook::flag::register(signal, Arc::clone(&signals.quit))?;
            }
            signal_hook::flag::register(SIGTSTP, Arc::clone(&signals.suspend))?;
            signal_hook::flag::register(SIGCONT, Arc::clone(&signals.resumed))?;
        }
        Ok(signals)
    }
}

/// Stops the process as Ctrl+Z would, with the terminal handed back first.
/// Where there is no job control the kernel ignores the stop and the screen is
/// simply redrawn.
#[cfg(unix)]
fn stop_until_continued() {
    // SAFETY: `sigaction` only reads and writes the zero-initialised structs
    // passed to it, and the previous disposition is put back unchanged.
    unsafe {
        let mut default: libc::sigaction = std::mem::zeroed();
        default.sa_sigaction = libc::SIG_DFL;
        let mut previous: libc::sigaction = std::mem::zeroed();
        if libc::sigaction(
            libc::SIGTSTP,
            std::ptr::addr_of!(default),
            std::ptr::addr_of_mut!(previous),
        ) == 0
        {
            libc::raise(libc::SIGTSTP);
            libc::sigaction(
                libc::SIGTSTP,
                std::ptr::addr_of!(previous),
                std::ptr::null_mut(),
            );
        }
    }
}

#[cfg(not(unix))]
fn stop_until_continued() {}

pub fn run() -> Result<String, Box<dyn Error>> {
    super::i18n::refresh();
    // Release builds abort on panic, so no destructor would run.
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_terminal();
        previous_hook(info);
    }));

    let signals = Signals::register()?;
    let link = TerminalLink::open()?;
    let unsaved = Unsaved::default();
    link.guard(Arc::clone(&unsaved))?;
    let guard = TerminalGuard;
    enter_terminal()?;
    let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;

    let mut app = Model::new();
    app.terminal_caps = super::caps::TerminalCaps::detect();
    let result = run_app(&mut terminal, &mut app, &signals, &link, &unsaved);

    if link.gone() {
        // Nothing to restore and nobody to tell; `result` may well be the
        // failed last write.
        if app.config_dirty {
            app.save_config();
        }
        stop_worker(&app, Duration::from_millis(300));
        std::process::exit(0);
    }
    let unloaded = stop_worker(&app, Duration::from_secs(2));
    drop(guard);
    result?;
    if unloaded {
        return Ok(String::from(tr(
            "Saved, but the daemon is busy and has not loaded it. \
             Run `sunreactorctl reload` when the display answers.",
        )));
    }

    Ok(String::from(tr("TUI exited successfully.")))
}

/// Waits briefly for queued commands to leave; `true` when a saved file is
/// still unread by the daemon.
fn stop_worker(app: &Model, limit: Duration) -> bool {
    let _ = app.ipc_tx.try_send(IpcCommand::Shutdown);
    let deadline = Instant::now() + limit;
    let mut unloaded = app.reload_waiting;
    while let Ok(event) = app
        .ipc_rx
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
    {
        match event {
            IpcEvent::CommandWaiting {
                action: ActionKind::SaveConfig,
                ..
            } => unloaded = true,
            IpcEvent::CommandSucceeded {
                action: ActionKind::SaveConfig,
                ..
            } => unloaded = false,
            _ => {}
        }
    }
    unloaded
}

fn run_app(
    terminal: &mut Screen,
    app: &mut Model,
    signals: &Signals,
    link: &TerminalLink,
    unsaved: &Unsaved,
) -> io::Result<()> {
    app.update_cell_metrics();
    let mut redraw_requested = true;
    let mut last_static_draw = Instant::now();

    loop {
        if signals.quit.load(Ordering::SeqCst) || link.gone() {
            // A pending keyboard adjustment is still what the user asked for.
            if app.config_dirty {
                app.save_config();
            }
            return Ok(());
        }
        if signals.suspend.swap(false, Ordering::SeqCst) {
            restore_terminal();
            stop_until_continued();
            signals.resumed.store(true, Ordering::SeqCst);
        }
        if signals.resumed.swap(false, Ordering::SeqCst) {
            enter_terminal()?;
            terminal.clear()?;
            redraw_requested = true;
        }

        let now = Instant::now();
        // Pending daemon requests animate a spinner; everything else animates
        // only while a bounded transient is running.
        let pending = matches!(app.action_state, super::model::ActionState::Pending { .. })
            && app.motion.level != crate::config::MotionLevel::Off;
        let animating = app.motion.needs_animation_frame(now) || pending;
        if redraw_requested
            || animating
            || now.duration_since(last_static_draw) >= Duration::from_secs(1)
        {
            terminal.draw(|frame| ui::ui(frame, app))?;
            redraw_requested = false;
            if !animating {
                last_static_draw = now;
            }
        }

        if app.should_quit {
            return Ok(());
        }

        // Transients are short, so they get a smooth cadence regardless of the
        // idle refresh preference; idle frames stay at one per second.
        let fps = app.animation_fps();
        let poll_timeout = if app.daemon_connection == DaemonConnection::Unknown {
            Duration::from_millis(10) // fast poll until connected
        } else if animating {
            Duration::from_millis(1000 / u64::from(fps))
        } else {
            // Keep debounce/timeout handling responsive without repainting static frames.
            Duration::from_millis(100)
        };

        link.wait(poll_timeout)?;
        loop {
            terminal_link::keep(unsaved, app.pending_save());
            // A closed terminal would never let `crossterm` return.
            if link.gone() {
                break;
            }
            match event::poll(Duration::ZERO) {
                Ok(true) => {}
                Ok(false) => break,
                // A signal can interrupt the wait; the loop head handles it.
                Err(error) if error.kind() == io::ErrorKind::Interrupted => break,
                Err(error) => return Err(error),
            }
            let message = match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Release => continue,
                Event::Key(key)
                    if key.code == KeyCode::Char('z')
                        && key.modifiers.contains(KeyModifiers::CONTROL) =>
                {
                    signals.suspend.store(true, Ordering::SeqCst);
                    break;
                }
                Event::Key(key) => update::Message::Key(key),
                Event::Paste(text) => update::Message::Paste(text),
                Event::Resize(cols, rows) => update::Message::Resize(cols, rows),
                _ => continue,
            };
            update::update(app, message);
            redraw_requested = true;
        }

        while let Ok(ipc_event) = app.ipc_rx.try_recv() {
            update::update(app, update::Message::Ipc(ipc_event));
            redraw_requested = true;
        }

        redraw_requested |= super::i18n::refresh();
        let dirty_before_tick = app.config_dirty;
        let action_before_tick = app.action_state.clone();
        update::update(app, update::Message::Tick);
        if dirty_before_tick != app.config_dirty || action_before_tick != app.action_state {
            redraw_requested = true;
        }
    }
}
