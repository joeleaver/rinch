//! The desktop microphone's voice processing (#3204), on fake devices
//! (`testing::fake_devices`): a fake microphone captures a synthetic
//! signal and, through a 40 ms echo path, what a fake speaker plays. No
//! real device is listed or opened.
//!
//! A microphone track's level is measured after its processing (what it
//! sends), so each switch is checked on the track's own level:
//! - Echo cancellation takes the far end's echo down by 15 dB or more, and
//!   the echo canceller reports its ERLE; off, the echo is sent.
//! - With the canceller on and adapted, a near-end voice still goes out.
//! - Noise suppression lowers steady noise; gain control raises a quiet
//!   voice. Off, each leaves the audio as it is.
//! - Processing is on by default, and only microphones have it.
//! - An unplugged microphone ends its track.

use crate::common;

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use common::init;
use common::media::Pair;
use rinch_rtc::media::{
    AudioLevel, AudioProcessing, AudioSourceOptions, AudioSourceWriter, LocalTrack, MediaError,
    MediaKind, MicrophoneOptions,
};
use rinch_rtc::testing::{self, FakeDevices};

/// The desktop backend's futures finish on their first poll.
fn now<F: Future>(f: F) -> F::Output {
    let mut f = std::pin::pin!(f);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match f.as_mut().poll(&mut cx) {
        std::task::Poll::Ready(v) => v,
        std::task::Poll::Pending => panic!("a desktop media future was pending"),
    }
}

/// A small xorshift: the same noise every run.
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

/// Speech-like far end: noise in 300 ms bursts with 200 ms gaps, about
/// -16 dBov while on, pushed 10 ms at a time on the clock.
fn far_end_talk(writer: AudioSourceWriter, run: Arc<AtomicBool>) {
    std::thread::Builder::new()
        .name("synth-far-end".into())
        .spawn(move || {
            let mut noise = Noise(0x1234_5678);
            let start = Instant::now();
            let mut k = 0u32;
            while run.load(Ordering::Relaxed) && !writer.is_ended() {
                let on = k % 50 < 30;
                let out: Vec<f32> = (0..480)
                    .map(|_| if on { noise.next() * 0.25 } else { 0.0 })
                    .collect();
                writer.push(&out);
                k += 1;
                let due = start + Duration::from_millis(10) * k;
                if let Some(d) = due.checked_duration_since(Instant::now()) {
                    std::thread::sleep(d);
                }
            }
        })
        .unwrap();
}

/// A sine at `amp` (48 kHz), for a fake input's signal.
fn sine(hz: f64, amp: f32) -> impl FnMut(&mut [f32]) + Send + 'static {
    let mut phase = 0f64;
    move |buf| {
        for s in buf {
            *s += (phase.sin() as f32) * amp;
            phase += 2.0 * std::f64::consts::PI * hz / 48_000.0;
        }
    }
}

/// A synthetic voice at `amp` peak: a glottal pulse train (pitch gliding
/// 100–140 Hz) through three vowel formants, in syllables of about 4 Hz.
/// Gain control acts only on what its voice detector takes for speech; a
/// steady tone is noise to it.
fn voice(amp: f32) -> impl FnMut(&mut [f32]) + Send + 'static {
    /// A two-pole resonator at `f` Hz, bandwidth `bw` Hz, unity gain at `f`.
    struct Formant {
        a1: f32,
        a2: f32,
        g: f32,
        y1: f32,
        y2: f32,
    }
    impl Formant {
        fn new(f: f32, bw: f32) -> Self {
            let r = (-std::f32::consts::PI * bw / 48_000.0).exp();
            let w = 2.0 * std::f32::consts::PI * f / 48_000.0;
            Self {
                a1: 2.0 * r * w.cos(),
                a2: -r * r,
                g: 1.0 - r,
                y1: 0.0,
                y2: 0.0,
            }
        }
        fn run(&mut self, x: f32) -> f32 {
            let y = self.g * x + self.a1 * self.y1 + self.a2 * self.y2;
            self.y2 = self.y1;
            self.y1 = y;
            y
        }
    }
    let mut formants = [
        Formant::new(700.0, 130.0),
        Formant::new(1220.0, 70.0),
        Formant::new(2600.0, 160.0),
    ];
    let mut n = 0u64;
    let mut phase = 0f32;
    move |buf| {
        for s in buf {
            let t = n as f32 / 48_000.0;
            n += 1;
            let f0 = 120.0 + 20.0 * (2.0 * std::f32::consts::PI * 0.7 * t).sin();
            phase += f0 / 48_000.0;
            let pulse = if phase >= 1.0 {
                phase -= 1.0;
                1.0
            } else {
                0.0
            };
            let v: f32 = formants.iter_mut().map(|f| f.run(pulse)).sum();
            // Syllables: 180 ms of voice, 70 ms between.
            let syl = (t * 4.0).fract();
            let env = if syl < 0.72 {
                (std::f32::consts::PI * syl / 0.72).sin()
            } else {
                0.0
            };
            *s += v * env * amp * 6.0;
        }
    }
}

fn devices() -> FakeDevices {
    let fake = testing::fake_devices();
    fake.add_audio_output("spk");
    fake.add_audio_input("mic");
    fake
}

fn mic(processing: AudioProcessing) -> LocalTrack {
    now(LocalTrack::microphone(MicrophoneOptions {
        device: Some("mic".into()),
        processing,
    }))
    .unwrap()
}

type Levels = Rc<RefCell<Vec<(Instant, AudioLevel)>>>;

fn record(track: &LocalTrack) -> Levels {
    let levels: Levels = Rc::default();
    let l = levels.clone();
    track.on_level(move |a| l.borrow_mut().push((Instant::now(), a)));
    levels
}

/// The mean power (dBov) of the levels in the next `ms`, while `pump`
/// keeps the call going.
fn mean_dbov(levels: &Levels, ms: u64, pump: &dyn Fn(u64)) -> f32 {
    let from = Instant::now();
    pump(ms);
    let l = levels.borrow();
    let p: Vec<f32> = l
        .iter()
        .filter(|(t, _)| *t > from)
        .map(|(_, a)| 10f32.powf(a.dbov / 10.0))
        .collect();
    assert!(
        p.len() >= (ms / 100) as usize,
        "{} levels in {ms} ms",
        p.len()
    );
    10.0 * (p.iter().sum::<f32>() / p.len() as f32).max(1e-13).log10()
}

fn wait(ms: u64) {
    let _ = common::pump_until(|| false, Duration::from_millis(ms));
}

/// The far side talks; its audio plays on the fake speaker, which the fake
/// microphone hears 40 ms later at half amplitude.
/// The far side's track is returned to be kept: dropped, it ends.
fn far_side(fake: &FakeDevices) -> (Pair, LocalTrack, Arc<AtomicBool>) {
    let run = Arc::new(AtomicBool::new(true));
    let (track, w) = LocalTrack::audio_source(AudioSourceOptions {
        sample_rate: 48_000,
        channels: 1,
    })
    .unwrap();
    far_end_talk(w, run.clone());
    let pair = Pair::new();
    pair.a.add_track(&track).unwrap();
    pair.connect(1);
    assert!(pair.remotes.borrow()[0].kind() == MediaKind::Audio);
    fake.set_echo("mic", Some(("spk", Duration::from_millis(40), 0.5)));
    pair.until("the far end on the speaker", || {
        let p = fake.played("spk");
        let tail = &p[p.len().saturating_sub(48_000)..];
        tail.iter().any(|s| s.abs() > 0.1)
    });
    (pair, track, run)
}

#[test]
fn echo_of_the_far_end_is_cancelled() {
    let _main = init();
    let fake = devices();
    let track = mic(AudioProcessing {
        echo_cancellation: true,
        ..AudioProcessing::OFF
    });
    let levels = record(&track);
    let (pair, _far, run) = far_side(&fake);
    let pump = |ms| pair.wait(ms);

    // AEC3 adapts within a few seconds of far-end speech.
    pair.until("the echo canceller to measure its ERLE", || {
        testing::echo_return_loss_enhancement(&track).is_some_and(|e| e > 10.0)
    });
    wait(1000);
    let cancelled = mean_dbov(&levels, 2000, &pump);
    let erle = testing::echo_return_loss_enhancement(&track).unwrap();

    now(track.set_audio_processing(AudioProcessing::OFF)).unwrap();
    assert_eq!(track.audio_processing(), Some(AudioProcessing::OFF));
    assert_eq!(testing::echo_return_loss_enhancement(&track), None);
    pair.wait(300);
    let echo = mean_dbov(&levels, 2000, &pump);
    eprintln!("echo {echo:.1} dBov, cancelled {cancelled:.1} dBov, ERLE {erle:.1} dB");
    assert!(echo > -30.0, "the echo path carried {echo} dBov");
    assert!(
        echo - cancelled >= 15.0,
        "echo {echo} dBov, with the canceller {cancelled} dBov"
    );

    // On again, adapted again; the far side goes quiet and the near end
    // talks: its voice goes out.
    now(track.set_audio_processing(AudioProcessing {
        echo_cancellation: true,
        ..AudioProcessing::OFF
    }))
    .unwrap();
    pair.until("the echo canceller again", || {
        testing::echo_return_loss_enhancement(&track).is_some_and(|e| e > 10.0)
    });
    run.store(false, Ordering::Relaxed);
    fake.set_input_signal("mic", sine(440.0, 0.3));
    pair.wait(1000);
    let voice = mean_dbov(&levels, 1000, &pump);
    assert!(voice > -20.0, "the near-end voice went out at {voice} dBov");
    pair.close();
    track.stop();
}

#[test]
fn noise_suppression_lowers_steady_noise() {
    let _main = init();
    let fake = devices();
    let mut noise = Noise(0x0bad_cafe);
    fake.set_input_signal("mic", move |buf| {
        buf.iter_mut().for_each(|s| *s += noise.next() * 0.05);
    });
    let track = mic(AudioProcessing::OFF);
    let levels = record(&track);
    wait(300);
    let raw = mean_dbov(&levels, 1000, &wait);
    now(track.set_audio_processing(AudioProcessing {
        noise_suppression: true,
        ..AudioProcessing::OFF
    }))
    .unwrap();
    wait(2000);
    let suppressed = mean_dbov(&levels, 1000, &wait);
    eprintln!("noise {raw:.1} dBov, suppressed {suppressed:.1} dBov");
    assert!(raw > -40.0, "the noise read {raw} dBov");
    assert!(
        raw - suppressed >= 6.0,
        "noise {raw} dBov, suppressed {suppressed} dBov"
    );
    track.stop();
}

#[test]
fn gain_control_raises_a_quiet_voice() {
    let _main = init();
    let fake = devices();
    fake.set_input_signal("mic", voice(0.01));
    let track = mic(AudioProcessing::OFF);
    let levels = record(&track);
    wait(300);
    let quiet = mean_dbov(&levels, 1000, &wait);
    now(track.set_audio_processing(AudioProcessing {
        auto_gain_control: true,
        ..AudioProcessing::OFF
    }))
    .unwrap();
    wait(2000);
    let raised = mean_dbov(&levels, 1000, &wait);
    eprintln!("quiet {quiet:.1} dBov, with gain control {raised:.1} dBov");
    assert!(quiet < -40.0, "the quiet tone read {quiet} dBov");
    assert!(
        raised - quiet >= 10.0,
        "quiet {quiet} dBov, with gain control {raised} dBov"
    );
    track.stop();
}

#[test]
fn processing_is_on_by_default_and_only_for_microphones() {
    let _main = init();
    let _fake = devices();
    assert_eq!(MicrophoneOptions::default().processing, AudioProcessing::ON);
    let track = now(LocalTrack::microphone(MicrophoneOptions {
        device: Some("mic".into()),
        ..Default::default()
    }))
    .unwrap();
    assert_eq!(track.audio_processing(), Some(AudioProcessing::ON));

    let (source, _w) = LocalTrack::audio_source(AudioSourceOptions::default()).unwrap();
    assert_eq!(source.audio_processing(), None);
    assert!(matches!(
        now(source.set_audio_processing(AudioProcessing::OFF)),
        Err(MediaError::NotSupported(_))
    ));
    track.stop();
    assert_eq!(track.audio_processing(), None);
}

#[test]
fn an_unknown_or_unplugged_microphone() {
    let _main = init();
    let fake = devices();
    assert!(matches!(
        now(LocalTrack::microphone(MicrophoneOptions {
            device: Some("nope".into()),
            ..Default::default()
        })),
        Err(MediaError::DeviceNotFound(_))
    ));
    let track = mic(AudioProcessing::ON);
    assert_eq!(fake.open_inputs(), 1);
    let ended = Rc::new(Cell::new(false));
    let e = ended.clone();
    track.on_ended(move || e.set(true));
    fake.remove("mic");
    assert!(common::pump_until(|| ended.get(), Duration::from_secs(5)));
    assert_eq!(fake.open_inputs(), 0);
}
