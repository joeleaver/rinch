//! The socket of a connection, which another thread may end.

use std::io::{self, Read};
use std::net::{Shutdown, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::interrupt::{GivenUp, Interrupt};

/// A connection, which may serve one request after another. Only the one it
/// serves can end it.
///
/// Ending it has to do two things that get in each other's way:
///
/// - A server that waits for room to send more must hear of it. A plain close
///   does that only if the server knows of the room there is: it then sends
///   more, and the system answers that with a reset. But Linux announces no
///   room that a read makes once the receiving half is shut down. A server left
///   without would wait until the system forgets the connection, a minute or
///   longer.
/// - What was sent and is still on its way must arrive, so the connection cannot
///   simply be reset: that discards it.
///
/// So **nothing is read once the receiving half is shut down**, and it is shut
/// down only to end a wait for input, when all that came before has been read
/// and its room announced. Then a plain close is right in every order: with
/// something unread it is a reset, made by the system, and with nothing unread
/// the server knows of the room.
pub(super) struct Socket {
    stream: TcpStream,
    user: Mutex<User>,
}

#[derive(Default)]
struct User {
    /// Counts the requests, and the times between them.
    number: u64,
    /// The connection was ended by [`Interrupt::give_up`].
    ended: bool,
    /// [`Socket::read`] waits, or is about to, and has taken nothing yet.
    waiting: bool,
}

impl Socket {
    pub(super) fn new(stream: TcpStream) -> Self {
        Self {
            stream,
            user: Mutex::default(),
        }
    }

    pub(super) fn stream(&self) -> &TcpStream {
        &self.stream
    }

    fn user(&self) -> MutexGuard<'_, User> {
        self.user.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The request is done with the connection, and can end it no more. `false`
    /// if it has ended it.
    pub(super) fn release(&self) -> bool {
        let mut user = self.user();
        user.number += 1;
        !user.ended
    }

    /// Nobody whom the connection served before can end it any more.
    fn next_user(&self) -> u64 {
        let mut user = self.user();
        user.number += 1;
        user.number
    }

    /// Let `interrupt` end the connection until it serves another request.
    pub(super) fn used_by(self: &Arc<Self>, interrupt: &Interrupt) -> Result<(), GivenUp> {
        let me = self.next_user();
        // Weak: the connection must close with the request, not with this.
        let socket = Arc::downgrade(self);
        interrupt.on_give_up(move || {
            if let Some(socket) = socket.upgrade() {
                let mut user = socket.user();
                if user.number == me {
                    user.ended = true;
                    // Shutting down the sending half ends a wait to send.
                    let half = if user.waiting {
                        Shutdown::Both
                    } else {
                        Shutdown::Write
                    };
                    let _ = socket.stream.shutdown(half);
                }
            }
        })
    }

    /// Wait for input and take it. An error if the connection was ended, whatever
    /// came: see [`Socket`].
    pub(super) fn read(&self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        self.unless_ended(true)?;
        // Waiting takes nothing: whether to is decided after it.
        let came = self.stream.peek(&mut [0]);
        self.unless_ended(false)?;
        match came? {
            0 => Ok(0),
            // It is there, and only this thread reads: no wait.
            _ => (&self.stream).read(buffer),
        }
    }

    /// Begin or end a wait for input.
    fn unless_ended(&self, waiting: bool) -> io::Result<()> {
        let mut user = self.user();
        user.waiting = waiting && !user.ended;
        if user.ended {
            return Err(io::ErrorKind::ConnectionAborted.into());
        }
        Ok(())
    }
}
