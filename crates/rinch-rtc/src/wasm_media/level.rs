//! Audio levels on the web (#3205): an `AnalyserNode` on the track, read
//! every 50 ms, its RMS handed to `media::level::deliver` (which decides
//! voice activity the same way the desktop does).
//!
//! - One metering `AudioContext` serves every meter. It is never connected
//!   to the speakers: an analyser runs without an output.
//! - A remote track is metered from its `MediaStreamTrack`, which also
//!   plays through its hidden `<audio>` (Chrome sends a remote WebRTC track
//!   into Web Audio only while a media element plays it). The element's
//!   volume and pause come after, so the level is what arrives.
//! - A context made outside a user gesture can start suspended and read
//!   silence; it is asked to run, and the page's next gesture resumes it.

use super::*;
use crate::media::level;
use crate::media::{LEVEL_INTERVAL_MS, Target};
use web_sys::{AnalyserNode, MediaStreamAudioSourceNode};

/// Samples read per window: about 43 ms at 48 kHz (a power of two, as
/// `fftSize` must be).
const FFT: u32 = 2048;

struct Meter {
    source: MediaStreamAudioSourceNode,
    timer: i32,
    _tick: Closure<dyn FnMut()>,
}

impl Drop for Meter {
    fn drop(&mut self) {
        if let Some(w) = window() {
            w.clear_interval_with_handle(self.timer);
        }
        let _ = self.source.disconnect();
    }
}

thread_local! {
    static CTX: RefCell<Option<AudioContext>> = const { RefCell::new(None) };
    static GESTURE: RefCell<Option<JsCallback>> = const { RefCell::new(None) };
    static METERS: RefCell<HashMap<Target, Meter>> = RefCell::new(HashMap::new());
}

/// The shared metering context, made on first use and asked to run.
fn context() -> Option<AudioContext> {
    let ctx = CTX.with(|c| {
        let mut c = c.borrow_mut();
        if c.is_none() {
            *c = AudioContext::new().ok();
        }
        c.clone()
    })?;
    quiet(ctx.resume());
    if ctx.state() != web_sys::AudioContextState::Running {
        GESTURE.with(|g| {
            let mut g = g.borrow_mut();
            if g.is_some() {
                return;
            }
            let c = ctx.clone();
            let cb = Closure::<dyn FnMut(JsValue)>::new(move |_e: JsValue| quiet(c.resume()));
            if let Some(win) = window() {
                for ev in GESTURES {
                    let _ = win.add_event_listener_with_callback(ev, cb.as_ref().unchecked_ref());
                }
            }
            *g = Some(cb);
        });
    }
    Some(ctx)
}

fn track(target: Target) -> Option<MediaStreamTrack> {
    match target {
        Target::Local(key) => local_track(key),
        Target::Remote { peer, key } => {
            with_peer(peer, |p| p.remotes.get(&key).map(|r| r.track.clone())).flatten()
        }
    }
}

/// Start (or stop) measuring a track's level for `media::level`.
pub(crate) fn meter_level(target: Target, on: bool) {
    // Dropped outside the borrow: dropping a meter calls into the browser.
    let old = METERS.with(|m| m.borrow_mut().remove(&target));
    drop(old);
    if !on {
        return;
    }
    let Some(meter) = start(target) else {
        tracing::warn!("rinch-rtc: no level meter for {target:?}");
        return;
    };
    METERS.with(|m| m.borrow_mut().insert(target, meter));
}

fn start(target: Target) -> Option<Meter> {
    let track = track(target)?;
    let ctx = context()?;
    let stream = MediaStream::new_with_tracks(&Array::of1(&track)).ok()?;
    let source = ctx.create_media_stream_source(&stream).ok()?;
    let analyser: AnalyserNode = ctx.create_analyser().ok()?;
    analyser.set_fft_size(FFT);
    source.connect_with_audio_node(&analyser).ok()?;
    let mut buf = vec![0f32; FFT as usize];
    let tick = Closure::<dyn FnMut()>::new(move || {
        analyser.get_float_time_domain_data(&mut buf);
        let sum: f64 = buf.iter().map(|&x| f64::from(x) * f64::from(x)).sum();
        level::deliver(target, level::dbov(sum / buf.len() as f64));
    });
    let timer = window()?
        .set_interval_with_callback_and_timeout_and_arguments_0(
            tick.as_ref().unchecked_ref(),
            LEVEL_INTERVAL_MS as i32,
        )
        .ok()?;
    Some(Meter {
        source,
        timer,
        _tick: tick,
    })
}
