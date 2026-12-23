//! Sleeping until something happens. A thread blocks in `poll` on what it
//! serves; whoever has news for it writes to a socket pair it also watches.
//!
//! The daemon loop has one such pair: every source of events, and the shutdown
//! signals, ring it. Elsewhere than Linux the loop sleeps in short slices and
//! ringing does nothing.

#[cfg(target_os = "linux")]
pub(crate) use linux::{sleep_until_rung, wait_readable};
#[cfg(target_os = "linux")]
pub use linux::{wake_loop, wake_loop_on_signal};

#[cfg(not(target_os = "linux"))]
pub fn wake_loop() {}

#[cfg(target_os = "linux")]
mod linux {
    use std::io::{self, Read, Write};
    use std::os::fd::{AsRawFd, RawFd};
    use std::os::unix::net::UnixStream;
    use std::sync::LazyLock;
    use std::time::Duration;

    /// The pause after a `poll` that failed, so it cannot spin its caller.
    const FAILED_POLL_PAUSE: Duration = Duration::from_secs(1);

    struct Bell {
        ring: UnixStream,
        rung: UnixStream,
    }

    static BELL: LazyLock<Option<Bell>> = LazyLock::new(|| {
        let pair = UnixStream::pair().and_then(|(ring, rung)| {
            ring.set_nonblocking(true)?;
            rung.set_nonblocking(true)?;
            Ok(Bell { ring, rung })
        });
        pair.map_err(|error| tracing::warn!(error = %error, "loop_wakeup_unavailable"))
            .ok()
    });

    /// Has the daemon loop look again, now or at the start of its next sleep.
    pub fn wake_loop() {
        if let Some(bell) = BELL.as_ref() {
            // A full buffer already wakes it.
            let _ = (&bell.ring).write(&[0]);
        }
    }

    /// Rings the loop when `signal` arrives, after whatever was registered for
    /// the signal before.
    ///
    /// # Errors
    ///
    /// When the handler cannot be installed.
    pub fn wake_loop_on_signal(signal: i32) -> io::Result<()> {
        let bell = BELL
            .as_ref()
            .ok_or_else(|| io::Error::other("no socket pair"))?;
        signal_hook::low_level::pipe::register(signal, bell.ring.try_clone()?)?;
        Ok(())
    }

    /// The daemon loop's sleep: until `listener` has a client, someone rings,
    /// or `timeout` is over.
    pub(crate) fn sleep_until_rung(listener: RawFd, timeout: Duration) {
        let Some(bell) = BELL.as_ref() else {
            wait_readable([listener], Some(timeout.min(FAILED_POLL_PAUSE)));
            return;
        };
        let [_, rung] = wait_readable([listener, bell.rung.as_raw_fd()], Some(timeout));
        if rung {
            // Emptied before the loop reads any state: a later ring stays.
            let mut buffer = [0_u8; 64];
            while matches!((&bell.rung).read(&mut buffer), Ok(length) if length > 0) {}
        }
    }

    /// Waits until one of `fds` is readable, closed or broken, at most
    /// `timeout` (`None`: for ever). Returns which.
    pub(crate) fn wait_readable<const N: usize>(
        fds: [RawFd; N],
        timeout: Option<Duration>,
    ) -> [bool; N] {
        let mut polls = fds.map(|fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        });
        // Rounded up: a deadline under a millisecond away must not spin.
        let millis = timeout.map_or(-1, |timeout| {
            i32::try_from(timeout.as_nanos().div_ceil(1_000_000)).unwrap_or(i32::MAX)
        });
        // SAFETY: `polls` is an exclusively borrowed array of N pollfds.
        let ready = unsafe { libc::poll(polls.as_mut_ptr(), N as libc::nfds_t, millis) };
        if ready < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            std::thread::sleep(timeout.map_or(FAILED_POLL_PAUSE, |t| t.min(FAILED_POLL_PAUSE)));
        }
        polls.map(|poll| ready > 0 && poll.revents != 0)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::time::Instant;

        #[test]
        fn waits_for_the_first_of_data_closing_or_the_timeout() {
            let (mut writer, reader) = UnixStream::pair().expect("pair");
            let fd = reader.as_raw_fd();
            let started = Instant::now();
            assert_eq!(
                wait_readable([fd], Some(Duration::from_millis(20))),
                [false]
            );
            assert!(started.elapsed() >= Duration::from_millis(20));

            writer.write_all(&[1]).expect("write");
            assert_eq!(wait_readable([fd], None), [true]);
            (&reader).read_exact(&mut [0]).expect("read");

            drop(writer);
            assert_eq!(wait_readable([fd], None), [true]);
        }

        #[test]
        fn a_ring_ends_the_sleep_and_is_used_up() {
            // Nothing ever connects here.
            let (quiet, _peer) = UnixStream::pair().expect("pair");
            wake_loop();
            let started = Instant::now();
            sleep_until_rung(quiet.as_raw_fd(), Duration::from_secs(30));
            assert!(started.elapsed() < Duration::from_secs(5));
        }
    }
}
