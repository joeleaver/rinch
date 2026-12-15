//! The decoder process: the existing untrusted player, driven by the app's
//! messages, with its pictures sent through shared memory.
//!
//! It runs the same `VideoPlayer` and `MpvPlayer` an untrusted player in the
//! app runs, so every layer of an untrusted player holds here unchanged. Its
//! own loop stands in for the app's event loop: it polls the player every
//! few milliseconds while it plays, and otherwise waits for a message.
//!
//! It ends when the app's end of the socket closes, and after it has reported
//! that its player is in `Error`: whatever made the file fail, a heap grown to
//! the cap among them, ends with the process.

use std::collections::VecDeque;
use std::ffi::CString;
use std::fs::File;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};

use super::frames::{SLOTS, Shared};
use super::wire::{
    self, Command, Control, Failure, FrameReady, Init, MAX_MESSAGE, Received, Report, Snapshot,
};
use crate::error::VideoError;
use crate::native::libmpv::loader::loader;
use crate::native::mpv_player::create_from_file;
use crate::{PlaybackState, PlayerOptions, Polling, UntrustedOptions, VideoPlayer};

/// The longest the child goes without a message to the app.
const HEARTBEAT: Duration = Duration::from_millis(500);

/// How often a playing player is polled: as the app's event loop would at
/// 250 frames a second.
const POLL_INTERVAL: Duration = Duration::from_millis(4);

/// Run the decoder on `socket`, then exit.
pub(super) fn serve(socket: OwnedFd) -> ! {
    // Under memory pressure, this process is the one to go.
    if let Err(e) = std::fs::write("/proc/self/oom_score_adj", "1000") {
        eprintln!("rinch-video decoder: cannot raise its OOM score: {e}");
    }
    let code = match run(socket.as_fd()) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("rinch-video decoder: {e}");
            1
        }
    };
    std::process::exit(code)
}

fn run(socket: BorrowedFd<'_>) -> Result<(), String> {
    let mut buffer = vec![0u8; MAX_MESSAGE];
    let (command, fd) = match wire::recv(socket, &mut buffer, true).map_err(|e| e.to_string())? {
        Received::Message(len, fd) => (Command::decode(&buffer[..len])?, fd),
        Received::Closed | Received::Nothing => return Ok(()),
    };
    let (Command::Init(init), Some(fd)) = (command, fd) else {
        return Err("the first message is not Init with a file".into());
    };
    let writer = Arc::new(Mutex::new(FrameWriter::default()));
    let player = match start(&init, File::from(fd), &writer) {
        Ok(player) => player,
        Err(e) => return send(socket, &Report::Failed(failure(e)), None),
    };
    send(socket, &Report::Ready, None)?;
    Session {
        socket,
        buffer,
        player,
        writer,
        ack: 0,
        last: None,
        last_sent: Instant::now(),
    }
    .run()
}

/// The untrusted player of `file`, with what `init` asks.
fn start(
    init: &Init,
    file: File,
    writer: &Arc<Mutex<FrameWriter>>,
) -> Result<VideoPlayer, VideoError> {
    let lib = loader().load_from(&init.library)?;
    let limits = UntrustedOptions::new()
        .max_side(init.max_side)
        .max_pixels(init.max_pixels);
    let options = PlayerOptions::new().paused(init.paused).untrusted(limits);
    let audio_output = match &init.audio_output {
        Some(ao) => Some(CString::new(ao.as_str()).map_err(|e| VideoError::Mpv {
            action: "set the audio output",
            message: e.to_string(),
        })?),
        None => None,
    };
    let mut audio_refused = None;
    let player = create_from_file(lib, file, &options, |core| {
        if let Some(ao) = &audio_output {
            let code = core.set_option(c"ao", ao);
            if code < 0 {
                audio_refused = Some(lib.error_string(code));
            }
        }
    })?;
    if let Some(message) = audio_refused {
        return Err(VideoError::Mpv {
            action: "set the audio output",
            message,
        });
    }
    player.set_volume(init.volume);
    player.set_muted(init.muted);
    let sink = Arc::clone(writer);
    player.set_frame_sink(Arc::new(move |pixels, width, height| {
        sink.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .picture(pixels, width, height);
    }));
    // So that playing it does not ask the app's sink factory for one.
    player.frame_sink_installed.set(true);
    Ok(player)
}

fn failure(e: VideoError) -> Failure {
    match e {
        VideoError::RequiredOption { name, message } => Failure::RequiredOption {
            name: name.into(),
            message,
        },
        e => Failure::Other(e.to_string()),
    }
}

fn send(socket: BorrowedFd<'_>, report: &Report, fd: Option<BorrowedFd<'_>>) -> Result<(), String> {
    // Blocking: the app never blocks on this socket, so a full one only means
    // it is not polling the player now, and will.
    wire::send(socket, &report.encode(), fd, true).map_err(|e| format!("cannot reach the app: {e}"))
}

struct Session<'a> {
    socket: BorrowedFd<'a>,
    buffer: Vec<u8>,
    player: VideoPlayer,
    writer: Arc<Mutex<FrameWriter>>,
    /// The last control carried out.
    ack: u64,
    /// The last snapshot sent.
    last: Option<Snapshot>,
    last_sent: Instant,
}

impl Session<'_> {
    fn run(mut self) -> Result<(), String> {
        loop {
            let wait = if crate::is_video_active() {
                Some(POLL_INTERVAL)
            } else if self.idle() {
                // The app does not poll this player now, so it reads nothing
                // from here: only a command, or the end, wakes it.
                None
            } else {
                Some(HEARTBEAT.saturating_sub(self.last_sent.elapsed()))
            };
            let timeout = wait
                .map(Timespec::try_from)
                .transpose()
                .map_err(|e| e.to_string())?;
            let mut fds = [PollFd::new(&self.socket, PollFlags::IN)];
            match poll(&mut fds, timeout.as_ref()) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(format!("cannot wait for the app: {e}")),
            }

            let mut acted = false;
            loop {
                match wire::recv(self.socket, &mut self.buffer, false) {
                    Ok(Received::Message(len, _)) => {
                        acted |= self.handle(Command::decode(&self.buffer[..len])?)?;
                    }
                    Ok(Received::Nothing) => break,
                    // The app is done with this file, or gone.
                    Ok(Received::Closed) => return Ok(()),
                    Err(e) => return Err(format!("cannot read from the app: {e}")),
                }
            }

            crate::poll_active_players();
            let frames_failed = self.send_frames()?;

            let mut snapshot = self.snapshot();
            if let Some(reason) = frames_failed {
                snapshot.state = PlaybackState::Error(reason);
            }
            let changed = self.last.as_ref() != Some(&snapshot);
            let beat = snapshot.polling != Polling::Done && self.last_sent.elapsed() >= HEARTBEAT;
            if acted || changed || beat {
                send(self.socket, &Report::State(snapshot.clone()), None)?;
                self.last_sent = Instant::now();
            }
            let over = matches!(snapshot.state, PlaybackState::Error(_));
            self.last = Some(snapshot);
            if over {
                return Ok(());
            }
        }
    }

    /// Whether the app has stopped polling this player: the last snapshot it
    /// was sent said none is needed.
    fn idle(&self) -> bool {
        self.last
            .as_ref()
            .is_some_and(|s| s.polling == Polling::Done)
    }

    /// Carry out `command`. True for a control, which the app is told of.
    fn handle(&mut self, command: Command) -> Result<bool, String> {
        match command {
            Command::Init(_) => Err("a second Init".into()),
            Command::FrameDone { generation, slot } => {
                self.lock_writer().returned(generation, usize::from(slot));
                Ok(false)
            }
            Command::Control { seq, control } => {
                match control {
                    Control::Play => self.player.play(),
                    Control::Pause => self.player.pause(),
                    Control::Seek(seconds) => self.player.seek(seconds),
                    Control::Volume(volume) => self.player.set_volume(volume),
                    Control::Muted(muted) => self.player.set_muted(muted),
                }
                self.ack = seq;
                Ok(true)
            }
        }
    }

    fn lock_writer(&self) -> std::sync::MutexGuard<'_, FrameWriter> {
        self.writer.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Send what the frame sink queued. A buffer that could not be made is
    /// the reason the player fails.
    fn send_frames(&mut self) -> Result<Option<String>, String> {
        let (outbox, failed) = {
            let mut writer = self.lock_writer();
            (std::mem::take(&mut writer.outbox), writer.failed.take())
        };
        for (report, fd) in outbox {
            send(self.socket, &report, fd.as_ref().map(|fd| fd.as_fd()))?;
        }
        Ok(failed)
    }

    fn snapshot(&self) -> Snapshot {
        let p = &self.player;
        Snapshot {
            ack: self.ack,
            playing: p.playing.get(),
            position: p.position.get(),
            duration: p.duration.get(),
            volume: p.volume.get(),
            muted: p.muted.get(),
            buffered: p.buffered.get(),
            state: p.state.get(),
            seeking: p.seeking.get(),
            polling: p.inner.borrow().polling(),
        }
    }
}

/// The frame sink's side: pictures into the shared buffer, and the messages
/// that say so, for the loop to send.
#[derive(Default)]
struct FrameWriter {
    shared: Option<Shared>,
    generation: u32,
    /// Slots the app has not given back.
    busy: [bool; SLOTS],
    /// The newest picture that found no free slot, and its size.
    pending: Vec<u8>,
    pending_size: Option<(u32, u32)>,
    outbox: VecDeque<(Report, Option<OwnedFd>)>,
    failed: Option<String>,
}

impl FrameWriter {
    fn picture(&mut self, pixels: &[u8], width: u32, height: u32) {
        if self
            .shared
            .as_ref()
            .is_none_or(|shared| shared.slot_bytes() < pixels.len())
            && !self.new_buffer(pixels.len())
        {
            return;
        }
        match self.busy.iter().position(|busy| !busy) {
            Some(slot) => self.put(slot, pixels, width, height),
            None => {
                self.pending.clear();
                self.pending.extend_from_slice(pixels);
                self.pending_size = Some((width, height));
            }
        }
    }

    /// A buffer for pictures of `bytes`, sent to the app before any picture
    /// in it.
    fn new_buffer(&mut self, bytes: usize) -> bool {
        let made = Shared::create(bytes).and_then(|shared| {
            let fd = shared.fd().as_fd().try_clone_to_owned()?;
            Ok((shared, fd))
        });
        let (shared, fd) = match made {
            Ok(made) => made,
            Err(e) => {
                self.failed = Some(format!("cannot make a buffer for its pictures: {e}"));
                return false;
            }
        };
        self.generation = self.generation.wrapping_add(1);
        self.busy = [false; SLOTS];
        self.pending_size = None;
        self.outbox.push_back((
            Report::Buffer {
                generation: self.generation,
                slot_bytes: bytes as u64,
            },
            Some(fd),
        ));
        self.shared = Some(shared);
        true
    }

    fn put(&mut self, slot: usize, pixels: &[u8], width: u32, height: u32) {
        let Some(shared) = &self.shared else { return };
        shared.write(slot, pixels);
        self.busy[slot] = true;
        self.outbox.push_back((
            Report::Frame(FrameReady {
                generation: self.generation,
                slot: slot as u8,
                width,
                height,
            }),
            None,
        ));
    }

    /// The app has copied `slot` out.
    fn returned(&mut self, generation: u32, slot: usize) {
        if generation != self.generation || slot >= SLOTS {
            return;
        }
        self.busy[slot] = false;
        if let Some((width, height)) = self.pending_size.take() {
            let pending = std::mem::take(&mut self.pending);
            self.put(slot, &pending, width, height);
            self.pending = pending;
        }
    }
}
