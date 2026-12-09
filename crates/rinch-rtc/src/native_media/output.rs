//! The process's one remote-audio output, and the device it plays on
//! (#3206).
//!
//! - It opens on the main thread when the first remote audio reaches the
//!   mixer (`mixer_push`), on the device the app chose, or the default.
//! - `set_audio_output` moves it during a call: the new stream opens before
//!   the old one closes, and the tracks' buffers are the mixer's, so no
//!   track is dropped or restarted.
//! - Every stream pulls from the mixer only while it is the current one:
//!   its fill closure carries a generation, and a stream whose generation
//!   is past fills silence. Two streams pulling at once would each take
//!   half the samples.
//! - The chosen device going away (the stream's lost signal, or the
//!   watcher no longer listing it) moves playback to the default and fires
//!   `on_audio_output_lost`. The default going away reopens the default
//!   (the system's new one).

use super::host::{DeviceClass, OpenError, Opened, host};
use super::*;

use std::sync::atomic::AtomicU64;

/// The current stream's generation; a stream filling with another plays
/// silence.
static GEN: AtomicU64 = AtomicU64::new(0);

struct Current {
    /// The device it was opened on (`None`: the default).
    device: Option<String>,
    generation: u64,
    _opened: Opened,
}

#[derive(Default)]
struct OutState {
    /// The app's choice (`None`: the default).
    chosen: Option<String>,
    current: Option<Current>,
    /// The peer whose audio opened it: errors are reported to it.
    peer: u64,
}

thread_local! {
    // Main thread: the stream inside (a cpal stream) is not Send.
    static OUT: RefCell<OutState> = RefCell::new(OutState::default());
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
        rinch_core::dispatch_main_callback(Box::new(move || stream_lost(generation)));
    });
    let opened = host().open_output(device, fill, lost)?;
    // Channels first: the rate is what releases the callback.
    channels.store(u32::from(opened.channels), Ordering::Release);
    rate.store(opened.rate, Ordering::Release);
    Ok(opened)
}

/// Open the output for the first remote audio (main thread, from
/// `mixer_push`).
pub(super) fn open_output(peer: u64) {
    let open = OUT.with(|o| {
        let mut o = o.borrow_mut();
        o.peer = peer;
        o.current.is_none()
    });
    if open {
        start();
    }
}

/// (Re)open on the chosen device, falling back to the default if it is
/// gone. Main thread.
fn start() {
    let generation = GEN.fetch_add(1, Ordering::AcqRel) + 1;
    let chosen = OUT.with(|o| o.borrow().chosen.clone());
    let mut result = open_on(chosen.as_deref(), generation).map(|o| (chosen.clone(), o));
    // Told only once the fallback plays (end of this function): a handler
    // that chooses another output then moves a stream that is open.
    let mut lost = None;
    if let (Err(OpenError::NotFound(_)), Some(id)) = (&result, &chosen) {
        lost = Some(id.clone());
        OUT.with(|o| o.borrow_mut().chosen = None);
        result = open_on(None, generation).map(|o| (None, o));
    }
    match result {
        Ok((device, opened)) => {
            let old = OUT.with(|o| {
                o.borrow_mut().current.replace(Current {
                    device,
                    generation,
                    _opened: opened,
                })
            });
            // Closed after the new stream is current (outside the borrow:
            // closing a cpal stream joins its thread).
            drop(old);
        }
        Err(e) => {
            let (old, peer) = OUT.with(|o| {
                let mut o = o.borrow_mut();
                (o.current.take(), o.peer)
            });
            drop(old);
            with_mixer(|m| {
                if matches!(m.output, Output::Device) {
                    m.output = Output::Failed;
                }
            });
            crate::registry::dispatch(
                peer,
                crate::registry::Event::Error(RtcError::Media(format!(
                    "remote audio cannot play: no audio output ({e})"
                ))),
            );
        }
    }
    if let Some(id) = lost {
        crate::media::output_lost(id);
    }
}

/// `media::set_audio_output` on desktop.
pub(crate) fn set_audio_output(
    device: Option<String>,
) -> impl std::future::Future<Output = Result<(), MediaError>> + 'static {
    std::future::ready(switch(device))
}

fn switch(device: Option<String>) -> Result<(), MediaError> {
    if let Some(id) = &device
        && !host()
            .devices(DeviceClass::AudioOutput)
            .iter()
            .any(|d| &d.id == id)
    {
        return Err(MediaError::DeviceNotFound(id.clone()));
    }
    let (previous, playing) = OUT.with(|o| {
        let mut o = o.borrow_mut();
        let previous = std::mem::replace(&mut o.chosen, device.clone());
        let playing = o.current.as_ref().map(|c| (c.device.clone(), c.generation));
        (previous, playing)
    });
    let Some((on, old_gen)) = playing else {
        // Nothing open: the choice is used when remote audio arrives. A
        // failed output may work on the new device: let the next remote
        // audio try again.
        with_mixer(|m| {
            if matches!(m.output, Output::Failed) {
                m.output = Output::None;
            }
        });
        return Ok(());
    };
    if on == device {
        return Ok(());
    }
    let generation = GEN.fetch_add(1, Ordering::AcqRel) + 1;
    match open_on(device.as_deref(), generation) {
        Ok(opened) => {
            let old = OUT.with(|o| {
                o.borrow_mut().current.replace(Current {
                    device,
                    generation,
                    _opened: opened,
                })
            });
            drop(old);
            Ok(())
        }
        Err(e) => {
            // The old stream plays on, as current again.
            let _ = GEN.compare_exchange(generation, old_gen, Ordering::AcqRel, Ordering::Acquire);
            OUT.with(|o| o.borrow_mut().chosen = previous);
            Err(match e {
                OpenError::NotFound(m) => MediaError::DeviceNotFound(m),
                OpenError::Other(m) => MediaError::Backend(m),
            })
        }
    }
}

/// `media::audio_output`.
pub(crate) fn audio_output() -> Option<String> {
    OUT.with(|o| o.borrow().chosen.clone())
}

/// The stream of generation `generation` lost its device (main thread).
fn stream_lost(generation: u64) {
    let current = OUT.with(|o| {
        let o = o.borrow();
        o.current
            .as_ref()
            .filter(|c| c.generation == generation)
            .map(|c| c.device.clone())
    });
    // A stream already replaced: nothing is playing on it.
    let Some(device) = current else { return };
    lose(device);
}

/// The stream on `device` is gone: move to the default, and say so if the
/// app had chosen it.
fn lose(device: Option<String>) {
    let old = OUT.with(|o| o.borrow_mut().current.take());
    drop(old);
    let lost = device.filter(|id| {
        OUT.with(|o| {
            let mut o = o.borrow_mut();
            let chosen = o.chosen.as_ref() == Some(id);
            if chosen {
                o.chosen = None;
            }
            chosen
        })
    });
    // The default plays before the app hears of it.
    start();
    if let Some(id) = lost {
        crate::media::output_lost(id);
    }
}

/// The watcher saw the output list change (main thread): a chosen device
/// that is gone is lost, and an output that failed may open now.
pub(super) fn outputs_changed(outputs: &[crate::media::DeviceInfo]) {
    // The snapshot is the watcher thread's, and may be older than a choice
    // made since: a device it lacks is looked for again before it is lost.
    let listed = |id: &String| {
        outputs.iter().any(|d| &d.id == id)
            || host()
                .devices(DeviceClass::AudioOutput)
                .iter()
                .any(|d| &d.id == id)
    };
    let (chosen, playing_on) = OUT.with(|o| {
        let o = o.borrow();
        (
            o.chosen.clone(),
            o.current.as_ref().map(|c| c.device.clone()),
        )
    });
    match (chosen, playing_on) {
        // Playing on a device that is gone (its stream has not said so).
        (_, Some(Some(id))) if !listed(&id) => lose(Some(id)),
        // Chosen, not open yet, and gone.
        (Some(id), None) if !listed(&id) => {
            OUT.with(|o| o.borrow_mut().chosen = None);
            crate::media::output_lost(id);
        }
        _ => {}
    }
    with_mixer(|m| {
        if matches!(m.output, Output::Failed) {
            m.output = Output::None;
        }
    });
}

/// Test hook: whatever stream still pulls stops (a test thread's output
/// dies with the thread, possibly after the next test began).
pub(super) fn retire_streams() {
    GEN.fetch_add(1, Ordering::AcqRel);
}

/// Test hook: the device the stream is open on (`Some(None)`: the
/// default), or `None` with no stream.
pub(super) fn playing_on() -> Option<Option<String>> {
    OUT.with(|o| o.borrow().current.as_ref().map(|c| c.device.clone()))
}
