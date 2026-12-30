//! `MediaView` on the desktop: a div fed through rinch-core's named
//! video sink.

use super::*;

thread_local! {
    /// View id → its element and what it shows (this thread's views).
    static VIEWS: RefCell<HashMap<String, NodeHandle>> = RefCell::new(HashMap::new());
}

/// One view: its id, its sink, and the thread its element is on. A remote
/// track may be shown by a view of another thread than its peer's.
struct View {
    id: String,
    sink: VideoFrameSink,
    home: Home,
}

/// The views of one track (a local track's self-views, or a remote
/// track's): their sinks, and whether they have been told a frame exists.
///
/// A view is black (`data-viewport-ready="false"`, which the compositor
/// does not paint) until [`view_ready`] runs for it, after its first frame.
/// `shown` is reset by [`Views::add`] under the list's lock, so a frame
/// delivered after a view is added always readies it: a reset outside the
/// lock could be overtaken by a delivery that readied only the older views
/// and set `shown`, leaving the new one black for good.
#[derive(Default)]
pub(crate) struct Views {
    list: Mutex<Vec<View>>,
    shown: AtomicBool,
}

impl Views {
    pub(crate) fn add(&self, id: String, sink: VideoFrameSink) {
        if let Ok(mut v) = self.list.lock() {
            v.push(View {
                id,
                sink,
                home: Home::current(),
            });
            self.shown.store(false, Ordering::Release);
        }
    }

    pub(crate) fn remove(&self, id: &str) {
        if let Ok(mut v) = self.list.lock() {
            v.retain(|view| view.id != id);
        }
    }

    pub(crate) fn clear(&self) {
        if let Ok(mut v) = self.list.lock() {
            v.clear();
        }
    }

    /// A view is waiting for its first frame. A still local source pushes
    /// no new frame, so its pump shows the last one again.
    pub(crate) fn waiting(&self) -> bool {
        !self.shown.load(Ordering::Acquire)
    }

    /// A frame to every view. The first since a view was added readies
    /// them, each on the thread where its element is.
    pub(crate) fn deliver(&self, rgba: &[u8], w: u32, h: u32) {
        let Ok(v) = self.list.lock() else { return };
        for view in v.iter() {
            (view.sink)(rgba, w, h);
        }
        if !v.is_empty() && !self.shown.swap(true, Ordering::AcqRel) {
            for view in v.iter() {
                let id = view.id.clone();
                view.home.run(move || view_ready(&id));
            }
        }
    }
}

fn view_ready(id: &str) {
    VIEWS.with(|v| {
        if let Some(el) = v.borrow().get(id) {
            el.set_attribute("data-viewport-ready", "true");
            el.set_style("background-color", "transparent");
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
            .map(|s| s.views.add(id.clone(), sink.clone()))
            .is_some(),
        MediaTrack::Remote(r) => remote(r.peer, r.key)
            .map(|s| s.views.add(id.clone(), sink.clone()))
            .is_some(),
    };
    if !attached {
        return el;
    }
    VIEWS.with(|v| v.borrow_mut().insert(id.clone(), el.clone()));
    let track = t.clone();
    scope.on_cleanup(move || {
        // `try_with`: a scope torn down as its thread ends finds no table.
        let el = VIEWS.try_with(|v| v.borrow_mut().remove(&id));
        drop(el);
        // The sink goes with its last clone, which unregisters the surface.
        match &track {
            MediaTrack::Local(l) => {
                if let Some(s) = local_source(l.key()) {
                    s.views.remove(&id);
                }
            }
            MediaTrack::Remote(r) => {
                if let Some(s) = remote(r.peer, r.key) {
                    s.views.remove(&id);
                }
            }
            MediaTrack::None => {}
        }
    });
    el
}
