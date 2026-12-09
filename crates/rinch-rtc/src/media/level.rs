//! Audio levels and voice activity (#3205): `on_level` on local and remote
//! audio tracks.
//!
//! - The backend measures: desktop in [`LevelTap::feed`] on the audio
//!   threads (a local track's samples as they are queued, a remote track's
//!   after decode), the web with an `AnalyserNode`. Either hands one dBov
//!   value per 50 ms window to [`deliver`] on the main thread.
//! - The voice-activity decision is made here, from those values, so it is
//!   the same on every backend: over the threshold is speech, and speech
//!   lasts until the level has stayed under it for the hang time.
//! - Measuring runs only while a track has a listener: the first `on_level`
//!   turns it on (`backend::meter_level`), and the last listener going
//!   away (its owner unmounted) turns it off.

use super::*;

/// How often a level is reported: one per 50 ms window (20 Hz).
pub const LEVEL_INTERVAL_MS: u32 = 50;

/// The quietest level reported, in dBov: digital silence (RFC 6464's
/// floor).
pub const SILENCE_DBOV: f32 = -127.0;

/// One audio level report.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AudioLevel {
    /// The RMS level of the last 50 ms, in dBov: 0 is a full-scale square
    /// wave, a full-scale sine is about -3, and [`SILENCE_DBOV`] is digital
    /// silence. Measured before the track's volume and pause, so a muted
    /// remote track still reports what it receives.
    pub dbov: f32,
    /// Voice activity: the level crossed [`VadOptions::threshold_dbov`] and
    /// has not stayed under it for [`VadOptions::hang_ms`] since.
    pub speaking: bool,
}

/// The voice-activity detector's settings ([`LocalTrack::set_vad`],
/// [`RemoteTrack::set_vad`]). A level detector with hang time: it tells
/// a talking person from a quiet room, not speech from music or noise.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VadOptions {
    /// Over this level is speech. Default -45 dBov.
    pub threshold_dbov: f32,
    /// How long speech lasts after the level drops under the threshold,
    /// so the gaps between words do not end it. Default 300 ms.
    pub hang_ms: u32,
}

impl Default for VadOptions {
    fn default() -> Self {
        Self {
            threshold_dbov: -45.0,
            hang_ms: 300,
        }
    }
}

/// The track a level belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Target {
    Local(u64),
    Remote { peer: u64, key: u64 },
}

/// The dBov of a mean square (`SILENCE_DBOV` for silence).
pub(crate) fn dbov(mean_square: f64) -> f32 {
    if mean_square <= 0.0 {
        return SILENCE_DBOV;
    }
    ((10.0 * mean_square.log10()) as f32).clamp(SILENCE_DBOV, 0.0)
}

/// A meter on an audio thread: sums squares over 50 ms windows and sends
/// each window's level to the main thread. Off (one atomic load per call)
/// until the main thread turns it on for a target.
#[derive(Default)]
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) struct LevelTap {
    on: AtomicBool,
    state: Mutex<TapState>,
}

#[derive(Default)]
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
struct TapState {
    target: Option<Target>,
    sum: f64,
    frames: usize,
}

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
impl LevelTap {
    /// Measure for `target`, or stop with `None` (a partial window is
    /// dropped).
    pub(crate) fn set(&self, target: Option<Target>) {
        if let Ok(mut s) = self.state.lock() {
            *s = TapState {
                target,
                ..TapState::default()
            };
        }
        self.on.store(target.is_some(), Ordering::Release);
    }

    /// Whether it is measuring (test hook).
    pub(crate) fn is_on(&self) -> bool {
        self.on.load(Ordering::Acquire)
    }

    /// Interleaved samples at `rate`, `channels`: any audio thread.
    pub(crate) fn feed(&self, samples: &[f32], channels: u16, rate: u32) {
        if !self.on.load(Ordering::Acquire) {
            return;
        }
        let ch = usize::from(channels.max(1));
        let window = (rate as usize * LEVEL_INTERVAL_MS as usize / 1000).max(1);
        let mut done = Vec::new();
        let target = {
            let Ok(mut s) = self.state.lock() else { return };
            let Some(target) = s.target else { return };
            for frame in samples.chunks(ch) {
                // The mean over the channels: a mono signal copied to two
                // channels reads the same as mono.
                let sq: f32 = frame.iter().map(|x| x * x).sum();
                s.sum += f64::from(sq) / frame.len() as f64;
                s.frames += 1;
                if s.frames == window {
                    done.push(dbov(s.sum / window as f64));
                    (s.sum, s.frames) = (0.0, 0);
                }
            }
            target
        };
        for level in done {
            rinch_core::dispatch_main_callback(Box::new(move || deliver(target, level)));
        }
    }
}

/// A track's listeners and detector state (main thread).
struct Listening {
    slots: Vec<Slot<AudioLevel>>,
    vad: VadOptions,
    /// Windows left before speech ends; 0 is not speaking.
    hang: u32,
}

impl Listening {
    fn new(vad: VadOptions) -> Self {
        Self {
            slots: Vec::new(),
            vad,
            hang: 0,
        }
    }
}

thread_local! {
    static LEVELS: RefCell<HashMap<Target, Listening>> = RefCell::new(HashMap::new());
}

/// Add a listener for `target`'s level, starting the meter for its first.
pub(crate) fn listen(target: Target, cb: Box<dyn FnMut(AudioLevel)>) {
    let first = LEVELS.with(|l| {
        let mut l = l.borrow_mut();
        let e = l
            .entry(target)
            .or_insert_with(|| Listening::new(VadOptions::default()));
        e.slots.push(Slot::new(cb));
        e.slots.len() == 1
    });
    if first {
        backend::meter_level(target, true);
    }
}

/// Set `target`'s detector (kept for its later listeners too).
pub(crate) fn set_vad(target: Target, vad: VadOptions) {
    LEVELS.with(|l| {
        l.borrow_mut()
            .entry(target)
            .or_insert_with(|| Listening::new(vad))
            .vad = vad;
    });
}

/// The track is gone: drop its listeners (and stop its meter).
pub(crate) fn forget(target: Target) {
    let had = LEVELS
        .try_with(|l| l.borrow_mut().remove(&target))
        .ok()
        .flatten()
        .is_some_and(|e| !e.slots.is_empty());
    if had {
        backend::meter_level(target, false);
    }
}

/// One window's level for `target` (main thread, from the backend).
pub(crate) fn deliver(target: Target, dbov: f32) {
    let taken = LEVELS.with(|l| {
        let mut l = l.borrow_mut();
        let e = l.get_mut(&target)?;
        if e.slots.is_empty() {
            return None;
        }
        if dbov > e.vad.threshold_dbov {
            // This window, then the hang's windows.
            e.hang = e.vad.hang_ms.div_ceil(LEVEL_INTERVAL_MS) + 1;
        } else {
            e.hang = e.hang.saturating_sub(1);
        }
        let level = AudioLevel {
            dbov,
            speaking: e.hang > 0,
        };
        Some((std::mem::take(&mut e.slots), level))
    });
    let Some((slots, level)) = taken else { return };
    let kept: Vec<Slot<AudioLevel>> = slots
        .into_iter()
        .filter_map(|s| registry::run_slot(s, level))
        .collect();
    let left = LEVELS.with(|l| {
        let mut l = l.borrow_mut();
        let Some(e) = l.get_mut(&target) else {
            return 0;
        };
        let added = std::mem::replace(&mut e.slots, kept);
        e.slots.extend(added);
        e.slots.len()
    });
    if left == 0 {
        backend::meter_level(target, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dbov_of_full_scale_and_silence() {
        assert_eq!(dbov(1.0), 0.0);
        assert!((dbov(0.5) - -3.0103).abs() < 1e-3, "a full-scale sine");
        assert_eq!(dbov(0.0), SILENCE_DBOV);
        assert_eq!(dbov(1e-30), SILENCE_DBOV);
    }
}
