//! A web microphone's voice processing (#3204): asked of the browser
//! through the track's constraints. `getUserMedia` is replaced by a stub
//! that records what it was asked and grants a Web Audio oscillator's
//! track, so no device is opened; `applyConstraints` is wrapped to record
//! (or refuse) each change.

use rinch_rtc::media::{
    AudioProcessing, AudioSourceOptions, LocalTrack, MediaError, MicrophoneOptions,
};
use wasm_bindgen_test::*;

/// Install the stubs. `window.__asked`: each `getUserMedia` constraints
/// object; `window.__applied`: each `applyConstraints` argument; while
/// `window.__refuse` is set, `applyConstraints` rejects.
fn stub() {
    js_sys::eval(
        "window.__asked = []; window.__applied = []; window.__refuse = false; \
         window.__gumSaved = window.__gumSaved || navigator.mediaDevices.getUserMedia; \
         navigator.mediaDevices.getUserMedia = async (c) => { \
           window.__asked.push(c); \
           const ctx = new AudioContext(); const o = ctx.createOscillator(); \
           const d = ctx.createMediaStreamDestination(); o.connect(d); o.start(); \
           const t = d.stream.getAudioTracks()[0]; \
           t.applyConstraints = async (a) => { \
             if (window.__refuse) throw new DOMException('refused', 'OverconstrainedError'); \
             window.__applied.push(a); }; \
           return d.stream; };",
    )
    .unwrap();
}

fn unstub() {
    js_sys::eval("navigator.mediaDevices.getUserMedia = window.__gumSaved;").unwrap();
}

/// `window[list][i][field]`, as a JS value.
fn asked(list: &str, i: u32, path: &str) -> wasm_bindgen::JsValue {
    js_sys::eval(&format!("window.{list}[{i}].{path}")).unwrap()
}

#[wasm_bindgen_test]
async fn the_microphone_asks_the_browser_for_its_processing() {
    stub();
    // The default: all three on, as getUserMedia's own default.
    let mic = LocalTrack::microphone(MicrophoneOptions::default())
        .await
        .unwrap();
    for c in ["echoCancellation", "noiseSuppression", "autoGainControl"] {
        assert_eq!(asked("__asked", 0, &format!("audio.{c}")), true, "{c}");
    }
    assert_eq!(mic.audio_processing(), Some(AudioProcessing::ON));

    // A device, everything off.
    let studio = LocalTrack::microphone(MicrophoneOptions {
        device: Some("dev-1".into()),
        processing: AudioProcessing::OFF,
    })
    .await
    .unwrap();
    assert_eq!(asked("__asked", 1, "audio.deviceId.exact"), "dev-1");
    for c in ["echoCancellation", "noiseSuppression", "autoGainControl"] {
        assert_eq!(asked("__asked", 1, &format!("audio.{c}")), false, "{c}");
    }

    // Changed mid-call: applyConstraints, and the new value is kept.
    let speech = AudioProcessing {
        echo_cancellation: false,
        ..AudioProcessing::ON
    };
    mic.set_audio_processing(speech).await.unwrap();
    assert_eq!(asked("__applied", 0, "echoCancellation"), false);
    assert_eq!(asked("__applied", 0, "noiseSuppression"), true);
    assert_eq!(asked("__applied", 0, "autoGainControl"), true);
    assert_eq!(mic.audio_processing(), Some(speech));

    // Refused by the browser: the error, and the old value stays.
    js_sys::eval("window.__refuse = true").unwrap();
    let refused = mic.set_audio_processing(AudioProcessing::OFF).await;
    assert!(
        matches!(refused, Err(MediaError::Backend(_))),
        "{refused:?}"
    );
    assert_eq!(mic.audio_processing(), Some(speech));

    // Stopped, it is no longer a microphone with processing.
    mic.stop();
    assert_eq!(mic.audio_processing(), None);
    drop(studio);
    unstub();
}

#[wasm_bindgen_test]
async fn only_microphones_have_processing() {
    let (source, _w) = LocalTrack::audio_source(AudioSourceOptions::default()).unwrap();
    assert_eq!(source.audio_processing(), None);
    let r = source.set_audio_processing(AudioProcessing::OFF).await;
    assert!(matches!(r, Err(MediaError::NotSupported(_))), "{r:?}");
}
