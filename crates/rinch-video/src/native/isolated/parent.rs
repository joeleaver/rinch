//! The app's side of an isolated player: a [`VideoPlayerBackend`] that
//! starts a decoder process for each source, passes on what is asked of the
//! player, and shows what the process reports.
//!
//! Everything from the child is checked as a stranger's file would be: a
//! message that does not decode, a frame over the player's limits or a buffer
//! that is not what it says ends the child, as a crash or a hang does, and the
//! player is in `Error`.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fs::File;
use std::os::fd::{AsFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};

use super::frames::{SLOTS, Shared};
use super::process::{Process, describe};
use super::watch;
use super::wire::{
    self, Command, Control, Failure, FrameReady, Init, MAX_MESSAGE, Received, Report, Snapshot,
};
use crate::error::VideoError;
use crate::isolation::{Isolation, decoder_call_made};
use crate::native::libmpv::loader::loader;
use crate::native::local_stream::open_regular_file;
use crate::native::mpv_player::{PlayerSignals, start};
use crate::options::PlayerOptions;
use crate::player::{FrameSink, PlaybackState, Polling, VideoPlayer, VideoPlayerBackend};

/// The most messages read in one poll: a child cannot keep the app's loop
/// reading.
const MAX_PER_POLL: usize = 256;

/// Create an isolated player of `src`: its decoder process is started, and is
/// ready, before this returns.
pub(crate) fn create(
    src: &str,
    options: &PlayerOptions,
    isolation: &Isolation,
) -> Result<VideoPlayer, VideoError> {
    let limits = options
        .untrusted
        .as_ref()
        .ok_or_else(|| VideoError::Source("not an untrusted player".into()))?;
    // An unusable source needs no process.
    let file = match src.is_empty() {
        true => None,
        false => Some(open_regular_file(src)?),
    };
    // The decoder loads this same file. A library loaded without a path
    // (by its name) is found by the system by its address.
    let lib = loader().get()?;
    let library = lib.file().map(Path::to_path_buf).ok_or_else(|| {
        VideoError::DecoderProcess(format!(
            "the system does not say which file {} is",
            lib.path.display()
        ))
    })?;
    let backend = IsolatedPlayer {
        library,
        isolation: isolation.clone(),
        max_side: limits.max_side,
        max_pixels: limits.max_pixels,
        signals: PlayerSignals::new(),
        key: watch::new_key(),
        decoder: RefCell::default(),
        source: Cell::new(0),
        paused: Cell::new(options.paused),
        volume: Cell::new(1.0),
        muted: Cell::new(false),
        frame_sink: RefCell::default(),
        pixels: RefCell::default(),
        buffer: RefCell::default(),
    };
    if let Some(file) = file {
        backend.start(file, options.paused)?;
    }
    let (signals, key) = (backend.signals.clone(), backend.key);
    let player = start(Box::new(backend), signals, options.paused);
    watch::register(key, &player.inner);
    Ok(player)
}

pub(super) struct IsolatedPlayer {
    /// The libmpv this process loaded, which the child loads too.
    library: PathBuf,
    isolation: Isolation,
    max_side: u32,
    max_pixels: u32,
    signals: PlayerSignals,
    /// Its key in [`watch`]'s registry.
    key: u64,
    /// The process decoding the current source. Taken out while it is
    /// polled, so that a signal written then can call back into the player.
    decoder: RefCell<Option<Decoder>>,
    /// Counts sources: a picture from before `set_source` is not shown.
    source: Cell<u64>,
    /// mpv's `pause`, which a new source keeps: set by `play` and `pause`,
    /// and by the end of a file (mpv pauses on its last picture), not by a
    /// failure.
    paused: Cell<bool>,
    volume: Cell<f32>,
    muted: Cell<bool>,
    frame_sink: RefCell<Option<FrameSink>>,
    /// The app's copy of the newest picture.
    pixels: RefCell<Vec<u8>>,
    /// Where a message is read into.
    buffer: RefCell<Vec<u8>>,
}

struct Decoder {
    process: Process,
    /// The number of the last control sent.
    sent: u64,
    /// The last control the child said it carried out.
    acked: u64,
    /// Encoded commands the socket had no room for yet.
    outbox: VecDeque<Vec<u8>>,
    last_heard: Instant,
    /// What the child's player last said.
    polling: Polling,
    /// The child said its player is in `Error`.
    failed: bool,
    frames: Option<(u32, Shared)>,
    /// The newest picture not yet copied out.
    latest: Option<FrameReady>,
}

/// Why a decoder process is done with.
enum End {
    /// It closed its socket. What it reported first, if anything.
    Closed(Option<Snapshot>),
    /// It did not answer in time.
    Hung,
    /// It sent something it must not.
    Protocol(String),
}

impl Decoder {
    fn new(process: Process) -> Self {
        Self {
            process,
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
    fn flush(&mut self) {
        while let Some(message) = self.outbox.front() {
            match wire::send(self.process.socket(), message, None, false) {
                Ok(()) => {
                    self.outbox.pop_front();
                }
                Err(_) => break,
            }
        }
    }

    fn queue(&mut self, command: &Command) {
        self.outbox.push_back(command.encode());
        self.flush();
    }
}

impl IsolatedPlayer {
    fn memory_note(&self) -> String {
        format!(
            "its memory limit is {} MiB, and a file that needs more ends it",
            self.isolation.memory_limit / (1024 * 1024)
        )
    }

    /// Start a decoder process for `file` and wait until it is ready.
    fn start(&self, file: File, paused: bool) -> Result<(), VideoError> {
        let process = Process::spawn(&self.isolation, decoder_call_made())?;
        let init = Command::Init(Init {
            library: self.library.clone(),
            max_side: self.max_side,
            max_pixels: self.max_pixels,
            paused,
            volume: self.volume.get(),
            muted: self.muted.get(),
            audio_output: self.isolation.audio_output.clone(),
        });
        watch::watch(&process, self.key);
        if let Err(e) = wire::send(process.socket(), &init.encode(), Some(file.as_fd()), true) {
            let status = process.finish();
            return Err(VideoError::DecoderProcess(format!(
                "cannot reach it ({e}); it {}",
                describe(status)
            )));
        }
        drop(file);

        // None: a timeout too long to say is none.
        let deadline = Instant::now().checked_add(self.isolation.timeout);
        let mut buffer = self.buffer.borrow_mut();
        buffer.resize(MAX_MESSAGE, 0);
        loop {
            let left = deadline.map(|d| d.saturating_duration_since(Instant::now()));
            if left.is_some_and(|left| left.is_zero()) {
                process.kill_and_wait();
                return Err(VideoError::DecoderProcess(format!(
                    "it was not ready within {} s",
                    self.isolation.timeout.as_secs_f64()
                )));
            }
            wait_readable(&process, left);
            let report = match wire::recv(process.socket(), &mut buffer, false) {
                Ok(Received::Nothing) => continue,
                Ok(Received::Message(len, _)) => Report::decode(&buffer[..len]),
                Ok(Received::Closed) => {
                    let status = process.finish();
                    return Err(VideoError::DecoderProcess(format!(
                        "it {} before it was ready; {}",
                        describe(status),
                        self.memory_note()
                    )));
                }
                Err(e) => Err(e.to_string()),
            };
            match report {
                Ok(Report::Ready) => break,
                Ok(Report::Failed(failure)) => {
                    process.finish();
                    return Err(match failure {
                        Failure::RequiredOption { name, message } => {
                            match crate::native::untrusted::option_name(&name) {
                                Some(name) => VideoError::RequiredOption { name, message },
                                None => VideoError::DecoderProcess(message),
                            }
                        }
                        Failure::Other(message) => VideoError::DecoderProcess(message),
                    });
                }
                Ok(other) => {
                    process.kill_and_wait();
                    return Err(protocol_error(format!("{other:?} before it was ready")));
                }
                Err(e) => {
                    process.kill_and_wait();
                    return Err(protocol_error(e));
                }
            }
        }
        *self.decoder.borrow_mut() = Some(Decoder::new(process));
        Ok(())
    }

    fn control(&self, control: Control) {
        let mut slot = self.decoder.borrow_mut();
        let Some(decoder) = slot.as_mut() else {
            return;
        };
        // A child asked nothing since it last answered may have been idle,
        // unpolled, for longer than the timeout: its time to answer starts
        // now.
        if decoder.acked == decoder.sent {
            decoder.last_heard = decoder.last_heard.max(Instant::now());
        }
        decoder.sent += 1;
        let command = Command::Control {
            seq: decoder.sent,
            control,
        };
        // A child that has gone is found, and reported, by the next poll.
        decoder.queue(&command);
        drop(slot);
    }

    /// Read what the child sent. No signal is written here.
    fn pump(&self, decoder: &mut Decoder) -> Result<Option<Snapshot>, End> {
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
                    self.take(decoder, report, fd, &mut snapshot)?;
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
        // and polls an idle player too.)
        let owes = decoder.acked < decoder.sent || decoder.polling != Polling::Done;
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
    fn copy_frame(&self, decoder: &mut Decoder) -> Option<(u32, u32)> {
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

    /// Show the picture copied out.
    fn deliver(&self, width: u32, height: u32) {
        let delivered = {
            let pixels = self.pixels.borrow();
            match self.frame_sink.borrow().as_ref() {
                Some(sink) => {
                    sink(&pixels, width, height);
                    true
                }
                None => false,
            }
        };
        // Borrows released first: an effect this wakes may call back into
        // the player (see `MpvPlayer::render_sw_frame`).
        if delivered {
            self.signals.has_frame.set_if_changed(true);
        }
    }

    /// Mirror the child's player. `has_frame` is this process's own.
    fn apply(&self, s: Snapshot) {
        if s.state == PlaybackState::Ended {
            self.paused.set(true);
        }
        let signals = &self.signals;
        signals.playing.set_if_changed(s.playing);
        signals.position.set_if_changed(s.position);
        signals.duration.set_if_changed(s.duration);
        signals.volume.set_if_changed(s.volume);
        signals.muted.set_if_changed(s.muted);
        signals.buffered.set_if_changed(s.buffered);
        signals.seeking.set_if_changed(s.seeking);
        signals.state.set_if_changed(s.state);
    }

    /// The decoder process is done with: end it, and say why.
    fn end(&self, decoder: Decoder, end: End) {
        let Decoder {
            process, failed, ..
        } = decoder;
        match end {
            End::Closed(last) => {
                let failed = failed
                    || last
                        .as_ref()
                        .is_some_and(|s| matches!(s.state, PlaybackState::Error(_)));
                let status = process.finish();
                let source = self.source.get();
                if let Some(snapshot) = last {
                    self.apply(snapshot);
                }
                // Unless what `apply` woke gave the player another source,
                // which this is not about.
                if !failed && self.source.get() == source {
                    self.fail(format!(
                        "the decoder process {}; {}",
                        describe(status),
                        self.memory_note()
                    ));
                }
            }
            End::Hung => {
                process.kill();
                self.fail(format!(
                    "the decoder process did not answer for {} s, and was ended",
                    self.isolation.timeout.as_secs_f64()
                ));
            }
            End::Protocol(what) => {
                process.kill();
                self.fail(format!("the decoder process sent {what}, and was ended"));
            }
        }
    }

    fn fail(&self, reason: String) {
        tracing::error!("rinch-video: {reason}");
        self.signals.seeking.set_if_changed(false);
        self.signals.playing.set_if_changed(false);
        self.signals.state.set(PlaybackState::Error(reason));
    }

    /// End the current decoder process, if there is one.
    fn stop(&self) {
        self.source.set(self.source.get() + 1);
        let decoder = self.decoder.borrow_mut().take();
        if let Some(decoder) = decoder {
            decoder.process.kill();
        }
    }

    #[cfg(test)]
    pub(super) fn process_id(&self) -> Option<u32> {
        self.decoder.borrow().as_ref().map(|d| d.process.id())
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

fn protocol_error(what: String) -> VideoError {
    VideoError::DecoderProcess(format!("it sent {what}"))
}

/// Wait until `process` has sent something, or `left` has passed.
/// `None`: as long as it takes.
fn wait_readable(process: &Process, left: Option<Duration>) {
    let socket = process.socket();
    let mut fds = [PollFd::new(&socket, PollFlags::IN)];
    let timeout = left.and_then(|left| Timespec::try_from(left).ok());
    let _ = poll(&mut fds, timeout.as_ref());
}

impl VideoPlayerBackend for IsolatedPlayer {
    fn play(&self) {
        self.paused.set(false);
        self.control(Control::Play);
    }

    fn pause(&self) {
        self.paused.set(true);
        self.control(Control::Pause);
    }

    fn seek(&self, seconds: f64) {
        self.control(Control::Seek(seconds));
    }

    fn set_volume(&self, volume: f32) {
        self.volume.set(volume);
        self.control(Control::Volume(volume));
    }

    fn set_muted(&self, muted: bool) {
        self.muted.set(muted);
        self.control(Control::Muted(muted));
    }

    fn set_source(&self, src: &str) {
        self.stop();
        // The new process starts paused or not as one mpv would.
        let paused = self.paused.get();
        if let Err(e) = open_regular_file(src).and_then(|file| self.start(file, paused)) {
            self.fail(e.to_string());
        }
    }

    fn cleanup(&self) {
        self.stop();
        // The sink owns this player's render surface (issue #363).
        self.frame_sink.borrow_mut().take();
        *self.pixels.borrow_mut() = Vec::new();
    }

    fn poll_updates(&self) {
        let Some(mut decoder) = self.decoder.borrow_mut().take() else {
            return;
        };
        let source = self.source.get();
        let outcome = self.pump(&mut decoder);
        let frame = match outcome {
            Ok(_) => self.copy_frame(&mut decoder),
            Err(_) => None,
        };
        match outcome {
            Ok(snapshot) => {
                *self.decoder.borrow_mut() = Some(decoder);
                if let Some(snapshot) = snapshot {
                    self.apply(snapshot);
                }
                // Unless what `apply` woke gave the player another source.
                if let Some((width, height)) = frame
                    && self.source.get() == source
                {
                    self.deliver(width, height);
                }
            }
            Err(end) => self.end(decoder, end),
        }
    }

    fn polling(&self) -> Polling {
        match self.decoder.borrow().as_ref() {
            None => Polling::Done,
            // A child that failed exits: polled until it has, and is reaped.
            Some(d)
                if d.failed || !d.outbox.is_empty() || d.acked < d.sent || d.latest.is_some() =>
            {
                Polling::Needed
            }
            Some(d) => d.polling,
        }
    }

    fn set_frame_sink(&self, sink: FrameSink) {
        *self.frame_sink.borrow_mut() = Some(sink);
    }
}

impl Drop for IsolatedPlayer {
    fn drop(&mut self) {
        self.stop();
        watch::unregister(self.key);
    }
}
