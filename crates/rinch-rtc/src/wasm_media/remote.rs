//! Remote tracks' playback and frames on the web, and `MediaView`'s
//! `<video>`.

use super::*;

fn remote_audio(p: u64, k: u64) -> Option<HtmlAudioElement> {
    with_peer(p, |peer| peer.remotes.get(&k).and_then(|r| r.audio.clone())).flatten()
}

pub(crate) fn set_remote_volume(p: u64, k: u64, v: f32) {
    if let Some(a) = remote_audio(p, k) {
        a.set_volume(v as f64);
    }
}

/// Nothing to do on the web: the `<audio>` element is made and `on_track`
/// runs in one task, so a pause there comes before any playback.
pub(crate) fn remote_announced(_p: u64, _k: u64) {}

pub(crate) fn set_remote_playing(p: u64, k: u64, playing: bool) {
    if let Some(a) = remote_audio(p, k) {
        if playing {
            start_playing(p, &a);
        } else {
            let _ = a.pause();
        }
    }
}

/// Read a remote video track back: a hidden `<video>` drawn into a canvas
/// on each animation frame that has a new video frame. Costly; for tests
/// and analysis.
pub(crate) fn on_remote_frame(p: u64, k: u64, cb: media::FrameCallback) {
    let Some(stream) = with_peer(p, |peer| {
        let r = peer.remotes.get_mut(&k)?;
        if let Some(old) = r.frames.take() {
            old.stop();
        }
        Some(Clone::clone(&r.stream))
    })
    .flatten() else {
        return;
    };
    let Some(doc) = document() else { return };
    let Ok(video) = doc.create_element("video") else {
        return;
    };
    let video: HtmlVideoElement = video.unchecked_into();
    video.set_muted(true);
    video.set_autoplay(true);
    let _ = video.set_attribute("playsinline", "");
    video.set_src_object(Some(&stream));
    let _ = video.play();
    let Ok(canvas) = doc.create_element("canvas") else {
        return;
    };
    let canvas: HtmlCanvasElement = canvas.unchecked_into();
    let ctx_opts = Object::new();
    let _ = Reflect::set(&ctx_opts, &"willReadFrequently".into(), &JsValue::TRUE);
    let Some(ctx) = canvas
        .get_context_with_context_options("2d", &ctx_opts)
        .ok()
        .flatten()
        .and_then(|c| c.dyn_into::<CanvasRenderingContext2d>().ok())
    else {
        return;
    };
    let mut cb = cb;
    let v2 = video.clone();
    let frames = every_video_frame(video.clone(), move || {
        let (w, h) = (v2.video_width(), v2.video_height());
        if w == 0 || h == 0 {
            return true;
        }
        if canvas.width() != w || canvas.height() != h {
            canvas.set_width(w);
            canvas.set_height(h);
        }
        if ctx
            .draw_image_with_html_video_element(&v2, 0.0, 0.0)
            .is_err()
        {
            return true;
        }
        if let Ok(img) = ctx.get_image_data(0.0, 0.0, w as f64, h as f64) {
            cb(&img.data(), w, h);
        }
        true
    });
    let mut reader = Some(FrameReader { frames, video });
    with_peer(p, |peer| {
        if let Some(r) = peer.remotes.get_mut(&k) {
            r.frames = reader.take();
        }
    });
    // The track or the peer went meanwhile: nothing would stop it later.
    if let Some(r) = reader {
        r.stop();
    }
}

/// Run `tick` once per new video frame `video` presents, until it returns
/// `false`: `requestVideoFrameCallback` where the browser has it (a live
/// stream's `currentTime` advances with the clock, frames or not, so it
/// cannot tell a new frame), else every animation frame.
fn every_video_frame(video: HtmlVideoElement, tick: impl FnMut() -> bool + 'static) -> Loop {
    let has_rvfc = Reflect::get(&video, &"requestVideoFrameCallback".into())
        .map(|f| f.is_function())
        .unwrap_or(false);
    if !has_rvfc {
        return every_frame(tick);
    }
    let (slot, stop) = loop_slot::<dyn FnMut(JsValue, JsValue)>();
    let (slot2, v2) = (slot.clone(), video.clone());
    let mut tick = tick;
    *slot.borrow_mut() = Some(Closure::new(move |_now: JsValue, _meta: JsValue| {
        let again = tick() && {
            let b = slot2.borrow();
            b.as_ref()
                .map(|c| call(&v2, "requestVideoFrameCallback", &[c.as_ref()]).is_ok())
                .unwrap_or(false)
        };
        if !again {
            let gone = slot2.borrow_mut().take();
            wasm_bindgen_futures::spawn_local(async move { drop(gone) });
        }
    }));
    let started = {
        let b = slot.borrow();
        b.as_ref()
            .map(|c| call(&video, "requestVideoFrameCallback", &[c.as_ref()]).is_ok())
            .unwrap_or(false)
    };
    if !started {
        slot.borrow_mut().take();
    }
    stop
}

// ------------------------------------------------------------- the view

fn view_track(t: &MediaTrack) -> Option<MediaStreamTrack> {
    match t {
        MediaTrack::None => None,
        MediaTrack::Local(l) => local_track(l.key()),
        MediaTrack::Remote(r) => with_peer(r.peer, |p| {
            p.remotes.get(&r.key).map(|x| Clone::clone(&x.track))
        })
        .flatten(),
    }
}

/// A `<video autoplay playsinline muted>`; once it is in the page, found by
/// its `data-rtc-view` attribute (rinch-web has no `NodeHandle`-to-element
/// API), its `srcObject` is set to a stream holding the track.
pub(crate) fn create_view(scope: &mut RenderScope, view_id: &str, t: &MediaTrack) -> NodeHandle {
    let el = scope.create_element("video");
    el.set_attribute("data-rtc-view", view_id);
    el.set_attribute("autoplay", "");
    el.set_attribute("playsinline", "");
    el.set_attribute("muted", "");
    let Some(track) = view_track(t) else {
        return el;
    };
    let own: Array = [JsValue::from(track)].into_iter().collect();
    let Ok(stream) = MediaStream::new_with_tracks(&own) else {
        return el;
    };
    let selector = format!("[data-rtc-view=\"{view_id}\"]");
    // The element once found, so unmounting can let go of the track.
    let shown: Rc<RefCell<Option<HtmlVideoElement>>> = Rc::default();
    let shown2 = shown.clone();
    // Mounting is not synchronous on every path: look for it each frame,
    // for up to ~5 s.
    let mut frames = 0u32;
    let lookup = every_frame(move || {
        frames += 1;
        let found = document()
            .and_then(|d| d.query_selector(&selector).ok().flatten())
            .and_then(|e| e.dyn_into::<HtmlVideoElement>().ok());
        match found {
            Some(video) => {
                // Muted: an unmuted <video> may be refused autoplay, and
                // remote audio has its own element. The `muted` attribute
                // already does it in Chrome and Firefox here (rinch-web sets
                // it before the element is connected; measured: removing
                // this line changes no test); the property is set too, for
                // a DOM that does not carry the attribute through.
                video.set_muted(true);
                video.set_src_object(Some(&stream));
                let _ = video.play();
                *shown2.borrow_mut() = Some(video);
                false
            }
            None => frames < 300,
        }
    });
    // Unmounted: stop looking, and clear `srcObject` so the element (which
    // the page may keep a while) does not hold the track.
    scope.on_cleanup(move || {
        lookup.stop();
        if let Some(v) = shown.borrow_mut().take() {
            let _ = v.pause();
            v.set_src_object(None);
        }
    });
    el
}
