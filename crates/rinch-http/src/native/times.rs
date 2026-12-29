//! The times a request has: how long it may get nowhere, and what is said when
//! one runs out.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ureq::{Error, Timeout};

/// How long a request gets nowhere before it fails, if its caller set no time
/// limit.
#[derive(Clone, Copy)]
pub(super) struct Patience {
    /// Looking a name up, and connecting: each in all.
    pub(super) connect: Duration,
    /// Each wait for something to arrive, or for the system to take something
    /// to send. It starts anew whenever any bytes move.
    pub(super) silence: Duration,
}

impl Patience {
    /// As much as Firefox has for a server that says nothing: one may compute
    /// for minutes before its first byte.
    const DEFAULT: Self = Self {
        connect: Duration::from_secs(30),
        silence: Duration::from_secs(300),
    };

    /// The one for a request to `url`.
    pub(super) fn for_request(_url: &str) -> Self {
        #[cfg(test)]
        if let Some(short) = super::test_net::patience(_url) {
            return short;
        }
        Self::DEFAULT
    }
}

/// Which of a request's times ran out.
#[derive(Clone, Copy, Debug)]
pub(super) enum Missed {
    /// The caller's.
    Deadline,
    Connecting(Duration),
    Silence(Duration),
    /// A shorter wait `ureq` asked for.
    Asked(Timeout),
}

impl From<Missed> for Error {
    fn from(missed: Missed) -> Self {
        let text = match missed {
            Missed::Deadline => return Error::Timeout(Timeout::Global),
            Missed::Asked(reason) => return Error::Timeout(reason),
            Missed::Connecting(limit) => format!("not connected within {limit:?}"),
            Missed::Silence(limit) => format!("nothing arrived or could be sent for {limit:?}"),
        };
        Error::Io(io::Error::new(io::ErrorKind::TimedOut, text))
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Until {
    pub(super) at: Instant,
    pub(super) missed: Missed,
}

impl Until {
    /// What is left: an error once nothing is.
    pub(super) fn left(&self) -> Result<Duration, Error> {
        match self.at.saturating_duration_since(Instant::now()) {
            Duration::ZERO => Err(self.missed.into()),
            left => Ok(left),
        }
    }
}

/// A connection in the making, until TLS is through as well. Its time is one for
/// all of it, a proxy's own connection included.
#[derive(Clone, Debug)]
pub(super) struct Connecting {
    pub(super) until: Until,
    over: Arc<AtomicBool>,
}

impl Connecting {
    pub(super) fn new(until: Until) -> Self {
        Self {
            until,
            over: Arc::default(),
        }
    }

    /// TLS is through, or there is none.
    pub(super) fn end(&self) {
        self.over.store(true, Ordering::Relaxed);
    }

    /// Until when it may take, unless it is over.
    pub(super) fn until(&self) -> Option<Until> {
        (!self.over.load(Ordering::Relaxed)).then_some(self.until)
    }
}
