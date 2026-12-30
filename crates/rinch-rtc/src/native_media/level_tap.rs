//! The desktop's audio level meters (#3205; `media::level` has the API).
//!
//! - A local track's meter is fed by its audio pump, which runs on a 20 ms
//!   clock whatever the source does: after the zero padding of an empty
//!   queue and the `enabled` mask, so a source that stops pushing, or a
//!   track muted with `set_enabled(false)`, reads as silence (what the
//!   track sends, as on the web).
//! - A remote track's meter is fed with each decoded packet. Packets stop
//!   when the far side stops sending or the network drops, so the
//!   `rinch-rtc-levels` thread ticks every metering tap: one that has had
//!   nothing for two windows reports silence, once a window, until audio
//!   comes back. Without it the last level, `speaking` included, would
//!   stand for as long as nothing arrived.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use rinch_core::worker_loop::Home;

use crate::media::level::{self, LEVEL_INTERVAL_MS, SILENCE_DBOV, Target};

const WINDOW: Duration = Duration::from_millis(LEVEL_INTERVAL_MS as u64);

/// A meter on an audio thread: sums squares over 50 ms windows and sends
/// each window's level to the thread that listens. Off (one atomic load per
/// call) until that thread turns it on for a target.
#[derive(Default)]
pub(crate) struct LevelTap {
    on: AtomicBool,
    state: Mutex<TapState>,
}

#[derive(Default)]
struct TapState {
    /// What is measured, and the thread its listeners are on.
    target: Option<(Target, Home)>,
    sum: f64,
    frames: usize,
    /// When the meter last had samples (or last reported silence for their
    /// absence).
    fed: Option<Instant>,
}

/// The metering taps the ticker looks at.
static ACTIVE: Mutex<Vec<Weak<LevelTap>>> = Mutex::new(Vec::new());
static TICKING: AtomicBool = AtomicBool::new(false);

impl LevelTap {
    /// Measure for `target`, or stop with `None` (a partial window is
    /// dropped).
    pub(crate) fn set(self: &Arc<Self>, target: Option<Target>) {
        let on = target.is_some();
        if let Ok(mut s) = self.state.lock() {
            *s = TapState {
                target: target.map(|t| (t, Home::current())),
                fed: Some(Instant::now()),
                ..TapState::default()
            };
        }
        self.on.store(on, Ordering::Release);
        if on {
            if let Ok(mut a) = ACTIVE.lock()
                && !a
                    .iter()
                    .any(|w| std::ptr::eq(w.as_ptr(), Arc::as_ptr(self)))
            {
                a.push(Arc::downgrade(self));
            }
            tick_on();
        }
    }

    /// Whether it is measuring (test hook).
    pub(crate) fn is_on(&self) -> bool {
        self.on.load(Ordering::Acquire)
    }

    /// Interleaved samples at `rate`, `channels`: any audio thread.
    pub(crate) fn feed(&self, samples: &[f32], channels: u16, rate: u32) {
        if !self.on.load(Ordering::Acquire) || samples.is_empty() {
            return;
        }
        let ch = usize::from(channels.max(1));
        let window = (rate as usize * LEVEL_INTERVAL_MS as usize / 1000).max(1);
        let mut done = Vec::new();
        let target = {
            let Ok(mut s) = self.state.lock() else { return };
            let Some(target) = s.target.clone() else {
                return;
            };
            s.fed = Some(Instant::now());
            for frame in samples.chunks(ch) {
                // The mean over the channels: a mono signal copied to two
                // channels reads the same as mono.
                let sq: f32 = frame.iter().map(|x| x * x).sum();
                s.sum += f64::from(sq) / frame.len() as f64;
                s.frames += 1;
                if s.frames == window {
                    done.push(level::dbov(s.sum / window as f64));
                    (s.sum, s.frames) = (0.0, 0);
                }
            }
            target
        };
        for dbov in done {
            send(&target, dbov);
        }
    }

    /// Nothing fed for two windows: report one window of silence.
    fn tick(&self, now: Instant) {
        if !self.on.load(Ordering::Acquire) {
            return;
        }
        let target = {
            let Ok(mut s) = self.state.lock() else { return };
            let (Some(target), Some(fed)) = (s.target.clone(), s.fed) else {
                return;
            };
            if now.saturating_duration_since(fed) < WINDOW * 2 {
                return;
            }
            // The next silent window is due one window from now.
            s.fed = Some(now - WINDOW);
            (s.sum, s.frames) = (0.0, 0);
            target
        };
        send(&target, SILENCE_DBOV);
    }
}

fn send((target, home): &(Target, Home), dbov: f32) {
    let target = *target;
    home.run(move || level::deliver(target, dbov));
}

/// Start the ticker if it is not running. It ends when no tap meters.
fn tick_on() {
    if TICKING.swap(true, Ordering::AcqRel) {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("rinch-rtc-levels".into())
        .spawn(|| {
            loop {
                std::thread::sleep(WINDOW);
                let taps: Vec<Arc<LevelTap>> = match ACTIVE.lock() {
                    Ok(mut a) => {
                        a.retain(|w| w.upgrade().is_some_and(|t| t.is_on()));
                        a.iter().filter_map(Weak::upgrade).collect()
                    }
                    Err(_) => Vec::new(),
                };
                if taps.is_empty() {
                    TICKING.store(false, Ordering::Release);
                    // A tap turned on after the check above restarts it.
                    let again = ACTIVE.lock().is_ok_and(|a| !a.is_empty());
                    if !(again && !TICKING.swap(true, Ordering::AcqRel)) {
                        return;
                    }
                    continue;
                }
                let now = Instant::now();
                for t in taps {
                    t.tick(now);
                }
            }
        });
    if let Err(e) = spawned {
        TICKING.store(false, Ordering::Release);
        tracing::warn!("rinch-rtc: no level ticker ({e}); a stalled track keeps its level");
    }
}
