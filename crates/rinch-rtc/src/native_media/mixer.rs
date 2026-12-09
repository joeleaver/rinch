//! The remote-audio mixer and the process's one audio output.

use super::*;

/// Remote audio, per track: 48 kHz stereo, buffered.
pub(super) struct MixTrack {
    sink: Arc<RemoteSink>,
    pub(super) buf: VecDeque<f32>,
    /// Started: 60 ms were buffered. An underrun un-primes it.
    primed: bool,
}

/// 60 ms of 48 kHz stereo before a track starts playing.
const PRIME: usize = 48 * 60 * 2;
/// At most 300 ms buffered; older samples go.
const MAX_BUF: usize = 48 * 300 * 2;
/// Past this much buffered (160 ms), the buffer is cut back to
/// `DRIFT_TARGET` (80 ms).
const DRIFT_HIGH: usize = 48 * 160 * 2;
const DRIFT_TARGET: usize = 48 * 80 * 2;

pub(super) enum Output {
    /// Nothing opened yet.
    None,
    /// A device, opened on the main thread.
    Device,
    /// The device could not be opened: decode on, play nothing.
    Failed,
    /// Test hook: mixed audio is collected by `testing::capture_audio_output`.
    Capture,
}

pub(super) struct Mixer {
    pub(super) tracks: HashMap<(u64, u64), MixTrack>,
    pub(super) output: Output,
}

static MIXER: Mutex<Option<Mixer>> = Mutex::new(None);

pub(super) fn with_mixer<R>(f: impl FnOnce(&mut Mixer) -> R) -> R {
    let mut m = MIXER.lock().unwrap_or_else(|e| e.into_inner());
    f(m.get_or_insert_with(|| Mixer {
        tracks: HashMap::new(),
        output: Output::None,
    }))
}

thread_local! {
    /// The process's audio output (main thread: a cpal stream is not Send).
    static OUTPUT: RefCell<Option<rinch_av::audio::AudioOutputStream>> = const { RefCell::new(None) };
}

/// Decoded remote audio (48 kHz stereo) for track (peer, key).
pub(crate) fn mixer_push(peer: u64, key: u64, sink: &Arc<RemoteSink>, pcm: &[f32]) {
    let open = with_mixer(|m| {
        let t = m.tracks.entry((peer, key)).or_insert_with(|| MixTrack {
            sink: sink.clone(),
            buf: VecDeque::new(),
            primed: false,
        });
        t.buf.extend(pcm.iter().copied());
        // The far side's clock runs a little fast against ours: let the
        // buffer drift no further than 160 ms before cutting it back to
        // 80 ms (one cut, not a stream of them), so latency stays bounded.
        if t.buf.len() > DRIFT_HIGH {
            let cut = t.buf.len() - DRIFT_TARGET;
            t.buf.drain(..cut);
        }
        while t.buf.len() > MAX_BUF {
            t.buf.pop_front();
        }
        if matches!(m.output, Output::None) {
            m.output = Output::Device;
            true
        } else {
            false
        }
    });
    if open {
        // Open the device on the main thread; failure (no device, as on a
        // CI runner) is said once and leaves decoding running.
        rinch_core::dispatch_main_callback(Box::new(move || open_output(peer)));
    }
}

fn open_output(peer: u64) {
    if OUTPUT.with(|o| o.borrow().is_some()) {
        return;
    }
    // 0 until the device's real rate is known: the first callback can come
    // before `open_audio_output` returns, and must not build a resampler
    // for a guessed rate.
    let rate = Arc::new(AtomicU32::new(0));
    let channels = Arc::new(AtomicU32::new(2));
    let (r2, c2) = (rate.clone(), channels.clone());
    let mut resampler: Option<Resampler> = None;
    let mut mixed: Vec<f32> = Vec::new();
    let mut converted: Vec<f32> = Vec::new();
    let fill = move |out: &mut [f32]| {
        let dev_rate = r2.load(Ordering::Acquire);
        if dev_rate == 0 {
            out.fill(0.0);
            return;
        }
        let dev_ch = c2.load(Ordering::Acquire).max(1) as usize;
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
    };
    match rinch_av::audio::open_audio_output(rinch_av::audio::AudioOutputConfig::default(), fill) {
        Ok(stream) => {
            // Channels first: the rate is what releases the callback.
            channels.store(u32::from(stream.config().channels), Ordering::Release);
            rate.store(stream.config().sample_rate, Ordering::Release);
            OUTPUT.with(|o| *o.borrow_mut() = Some(stream));
        }
        Err(e) => {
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
}

/// Mix `frames` frames of 48 kHz stereo from every primed track into `out`.
pub(super) fn mix(frames: usize, out: &mut Vec<f32>) {
    out.resize(frames * 2, 0.0);
    out.iter_mut().for_each(|s| *s = 0.0);
    with_mixer(|m| {
        for t in m.tracks.values_mut() {
            if !t.primed {
                if t.buf.len() >= PRIME {
                    t.primed = true;
                } else {
                    continue;
                }
            }
            let v = t.sink.volume();
            let n = (frames * 2).min(t.buf.len());
            for (i, s) in t.buf.drain(..n).enumerate() {
                out[i] += s * v;
            }
            if n < frames * 2 {
                t.primed = false;
            }
        }
    });
    for s in out.iter_mut() {
        *s = s.clamp(-1.0, 1.0);
    }
}

pub(crate) fn mixer_remove(peer: u64, key: u64) {
    with_mixer(|m| m.tracks.remove(&(peer, key)));
}

pub(super) fn mixer_remove_peer(peer: u64) {
    with_mixer(|m| m.tracks.retain(|(p, _), _| *p != peer));
}
