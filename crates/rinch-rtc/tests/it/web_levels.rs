//! Audio levels in the browser (#3205): a synthetic tone, switched to
//! silence and back, on a local audio source and on the remote track it
//! becomes. No `getUserMedia`, so no device.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rinch_rtc::media::{AudioLevel, AudioSourceOptions, AudioSourceWriter, LocalTrack};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use wasm_bindgen_test::*;

use crate::web_media::{Pair, remote_slot, sleep, until};

/// 20 ms of a half-scale 440 Hz sine per 20 ms tick while `loud`, digital
/// silence otherwise (48 kHz mono).
fn switched_tone(writer: AudioSourceWriter, loud: Rc<Cell<bool>>) -> (i32, Closure<dyn FnMut()>) {
    let phase = Cell::new(0f64);
    let cb = Closure::<dyn FnMut()>::new(move || {
        let mut p = phase.get();
        let out: Vec<f32> = (0..960)
            .map(|_| {
                p += 2.0 * std::f64::consts::PI * 440.0 / 48_000.0;
                if loud.get() {
                    (p.sin() * 0.5) as f32
                } else {
                    0.0
                }
            })
            .collect();
        phase.set(p % (2.0 * std::f64::consts::PI));
        writer.push(&out);
    });
    let id = web_sys::window()
        .unwrap()
        .set_interval_with_callback_and_timeout_and_arguments_0(cb.as_ref().unchecked_ref(), 20)
        .unwrap();
    (id, cb)
}

type Levels = Rc<RefCell<Vec<AudioLevel>>>;

fn recorder() -> (Levels, impl FnMut(AudioLevel) + 'static) {
    let levels: Levels = Rc::default();
    let l = levels.clone();
    (levels, move |a| l.borrow_mut().push(a))
}

fn last(levels: &Levels) -> Option<AudioLevel> {
    levels.borrow().last().copied()
}

async fn rise_and_fall(levels: &Levels, loud: &Cell<bool>) {
    until("the tone's level", || {
        last(levels).is_some_and(|l| l.dbov > -20.0 && l.speaking)
    })
    .await;
    loud.set(false);
    until("silence", || last(levels).is_some_and(|l| l.dbov < -60.0)).await;
    until("speech to end", || {
        last(levels).is_some_and(|l| !l.speaking)
    })
    .await;
    loud.set(true);
    until("the tone again", || {
        last(levels).is_some_and(|l| l.dbov > -20.0 && l.speaking)
    })
    .await;
}

#[wasm_bindgen_test]
async fn levels_follow_local_and_remote_audio() {
    let (track, writer) = LocalTrack::audio_source(AudioSourceOptions {
        sample_rate: 48_000,
        channels: 1,
    })
    .unwrap();
    let loud = Rc::new(Cell::new(true));
    let (timer, _feed) = switched_tone(writer, loud.clone());

    let (local, cb) = recorder();
    track.on_level(cb);
    rise_and_fall(&local, &loud).await;
    // About 20 a second.
    let n0 = local.borrow().len();
    sleep(1000).await;
    let n = local.borrow().len() - n0;
    assert!((14..=24).contains(&n), "{n} levels in a second");

    let pair = Pair::new();
    let remotes = remote_slot(&pair.b);
    pair.a.add_track(&track).unwrap();
    pair.connect().await;
    until("b hears the track", || !remotes.borrow().is_empty()).await;
    let remote = remotes.borrow()[0].clone();
    let (far, cb) = recorder();
    remote.on_level(cb);
    // Volume is after the meter.
    remote.set_volume(0.0);
    rise_and_fall(&far, &loud).await;
    // So is pause.
    remote.set_playing(false);
    sleep(500).await;
    let l = last(&far).unwrap();
    assert!(l.dbov > -20.0 && l.speaking, "paused: {l:?}");

    pair.b.close();
    pair.a.close();
    web_sys::window().unwrap().clear_interval_with_handle(timer);
}
