//! The process's one remote-audio output, and the device it plays on
//! (#3206).
//!
//! - It has a thread of its own, `rinch-rtc-output`, started when first needed
//!   and kept for the life of the process. A cpal stream is not `Send`, and the
//!   app's threads come and go: a stream one of them held would end with it,
//!   under the calls of the others (#3903).
//! - It opens when the first remote audio reaches the mixer (`mixer_push`), on
//!   the device the app chose, or the default.
//! - `set_audio_output` moves it during a call: the new stream opens before
//!   the old one closes, and the tracks' buffers are the mixer's, so no
//!   track is dropped or restarted. The caller waits for the open.
//! - Every stream pulls from the mixer only while it is the current one:
//!   its fill closure carries a generation, and a stream whose generation
//!   is past fills silence. Two streams pulling at once would each take
//!   half the samples.
//! - The chosen device going away (the stream's lost signal, or the
//!   watcher no longer listing it) moves playback to the default and fires
//!   `on_audio_output_lost`. The default going away reopens the default
//!   (the system's new one).
//!
//! The thread waits for no other thread but the device's, so anyone may wait
//! for it.

use super::host::{DeviceClass, OpenError, Opened, host};
use super::*;

use std::sync::atomic::AtomicU64;
use std::sync::mpsc::{Receiver, SendError, Sender, channel};
use std::sync::{MutexGuard, PoisonError};

/// The current stream's generation; a stream filling with another plays
/// silence.
static GEN: AtomicU64 = AtomicU64::new(0);

/// What any thread may read; the output thread writes it.
struct State {
    /// The app's choice (`None`: the default).
    chosen: Option<String>,
    /// The device the open stream was opened on (`Some(None)`: the default).
    playing: Option<Option<String>>,
}

static STATE: Mutex<State> = Mutex::new(State {
    chosen: None,
    playing: None,
});

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the output thread is asked. Each `Sender` is answered once it is done.
enum Cmd {
    /// Remote audio of this peer has arrived, and no output is open.
    Open { peer: u64 },
    Switch {
        device: Option<String>,
        done: Sender<Result<(), MediaError>>,
    },
    /// The stream of this generation lost its device.
    Lost(u64),
    /// The outputs there are now, from the watcher.
    Listed {
        outputs: Vec<DeviceInfo>,
        done: Sender<()>,
    },
    /// Close the stream.
    Close { done: Sender<()> },
}

/// The output thread's queue, once it has been started.
static THREAD: Mutex<Option<Sender<Cmd>>> = Mutex::new(None);

/// Send `cmd` to the output thread, starting it if need be.
fn send(mut cmd: Cmd) -> std::io::Result<()> {
    let mut thread = THREAD.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(tx) = thread.as_ref() {
        match tx.send(cmd) {
            Ok(()) => return Ok(()),
            // It panicked (in a device's driver, say): start another.
            Err(SendError(back)) => cmd = back,
        }
    }
    let (tx, rx) = channel();
    std::thread::Builder::new()
        .name("rinch-rtc-output".into())
        .spawn(move || run(rx))?;
    let _ = tx.send(cmd);
    *thread = Some(tx);
    Ok(())
}

fn run(rx: Receiver<Cmd>) {
    state().playing = None;
    let mut out = OutputThread::default();
    while let Ok(cmd) = rx.recv() {
        match cmd {
            Cmd::Open { peer } => {
                out.peer = peer;
                if out.current.is_none() {
                    out.start();
                }
            }
            Cmd::Switch { device, done } => {
                let _ = done.send(out.switch(device));
            }
            Cmd::Lost(generation) => {
                // One already replaced: nothing is playing on it.
                if out.current.as_ref().map(|c| c.generation) == Some(generation) {
                    out.lose();
                }
            }
            Cmd::Listed { outputs, done } => {
                out.listed(&outputs);
                let _ = done.send(());
            }
            Cmd::Close { done } => {
                out.set_current(None);
                let _ = done.send(());
            }
        }
    }
}

/// The fill closure for generation `generation`: the mixer's 48 kHz stereo,
/// resampled and laid out for the device.
fn make_fill(generation: u64, rate: Arc<AtomicU32>, channels: Arc<AtomicU32>) -> host::Fill {
    let mut resampler: Option<Resampler> = None;
    let mut mixed: Vec<f32> = Vec::new();
    let mut converted: Vec<f32> = Vec::new();
    Box::new(move |out: &mut [f32]| {
        // 0 until the device's real rate is known: the first callback can
        // come before the open returns, and must not build a resampler for
        // a guessed rate.
        let dev_rate = rate.load(Ordering::Acquire);
        if dev_rate == 0 || GEN.load(Ordering::Acquire) != generation {
            out.fill(0.0);
            return;
        }
        let dev_ch = channels.load(Ordering::Acquire).max(1) as usize;
        let frames = out.len() / dev_ch;
        let rs = resampler.get_or_insert_with(|| Resampler::new(48_000, dev_rate, 2));
        // Pull enough 48 kHz stereo for `frames` device frames.
        while converted.len() < frames * 2 {
            let want =
                ((frames * 2 - converted.len()) / 2 * 48_000 / dev_rate as usize + 2).max(32);
            mixed.clear();
            mix(want, &mut mixed);
            rs.process(&mixed, &mut converted);
        }
        for f in 0..frames {
            let (l, r) = (converted[f * 2], converted[f * 2 + 1]);
            for c in 0..dev_ch {
                out[f * dev_ch + c] = match (dev_ch, c) {
                    (1, _) => (l + r) * 0.5,
                    (_, 0) => l,
                    (_, 1) => r,
                    _ => 0.0,
                };
            }
        }
        converted.drain(..frames * 2);
    })
}

/// Open `device` as generation `generation`. Does not touch `GEN`.
fn open_on(device: Option<&str>, generation: u64) -> Result<Opened, OpenError> {
    let rate = Arc::new(AtomicU32::new(0));
    let channels = Arc::new(AtomicU32::new(2));
    let fill = make_fill(generation, rate.clone(), channels.clone());
    let lost = Box::new(move || {
        let _ = send(Cmd::Lost(generation));
    });
    let opened = host().open_output(device, fill, lost)?;
    // Channels first: the rate is what releases the callback.
    channels.store(u32::from(opened.channels), Ordering::Release);
    rate.store(opened.rate, Ordering::Release);
    Ok(opened)
}

struct Current {
    /// The device it was opened on (`None`: the default).
    device: Option<String>,
    generation: u64,
    _opened: Opened,
}

/// The output thread's own: the open stream.
#[derive(Default)]
struct OutputThread {
    current: Option<Current>,
    /// The peer whose audio opened it: errors are reported to it.
    peer: u64,
}

impl OutputThread {
    /// Play on `new` from now on, and close the stream before it.
    fn set_current(&mut self, new: Option<Current>) {
        state().playing = new.as_ref().map(|c| c.device.clone());
        let old = std::mem::replace(&mut self.current, new);
        // Outside the lock: closing a cpal stream joins its thread.
        drop(old);
    }

    /// (Re)open on the chosen device, falling back to the default if it is
    /// gone.
    fn start(&mut self) {
        let generation = GEN.fetch_add(1, Ordering::AcqRel) + 1;
        let chosen = state().chosen.clone();
        let mut result = open_on(chosen.as_deref(), generation).map(|o| (chosen.clone(), o));
        // Told only once the fallback plays (end of this function): a handler
        // that chooses another output then moves a stream that is open.
        let mut lost = None;
        if let (Err(OpenError::NotFound(_)), Some(id)) = (&result, &chosen) {
            lost = Some(id.clone());
            state().chosen = None;
            result = open_on(None, generation).map(|o| (None, o));
        }
        match result {
            Ok((device, opened)) => self.set_current(Some(Current {
                device,
                generation,
                _opened: opened,
            })),
            Err(e) => {
                self.set_current(None);
                failed(self.peer, &e);
            }
        }
        if let Some(id) = lost {
            media::tell_output_lost(id);
        }
    }

    /// `media::set_audio_output`.
    fn switch(&mut self, device: Option<String>) -> Result<(), MediaError> {
        if let Some(id) = &device
            && !is_output(id)
        {
            return Err(MediaError::DeviceNotFound(id.clone()));
        }
        let previous = std::mem::replace(&mut state().chosen, device.clone());
        let Some(playing) = &self.current else {
            // Nothing open: the choice is used when remote audio arrives. A
            // failed output may work on the new device: let the next remote
            // audio try again.
            retry_failed();
            return Ok(());
        };
        if playing.device == device {
            return Ok(());
        }
        let old_gen = playing.generation;
        let generation = GEN.fetch_add(1, Ordering::AcqRel) + 1;
        match open_on(device.as_deref(), generation) {
            Ok(opened) => {
                self.set_current(Some(Current {
                    device,
                    generation,
                    _opened: opened,
                }));
                Ok(())
            }
            Err(e) => {
                // The old stream plays on, as current again.
                GEN.store(old_gen, Ordering::Release);
                state().chosen = previous;
                Err(match e {
                    OpenError::NotFound(m) => MediaError::DeviceNotFound(m),
                    OpenError::Other(m) => MediaError::Backend(m),
                })
            }
        }
    }

    /// The current stream's device is gone: move to the default, and say so if
    /// the app had chosen it.
    fn lose(&mut self) {
        let device = self.current.as_ref().and_then(|c| c.device.clone());
        self.set_current(None);
        let lost = device.filter(|id| state().chosen.take_if(|c| c == id).is_some());
        // The default plays before the app hears of it.
        self.start();
        if let Some(id) = lost {
            media::tell_output_lost(id);
        }
    }

    /// The output list changed: a chosen device that is gone is lost, and an
    /// output that failed may open now.
    fn listed(&mut self, outputs: &[DeviceInfo]) {
        // The list is the watcher's, and may be older than a choice made
        // since: a device it lacks is looked for again before it is lost.
        let gone = |id: &String| !outputs.iter().any(|d| &d.id == id) && !is_output(id);
        let playing = self.current.as_ref().map(|c| c.device.clone());
        let chosen = state().chosen.clone();
        match (chosen, playing) {
            // Playing on a device that is gone (its stream has not said so).
            (_, Some(Some(id))) if gone(&id) => self.lose(),
            // Chosen, not open yet, and gone.
            (Some(id), None) if gone(&id) => {
                state().chosen = None;
                media::tell_output_lost(id);
            }
            _ => {}
        }
        retry_failed();
    }
}

fn is_output(id: &str) -> bool {
    host()
        .devices(DeviceClass::AudioOutput)
        .iter()
        .any(|d| d.id == id)
}

/// Let the next remote audio try an output that failed again.
fn retry_failed() {
    with_mixer(|m| {
        if matches!(m.output, Output::Failed) {
            m.output = Output::None;
        }
    });
}

/// No output opened for `peer`'s audio.
fn failed(peer: u64, e: &dyn std::fmt::Display) {
    with_mixer(|m| {
        if matches!(m.output, Output::Device) {
            m.output = Output::Failed;
        }
    });
    crate::native::emit(
        peer,
        crate::registry::Event::Error(RtcError::Media(format!(
            "remote audio cannot play: no audio output ({e})"
        ))),
    );
}

/// Open the output for the first remote audio (from `mixer_push`). Waits for
/// nothing.
pub(super) fn open_output(peer: u64) {
    if let Err(e) = send(Cmd::Open { peer }) {
        failed(peer, &e);
    }
}

/// `media::set_audio_output` on desktop. Any thread.
pub(crate) fn set_audio_output(
    device: Option<String>,
) -> impl std::future::Future<Output = Result<(), MediaError>> + 'static {
    let (done, answer) = channel();
    let result = send(Cmd::Switch { device, done })
        .map_err(|e| MediaError::Backend(format!("audio output thread: {e}")))
        .and_then(|()| {
            answer.recv().unwrap_or_else(|_| {
                Err(MediaError::Backend("the audio output thread ended".into()))
            })
        });
    std::future::ready(result)
}

/// `media::audio_output`. Any thread.
pub(crate) fn audio_output() -> Option<String> {
    state().chosen.clone()
}

/// The watcher saw the output list change. Returns once a chosen device that
/// is gone has been given up and its listeners' callbacks are queued.
pub(super) fn outputs_changed(outputs: &[DeviceInfo]) {
    let in_use = {
        let s = state();
        s.chosen.is_some() || s.playing.is_some()
    };
    if !in_use {
        return retry_failed();
    }
    let (done, answer) = channel();
    let outputs = outputs.to_vec();
    if send(Cmd::Listed { outputs, done }).is_ok() {
        let _ = answer.recv();
    }
}

/// Close the open stream, if any, waiting at most `wait`.
fn close(wait: Duration) {
    let (done, answer) = channel();
    let asked = THREAD
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .is_some_and(|tx| tx.send(Cmd::Close { done }).is_ok());
    if asked {
        let _ = answer.recv_timeout(wait);
    }
}

/// The process is exiting: close the device, so its thread is not still
/// playing while the sound libraries take themselves down.
pub(crate) fn close_output_at_exit() {
    close(Duration::from_millis(200));
}

/// Test hook: no stream, and the default chosen.
pub(super) fn reset() {
    GEN.fetch_add(1, Ordering::AcqRel);
    close(Duration::from_secs(5));
    state().chosen = None;
}

/// Test hook: the device the stream is open on (`Some(None)`: the
/// default), or `None` with no stream.
pub(super) fn playing_on() -> Option<Option<String>> {
    state().playing.clone()
}
