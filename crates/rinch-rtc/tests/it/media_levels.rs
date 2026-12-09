//! Audio levels and voice activity (#3205), on synthetic sources only: a
//! tone that is switched to silence and back.
//!
//! - A local audio track's level rises for the tone and falls to digital
//!   silence, about 20 times a second; speech ends after the hang time.
//! - A remote audio track's level, measured after decode, does the same.
//! - A muted local track reads silence (what it sends), and a remote track
//!   whose packets stop reads silence, not its last level.
//! - The meter stops when the last listener's owner is gone.

use crate::common;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use common::init;
use common::media::Pair;
use rinch_core::reactive::Scope;
use rinch_rtc::media::{
    AudioLevel, AudioSourceOptions, AudioSourceWriter, LocalTrack, MediaKind, SILENCE_DBOV,
    VadOptions,
};

/// A 440 Hz sine at half scale (about -9 dBov) while `loud`, at 48 kHz
/// mono, paced to the clock in 10 ms pushes. While not `loud` it pushes
/// nothing at all: the track's pump pads with silence.
fn switched_tone(writer: AudioSourceWriter, loud: Arc<AtomicBool>, run: Arc<AtomicBool>) {
    std::thread::Builder::new()
        .name("synth-switched-tone".into())
        .spawn(move || {
            let start = Instant::now();
            let mut phase = 0f64;
            let mut k = 0u32;
            while run.load(Ordering::Relaxed) && !writer.is_ended() {
                k += 1;
                if loud.load(Ordering::Relaxed) {
                    let out: Vec<f32> = (0..480)
                        .map(|_| {
                            phase += 2.0 * std::f64::consts::PI * 440.0 / 48_000.0;
                            (phase.sin() * 0.5) as f32
                        })
                        .collect();
                    writer.push(&out);
                }
                let due = start + Duration::from_millis(10) * k;
                if let Some(d) = due.checked_duration_since(Instant::now()) {
                    std::thread::sleep(d);
                }
            }
        })
        .unwrap();
}

fn source() -> (LocalTrack, Arc<AtomicBool>, Arc<AtomicBool>) {
    let (track, w) = LocalTrack::audio_source(AudioSourceOptions {
        sample_rate: 48_000,
        channels: 1,
    })
    .unwrap();
    let loud = Arc::new(AtomicBool::new(true));
    let run = Arc::new(AtomicBool::new(true));
    switched_tone(w, loud.clone(), run.clone());
    (track, loud, run)
}

type Levels = Rc<RefCell<Vec<(Instant, AudioLevel)>>>;

fn recorder() -> (Levels, impl FnMut(AudioLevel) + 'static) {
    let levels: Levels = Rc::default();
    let l = levels.clone();
    (levels, move |a| l.borrow_mut().push((Instant::now(), a)))
}

fn last(levels: &Levels) -> Option<AudioLevel> {
    levels.borrow().last().map(|(_, l)| *l)
}

/// The tone reads loud and speaking; switched off, the level falls under
/// `quiet` and speech ends only after the hang.
fn rise_and_fall(
    until: &dyn Fn(&str, &mut dyn FnMut() -> bool),
    levels: &Levels,
    loud: &AtomicBool,
    quiet: f32,
) {
    until("the tone's level", &mut || {
        last(levels).is_some_and(|l| l.dbov > -15.0 && l.speaking)
    });
    let tone = last(levels).unwrap().dbov;
    assert!(tone < -3.0, "half-scale sine read {tone} dBov");

    loud.store(false, Ordering::Relaxed);
    let off = Instant::now();
    until("silence", &mut || {
        last(levels).is_some_and(|l| l.dbov < quiet)
    });
    until("speech to end", &mut || {
        last(levels).is_some_and(|l| !l.speaking)
    });
    let ended = levels
        .borrow()
        .iter()
        .find(|(t, l)| *t > off && !l.speaking)
        .map(|(t, _)| *t)
        .unwrap();
    // The hang (300 ms) holds speech over the first quiet windows.
    let held = ended - off;
    assert!(
        held >= Duration::from_millis(250),
        "speech ended {held:?} after the tone stopped (hang 300 ms)"
    );
    let quiet_but_speaking = levels
        .borrow()
        .iter()
        .any(|(t, l)| *t > off && l.dbov < quiet && l.speaking);
    assert!(quiet_but_speaking, "no quiet window was held by the hang");

    // And back.
    loud.store(true, Ordering::Relaxed);
    until("the tone again", &mut || {
        last(levels).is_some_and(|l| l.dbov > -15.0 && l.speaking)
    });
}

#[test]
fn a_local_tracks_level_follows_its_audio() {
    let _main = init();
    let (track, loud, run) = source();
    let (levels, cb) = recorder();
    track.on_level(cb);
    let until = |what: &str, cond: &mut dyn FnMut() -> bool| {
        assert!(
            common::pump_until(cond, Duration::from_secs(10)),
            "timed out waiting for {what}"
        );
    };
    rise_and_fall(&until, &levels, &loud, SILENCE_DBOV + 0.5);

    // About 20 a second.
    let n0 = levels.borrow().len();
    let _ = common::pump_until(|| false, Duration::from_secs(2));
    let per_s = (levels.borrow().len() - n0) as f32 / 2.0;
    assert!((17.0..=23.0).contains(&per_s), "{per_s} levels a second");
    run.store(false, Ordering::Relaxed);
}

#[test]
fn a_remote_tracks_level_is_measured_after_decode() {
    let _main = init();
    let _mixed = rinch_rtc::testing::capture_audio_output();
    let (track, loud, run) = source();
    let pair = Pair::new();
    pair.a.add_track(&track).unwrap();
    pair.connect(1);
    let remote = pair
        .remotes
        .borrow()
        .iter()
        .find(|t| t.kind() == MediaKind::Audio)
        .cloned()
        .unwrap();
    let (levels, cb) = recorder();
    remote.on_level(cb);
    let until = |what: &str, cond: &mut dyn FnMut() -> bool| pair.until(what, cond);
    // Opus decodes silence to near zero, not exactly zero.
    rise_and_fall(&until, &levels, &loud, -60.0);

    // Volume and pause are after the meter: still measured.
    remote.set_volume(0.0);
    let n0 = levels.borrow().len();
    pair.wait(500);
    assert!(levels.borrow().len() > n0);
    assert!(last(&levels).unwrap().dbov > -15.0);
    run.store(false, Ordering::Relaxed);
    pair.close();
}

#[test]
fn the_detector_is_set_per_track() {
    let _main = init();
    let (track, _loud, run) = source();
    // The tone (about -9 dBov) is under this threshold: never speech.
    track.set_vad(VadOptions {
        threshold_dbov: -3.0,
        hang_ms: 0,
    });
    let (levels, cb) = recorder();
    track.on_level(cb);
    assert!(common::pump_until(
        || levels.borrow().len() >= 10,
        Duration::from_secs(10)
    ));
    assert!(
        levels
            .borrow()
            .iter()
            .all(|(_, l)| !l.speaking && l.dbov > -15.0)
    );
    run.store(false, Ordering::Relaxed);
}

#[test]
fn the_meter_runs_only_while_a_listener_is_kept() {
    let _main = init();
    let (track, _loud, run) = source();
    assert!(!rinch_rtc::testing::level_metering(&track));

    let component = Scope::new();
    let (levels, cb) = recorder();
    component.run(|| {
        track.on_level(cb);
    });
    assert!(rinch_rtc::testing::level_metering(&track));
    assert!(common::pump_until(
        || !levels.borrow().is_empty(),
        Duration::from_secs(10)
    ));

    // Unmounted: the next window finds no listener, and the meter stops.
    component.dispose();
    let n = levels.borrow().len();
    assert!(common::pump_until(
        || !rinch_rtc::testing::level_metering(&track),
        Duration::from_secs(10)
    ));
    let _ = common::pump_until(|| false, Duration::from_millis(200));
    assert_eq!(levels.borrow().len(), n, "a level after the unmount");
    run.store(false, Ordering::Relaxed);
}

#[test]
fn a_muted_local_track_reads_silence() {
    let _main = init();
    let (track, _loud, run) = source();
    let (levels, cb) = recorder();
    track.on_level(cb);
    assert!(common::pump_until(
        || last(&levels).is_some_and(|l| l.dbov > -15.0 && l.speaking),
        Duration::from_secs(10)
    ));
    track.set_enabled(false);
    assert!(
        common::pump_until(
            || last(&levels).is_some_and(|l| l.dbov == SILENCE_DBOV && !l.speaking),
            Duration::from_secs(10)
        ),
        "muted, still {:?}",
        last(&levels)
    );
    track.set_enabled(true);
    assert!(common::pump_until(
        || last(&levels).is_some_and(|l| l.dbov > -15.0),
        Duration::from_secs(10)
    ));
    run.store(false, Ordering::Relaxed);
}

#[test]
fn a_remote_track_whose_packets_stop_reads_silence() {
    let _main = init();
    let _mixed = rinch_rtc::testing::capture_audio_output();
    let (track, _loud, run) = source();
    let pair = Pair::new();
    pair.a.add_track(&track).unwrap();
    pair.connect(1);
    let remote = pair.remotes.borrow()[0].clone();
    let (levels, cb) = recorder();
    remote.on_level(cb);
    pair.until("the tone's level", || {
        last(&levels).is_some_and(|l| l.dbov > -15.0 && l.speaking)
    });
    // The sender stops: no more packets, and no end of the remote track
    // either (the far side only stopped sending).
    track.stop();
    pair.until("silence without packets", || {
        last(&levels).is_some_and(|l| l.dbov == SILENCE_DBOV && !l.speaking)
    });
    // Still reported, at about the same pace.
    let n0 = levels.borrow().len();
    pair.wait(500);
    let n = levels.borrow().len() - n0;
    // Ten at 20 Hz; a loaded machine delays some, so only "still coming".
    assert!(n >= 4, "{n} silent levels in 500 ms");
    run.store(false, Ordering::Relaxed);
    pair.close();
}
