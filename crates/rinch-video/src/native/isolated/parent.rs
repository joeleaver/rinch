//! The app's side of an isolated player: a [`VideoPlayerBackend`] that
//! starts a decoder process for each source, passes on what is asked of the
//! player, and shows what the process reports.
//!
//! Everything from the child is checked as a stranger's file would be: a
//! message that does not decode, a frame over the player's limits or a buffer
//! that is not what it says ends the child, as a crash or a hang does, and the
//! player is in `Error`.
//!
//! Only [`create`] waits for the child: for it to be ready, as creating an
//! in-process player waits for mpv, so that a file or an option the child
//! refuses is creation's error. Nothing else waits on the main thread (#3620):
//! a new source's process is ready when a poll reads its `Ready`, and one that
//! closed its socket is reaped by a poll once it has exited (`exit.rs`).

mod exit;
mod read;

use std::cell::{Cell, RefCell};
use std::fs::File;
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rustix::event::{PollFd, PollFlags, Timespec, poll};

use self::exit::Exiting;
use self::read::Decoder;
use super::process::Process;
use super::watch;
use super::wire::{self, Command, Control, Init, Snapshot};
use crate::error::VideoError;
use crate::isolation::{Isolation, decoder_call_made};
use crate::native::libmpv::loader::loader;
use crate::native::local_stream::open_regular_file;
use crate::native::mpv_player::{PlayerSignals, start};
use crate::options::PlayerOptions;
use crate::player::{FrameSink, PlaybackState, Polling, VideoPlayer, VideoPlayerBackend};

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
        exiting: RefCell::default(),
        source: Cell::new(0),
        paused: Cell::new(options.paused),
        volume: Cell::new(1.0),
        muted: Cell::new(false),
        failure: RefCell::default(),
        frame_sink: RefCell::default(),
        pixels: RefCell::default(),
        buffer: RefCell::default(),
    };
    if let Some(file) = file {
        backend.start(file, options.paused)?;
        backend.wait_ready()?;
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
    /// The current source's process once it is done with, until it is
    /// reaped. Never there with a `decoder`.
    exiting: RefCell<Option<Exiting>>,
    /// Counts sources: a picture from before `set_source` is not shown.
    source: Cell<u64>,
    /// mpv's `pause`, which a new source keeps: set by `play` and `pause`,
    /// and by the end of a file (mpv pauses on its last picture), not by a
    /// failure.
    paused: Cell<bool>,
    volume: Cell<f32>,
    muted: Cell<bool>,
    /// Why the current source failed, if it did: shown until another is set.
    failure: RefCell<Option<String>>,
    frame_sink: RefCell<Option<FrameSink>>,
    /// The app's copy of the newest picture.
    pixels: RefCell<Vec<u8>>,
    /// Where a message is read into.
    buffer: RefCell<Vec<u8>>,
}

impl IsolatedPlayer {
    /// Start a decoder process for `file`, and send it what it needs. It is
    /// ready when it says so, which [`pump`](Self::pump) reads; this does not
    /// wait for that. An error only if the process cannot be started.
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
        let sent = wire::send(process.socket(), &init.encode(), Some(file.as_fd()), true);
        drop(file);
        match sent {
            Ok(()) => *self.decoder.borrow_mut() = Some(Decoder::new(process)),
            Err(e) => self.exit(process, exit::Why::Unreachable(e.to_string())),
        }
        Ok(())
    }

    /// Wait until the decoder process just started is ready: for
    /// [`create`], whose error is the child's if it is not.
    fn wait_ready(&self) -> Result<(), VideoError> {
        loop {
            let Some(mut decoder) = self.decoder.borrow_mut().take() else {
                // It could not be reached.
                return Err(self.wait_exit(None));
            };
            match self.pump(&mut decoder) {
                // Nothing but `Ready` is read before it.
                Ok(_) if decoder.ready => {
                    *self.decoder.borrow_mut() = Some(decoder);
                    return Ok(());
                }
                Ok(_) => {
                    let left = self
                        .isolation
                        .timeout
                        .saturating_sub(decoder.last_heard.elapsed());
                    wait_readable(&decoder.process, left);
                    *self.decoder.borrow_mut() = Some(decoder);
                }
                Err(end) => {
                    let error = self.end(decoder, end);
                    return Err(self.wait_exit(error));
                }
            }
        }
    }

    fn control(&self, control: Control) {
        let mut slot = self.decoder.borrow_mut();
        let Some(decoder) = slot.as_mut() else {
            return;
        };
        // A child asked nothing since it last answered may have been idle,
        // unpolled, for longer than the timeout: its time to answer starts
        // now. (One not yet ready owes `Ready` from its start.)
        if decoder.ready && decoder.acked == decoder.sent {
            decoder.last_heard = decoder.last_heard.max(std::time::Instant::now());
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
        if let PlaybackState::Error(reason) = &s.state {
            self.failure.replace(Some(reason.clone()));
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

    fn fail(&self, error: VideoError) {
        let reason = error.to_string();
        tracing::error!("rinch-video: {reason}");
        self.failure.replace(Some(reason.clone()));
        self.signals.seeking.set_if_changed(false);
        self.signals.playing.set_if_changed(false);
        self.signals.state.set(PlaybackState::Error(reason));
    }

    /// Show again that the source failed, if it did: `play()` and `pause()`
    /// overwrite the state, and there is no decoder left to say it.
    fn show_failure(&self) {
        let Some(reason) = self.failure.borrow().clone() else {
            return;
        };
        self.signals.playing.set_if_changed(false);
        self.signals
            .state
            .set_if_changed(PlaybackState::Error(reason));
    }

    /// End the current decoder process, if there is one.
    fn stop(&self) {
        self.source.set(self.source.get() + 1);
        self.failure.take();
        let decoder = self.decoder.borrow_mut().take();
        if let Some(decoder) = decoder {
            decoder.process.kill();
        }
        let exiting = self.exiting.borrow_mut().take();
        if let Some(exiting) = exiting {
            exiting.kill();
        }
    }

    #[cfg(test)]
    pub(super) fn process_id(&self) -> Option<u32> {
        self.decoder.borrow().as_ref().map(|d| d.process.id())
    }
}

/// Wait until `process` has sent something, or `left` has passed (a time too
/// long to say: as long as it takes).
fn wait_readable(process: &Process, left: Duration) {
    let socket = process.socket();
    let mut fds = [PollFd::new(&socket, PollFlags::IN)];
    let timeout = Timespec::try_from(left).ok();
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

    /// Starts the new process and returns: it is `Loading` until a poll
    /// reads that the process is ready, and what it says then.
    fn set_source(&self, src: &str) {
        self.stop();
        // The new process starts paused or not as one mpv would.
        let paused = self.paused.get();
        if let Err(e) = open_regular_file(src).and_then(|file| self.start(file, paused)) {
            self.fail(e);
        }
    }

    fn cleanup(&self) {
        self.stop();
        // The sink owns this player's render surface (issue #363).
        self.frame_sink.borrow_mut().take();
        *self.pixels.borrow_mut() = Vec::new();
    }

    fn poll_updates(&self) {
        self.reap();
        self.show_failure();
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
            Err(end) => {
                if let Some(error) = self.end(decoder, end) {
                    self.fail(error);
                }
                // A child that closed its socket has most likely exited.
                self.reap();
            }
        }
    }

    fn polling(&self) -> Polling {
        if self.exiting.borrow().is_some() {
            // Until it is reaped, and how it ended is said.
            return Polling::Needed;
        }
        if self.failure.borrow().is_some()
            && !matches!(
                self.signals.state.try_get(),
                Some(PlaybackState::Error(_)) | None
            )
        {
            // `play()` says it plays: the next poll shows the failure again.
            return Polling::Needed;
        }
        match self.decoder.borrow().as_ref() {
            None => Polling::Done,
            // A child that failed exits: polled until it has, and is reaped.
            Some(d)
                if !d.ready
                    || d.failed
                    || !d.outbox.is_empty()
                    || d.acked < d.sent
                    || d.latest.is_some() =>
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
