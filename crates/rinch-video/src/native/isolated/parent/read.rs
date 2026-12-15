//! Reading what a decoder process sends, from its `Ready` on, and checking
//! each message as a stranger's file would be.

use std::collections::VecDeque;
use std::os::fd::OwnedFd;
use std::time::Instant;

use super::IsolatedPlayer;
use crate::native::isolated::frames::{SLOTS, Shared};
use crate::native::isolated::process::Process;
use crate::native::isolated::wire::{
    self, Command, Failure, FrameReady, MAX_MESSAGE, Received, Report, Snapshot,
};
use crate::player::{PlaybackState, Polling};

/// The most messages read in one poll: a child cannot keep the app's loop
/// reading.
const MAX_PER_POLL: usize = 256;

pub(super) struct Decoder {
    pub process: Process,
    /// It said `Ready`. Until it has, it owes that answer, and nothing else
    /// may come first.
    pub ready: bool,
    /// The number of the last control sent.
    pub sent: u64,
    /// The last control the child said it carried out.
    pub acked: u64,
    /// Encoded commands the socket had no room for yet.
    pub outbox: VecDeque<Vec<u8>>,
    pub last_heard: Instant,
    /// What the child's player last said.
    pub polling: Polling,
    /// The child said its player is in `Error`.
    pub failed: bool,
    frames: Option<(u32, Shared)>,
    /// The newest picture not yet copied out.
    pub latest: Option<FrameReady>,
}

/// Why a decoder process is done with.
pub(super) enum End {
    /// It closed its socket. What it reported first, if anything.
    Closed(Option<Snapshot>),
    /// It could not start its player, and said why.
    Refused(Failure),
    /// It did not answer in time.
    Hung,
    /// It sent something it must not.
    Protocol(String),
}

impl Decoder {
    /// A process just sent its `Init`, which owes `Ready` within the timeout.
    pub fn new(process: Process) -> Self {
        Self {
            process,
            ready: false,
            sent: 0,
            acked: 0,
            outbox: VecDeque::new(),
            last_heard: Instant::now(),
            polling: Polling::Needed,
            failed: false,
            frames: None,
            latest: None,
        }
    }

    /// Send what is queued, as far as the socket has room. A child that is
    /// gone (EPIPE) is found by reading, which also takes what it sent first,
    /// such as why its player failed.
    pub fn flush(&mut self) {
        while let Some(message) = self.outbox.front() {
            match wire::send(self.process.socket(), message, None, false) {
                Ok(()) => {
                    self.outbox.pop_front();
                }
                Err(_) => break,
            }
        }
    }

    pub fn queue(&mut self, command: &Command) {
        self.outbox.push_back(command.encode());
        self.flush();
    }
}

impl IsolatedPlayer {
    /// Read what the child sent. No signal is written here. Stops after its
    /// `Ready`: what follows is read by the next call, once the player has
    /// what a ready decoder needs.
    pub(super) fn pump(&self, decoder: &mut Decoder) -> Result<Option<Snapshot>, End> {
        decoder.flush();
        let mut buffer = self.buffer.borrow_mut();
        buffer.resize(MAX_MESSAGE, 0);
        let mut snapshot = None;
        let mut heard = false;
        for _ in 0..MAX_PER_POLL {
            match wire::recv(decoder.process.socket(), &mut buffer, false) {
                Ok(Received::Message(len, fd)) => {
                    heard = true;
                    let report = Report::decode(&buffer[..len]).map_err(End::Protocol)?;
                    let was_ready = decoder.ready;
                    self.take(decoder, report, fd, &mut snapshot)?;
                    if decoder.ready != was_ready {
                        break;
                    }
                }
                Ok(Received::Nothing) => break,
                Ok(Received::Closed) => return Err(End::Closed(snapshot)),
                Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
                    return Err(End::Protocol(e.to_string()));
                }
                Err(_) => return Err(End::Closed(snapshot)),
            }
        }
        // An idle child is silent: only one that owes an answer, or whose
        // player needs polling, can be late. (`VideoPlayer::poll` is public,
        // and polls an idle player too.) One that is starting owes `Ready`.
        let owes =
            !decoder.ready || decoder.acked < decoder.sent || decoder.polling != Polling::Done;
        if heard {
            decoder.last_heard = Instant::now();
        } else if owes && decoder.last_heard.elapsed() > self.isolation.timeout {
            return Err(End::Hung);
        }
        decoder.flush();
        Ok(snapshot)
    }

    /// One report, taken in.
    fn take(
        &self,
        decoder: &mut Decoder,
        report: Report,
        fd: Option<OwnedFd>,
        snapshot: &mut Option<Snapshot>,
    ) -> Result<(), End> {
        let unexpected = |what: &str| Err(End::Protocol(format!("{what} it should not send")));
        if !decoder.ready {
            return match report {
                Report::Ready => {
                    decoder.ready = true;
                    Ok(())
                }
                Report::Failed(failure) => Err(End::Refused(failure)),
                other => Err(End::Protocol(format!("{other:?} before it was ready"))),
            };
        }
        match report {
            Report::State(state) => {
                if state.ack > decoder.sent {
                    return unexpected("an answer to a command never sent, which");
                }
                check_numbers(&state).map_err(End::Protocol)?;
                decoder.acked = state.ack;
                // One from before a command sent since would undo what the
                // player already set for it, unless it failed: then that is
                // all there is to say.
                let failed = matches!(state.state, PlaybackState::Error(_));
                if state.ack == decoder.sent || failed {
                    decoder.polling = state.polling;
                    decoder.failed |= failed;
                    *snapshot = Some(state);
                }
                Ok(())
            }
            Report::Buffer {
                generation,
                slot_bytes,
            } => {
                let Some(fd) = fd else {
                    return unexpected("a frame buffer without its descriptor, which");
                };
                let max = u64::from(self.max_pixels) * 4;
                let shared = Shared::open(fd, slot_bytes, max).map_err(End::Protocol)?;
                decoder.frames = Some((generation, shared));
                decoder.latest = None;
                Ok(())
            }
            Report::Frame(frame) => {
                self.check_frame(decoder, &frame).map_err(End::Protocol)?;
                if let Some(old) = decoder.latest.replace(frame) {
                    decoder.outbox.push_back(
                        Command::FrameDone {
                            generation: old.generation,
                            slot: old.slot,
                        }
                        .encode(),
                    );
                }
                Ok(())
            }
            Report::Ready | Report::Failed(_) => unexpected("a second answer to Init, which"),
        }
    }

    fn check_frame(&self, decoder: &Decoder, frame: &FrameReady) -> Result<(), String> {
        let Some((generation, shared)) = &decoder.frames else {
            return Err("a frame before its buffer".into());
        };
        if frame.generation != *generation || usize::from(frame.slot) >= SLOTS {
            return Err(format!("a frame in no buffer: {frame:?}"));
        }
        let (w, h) = (frame.width, frame.height);
        let pixels = u64::from(w) * u64::from(h);
        if w == 0
            || h == 0
            || w > self.max_side
            || h > self.max_side
            || pixels > u64::from(self.max_pixels)
            || pixels * 4 > shared.slot_bytes() as u64
        {
            return Err(format!("a {w}x{h} frame, over its limits or its slot"));
        }
        Ok(())
    }

    /// Copy the newest picture out and give its slot back. Its size, if there
    /// was one.
    pub(super) fn copy_frame(&self, decoder: &mut Decoder) -> Option<(u32, u32)> {
        let frame = decoder.latest.take()?;
        let (_, shared) = decoder.frames.as_ref()?;
        let len = frame.width as usize * frame.height as usize * 4;
        shared.read(usize::from(frame.slot), len, &mut self.pixels.borrow_mut());
        decoder.outbox.push_back(
            Command::FrameDone {
                generation: frame.generation,
                slot: frame.slot,
            }
            .encode(),
        );
        // A child gone is found by the next poll.
        decoder.flush();
        Some((frame.width, frame.height))
    }
}

/// A snapshot's numbers are finite. A NaN, never equal to itself, would
/// rewrite its signal and wake its effects at every poll. (Not "not
/// negative": `seek(-6.0)` sets the position to -6 until mpv answers, in a
/// player of either kind.)
fn check_numbers(s: &Snapshot) -> Result<(), String> {
    let numbers = [s.position, s.duration, s.buffered, f64::from(s.volume)];
    match numbers.iter().all(|n| n.is_finite()) {
        true => Ok(()),
        false => Err(format!(
            "a position, duration, buffer or volume no player has: {numbers:?}"
        )),
    }
}
