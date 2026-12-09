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
        rinch_core::dispatch_main_callback(Box::new(move || super::output::open_output(peer)));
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
    // What is played is the echo cancellers' far end.
    super::apm::played(out);
}

pub(crate) fn mixer_remove(peer: u64, key: u64) {
    with_mixer(|m| m.tracks.remove(&(peer, key)));
}

pub(super) fn mixer_remove_peer(peer: u64) {
    with_mixer(|m| m.tracks.retain(|(p, _), _| *p != peer));
}
