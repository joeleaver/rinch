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

/// `navigator.mediaDevices.enumerateDevices` answers `devices` (kind, id,
/// label: real `MediaDeviceInfo` objects in all but their values) until
/// dropped. No device exists, so no permission is asked.
struct FakeEnumeration;

impl FakeEnumeration {
    fn install(devices: &[(&str, &str, &str)]) -> Self {
        let list: String = devices
            .iter()
            .map(|(k, id, label)| format!("mk({k:?}, {id:?}, {label:?}),"))
            .collect();
        js_sys::Function::new_no_args(&format!(
            "const mk = (kind, deviceId, label) => {{
                const d = Object.create(MediaDeviceInfo.prototype);
                Object.defineProperties(d, {{
                    kind: {{ value: kind }}, deviceId: {{ value: deviceId }},
                    label: {{ value: label }}, groupId: {{ value: '' }},
                }});
                return d;
            }};
            navigator.mediaDevices.enumerateDevices = () => Promise.resolve([{list}]);"
        ))
        .call0(&wasm_bindgen::JsValue::UNDEFINED)
        .unwrap();
        FakeEnumeration
    }
}

impl Drop for FakeEnumeration {
    fn drop(&mut self) {
        let _ = js_sys::Function::new_no_args("delete navigator.mediaDevices.enumerateDevices;")
            .call0(&wasm_bindgen::JsValue::UNDEFINED);
    }
}

fn flags(list: &[media::DeviceInfo]) -> Vec<(&str, &str, bool)> {
    list.iter()
        .map(|d| (d.id.as_str(), d.name.as_str(), d.is_default))
        .collect()
}

/// The spec has a browser list each kind's default first (Chrome's first
/// is its `"default"` entry): that one is flagged, and every entry is
/// kept, as `enumerateDevices` gave it (#3272).
#[wasm_bindgen_test]
async fn the_first_of_each_kind_is_the_default() {
    let _fake = FakeEnumeration::install(&[
        ("audioinput", "default", "Default - Mic B"),
        ("videoinput", "cam-a", "Cam A"),
        ("audioinput", "mic-a", "Mic A"),
        ("audiooutput", "spk-a", "Spk A"),
        ("audioinput", "mic-b", "Mic B"),
        ("videoinput", "cam-b", "Cam B"),
        ("audiooutput", "spk-b", "Spk B"),
    ]);
    assert_eq!(
        flags(&media::audio_inputs().await),
        [
            ("default", "Default - Mic B", true),
            ("mic-a", "Mic A", false),
            ("mic-b", "Mic B", false),
        ]
    );
    assert_eq!(
        flags(&media::video_inputs().await),
        [("cam-a", "Cam A", true), ("cam-b", "Cam B", false)]
    );
    assert_eq!(
        flags(&media::audio_outputs().await),
        [("spk-a", "Spk A", true), ("spk-b", "Spk B", false)]
    );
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
