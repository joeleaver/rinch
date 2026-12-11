//! Web media backend: the browser's own tracks, senders and transceivers
//! (design record `docs/design/rtc-media.md`, section 2).
//!
//! No frame passes through Rust on the way out or in: a camera is a
//! `getUserMedia` track, an app-fed source is a hidden canvas's
//! `captureStream` (video) or an `AudioContext` feeding a
//! `MediaStreamAudioDestinationNode` (audio), and a remote track plays in a
//! `<video>` ([`MediaView`](crate::media::MediaView)) or a hidden `<audio>`.
//!
//! Everything runs on the one web thread. The JS closures are owned here and
//! detached before they drop, as in `wasm.rs`.
//!
//! **`MediaStreamTrack` and `MediaStream` have an inherent `clone`**, the
//! JS `clone()` that makes a *new* track (or stream). It outranks
//! `Clone::clone`, so `track.clone()` here would hand a sender a copy that
//! `set_enabled` and `stop` never reach. Write `Clone::clone(&track)`.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::future::Future;
use std::rc::Rc;
use std::sync::atomic::Ordering;

use js_sys::{Array, Object, Reflect};
use rinch_core::dom::{NodeHandle, RenderScope};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    AudioContext, AudioContextOptions, AudioProcessingEvent, CanvasRenderingContext2d,
    HtmlAudioElement, HtmlCanvasElement, HtmlVideoElement, MediaDeviceInfo, MediaDeviceKind,
    MediaStream, MediaStreamAudioDestinationNode, MediaStreamConstraints, MediaStreamTrack,
    MediaTrackConstraints, RtcPeerConnection, RtcRtpSender, RtcRtpTransceiver,
    RtcRtpTransceiverDirection, RtcRtpTransceiverInit, RtcTrackEvent, ScriptProcessorNode,
};

use crate::RtcError;
use crate::media::{
    self, AudioQueue, AudioSourceOptions, AudioSourceWriter, CameraOptions, DeviceInfo, Direction,
    MediaError, MediaEvent, MediaKind, MediaTrack, MicrophoneOptions, VideoSourceOptions,
    VideoSourceWriter,
};
use crate::registry::{self, Event};

mod devices;
mod level;
mod processing;
pub(crate) use devices::{
    audio_output, audio_output_devices, devices, set_audio_output, watch_devices,
};
pub(crate) use level::meter_level;
pub(crate) use processing::{audio_processing, set_audio_processing};

mod local;
mod peer;
mod remote;
mod screen;
mod sources;
#[doc(hidden)]
pub mod testing;
pub(crate) use local::*;
pub(crate) use peer::*;
pub(crate) use remote::*;
pub(crate) use screen::{open_screen, screen_availability};
pub(crate) use sources::*;

type JsCallback = Closure<dyn FnMut(JsValue)>;

fn js_err(e: &JsValue) -> String {
    e.as_string()
        .or_else(|| {
            Reflect::get(e, &"message".into())
                .ok()
                .and_then(|m| m.as_string())
        })
        .unwrap_or_else(|| format!("{e:?}"))
}

fn window() -> Option<web_sys::Window> {
    web_sys::window()
}

fn document() -> Option<web_sys::Document> {
    window()?.document()
}

/// Call `obj[name](args..)`, catching a throw (web-sys's bindings for
/// `addTrack`, `addTransceiver` and friends do not).
fn call(obj: &JsValue, name: &str, args: &[&JsValue]) -> Result<JsValue, JsValue> {
    let f: js_sys::Function = Reflect::get(obj, &name.into())?.dyn_into()?;
    let a: Array = args.iter().copied().collect();
    f.apply(obj, &a)
}

/// A running frame loop. [`stop`](Self::stop) breaks it from outside: a
/// loop whose callback is never called again (a video that presents no more
/// frames) would otherwise hold its closure, and everything it captured,
/// for ever, since the closure holds itself to re-register.
struct Loop(Box<dyn Fn()>);

impl Loop {
    fn stop(&self) {
        (self.0)()
    }
}

/// The slot a self-re-registering closure lives in, and the stopper for it.
fn loop_slot<F: ?Sized + 'static>() -> (Rc<RefCell<Option<Closure<F>>>>, Loop) {
    let slot: Rc<RefCell<Option<Closure<F>>>> = Rc::new(RefCell::new(None));
    let weak = Rc::downgrade(&slot);
    let stop = Loop(Box::new(move || {
        if let Some(s) = weak.upgrade() {
            // Dropped after the current call: it may be the caller.
            let gone = s.borrow_mut().take();
            wasm_bindgen_futures::spawn_local(async move { drop(gone) });
        }
    }));
    (slot, stop)
}

/// Run `tick` on every animation frame until it returns `false` or the
/// returned [`Loop`] is stopped.
fn every_frame(tick: impl FnMut() -> bool + 'static) -> Loop {
    let (slot, stop) = loop_slot::<dyn FnMut(f64)>();
    let slot2 = slot.clone();
    let mut tick = tick;
    *slot.borrow_mut() = Some(Closure::new(move |_t: f64| {
        let again = tick();
        let next = again
            .then(|| {
                let w = window()?;
                let b = slot2.borrow();
                w.request_animation_frame(b.as_ref()?.as_ref().unchecked_ref())
                    .ok()
            })
            .flatten();
        if next.is_none() {
            let gone = slot2.borrow_mut().take();
            wasm_bindgen_futures::spawn_local(async move { drop(gone) });
        }
    }));
    let started = window().and_then(|w| {
        let b = slot.borrow();
        w.request_animation_frame(b.as_ref()?.as_ref().unchecked_ref())
            .ok()
    });
    if started.is_none() {
        slot.borrow_mut().take();
    }
    stop
}

struct LocalWeb {
    track: MediaStreamTrack,
    _on_ended: JsCallback,
    source: Option<Source>,
}

// ------------------------------------------------------------ per peer

struct Tx {
    key: u64,
    sender: u64,
    tx: RtcRtpTransceiver,
}

struct RemoteWeb {
    track: MediaStreamTrack,
    stream: MediaStream,
    audio: Option<HtmlAudioElement>,
    /// An `on_frame` read-back: its loop and its hidden `<video>`.
    frames: Option<FrameReader>,
    _closures: Vec<JsCallback>,
}

impl RemoteWeb {
    fn detach(&self) {
        self.track.set_onmute(None);
        self.track.set_onunmute(None);
        self.track.set_onended(None);
        if let Some(a) = &self.audio {
            let _ = a.pause();
            a.set_src_object(None);
            a.remove();
        }
        if let Some(f) = &self.frames {
            f.stop();
        }
    }
}

struct FrameReader {
    frames: Loop,
    video: HtmlVideoElement,
}

impl FrameReader {
    /// Break the loop (its closure holds itself, the canvas and the app's
    /// callback) and let the hidden `<video>` go.
    fn stop(&self) {
        self.frames.stop();
        let _ = self.video.pause();
        self.video.set_src_object(None);
    }
}

struct MediaPeer {
    pc: RtcPeerConnection,
    /// One stream for everything this side sends, so the far side sees one
    /// person's audio and video grouped (`RemoteTrack::stream_ids`).
    stream: MediaStream,
    txs: Vec<Tx>,
    senders: HashMap<u64, RtcRtpSender>,
    remotes: HashMap<u64, RemoteWeb>,
    _closures: Vec<JsCallback>,
}
