//! Audio levels and voice activity (#3205): `on_level` on local and remote
//! audio tracks.
//!
//! - The backend measures: the desktop in `native_media/level_tap.rs` (a
//!   local track's samples as its pump sends them, a remote track's after
//!   decode), the web with an `AnalyserNode` (`wasm_media/level.rs`). Either hands one dBov
//!   value per 50 ms window to [`deliver`] on the thread that listens.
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

impl Target {
    /// Whether a `shutdown()` closed the peer it hangs on. A local track hangs on
    /// none.
    fn is_shut(self) -> bool {
        match self {
            Target::Local(_) => false,
            Target::Remote { peer, .. } => is_shut(peer),
        }
    }
}

/// The dBov of a mean square (`SILENCE_DBOV` for silence).
pub(crate) fn dbov(mean_square: f64) -> f32 {
    if mean_square <= 0.0 {
        return SILENCE_DBOV;
    }
    ((10.0 * mean_square.log10()) as f32).clamp(SILENCE_DBOV, 0.0)
}

/// A track's listeners and detector state (this thread's).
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

/// Whether `target` is a track that has not ended: a listener or detector
/// set on an ended one would never be fed, nor forgotten.
fn alive(target: Target) -> bool {
    match target {
        Target::Local(key) => local::local_live(key),
        Target::Remote { peer, key } => peer::remote_live(peer, key),
    }
}

/// Add a listener for `target`'s level, starting the meter for its first.
/// On a track that has ended it is dropped at once.
pub(crate) fn listen(target: Target, cb: Box<dyn FnMut(AudioLevel)>) {
    if alive(target) {
        add(target, cb);
    }
}

fn add(target: Target, cb: Box<dyn FnMut(AudioLevel)>) {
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
    if !alive(target) {
        return;
    }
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

/// Drop this thread's listeners of the remote tracks whose peers are shut.
pub(crate) fn sweep_shut() {
    let targets: Vec<Target> = LEVELS
        .try_with(|l| l.borrow().keys().copied().filter(|t| t.is_shut()).collect())
        .unwrap_or_default();
    for target in targets {
        forget(target);
    }
}

/// One window's level for `target`, from the backend, on the listeners' thread.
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
        // Asked before each: a listener may call `shutdown()`.
        .filter_map(|s| {
            if target.is_shut() {
                None
            } else {
                registry::run_slot(s, level)
            }
        })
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

    /// The detector, window by window: speech starts with the first loud
    /// window and holds for the hang (300 ms: six quiet windows) after the
    /// last one.
    #[test]
    fn speech_holds_for_the_hang_after_the_last_loud_window() {
        let target = Target::Local(u64::MAX - 7);
        let seen: Rc<RefCell<Vec<bool>>> = Rc::default();
        let s = seen.clone();
        add(target, Box::new(move |l| s.borrow_mut().push(l.speaking)));
        let feed = |levels: &[f32]| levels.iter().for_each(|&l| deliver(target, l));
        feed(&[
            -60.0, -30.0, -60.0, -60.0, -60.0, -60.0, -60.0, -60.0, -60.0,
        ]);
        assert_eq!(
            *seen.borrow(),
            [false, true, true, true, true, true, true, true, false]
        );
        // At the threshold is not over it; a loud window mid-hang restarts it.
        seen.borrow_mut().clear();
        feed(&[-45.0, -44.0, -60.0, -60.0, -44.0, -60.0]);
        assert_eq!(*seen.borrow(), [false, true, true, true, true, true]);

        // `set_vad` on a target that is not a live track is ignored: the
        // default detector (-45 dBov) still decides below.
        set_vad(
            target,
            VadOptions {
                threshold_dbov: -20.0,
                hang_ms: 0,
            },
        );
        seen.borrow_mut().clear();
        feed(&[-30.0, -10.0, -30.0]);
        assert_eq!(*seen.borrow(), [true, true, true]);
        forget(target);
    }
}
