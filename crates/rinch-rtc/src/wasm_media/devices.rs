//! Devices on the web (#3206): the pickers' lists from `enumerateDevices`,
//! the output remote audio plays on (`setSinkId` on every remote
//! `<audio>`), and `devicechange`.

use super::*;

thread_local! {
    /// The chosen output (`None`: the default, sink id "").
    static SINK: RefCell<Option<String>> = const { RefCell::new(None) };
    /// The `devicechange` listener while something watches.
    static WATCH: RefCell<Option<Closure<dyn FnMut()>>> = const { RefCell::new(None) };
}

async fn enumerate(want: MediaDeviceKind) -> Vec<DeviceInfo> {
    let Some(devices) = window().and_then(|w| w.navigator().media_devices().ok()) else {
        return Vec::new();
    };
    let Ok(promise) = devices.enumerate_devices() else {
        return Vec::new();
    };
    let Ok(list) = JsFuture::from(promise).await else {
        return Vec::new();
    };
    // The spec has the browser list the system's default first in each
    // kind (Chrome's first is its `"default"` entry, which follows the
    // system's choice).
    Array::from(&list)
        .iter()
        .filter_map(|d| d.dyn_into::<MediaDeviceInfo>().ok())
        .filter(|d| d.kind() == want)
        .enumerate()
        .map(|(i, d)| DeviceInfo {
            id: d.device_id(),
            name: d.label(),
            is_default: i == 0,
        })
        .collect()
}

pub(crate) async fn devices(kind: MediaKind) -> Vec<DeviceInfo> {
    enumerate(match kind {
        MediaKind::Audio => MediaDeviceKind::Audioinput,
        MediaKind::Video => MediaDeviceKind::Videoinput,
    })
    .await
}

pub(crate) async fn audio_output_devices() -> Vec<DeviceInfo> {
    enumerate(MediaDeviceKind::Audiooutput).await
}

/// `el.setSinkId(id)`, through Reflect: web-sys has it only behind
/// `web_sys_unstable_apis`, and Firefox before 116 and older Safari lack it.
/// `None` when the browser has no `setSinkId`.
fn set_sink(el: &web_sys::Element, id: &str) -> Option<Result<js_sys::Promise, JsValue>> {
    let f = Reflect::get(el, &JsValue::from_str("setSinkId"))
        .ok()?
        .dyn_into::<js_sys::Function>()
        .ok()?;
    Some(
        f.call1(el, &JsValue::from_str(id))
            .and_then(|p| p.dyn_into::<js_sys::Promise>()),
    )
}

fn remote_audio() -> Vec<web_sys::Element> {
    let Some(list) = document().and_then(|d| d.query_selector_all("[data-rinch-rtc-audio]").ok())
    else {
        return Vec::new();
    };
    (0..list.length())
        .filter_map(|i| list.item(i)?.dyn_into::<web_sys::Element>().ok())
        .collect()
}

/// Point every remote `<audio>` at `sink` ("" is the default).
async fn apply(sink: &str) -> Result<(), MediaError> {
    for el in remote_audio() {
        match set_sink(&el, sink) {
            None if sink.is_empty() => {}
            None => {
                return Err(MediaError::NotSupported(
                    "this browser cannot choose the audio output (no setSinkId)".into(),
                ));
            }
            Some(Err(e)) => return Err(sink_error(e)),
            Some(Ok(p)) => {
                JsFuture::from(p).await.map_err(sink_error)?;
            }
        }
    }
    Ok(())
}

fn sink_error(e: JsValue) -> MediaError {
    let name = Reflect::get(&e, &JsValue::from_str("name"))
        .ok()
        .and_then(|n| n.as_string())
        .unwrap_or_default();
    let msg = format!("{e:?}");
    match name.as_str() {
        "NotFoundError" => MediaError::DeviceNotFound(msg),
        "NotAllowedError" => MediaError::PermissionDenied,
        _ => MediaError::Backend(msg),
    }
}

/// Whether this browser's media elements have `setSinkId`.
fn sink_supported() -> bool {
    js_sys::Reflect::get(&js_sys::global(), &JsValue::from_str("HTMLMediaElement"))
        .and_then(|c| Reflect::get(&c, &JsValue::from_str("prototype")))
        .and_then(|p| Reflect::has(&p, &JsValue::from_str("setSinkId")))
        .unwrap_or(false)
}

pub(crate) async fn set_audio_output(device: Option<String>) -> Result<(), MediaError> {
    if device.is_some() && !sink_supported() {
        return Err(MediaError::NotSupported(
            "this browser cannot choose the audio output (no setSinkId)".into(),
        ));
    }
    if let Some(id) = &device
        && !audio_output_devices().await.iter().any(|d| &d.id == id)
    {
        return Err(MediaError::DeviceNotFound(format!(
            "no audio output {id:?}"
        )));
    }
    // Chosen first, so an `<audio>` created while this waits takes it
    // too (`play_audio` reads it).
    let old = SINK.with(|s| s.replace(device.clone()));
    if let Err(e) = apply(device.as_deref().unwrap_or("")).await {
        SINK.with(|s| *s.borrow_mut() = old.clone());
        let _ = apply(old.as_deref().unwrap_or("")).await;
        return Err(e);
    }
    Ok(())
}

pub(crate) fn audio_output() -> Option<String> {
    SINK.with(|s| s.borrow().clone())
}

/// Give a new remote `<audio>` the chosen output.
pub(super) fn sink_new(el: &web_sys::Element) {
    let Some(id) = audio_output() else { return };
    if let Some(Ok(p)) = set_sink(el, &id) {
        wasm_bindgen_futures::spawn_local(async move {
            if let Err(e) = JsFuture::from(p).await {
                tracing::warn!("rinch-rtc: setSinkId({id:?}) on a new remote <audio>: {e:?}");
            }
        });
    }
}

/// The lists changed: drop a chosen output that left them (back to the
/// default, and tell the app), then tell the app's listeners.
async fn changed() {
    if let Some(id) = audio_output()
        && !audio_output_devices().await.iter().any(|d| d.id == id)
        && audio_output().as_deref() == Some(id.as_str())
    {
        SINK.with(|s| *s.borrow_mut() = None);
        if let Err(e) = apply("").await {
            tracing::warn!("rinch-rtc: resetting the audio output: {e}");
        }
        crate::media::tell_output_lost(id);
    }
    crate::media::tell_devices_changed();
}

pub(crate) fn watch_devices(on: bool) {
    let Some(md) = window().and_then(|w| w.navigator().media_devices().ok()) else {
        return;
    };
    WATCH.with(|w| {
        let mut w = w.borrow_mut();
        match (on, w.is_some()) {
            (true, false) => {
                let cb = Closure::<dyn FnMut()>::new(|| {
                    wasm_bindgen_futures::spawn_local(changed());
                });
                let _ = md
                    .add_event_listener_with_callback("devicechange", cb.as_ref().unchecked_ref());
                *w = Some(cb);
            }
            (false, true) => {
                if let Some(cb) = w.take() {
                    let _ = md.remove_event_listener_with_callback(
                        "devicechange",
                        cb.as_ref().unchecked_ref(),
                    );
                }
            }
            _ => {}
        }
    });
}
