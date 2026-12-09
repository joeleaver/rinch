//! The audio output choice and device events in the browser (#3206). No
//! device is opened: an unknown id is refused, and a `devicechange`
//! dispatched on `navigator.mediaDevices` reaches `on_devices_changed`
//! (the same listener the browser's own event reaches).

use std::cell::Cell;
use std::rc::Rc;

use rinch_rtc::media::{self, MediaError};
use wasm_bindgen_test::*;

async fn tick() {
    let p = js_sys::Promise::new(&mut |resolve, _| {
        let _ = web_sys::window()
            .unwrap()
            .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 5);
    });
    let _ = wasm_bindgen_futures::JsFuture::from(p).await;
}

fn fire_devicechange() {
    let md = web_sys::window()
        .unwrap()
        .navigator()
        .media_devices()
        .unwrap();
    let ev = web_sys::Event::new("devicechange").unwrap();
    md.dispatch_event(&ev).unwrap();
}

#[wasm_bindgen_test]
async fn an_unknown_output_is_refused() {
    match media::set_audio_output(Some("no-such-output")).await {
        Err(MediaError::DeviceNotFound(_)) => {}
        other => panic!("expected DeviceNotFound, got {other:?}"),
    }
    assert_eq!(media::audio_output(), None);
    // Back to the default needs nothing from the browser.
    media::set_audio_output(None).await.unwrap();
    assert_eq!(media::audio_output(), None);
}

#[wasm_bindgen_test]
async fn devicechange_reaches_the_listeners() {
    let n = Rc::new(Cell::new(0));
    let c = n.clone();
    media::on_devices_changed(move || c.set(c.get() + 1));
    fire_devicechange();
    let deadline = js_sys::Date::now() + 5_000.0;
    while n.get() == 0 && js_sys::Date::now() < deadline {
        tick().await;
    }
    assert_eq!(n.get(), 1);
    fire_devicechange();
    let deadline = js_sys::Date::now() + 5_000.0;
    while n.get() == 1 && js_sys::Date::now() < deadline {
        tick().await;
    }
    assert_eq!(n.get(), 2);
}
