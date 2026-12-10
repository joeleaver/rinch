//! cpal's host, made once per process and shared.
//!
//! On Linux with a sound server, `cpal::default_host()` is a new PulseAudio
//! client: a socket and a reactor thread that waits on that socket with no
//! timeout. Dropping the client does not wake the thread, so each dropped
//! host left a thread, a descriptor and a client on the server behind, and
//! the device watcher lists twice every 2 s: about one leak a second, out
//! of descriptors in a quarter of an hour. So every caller borrows the one
//! host here.
//!
//! A server that goes away (a restart, a crash) ends the client's reactor
//! thread, and every request on it then fails `StreamInvalidated`. That
//! host is dead, so dropping it leaks nothing: it is replaced by a new
//! connection and the request is tried once more. Any other error is the
//! request's own and is returned as it is, with the host kept.
//!
//! A process that started before the sound server (a login race) got
//! cpal's ALSA host; once a server's socket appears, that host is replaced
//! by the server's on the next call. An ALSA host holds no thread, so
//! dropping it leaks nothing either.

use std::sync::Mutex;

use cpal::{ErrorKind, Host};

/// A host made on first use, and again only after its connection died or
/// a better one became possible.
pub(super) struct Shared<H> {
    slot: Mutex<Option<H>>,
}

impl<H> Shared<H> {
    pub(super) const fn new() -> Self {
        Self {
            slot: Mutex::new(None),
        }
    }

    /// Run `f` on the host (made by `make` if there is none yet, or if
    /// `stale` says a better one can be made now). A dead connection's
    /// error replaces the host and runs `f` once more.
    pub(super) fn with<T>(
        &self,
        make: impl Fn() -> H,
        stale: impl Fn(&H) -> bool,
        f: impl Fn(&H) -> Result<T, cpal::Error>,
    ) -> Result<T, cpal::Error> {
        let mut slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(&stale) {
            *slot = None;
        }
        let host = slot.get_or_insert_with(&make);
        match f(host) {
            Err(e) if e.kind() == ErrorKind::StreamInvalidated => {
                let host = slot.insert(make());
                f(host)
            }
            r => r,
        }
    }
}

static HOST: Shared<Host> = Shared::new();

/// Run `f` on the process's cpal host.
pub(super) fn with_host<T>(f: impl Fn(&Host) -> Result<T, cpal::Error>) -> Result<T, cpal::Error> {
    HOST.with(cpal::default_host, server_came_up, f)
}

/// The host is not the sound server's, and a server is there now.
#[cfg(target_os = "linux")]
fn server_came_up(host: &Host) -> bool {
    host.id() != cpal::HostId::PulseAudio
        && cpal::available_hosts().contains(&cpal::HostId::PulseAudio)
}

#[cfg(not(target_os = "linux"))]
fn server_came_up(_: &Host) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// A host is its serial number: which `make` made it.
    struct Counter(Cell<u32>);

    impl Counter {
        fn make(&self) -> u32 {
            self.0.set(self.0.get() + 1);
            self.0.get()
        }
    }

    #[test]
    fn one_host_serves_every_call() {
        let made = Counter(Cell::new(0));
        let shared = Shared::new();
        for _ in 0..5 {
            assert_eq!(
                shared.with(|| made.make(), |_| false, |h| Ok(*h)).unwrap(),
                1
            );
        }
        assert_eq!(made.0.get(), 1, "a host per call leaks a connection each");
    }

    #[test]
    fn a_dead_connection_is_replaced_once() {
        let made = Counter(Cell::new(0));
        let shared = Shared::new();
        shared.with(|| made.make(), |_| false, |h| Ok(*h)).unwrap();
        // Host 1 died: its requests fail invalidated; host 2 answers.
        let got = shared.with(
            || made.make(),
            |_| false,
            |h| match h {
                1 => Err(cpal::Error::new(ErrorKind::StreamInvalidated)),
                h => Ok(*h),
            },
        );
        assert_eq!(got.unwrap(), 2);
        assert_eq!(
            shared.with(|| made.make(), |_| false, |h| Ok(*h)).unwrap(),
            2
        );
        // A server that stays down: one new try, then the error.
        let got = shared.with(
            || made.make(),
            |_| false,
            |_| Err::<u32, _>(cpal::Error::new(ErrorKind::StreamInvalidated)),
        );
        assert_eq!(got.unwrap_err().kind(), ErrorKind::StreamInvalidated);
        assert_eq!(made.0.get(), 3);
    }

    #[test]
    fn a_stale_host_is_replaced_once() {
        let made = Counter(Cell::new(0));
        let shared = Shared::new();
        shared.with(|| made.make(), |_| false, |h| Ok(*h)).unwrap();
        // Host 1 is the fallback; a better one can be made now.
        let stale = |h: &u32| *h == 1;
        assert_eq!(shared.with(|| made.make(), stale, |h| Ok(*h)).unwrap(), 2);
        assert_eq!(shared.with(|| made.make(), stale, |h| Ok(*h)).unwrap(), 2);
        assert_eq!(made.0.get(), 2);
    }

    #[test]
    fn a_requests_own_error_keeps_the_host() {
        let made = Counter(Cell::new(0));
        let shared = Shared::new();
        let got = shared.with(
            || made.make(),
            |_| false,
            |_| Err::<u32, _>(cpal::Error::new(ErrorKind::DeviceNotAvailable)),
        );
        assert_eq!(got.unwrap_err().kind(), ErrorKind::DeviceNotAvailable);
        assert_eq!(
            shared.with(|| made.make(), |_| false, |h| Ok(*h)).unwrap(),
            1
        );
        assert_eq!(made.0.get(), 1);
    }
}
