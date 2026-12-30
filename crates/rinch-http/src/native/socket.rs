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
/// - A server that waits for room to send more must hear of it. A close does
///   that if something is unread, for it is then a reset, or if the server knows
///   of the room there is: it sends more, and the system answers with a reset.
///   But once the receiving half is shut down, Linux announces no room that a
///   read makes, and macOS and the BSDs little or none at all: they discard the
///   input, which also spares them the reset, and give up the buffer. A server
///   left without would wait until the system forgets the connection, a minute
///   or longer.
/// - What was sent and is still on its way should arrive, and a reset discards
///   it: so none is forced, and what came is read before the close.
///
/// So **nothing is read once the receiving half is shut down**, and it is shut
/// down only to end a wait for input with none there. At any other time the
/// sending half alone is, and the close first takes what came (`Drop`). Windows
/// always announces the room, but there input that meets a receiving half shut
/// down resets the connection at once.
/// `docs/internals/state-and-threading.md` has the table of every case.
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
    /// Its receiving half was shut down with that.
    deaf: bool,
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
                    let half = half_to_end(&socket.stream, user.waiting);
                    user.ended = true;
                    user.deaf = half == Shutdown::Both;
                    let _ = socket.stream.shutdown(half);
                    #[cfg(windows)]
                    end_wait(&socket.stream);
                }
            }
        })
    }

    /// Wait for input and take it. An error if the connection was ended, whatever
    /// came: `Drop` takes that.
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

/// The most the close of an ended connection reads: more than the request would
/// still have taken, and little enough that a server which never stops sending
/// does not keep it.
const LAST_INPUT: usize = 512 * 1024;

/// What came for an ended request, and was not read, would make the close a
/// reset. Nobody else has the socket here, so no wait sees it stop waiting.
impl Drop for Socket {
    fn drop(&mut self) {
        let user = self.user.get_mut().unwrap_or_else(PoisonError::into_inner);
        if !user.ended || user.deaf || self.stream.set_nonblocking(true).is_err() {
            return;
        }
        let mut buffer = [0; 16 * 1024];
        let mut taken = 0;
        while taken < LAST_INPUT {
            match self.stream.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => taken += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
    }
}

/// What to shut down to end a request whose thread is `waiting` for input, or
/// not. The sending half alone ends a wait to send. (On Windows `end_wait` ends
/// either wait.)
fn half_to_end(stream: &TcpStream, waiting: bool) -> Shutdown {
    if waiting && nothing_there(stream) {
        Shutdown::Both
    } else {
        // With input there, or the end of it, the thread wakes by itself.
        Shutdown::Write
    }
}

/// Whether a read would wait. `set_nonblocking` would reach the waiting thread
/// too, so this asks without.
#[cfg(unix)]
fn nothing_there(stream: &TcpStream) -> bool {
    use rustix::net::{RecvFlags, recv};
    let look = RecvFlags::PEEK | RecvFlags::DONTWAIT;
    recv(stream, &mut [0; 1], look) == Err(rustix::io::Errno::AGAIN)
}

/// The same, and `true` at the end of the input too: nothing comes after that, so
/// it does not matter which half is shut down.
#[cfg(windows)]
fn nothing_there(stream: &TcpStream) -> bool {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{FIONREAD, SOCKET, ioctlsocket};
    let mut there = 0;
    // SAFETY: `stream` keeps the socket open, and `there` outlives the call.
    let failed = unsafe { ioctlsocket(stream.as_raw_socket() as SOCKET, FIONREAD, &mut there) };
    failed == 0 && there == 0
}

/// End a send or a read that waits, which no shutdown does on Windows. The
/// socket has to be ended before: a send that begins after that fails, by the
/// shutdown of its half, and a read is refused by [`User::ended`] even where the
/// receiving half stays open. What began earlier is found here, so nothing slips
/// through between.
#[cfg(windows)]
fn end_wait(stream: &TcpStream) {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::IO::CancelIoEx;
    // SAFETY: `stream` keeps the socket open. Null stands for all that waits on it,
    // whichever thread began it. If nothing does, this does nothing.
    unsafe { CancelIoEx(stream.as_raw_socket() as HANDLE, std::ptr::null()) };
}
