//! The socket of a connection, which another thread may end.

use std::net::{Shutdown, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use super::interrupt::{GivenUp, Interrupt};

/// A connection, which may serve one request after another. Only the one it
/// serves can end it.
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

    /// Nobody whom the connection served before can end it any more.
    pub(super) fn next_user(&self) -> u64 {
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
                    let _ = socket.stream.shutdown(Shutdown::Both);
                }
            }
        })
    }

    /// Make the close that follows a reset if the connection was ended. Called
    /// after the last read.
    ///
    /// Linux tells the server of no new room once a socket is shut down. If the
    /// request then reads all that had come, a plain close sends nothing more:
    /// a server that waits for room to send the rest of its answer would wait
    /// until the system forgets the connection, a minute or longer.
    ///
    /// Ended only after this call, it needs no reset: the last read has told
    /// the server of the room, and what is sent there is answered with one.
    pub(super) fn reset_if_ended(&self) {
        if self.user().ended {
            let _ = socket2::SockRef::from(&self.stream).set_linger(Some(Duration::ZERO));
        }
    }
}
