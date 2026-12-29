//! rinch-video's player in a real browser, sought back after its end (#3949):
//! `play()` then plays from there. The element fires no event that says it is
//! no longer at its end, so the player once stayed `Ended`, from which
//! `play()` starts over.
//!
//! The "video" is a second of silence, played muted: nothing is heard, and no
//! browser wants a user's gesture for it.
//!
//! ```text
//! CHROMEDRIVER=/path/to/chromedriver \
//!   cargo test -p rinch-web --target wasm32-unknown-unknown --test it -- document::video_after_end_3949::
//! ```

use std::cell::Cell;
use std::rc::Rc;

use crate::page_frame::page_test;
use crate::support::turn::next_task;
use rinch_core::element::ThemeProviderProps;
use rinch_core::{Component, Effect};
use rinch_video::{
    PlaybackState, PlayerOptions, UntrustedOptions, VideoPlayer, VideoViewport, use_video_player,
    use_video_player_with,
};
use wasm_bindgen::JsCast;

/// A second of silence, 8 bits at 8 kHz, as a `data:` URL.
fn silence() -> String {
    const SAMPLES: u32 = 8000;
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + SAMPLES).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    for n in [16, 1 | 1 << 16, 8000, 8000, 1 | 8 << 16] {
        wav.extend(u32::to_le_bytes(n));
    }
    wav.extend(b"data");
    wav.extend(SAMPLES.to_le_bytes());
    wav.resize(wav.len() + SAMPLES as usize, 128);
    let binary: String = wav.into_iter().map(char::from).collect();
    let base64 = web_sys::window().unwrap().btoa(&binary).unwrap();
    format!("data:audio/wav;base64,{base64}")
}

async fn until(mut done: impl FnMut() -> bool) {
    while !done() {
        next_task().await;
    }
}

#[page_test]
async fn a_video_sought_back_after_its_end_plays_from_there() {
    let document = web_sys::window().unwrap().document().unwrap();
    let host = document.create_element("div").unwrap();
    document.body().unwrap().append_child(&host).unwrap();
    let made: Rc<Cell<Option<VideoPlayer>>> = Rc::default();
    let give = Rc::clone(&made);
    let root = rinch_web::mount_into(&host, ThemeProviderProps::default(), move |scope| {
        let player = use_video_player(&silence());
        give.set(Some(player.clone()));
        VideoViewport { player }.render(scope, &[])
    });
    let player = made.take().unwrap();
    let media: web_sys::HtmlMediaElement = host
        .query_selector("video")
        .unwrap()
        .unwrap()
        .dyn_into()
        .unwrap();
    player.set_muted(true);
    let state = player.state;
    let ended = || state.get() == PlaybackState::Ended;
    until(|| state.get() == PlaybackState::Paused).await;

    player.play();
    until(ended).await;
    assert!(media.paused(), "a browser pauses at the end");
    player.seek(0.5);
    assert_eq!(state.get(), PlaybackState::Paused);
    assert!(media.paused(), "and stays paused when sought back");
    until(|| !player.seeking.get()).await;
    assert_eq!(state.get(), PlaybackState::Paused);
    player.play();
    assert!(media.current_time() > 0.45, "{}", media.current_time());
    until(ended).await;

    // Sought back by an effect on the pause a browser makes at the end, just
    // before it says that it has ended.
    let (again, sought) = (player.clone(), Rc::new(Cell::new(false)));
    let seen = Rc::clone(&sought);
    player.seek(0.8);
    until(|| !player.seeking.get()).await;
    player.play();
    until(|| state.get() == PlaybackState::Playing && !media.paused()).await;
    let effect = Effect::new(move || {
        if state.get() == PlaybackState::Paused && !seen.replace(true) {
            again.seek(0.5);
        }
    });
    until(|| sought.get() && !player.seeking.get()).await;
    assert_eq!(state.get(), PlaybackState::Paused);
    player.play();
    assert!(media.current_time() > 0.45, "{}", media.current_time());
    drop(effect);

    root.unmount();
    host.remove();
}

/// The browser's player takes no untrusted file: there is no player, and it
/// says so whatever it is asked. Nothing polls it here.
#[page_test]
fn a_player_that_could_not_be_created_stays_failed() {
    let options = PlayerOptions::new().untrusted(UntrustedOptions::new());
    let player = use_video_player_with("a.mp4", &options);
    let error = player.state.get();
    assert!(matches!(error, PlaybackState::Error(_)), "{error:?}");
    player.play();
    assert_eq!(player.state.get(), error);
    assert!(!player.playing.get());
    player.pause();
    assert_eq!(player.state.get(), error);
}
