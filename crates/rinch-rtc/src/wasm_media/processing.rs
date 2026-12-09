//! A web microphone's voice processing (#3204): the browser's own echo
//! cancellation, noise suppression and gain control, asked for through the
//! track's constraints (`echoCancellation`, `noiseSuppression`,
//! `autoGainControl`) when it opens and by `applyConstraints` after.

use std::cell::RefCell;
use std::collections::HashMap;
use std::future::Future;

use js_sys::Reflect;
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::JsFuture;
use web_sys::MediaTrackConstraints;

use super::{js_err, local_track};
use crate::media::{AudioProcessing, MediaError};

thread_local! {
    /// Every open microphone (by local key) and the processing last asked
    /// for; other tracks are not in it.
    static MICS: RefCell<HashMap<u64, AudioProcessing>> = RefCell::new(HashMap::new());
}

/// Write `p` into `c` as the three constraints.
pub(super) fn constrain(c: &MediaTrackConstraints, p: AudioProcessing) {
    for (name, on) in [
        ("echoCancellation", p.echo_cancellation),
        ("noiseSuppression", p.noise_suppression),
        ("autoGainControl", p.auto_gain_control),
    ] {
        let _ = Reflect::set(c, &name.into(), &JsValue::from_bool(on));
    }
}

/// Microphone `key` opened, asking for `p`.
pub(super) fn opened(key: u64, p: AudioProcessing) {
    // Not for a track stopped before its grant came back: `forget` has run.
    if local_track(key).is_none() {
        return;
    }
    MICS.with(|m| m.borrow_mut().insert(key, p));
}

/// Track `key` stopped.
pub(super) fn forget(key: u64) {
    let _ = MICS.try_with(|m| m.borrow_mut().remove(&key));
}

pub(crate) fn audio_processing(key: u64) -> Option<AudioProcessing> {
    MICS.with(|m| m.borrow().get(&key).copied())
}

pub(crate) fn set_audio_processing(
    key: u64,
    p: AudioProcessing,
) -> impl Future<Output = Result<(), MediaError>> + 'static {
    // Started now, as the desktop's takes effect now: the future only
    // reports the browser's answer.
    let applied = match (audio_processing(key), local_track(key)) {
        (Some(_), Some(track)) => {
            let c = MediaTrackConstraints::new();
            constrain(&c, p);
            track
                .apply_constraints_with_constraints(&c)
                .map(JsFuture::from)
                .map_err(|e| MediaError::Backend(js_err(&e)))
        }
        _ => Err(MediaError::NotSupported(
            "audio processing is for microphone tracks".into(),
        )),
    };
    async move {
        applied?
            .await
            .map_err(|e| MediaError::Backend(js_err(&e)))?;
        MICS.with(|m| {
            if let Some(v) = m.borrow_mut().get_mut(&key) {
                *v = p;
            }
        });
        Ok(())
    }
}
