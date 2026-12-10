//! `MediaView` on the desktop: a div fed through rinch-core's named
//! video sink.

use super::*;

thread_local! {
    /// View id → its element and what it shows (main thread).
    static VIEWS: RefCell<HashMap<String, NodeHandle>> = RefCell::new(HashMap::new());
}

pub(super) fn view_ready(ids: &[String]) {
    VIEWS.with(|v| {
        for id in ids {
            if let Some(el) = v.borrow().get(id) {
                el.set_attribute("data-viewport-ready", "true");
                el.set_style("background-color", "transparent");
            }
        }
    });
}

/// A div carrying `data-viewport` (the compositor's key for a video surface)
/// and `data-rtc-view` (the same identity the web's `<video>` carries), fed
/// through rinch-core's named video sink. Black until the first frame.
pub(crate) fn create_view(scope: &mut RenderScope, view_id: &str, t: &MediaTrack) -> NodeHandle {
    let el = scope.create_element("div");
    el.set_attribute("data-rtc-view", view_id);
    el.set_attribute("data-viewport", view_id);
    el.set_attribute("data-viewport-ready", "false");
    el.set_style("pointer-events", "none");
    let Some(sink) = rinch_core::video_sink::create_video_sink(view_id) else {
        // No shell (a test, a headless tool): nothing to draw into.
        return el;
    };
    let id = view_id.to_string();
    let attached = match t {
        MediaTrack::None => false,
        MediaTrack::Local(l) => local_source(l.key())
            .and_then(|s| {
                s.views
                    .lock()
                    .ok()
                    .map(|mut v| v.push((id.clone(), sink.clone())))
            })
            .is_some(),
        MediaTrack::Remote(r) => remote(r.peer, r.key)
            .and_then(|s| {
                s.shown.store(false, Ordering::Release);
                s.views
                    .lock()
                    .ok()
                    .map(|mut v| v.push((id.clone(), sink.clone())))
            })
            .is_some(),
    };
    if !attached {
        return el;
    }
    VIEWS.with(|v| v.borrow_mut().insert(id.clone(), el.clone()));
    let track = t.clone();
    scope.on_cleanup(move || {
        VIEWS.with(|v| v.borrow_mut().remove(&id));
        // The sink goes with its last clone, which unregisters the surface.
        match &track {
            MediaTrack::Local(l) => {
                if let Some(s) = local_source(l.key())
                    && let Ok(mut v) = s.views.lock()
                {
                    v.retain(|(vid, _)| *vid != id);
                }
            }
            MediaTrack::Remote(r) => {
                if let Some(s) = remote(r.peer, r.key)
                    && let Ok(mut v) = s.views.lock()
                {
                    v.retain(|(vid, _)| *vid != id);
                }
            }
            MediaTrack::None => {}
        }
    });
    el
}
