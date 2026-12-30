//! Local tracks on the web: what keeps each one's source running,
//! `getUserMedia` for cameras and microphones, and enabling and
//! stopping a track.

use super::*;

/// What keeps an app-fed source running.
pub(super) enum Source {
    /// A hidden canvas painted from the writer's latest frame by a timer.
    Canvas {
        timer: i32,
        _tick: Closure<dyn FnMut()>,
    },
    /// An AudioContext pulling from the writer's queue.
    Audio {
        ctx: AudioContext,
        node: web_sys::AudioNode,
        _process: Option<JsCallback>,
        timer: Option<i32>,
        _pump: Option<Closure<dyn FnMut()>>,
        /// The context's `statechange` handler (drops the gesture listener
        /// once it runs).
        _on_state: JsCallback,
        /// While the browser holds the context: the window listener that
        /// resumes it on the page's next click, tap or key press.
        gesture: Rc<RefCell<Option<JsCallback>>>,
    },
}

pub(super) const GESTURES: [&str; 3] = ["pointerdown", "keydown", "touchend"];

pub(super) fn remove_gesture_listener(cb: &JsCallback) {
    if let Some(w) = window() {
        for ev in GESTURES {
            let _ = w.remove_event_listener_with_callback_and_bool(
                ev,
                cb.as_ref().unchecked_ref(),
                true,
            );
        }
    }
}

/// Let a promise settle with nothing listening, without the browser
/// reporting an unhandled rejection (a `resume()` that `close()` overtook).
pub(super) fn quiet(p: Result<js_sys::Promise, JsValue>) {
    if let Ok(p) = p {
        wasm_bindgen_futures::spawn_local(async move {
            let _ = JsFuture::from(p).await;
        });
    }
}

thread_local! {
    pub(super) static LOCAL_WEB: RefCell<HashMap<u64, LocalWeb>> = RefCell::new(HashMap::new());
    pub(super) static PEERS: RefCell<HashMap<u64, MediaPeer>> = RefCell::new(HashMap::new());
}

pub(super) fn local_track(key: u64) -> Option<MediaStreamTrack> {
    LOCAL_WEB.with(|l| l.borrow().get(&key).map(|w| Clone::clone(&w.track)))
}

/// Keep `track` for local track `key`, or stop it if the handle is gone or a
/// `shutdown()` ended it.
pub(super) fn keep_local(key: u64, track: MediaStreamTrack, source: Option<Source>) {
    if !media::local_live(key) {
        track.stop();
        if let Some(s) = source {
            stop_source(s);
        }
        return;
    }
    let on_ended = Closure::<dyn FnMut(JsValue)>::new(move |_e: JsValue| {
        // The device went away (unplugged, permission revoked).
        media::local_ended(key);
    });
    track.set_onended(Some(on_ended.as_ref().unchecked_ref()));
    let old = LOCAL_WEB.with(|l| {
        l.borrow_mut().insert(
            key,
            LocalWeb {
                track,
                _on_ended: on_ended,
                source,
            },
        )
    });
    if let Some(old) = old {
        release(old);
    }
}

fn stop_source(s: Source) {
    let Some(w) = window() else { return };
    match s {
        Source::Canvas { timer, .. } => w.clear_interval_with_handle(timer),
        Source::Audio {
            ctx,
            node,
            timer,
            gesture,
            ..
        } => {
            if let Some(t) = timer {
                w.clear_interval_with_handle(t);
            }
            if let Some(p) = node.dyn_ref::<ScriptProcessorNode>() {
                p.set_onaudioprocess(None);
            }
            ctx.set_onstatechange(None);
            if let Some(g) = gesture.borrow_mut().take() {
                remove_gesture_listener(&g);
            }
            let _ = node.disconnect();
            quiet(ctx.close());
        }
    }
}

/// Stop a local track's browser side. Its closures are dropped after the
/// current call: this may run inside one of them (an `on_ended` that drops
/// the last handle).
fn release(mut w: LocalWeb) {
    w.track.set_onended(None);
    w.track.stop();
    if let Some(s) = w.source.take() {
        stop_source(s);
    }
    wasm_bindgen_futures::spawn_local(async move { drop(w) });
}

pub(super) fn gum_error(e: &JsValue) -> MediaError {
    let name = Reflect::get(e, &"name".into())
        .ok()
        .and_then(|n| n.as_string())
        .unwrap_or_default();
    match name.as_str() {
        "NotAllowedError" | "SecurityError" => MediaError::PermissionDenied,
        "NotFoundError" | "OverconstrainedError" => MediaError::DeviceNotFound(js_err(e)),
        "NotReadableError" | "AbortError" => MediaError::DeviceInUse,
        "TypeError" => MediaError::NotSupported(js_err(e)),
        _ => MediaError::Backend(js_err(e)),
    }
}

async fn get_user_media(constraints: MediaStreamConstraints) -> Result<MediaStream, MediaError> {
    let devices = window()
        .ok_or_else(|| MediaError::NotSupported("no window".into()))?
        .navigator()
        .media_devices()
        .map_err(|_| {
            MediaError::NotSupported("navigator.mediaDevices (needs a secure context)".into())
        })?;
    let promise = devices
        .get_user_media_with_constraints(&constraints)
        .map_err(|e| gum_error(&e))?;
    JsFuture::from(promise)
        .await
        .map(|s| s.unchecked_into())
        .map_err(|e| gum_error(&e))
}

pub(super) fn first_track(stream: &MediaStream, kind: MediaKind) -> Option<MediaStreamTrack> {
    let tracks = match kind {
        MediaKind::Audio => stream.get_audio_tracks(),
        MediaKind::Video => stream.get_video_tracks(),
    };
    tracks.get(0).dyn_into().ok()
}

/// Ask for `constraints` and keep the first `kind` track for local track
/// `key` (see [`request_with`]).
fn request(
    key: u64,
    constraints: MediaStreamConstraints,
    kind: MediaKind,
) -> impl Future<Output = Result<(), MediaError>> + 'static {
    request_with(key, kind, get_user_media(constraints), |_| ())
}

/// Wait for `stream` and keep its first `kind` track for local track `key`,
/// `prepare`d first. The request runs in its own task, not in the returned
/// future: a future dropped while the permission prompt (or the screen
/// picker) is open, its component unmounted, must not leave the device the
/// browser grants later running. `keep_local` stops a track whose
/// `LocalTrack` is gone.
pub(super) fn request_with(
    key: u64,
    kind: MediaKind,
    stream: impl Future<Output = Result<MediaStream, MediaError>> + 'static,
    prepare: impl FnOnce(&MediaStreamTrack) + 'static,
) -> impl Future<Output = Result<(), MediaError>> + 'static {
    let (tx, rx) = oneshot();
    wasm_bindgen_futures::spawn_local(async move {
        let result = async {
            let stream = stream.await?;
            let track = first_track(&stream, kind)
                .ok_or_else(|| MediaError::DeviceNotFound(format!("no {kind:?} track")))?;
            // Any other tracks the stream carries are not ours to keep.
            for t in stream.get_tracks().iter() {
                if let Ok(t) = t.dyn_into::<MediaStreamTrack>()
                    && !Object::is(&t, &track)
                {
                    t.stop();
                }
            }
            prepare(&track);
            keep_local(key, track, None);
            Ok(())
        }
        .await;
        tx.send(result);
    });
    async move {
        rx.await
            .unwrap_or_else(|| Err(MediaError::Backend("the request was dropped".into())))
    }
}

pub(crate) fn open_camera(
    key: u64,
    o: CameraOptions,
) -> impl Future<Output = Result<(), MediaError>> + 'static {
    let video = MediaTrackConstraints::new();
    video.set_width_i32(o.width as i32);
    video.set_height_i32(o.height as i32);
    video.set_frame_rate_f64(o.fps as f64);
    if let Some(d) = &o.device {
        let exact = Object::new();
        let _ = Reflect::set(&exact, &"exact".into(), &d.into());
        video.set_device_id(&exact);
    }
    let c = MediaStreamConstraints::new();
    c.set_video(&video);
    request(key, c, MediaKind::Video)
}

pub(crate) fn open_microphone(
    key: u64,
    o: MicrophoneOptions,
) -> impl Future<Output = Result<(), MediaError>> + 'static {
    let c = MediaStreamConstraints::new();
    let audio = MediaTrackConstraints::new();
    if let Some(d) = &o.device {
        let exact = Object::new();
        let _ = Reflect::set(&exact, &"exact".into(), &d.into());
        audio.set_device_id(&exact);
    }
    processing::constrain(&audio, o.processing);
    c.set_audio(&audio);
    let opened = request(key, c, MediaKind::Audio);
    async move {
        opened.await?;
        processing::opened(key, o.processing);
        Ok(())
    }
}

/// A one-shot channel on the one web thread.
struct OneShot<T> {
    value: Option<T>,
    closed: bool,
    waker: Option<std::task::Waker>,
}

struct OneTx<T>(Rc<RefCell<OneShot<T>>>);
struct OneRx<T>(Rc<RefCell<OneShot<T>>>);

fn oneshot<T>() -> (OneTx<T>, OneRx<T>) {
    let s = Rc::new(RefCell::new(OneShot {
        value: None,
        closed: false,
        waker: None,
    }));
    (OneTx(s.clone()), OneRx(s))
}

impl<T> OneTx<T> {
    fn send(self, v: T) {
        let w = {
            let mut s = self.0.borrow_mut();
            s.value = Some(v);
            s.waker.take()
        };
        if let Some(w) = w {
            w.wake();
        }
    }
}

impl<T> Drop for OneTx<T> {
    fn drop(&mut self) {
        let w = {
            let mut s = self.0.borrow_mut();
            s.closed = true;
            s.waker.take()
        };
        if let Some(w) = w {
            w.wake();
        }
    }
}

impl<T> Future for OneRx<T> {
    type Output = Option<T>;
    fn poll(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<T>> {
        let mut s = self.0.borrow_mut();
        if let Some(v) = s.value.take() {
            return std::task::Poll::Ready(Some(v));
        }
        if s.closed {
            return std::task::Poll::Ready(None);
        }
        s.waker = Some(cx.waker().clone());
        std::task::Poll::Pending
    }
}

/// Whether the browser holds this local track's source until a gesture
/// (an app-fed audio source whose AudioContext is suspended).
pub(crate) fn waiting_for_gesture(key: u64) -> bool {
    LOCAL_WEB.with(|l| {
        l.borrow().get(&key).is_some_and(|w| {
            matches!(&w.source, Some(Source::Audio { ctx, .. })
                if ctx.state() == web_sys::AudioContextState::Suspended)
        })
    })
}

pub(crate) fn set_local_enabled(key: u64, enabled: bool) {
    if let Some(t) = local_track(key) {
        t.set_enabled(enabled);
    }
}

pub(crate) fn stop_local(key: u64) {
    processing::forget(key);
    // `try_with`: a track dropped during thread exit has nothing left to stop.
    let gone = LOCAL_WEB
        .try_with(|l| l.borrow_mut().remove(&key))
        .ok()
        .flatten();
    if let Some(w) = gone {
        release(w);
    }
}
