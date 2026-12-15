//! Untrusted players whose files are decoded in a process of their own, with
//! its memory capped (#3121). The design, and why each piece is as it is:
//! `docs/design/video-isolated-decoder.md`.
//!
//! - `process`: starting the child with its limits, and ending it.
//! - `wire`: the messages, over a `SOCK_SEQPACKET` socket pair.
//! - `frames`: the shared memory that carries pictures.
//! - `parent`: the app's side, a [`VideoPlayerBackend`](crate::VideoPlayerBackend).
//! - `child`: the decoder, which runs the existing untrusted player.

mod child;
mod frames;
mod parent;
mod process;
#[cfg(test)]
mod tests;
mod watch;
mod wire;

use std::os::fd::{FromRawFd, OwnedFd, RawFd};

pub(crate) use parent::create;

/// Become the decoder if this process was started as one; see
/// [`run_isolated_decoder_if_asked`](crate::run_isolated_decoder_if_asked).
pub(crate) fn serve_if_asked() {
    let Some(value) = std::env::var_os(process::VARIABLE) else {
        return;
    };
    let Some(fd) = value.to_str().and_then(|v| v.parse::<RawFd>().ok()) else {
        return;
    };
    // Set by hand, or inherited from a decoder by something it started (it
    // starts nothing): not a socket of the kind the app makes, so not ours.
    if !is_seqpacket_socket(fd) {
        return;
    }
    // SAFETY: the descriptor is open, by the check, and the app passed it to
    // this process alone: nothing else here uses it.
    let socket = unsafe { OwnedFd::from_raw_fd(fd) };
    // Nothing this process starts may hold it: the app learns of the end of
    // this process by the socket's end.
    if let Err(e) = rustix::io::fcntl_setfd(&socket, rustix::io::FdFlags::CLOEXEC) {
        tracing::error!("rinch-video: decoder socket: {e}");
        std::process::exit(1);
    }
    child::serve(socket)
}

fn is_seqpacket_socket(fd: RawFd) -> bool {
    let mut kind: libc::c_int = 0;
    let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
    // SAFETY: getsockopt writes at most `len` bytes into `kind`; on a
    // descriptor that is not open, or not a socket, it fails and writes
    // nothing.
    let answered = unsafe {
        libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_TYPE,
            (&raw mut kind).cast(),
            &mut len,
        )
    };
    answered == 0 && kind == libc::SOCK_SEQPACKET
}
