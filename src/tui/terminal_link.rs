//! Whether the terminal is still there. `crossterm` 0.27 (and 0.29) reads a
//! closed terminal for ever inside `event::poll`, so it is asked first, and a
//! guard ends the process if the library got there before we looked.

use std::sync::{Arc, Mutex, PoisonError};
#[cfg(not(unix))]
use std::{io, time::Duration};

use super::app::PendingSave;

/// The edit the guard writes if the UI thread can no longer do it.
pub(super) type Unsaved = Arc<Mutex<Option<PendingSave>>>;

pub(super) fn keep(unsaved: &Unsaved, edit: Option<PendingSave>) {
    *unsaved.lock().unwrap_or_else(PoisonError::into_inner) = edit;
}

#[cfg(unix)]
pub(super) use unix::TerminalLink;

#[cfg(unix)]
mod unix {
    use std::io::{self, IsTerminal};
    use std::os::fd::OwnedFd;
    use std::time::Duration;

    use rustix::event::{poll, PollFd, PollFlags};

    use super::{PoisonError, Unsaved};

    /// How long the UI thread has to end by itself.
    const GRACE: Duration = Duration::from_millis(700);

    /// The file `crossterm` reads its input from.
    pub(crate) struct TerminalLink(OwnedFd);

    fn hung(flags: PollFlags) -> bool {
        flags.intersects(PollFlags::HUP | PollFlags::ERR | PollFlags::NVAL)
    }

    impl TerminalLink {
        pub fn open() -> io::Result<Self> {
            let stdin = io::stdin();
            Ok(Self(if stdin.is_terminal() {
                rustix::io::dup(stdin)?
            } else {
                std::fs::File::options()
                    .read(true)
                    .write(true)
                    .open("/dev/tty")?
                    .into()
            }))
        }

        fn ask(&self, events: PollFlags, timeout_ms: i32) -> rustix::io::Result<PollFlags> {
            let mut fds = [PollFd::new(&self.0, events)];
            poll(&mut fds, timeout_ms)?;
            Ok(fds[0].revents())
        }

        /// Hung up, or readable with nothing to read: the end of the file.
        pub fn gone(&self) -> bool {
            self.ask(PollFlags::IN, 0).is_ok_and(|flags| {
                hung(flags)
                    || (flags.contains(PollFlags::IN)
                        && rustix::io::ioctl_fionread(&self.0) == Ok(0))
            })
        }

        /// Returns on input, a signal (a resize is one) or after `timeout`.
        pub fn wait(&self, timeout: Duration) -> io::Result<()> {
            let ms = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
            match self.ask(PollFlags::IN, ms) {
                Ok(_) | Err(rustix::io::Errno::INTR) => Ok(()),
                Err(error) => Err(error.into()),
            }
        }

        /// Ends the process, with the last edit saved, if the terminal hangs up
        /// and the UI thread is stuck.
        pub fn guard(&self, unsaved: Unsaved) -> io::Result<()> {
            let link = Self(rustix::io::dup(&self.0)?);
            std::thread::spawn(move || {
                loop {
                    // No events asked for: only a hang-up or an error wakes it.
                    match link.ask(PollFlags::empty(), -1) {
                        Ok(flags) if hung(flags) => break,
                        Ok(_) | Err(rustix::io::Errno::INTR) => {}
                        Err(_) => return,
                    }
                }
                std::thread::sleep(GRACE);
                let edit = unsaved
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .take();
                if let Some(edit) = edit {
                    edit.write();
                }
                std::process::exit(0);
            });
            Ok(())
        }
    }
}

/// Windows ends a console program itself when its window closes.
#[cfg(not(unix))]
pub(super) struct TerminalLink;

#[cfg(not(unix))]
#[allow(clippy::unused_self, clippy::unnecessary_wraps)]
impl TerminalLink {
    pub fn open() -> io::Result<Self> {
        Ok(Self)
    }
    pub fn gone(&self) -> bool {
        false
    }
    pub fn wait(&self, timeout: Duration) -> io::Result<()> {
        crossterm::event::poll(timeout).map(|_| ())
    }
    pub fn guard(&self, _unsaved: Unsaved) -> io::Result<()> {
        Ok(())
    }
}
