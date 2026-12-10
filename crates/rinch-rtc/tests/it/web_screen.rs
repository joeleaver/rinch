//! Screen share on the web (#3207), in a real browser, with
//! `getDisplayMedia` replaced by the test's own function
//! (`testing::fake_display_media`): no picker is shown and no screen is
//! captured. The "screen" is a canvas stream with a moving white box. It
//! reaches the far peer; the request asks for the options' limits; the
//! track is marked `contentHint = "detail"`; a dismissed picker is
//! `PermissionDenied`; the share's `ended` event (the browser's "Stop
//! sharing") ends the local track, and the app's stopping its transceiver
//! then ends the far one.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use js_sys::{Function, Reflect};
use rinch_rtc::media::{LocalTrack, MediaError, ScreenOptions};
use rinch_rtc::testing;
use wasm_bindgen::prelude::*;
use wasm_bindgen_test::*;

use crate::web_media::{Pair, remote_slot, until};

/// The fake picker: shares a 320×200 canvas painted at 15 fps, a white
/// 64-pixel box moving over a dark page, and keeps the constraints it was
/// asked with and the track it gave in `window.__rinchScreen`.
const SHARE: &str = r#"
    const cv = document.createElement('canvas');
    cv.width = 320; cv.height = 200;
    const g = cv.getContext('2d');
    let x = 0;
    const paint = () => {
        g.fillStyle = '#14181e'; g.fillRect(0, 0, 320, 200);
        g.fillStyle = '#ffffff'; g.fillRect(x, 68, 64, 64);
        x = (x + 4) % 256;
    };
    paint();
    const timer = setInterval(paint, 66);
    const stream = cv.captureStream(15);
    const track = stream.getVideoTracks()[0];
    track.addEventListener('ended', () => clearInterval(timer));
    window.__rinchScreen = { constraints, track, timer };
    return Promise.resolve(stream);
"#;

fn fake() -> Function {
    Function::new_with_args("constraints", SHARE)
}

fn shared() -> JsValue {
    Reflect::get(&web_sys::window().unwrap(), &"__rinchScreen".into()).unwrap()
}

fn get(v: &JsValue, path: &[&str]) -> JsValue {
    path.iter()
        .fold(v.clone(), |o, k| Reflect::get(&o, &(*k).into()).unwrap())
}

/// The person presses the browser's "Stop sharing": the track stops and
/// fires `ended`, which a page's own `stop()` does not.
fn stop_sharing() {
    let track: web_sys::MediaStreamTrack = get(&shared(), &["track"]).unchecked_into();
    track.stop();
    let _ = track.dispatch_event(&web_sys::Event::new("ended").unwrap());
}

/// One more offer and answer, `a` offering (the pair is connected: no
/// new candidates to trade).
async fn renegotiate(pair: &Pair) {
    let offer = pair.a.create_offer().await.unwrap();
    pair.b.set_remote_description(offer).await.unwrap();
    let answer = pair.b.create_answer().await.unwrap();
    pair.a.set_remote_description(answer).await.unwrap();
}

#[wasm_bindgen_test]
async fn a_shared_screen_reaches_the_far_peer_and_ends_when_the_person_stops() {
    testing::fake_display_media(Some(fake()));
    let options = ScreenOptions {
        max_width: 1280,
        max_height: 720,
        fps: 10,
        cursor: false,
    };
    let track = LocalTrack::screen(options).await.expect("the fake shares");
    testing::fake_display_media(None);

    let asked = get(&shared(), &["constraints"]);
    assert_eq!(
        get(&asked, &["video", "width", "max"]).as_f64(),
        Some(1280.0)
    );
    assert_eq!(
        get(&asked, &["video", "height", "max"]).as_f64(),
        Some(720.0)
    );
    assert_eq!(
        get(&asked, &["video", "frameRate", "max"]).as_f64(),
        Some(10.0)
    );
    assert_eq!(
        get(&asked, &["video", "cursor"]).as_string().as_deref(),
        Some("never")
    );
    assert_eq!(get(&asked, &["audio"]).as_bool(), Some(false));
    let browser_track = testing::local_media_track(&track).unwrap();
    assert_eq!(
        get(&browser_track, &["contentHint"]).as_string().as_deref(),
        Some("detail")
    );

    let local_ended = Rc::new(Cell::new(0));
    let le = local_ended.clone();
    track.on_ended(move || le.set(le.get() + 1));

    let pair = Pair::new();
    let remotes = remote_slot(&pair.b);
    pair.a.add_track(&track).unwrap();
    pair.connect().await;
    until("b gets the screen", || !remotes.borrow().is_empty()).await;
    let remote = remotes.borrow()[0].clone();
    let seen: Arc<Mutex<Option<(u32, u32, u32)>>> = Arc::default();
    let s = seen.clone();
    remote.on_frame(move |rgba, w, h| {
        let bright = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| (u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])) / 3 > 128)
            .count() as u32;
        *s.lock().unwrap() = Some((w, h, bright));
    });
    // The 64-pixel box, within a codec's blur.
    until("the far side sees the screen", || {
        matches!(*seen.lock().unwrap(), Some((320, 200, n)) if (64 * 64 * 7 / 10..64 * 64 * 13 / 10).contains(&n))
    })
    .await;

    let remote_ended = Rc::new(Cell::new(0));
    let re = remote_ended.clone();
    remote.on_ended(move || re.set(re.get() + 1));
    stop_sharing();
    until("the local track ends", || local_ended.get() == 1).await;
    assert!(track.ended());
    // The far track does not end by itself; the app stops the transceiver
    // and negotiates again.
    crate::web_media::sleep(300).await;
    assert_eq!(remote_ended.get(), 0);
    pair.a.transceivers()[0].stop();
    renegotiate(&pair).await;
    until("the far track ends", || remote_ended.get() == 1).await;
    assert!(remote.ended());
    assert_eq!(local_ended.get(), 1);
    pair.a.close();
    pair.b.close();
}

#[wasm_bindgen_test]
async fn a_dismissed_picker_is_permission_denied() {
    testing::fake_display_media(Some(Function::new_no_args(
        "return Promise.reject(new DOMException('dismissed', 'NotAllowedError'));",
    )));
    let got = LocalTrack::screen(ScreenOptions::default()).await;
    testing::fake_display_media(None);
    assert!(
        matches!(got, Err(MediaError::PermissionDenied)),
        "{:?}",
        got.err()
    );
}
