//! The audio output and device events (#3206), on fake devices
//! (`testing::fake_devices`): no real device is listed or opened.
//!
//! - Moving the output mid-call keeps the remote track playing, on the new
//!   device.
//! - Unplugging the chosen output falls back to the default and fires
//!   `on_audio_output_lost`, both while playing and while only chosen.
//! - Plugging or unplugging any device fires `on_devices_changed`.
//! - An unknown output id is `DeviceNotFound` and changes nothing.

use crate::common;

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use common::init;
use common::media::{Pair, tone};
use rinch_rtc::media::{
    self, AudioSourceOptions, LocalTrack, MediaError, audio_inputs, audio_output, audio_outputs,
    on_audio_output_lost, on_devices_changed, set_audio_output, video_inputs,
};
use rinch_rtc::testing::{self, FakeDevices};

/// The desktop backend's device futures finish on their first poll.
fn now<F: Future>(f: F) -> F::Output {
    let mut f = std::pin::pin!(f);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match f.as_mut().poll(&mut cx) {
        std::task::Poll::Ready(v) => v,
        std::task::Poll::Pending => panic!("a desktop device future was pending"),
    }
}

/// RMS of the last 100 ms `id` played (48 kHz stereo).
fn recent_rms(fake: &FakeDevices, id: &str) -> f32 {
    let p = fake.played(id);
    let tail = &p[p.len().saturating_sub(9600)..];
    if tail.is_empty() {
        return 0.0;
    }
    (tail.iter().map(|s| s * s).sum::<f32>() / tail.len() as f32).sqrt()
}

fn devices() -> FakeDevices {
    let fake = testing::fake_devices();
    fake.add_audio_output("spk-a");
    fake.add_audio_output("spk-b");
    fake
}

/// A call with a remote tone playing on the default output.
fn call() -> (Pair, LocalTrack, Arc<AtomicBool>) {
    let run = Arc::new(AtomicBool::new(true));
    let (audio, aw) = LocalTrack::audio_source(AudioSourceOptions {
        sample_rate: 48_000,
        channels: 1,
    })
    .unwrap();
    tone(aw, 48_000, run.clone());
    let pair = Pair::new();
    pair.a.add_track(&audio).unwrap();
    pair.connect(1);
    (pair, audio, run)
}

#[test]
fn output_moves_mid_call_without_dropping_tracks() {
    let _main = init();
    let fake = devices();
    assert_eq!(
        now(audio_outputs())
            .iter()
            .map(|d| d.id.as_str())
            .collect::<Vec<_>>(),
        ["spk-a", "spk-b"]
    );
    let (pair, _audio, run) = call();
    pair.until("the tone on the default output", || {
        recent_rms(&fake, "spk-a") > 0.1
    });
    assert_eq!(testing::playing_on(), Some(None));

    now(set_audio_output(Some("spk-b"))).unwrap();
    assert_eq!(audio_output().as_deref(), Some("spk-b"));
    assert_eq!(testing::playing_on(), Some(Some("spk-b".into())));
    let a_then = fake.played("spk-a").len();
    pair.until("the tone on the new output", || {
        recent_rms(&fake, "spk-b") > 0.1
    });
    pair.wait(500);
    // Still the same remote track, still playing, and only spk-b open.
    assert_eq!(pair.remotes.borrow().len(), 1);
    assert!(
        recent_rms(&fake, "spk-b") > 0.1,
        "the tone stopped after the move"
    );
    assert_eq!(fake.open_outputs(), 1);
    assert!(
        fake.played("spk-a").len() <= a_then + 2 * 960 * 2,
        "the old output kept playing"
    );
    assert_eq!(fake.opens(), ["default", "spk-b"]);

    // And back to the default.
    now(set_audio_output(None)).unwrap();
    assert_eq!(testing::playing_on(), Some(None));
    pair.until("the tone back on the default", || {
        recent_rms(&fake, "spk-a") > 0.1
    });
    run.store(false, std::sync::atomic::Ordering::Relaxed);
    pair.close();
}

#[test]
fn losing_the_playing_output_falls_back_before_telling_the_app() {
    let _main = init();
    let fake = devices();
    fake.add_audio_output("spk-c");
    let lost: Rc<RefCell<Vec<String>>> = Rc::default();
    let l = lost.clone();
    on_audio_output_lost(move |id| {
        // Already on the default when told; choosing again here moves the
        // open stream (the app's natural answer to the event).
        assert_eq!(testing::playing_on(), Some(None));
        l.borrow_mut().push(id);
        now(set_audio_output(Some("spk-c"))).unwrap();
    });
    now(set_audio_output(Some("spk-b"))).unwrap();
    let (pair, _audio, run) = call();
    pair.until("the tone on spk-b", || recent_rms(&fake, "spk-b") > 0.1);

    fake.remove("spk-b");
    pair.until("the lost event", || !lost.borrow().is_empty());
    assert_eq!(*lost.borrow(), ["spk-b"]);
    assert_eq!(audio_output().as_deref(), Some("spk-c"));
    assert_eq!(testing::playing_on(), Some(Some("spk-c".into())));
    pair.until("the tone on the handler's choice", || {
        recent_rms(&fake, "spk-c") > 0.1
    });
    assert_eq!(pair.remotes.borrow().len(), 1);
    run.store(false, std::sync::atomic::Ordering::Relaxed);
    pair.close();
}

#[test]
fn losing_a_chosen_output_before_the_watchers_first_look_is_reported() {
    let _main = init();
    let fake = devices();
    let lost: Rc<RefCell<Vec<String>>> = Rc::default();
    let l = lost.clone();
    on_audio_output_lost(move |id| l.borrow_mut().push(id));
    now(set_audio_output(Some("spk-b"))).unwrap();
    // Gone before the watcher lists anything: no difference to see, but its
    // first look still lacks the chosen output.
    fake.remove("spk-b");
    assert!(
        common::pump_until(|| !lost.borrow().is_empty(), Duration::from_secs(5)),
        "no lost event"
    );
    assert_eq!(audio_output(), None);
}

#[test]
fn losing_a_chosen_output_before_it_plays_is_reported() {
    let _main = init();
    testing::device_poll_ms(50);
    let fake = devices();
    let lost: Rc<RefCell<Vec<String>>> = Rc::default();
    let l = lost.clone();
    on_audio_output_lost(move |id| l.borrow_mut().push(id));
    // Chosen, nothing playing: only the watcher can notice.
    now(set_audio_output(Some("spk-b"))).unwrap();
    assert_eq!(testing::playing_on(), None);
    assert!(common::pump_until(
        testing::device_watcher_ready,
        Duration::from_secs(5)
    ));
    fake.remove("spk-b");
    assert!(
        common::pump_until(|| !lost.borrow().is_empty(), Duration::from_secs(5)),
        "no lost event"
    );
    assert_eq!(*lost.borrow(), ["spk-b"]);
    assert_eq!(audio_output(), None);
    // Nothing listens and nothing is chosen: the watcher stops.
    assert!(common::pump_until(
        || !testing::device_watcher_running(),
        Duration::from_secs(5)
    ));
}

#[test]
fn plugging_devices_fires_devices_changed() {
    let _main = init();
    testing::device_poll_ms(50);
    let fake = devices();
    let changes = Rc::new(Cell::new(0));
    let c = changes.clone();
    on_devices_changed(move || c.set(c.get() + 1));
    let wait_for = |n: u32| {
        assert!(
            common::pump_until(|| changes.get() >= n, Duration::from_secs(5)),
            "change {n} not seen"
        );
    };
    // A change before the watcher's first look is not a change.
    assert!(common::pump_until(
        testing::device_watcher_ready,
        Duration::from_secs(5)
    ));
    common::pump_until(|| false, Duration::from_millis(200));
    assert_eq!(changes.get(), 0, "fired with nothing changed");

    fake.add_audio_input("mic-1");
    wait_for(1);
    assert_eq!(now(audio_inputs())[0].id, "mic-1");
    fake.add_camera("cam-1");
    wait_for(2);
    assert_eq!(now(video_inputs())[0].id, "cam-1");
    fake.remove("spk-a");
    wait_for(3);
    assert_eq!(now(audio_outputs()).len(), 1);
    fake.remove("mic-1");
    wait_for(4);
    assert!(now(audio_inputs()).is_empty());
}

#[test]
fn an_unknown_output_is_not_found() {
    let _main = init();
    let _fake = devices();
    now(set_audio_output(Some("spk-b"))).unwrap();
    match now(set_audio_output(Some("nope"))) {
        Err(MediaError::DeviceNotFound(_)) => {}
        other => panic!("expected DeviceNotFound, got {other:?}"),
    }
    assert_eq!(media::audio_output().as_deref(), Some("spk-b"));
    now(set_audio_output(None)).unwrap();
}
