//! `NodeHandle::bounds_signal()` on the web (issue #1781).
//!
//! Desktop refreshes every registered bounds signal after each layout pass
//! (`RinchApp::refresh_bounds_signals`). The browser lays out on its own, so
//! rinch-web watches what can move a watched element and refreshes the signals
//! from `getBoundingClientRect()` in the next animation frame:
//!
//! - the element's own resize (a `ResizeObserver` over every watched element —
//!   this is also what sees a size a CSS animation or a `:hover` rule changes),
//! - any DOM write (a `MutationObserver` on the document: a sibling inserted
//!   above, a class flipped, text changed — each can move a box without
//!   resizing it),
//! - a scroll of anything (a capturing `scroll` listener on the document),
//! - a window resize, a `visualViewport` resize (a classic page scrollbar
//!   appearing or going, which changes `clientWidth`/`clientHeight` and fires
//!   no window `resize`, #3675), an image `load` (captured), the end of a
//!   transition or an animation, and `document.fonts` finishing a load.
//!
//! No DOM write or scroll inside a **shadow root** (an island mounted in one)
//! reaches a listener on the document, so the roots the watched elements are
//! in, and those around them, are observed as the document is (#4021,
//! [`Installed::follow_roots`]).
//!
//! The same refresh publishes the viewport size
//! (`documentElement.clientWidth/clientHeight`) to every document with a
//! `NodeHandle::viewport_signal()` (issue #3662), [`watch_viewport`] keeping
//! the listeners installed for it, and each watched element's
//! `scrollWidth/scrollHeight` to its `NodeHandle::scroll_size_signal()`s
//! (#3675), as its `clientWidth/clientHeight` to its
//! `NodeHandle::client_size_signal()`s (#4021): [`watch`] is how every kind of
//! signal starts watching an element, and it stays watched while it has a
//! signal of any kind. A change of
//! scroll size alone is seen by the same observers (a DOM write, a load, a
//! scroll): the `ResizeObserver` sees only the element's own box. Each
//! watched element's computed `direction` goes the same way to its
//! `NodeHandle::computed_rtl_signal()`s (#3735), one `getComputedStyle` per
//! such element per refresh; a flip is seen when a DOM write (a `dir` or
//! class flipped, a `<style>` edited) or a window resize (a width media
//! query) causes it, not when a CSSOM call alone does.
//!
//! Every one of those only schedules one refresh per frame. The observers and
//! listeners exist only while something is watched: they are installed by the
//! first [`watch`] and removed by the refresh that finds no registered signal
//! left (and no viewport signal), so a page with neither pays nothing.
//!
//! Not seen, or seen late:
//! - a box moved by a `:hover` rule without resizing, and the frames in the
//!   middle of a transition or animation that moves (not resizes) a box — the
//!   rect is refreshed when it ends;
//! - a scroll or a DOM write in a shadow root the element is only slotted
//!   into. The element's own resize still is seen;
//! - a change reaches the signal in the frame **after** it happens (the
//!   observers report after layout, the refresh is the next frame), not in the
//!   frame that paints it, as desktop's post-layout refresh does.
//!
//! Cost while anything is watched: every DOM write anywhere in the page makes a
//! mutation record and asks for a refresh (one per frame however many).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

/// The observers and listeners, alive while anything is watched.
struct Installed {
    resize: web_sys::ResizeObserver,
    mutation: web_sys::MutationObserver,
    /// `(target, event, capture)` for each listener added with [`Self::wake`].
    listeners: Vec<(web_sys::EventTarget, &'static str, bool)>,
    /// The shadow roots observed beside the document.
    roots: Vec<web_sys::ShadowRoot>,
    /// Schedules a refresh; shared by the observers and every listener.
    wake: Closure<dyn FnMut()>,
}

/// What is listened for, capturing, on the document and on each shadow root a
/// watched element is in.
const ROOT_EVENTS: [&str; 4] = ["scroll", "load", "transitionend", "animationend"];

impl Installed {
    /// Observe the DOM writes under `root`.
    fn observe_writes(&self, root: &web_sys::Node) {
        let init = web_sys::MutationObserverInit::new();
        init.set_subtree(true);
        init.set_child_list(true);
        init.set_attributes(true);
        init.set_character_data(true);
        let _ = self.mutation.observe_with_options(root, &init);
    }

    /// Observe the shadow roots the elements of `watched` are in now, nested
    /// ones and all, and no others. Run by each refresh: an element's first
    /// one comes a frame after it is watched, when it is mounted, and one
    /// mounted later resizes.
    fn follow_roots<'a>(&mut self, watched: impl Iterator<Item = &'a web_sys::Element>) {
        let mut roots: Vec<web_sys::ShadowRoot> = Vec::new();
        for el in watched.filter(|el| el.is_connected()) {
            let mut root = el.get_root_node();
            while let Some(shadow) = root.dyn_ref::<web_sys::ShadowRoot>() {
                if roots.contains(shadow) {
                    break;
                }
                roots.push(shadow.clone());
                root = shadow.host().get_root_node();
            }
        }
        let before = std::mem::replace(&mut self.roots, roots);
        let wake = self.wake.as_ref().unchecked_ref();
        let mut left = false;
        for root in before.iter().filter(|r| !self.roots.contains(r)) {
            left = true;
            for event in ROOT_EVENTS {
                let _ = root.remove_event_listener_with_callback_and_bool(event, wake, true);
            }
        }
        if left {
            // An observer lets go of all its targets or none. What it had yet
            // to report is measured by the refresh this runs in.
            self.mutation.disconnect();
            if let Some(document) = web_sys::window().and_then(|w| w.document()) {
                self.observe_writes(&document);
            }
        }
        for root in &self.roots {
            let new = !before.contains(root);
            if new {
                for event in ROOT_EVENTS {
                    let _ = root.add_event_listener_with_callback_and_bool(event, wake, true);
                }
            }
            if new || left {
                self.observe_writes(root);
            }
        }
    }
}

#[derive(Default)]
struct State {
    /// The watched elements by `(doc_key, node_id)` — the key their signals
    /// are registered under.
    watched: HashMap<(u64, u64), web_sys::Element>,
    /// The documents with a viewport signal (#3662).
    viewports: HashSet<u64>,
    installed: Option<Installed>,
    frame_pending: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// Start refreshing the bounds signals registered for `node_id` of the
/// document `doc_key` (called by `WebDocument::watch_bounds`, under the
/// document borrow: nothing here runs app code).
///
/// Called on every `bounds_signal()` call; a node already watched costs one
/// lookup and schedules nothing.
pub(crate) fn watch(doc_key: u64, node_id: u64, el: &web_sys::Element) {
    let new = STATE.with(|s| {
        let mut s = s.borrow_mut();
        if s.watched.contains_key(&(doc_key, node_id)) {
            return false;
        }
        if s.installed.is_none() {
            s.installed = install();
        }
        if let Some(i) = &s.installed {
            i.resize.observe(el);
        }
        s.watched.insert((doc_key, node_id), el.clone());
        true
    });
    if new {
        schedule();
    }
}

/// Publish the viewport size to `doc_key`'s viewport signals at each
/// refresh from now on (called by `WebDocument::watch_viewport`, under the
/// document borrow: nothing here runs app code). A repeat costs one lookup.
pub(crate) fn watch_viewport(doc_key: u64) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        if !s.viewports.insert(doc_key) {
            return;
        }
        if s.installed.is_none() {
            s.installed = install();
        }
    });
}

/// `node_id` of `doc_key` now names `el`, a new element in the old one's
/// place (`WebDocument::renew_element`, #2813): a watch on the node moves to
/// it, so a signal taken before the renewal goes on following the node. A node
/// nobody watches costs one lookup.
pub(crate) fn renew(doc_key: u64, node_id: u64, el: &web_sys::Element) {
    let moved = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let State {
            watched, installed, ..
        } = &mut *s;
        let Some(slot) = watched.get_mut(&(doc_key, node_id)) else {
            return false;
        };
        if let Some(i) = installed {
            i.resize.unobserve(slot);
            i.resize.observe(el);
        }
        *slot = el.clone();
        true
    });
    if moved {
        schedule();
    }
}

/// Forget everything `doc_key` watched (its document is being dropped).
pub(crate) fn forget_document(doc_key: u64) {
    let _ = STATE.try_with(|s| {
        if let Ok(mut s) = s.try_borrow_mut() {
            let State {
                watched,
                viewports,
                installed,
                ..
            } = &mut *s;
            watched.retain(|&(k, _), el| {
                let keep = k != doc_key;
                if !keep && let Some(i) = installed {
                    i.resize.unobserve(el);
                }
                keep
            });
            viewports.remove(&doc_key);
            if watched.is_empty() && viewports.is_empty() {
                uninstall(installed.take());
            }
        }
    });
}

fn install() -> Option<Installed> {
    let window = web_sys::window()?;
    let document = window.document()?;
    let wake = Closure::<dyn FnMut()>::new(schedule);
    let resize = web_sys::ResizeObserver::new(wake.as_ref().unchecked_ref()).ok()?;
    let mutation = web_sys::MutationObserver::new(wake.as_ref().unchecked_ref()).ok()?;
    let mut listeners: Vec<(web_sys::EventTarget, &'static str, bool)> =
        vec![(window.clone().into(), "resize", false)];
    listeners.extend(ROOT_EVENTS.map(|event| (document.clone().into(), event, true)));
    // The visual viewport resizes when a classic page scrollbar appears or
    // goes (#3675), which changes `clientWidth`/`clientHeight` and fires no
    // window `resize`; read without the web-sys feature, as `fonts` is.
    if let Ok(vv) = js_sys::Reflect::get(&window, &JsValue::from_str("visualViewport"))
        && let Ok(vv) = vv.dyn_into::<web_sys::EventTarget>()
    {
        listeners.push((vv, "resize", false));
    }
    // `document.fonts` (a `FontFaceSet`), read without the web-sys feature.
    if let Ok(fonts) = js_sys::Reflect::get(&document, &JsValue::from_str("fonts"))
        && let Ok(fonts) = fonts.dyn_into::<web_sys::EventTarget>()
    {
        listeners.push((fonts, "loadingdone", false));
    }
    for (target, event, capture) in &listeners {
        let _ = target.add_event_listener_with_callback_and_bool(
            event,
            wake.as_ref().unchecked_ref(),
            *capture,
        );
    }
    let installed = Installed {
        resize,
        mutation,
        listeners,
        roots: Vec::new(),
        wake,
    };
    installed.observe_writes(&document);
    Some(installed)
}

fn uninstall(installed: Option<Installed>) {
    let Some(mut i) = installed else { return };
    i.follow_roots(std::iter::empty());
    i.resize.disconnect();
    i.mutation.disconnect();
    for (target, event, capture) in &i.listeners {
        let _ = target.remove_event_listener_with_callback_and_bool(
            event,
            i.wake.as_ref().unchecked_ref(),
            *capture,
        );
    }
    // `i.wake` drops here; nothing refers to it any more.
}

/// Ask for one refresh at the next animation frame.
fn schedule() {
    let first = STATE.with(|s| {
        let mut s = s.borrow_mut();
        !std::mem::replace(&mut s.frame_pending, true)
    });
    if !first {
        return;
    }
    let cb = Closure::once_into_js(refresh);
    let asked = web_sys::window()
        .map(|w| w.request_animation_frame(cb.unchecked_ref()).is_ok())
        .unwrap_or(false);
    if !asked {
        STATE.with(|s| s.borrow_mut().frame_pending = false);
    }
}

/// `(x, y, width, height)`, the shape `update_bounds_signals` reads.
type Rect = (f32, f32, f32, f32);

/// One document's measurements in a refresh.
#[derive(Default)]
struct Measured {
    /// For its bounds signals.
    rects: HashMap<u64, Rect>,
    /// `(clientWidth, clientHeight)`, for its client-size signals (#4021).
    client_sizes: HashMap<u64, (f32, f32)>,
    /// `(scrollWidth, scrollHeight)`, for its scroll-size signals (#3675).
    scroll_sizes: HashMap<u64, (f32, f32)>,
    /// Whether its computed `direction` is `rtl`, for its direction signals
    /// (#3735).
    directions: HashMap<u64, bool>,
}

/// One document's registered nodes of each kind, in a refresh.
struct Live {
    bounds: HashSet<u64>,
    client: HashSet<u64>,
    scroll: HashSet<u64>,
    direction: HashSet<u64>,
}

impl Live {
    fn of(doc_key: u64) -> Self {
        let set = |nodes: Vec<u64>| nodes.into_iter().collect::<HashSet<u64>>();
        Live {
            bounds: set(rinch_core::reactive::registered_bounds_nodes(doc_key)),
            client: set(rinch_core::reactive::registered_client_size_nodes(doc_key)),
            scroll: set(rinch_core::reactive::registered_scroll_size_nodes(doc_key)),
            direction: set(rinch_core::reactive::registered_direction_nodes(doc_key)),
        }
    }

    fn has(&self, node_id: u64) -> bool {
        self.bounds.contains(&node_id)
            || self.client.contains(&node_id)
            || self.scroll.contains(&node_id)
            || self.direction.contains(&node_id)
    }
}

/// `getComputedStyle(el).direction == "rtl"`, as
/// `WebDocument::computed_rtl` reads it.
pub(crate) fn computed_rtl(el: &web_sys::Element) -> Option<bool> {
    let cs = web_sys::window()?.get_computed_style(el).ok().flatten()?;
    match cs.get_property_value("direction").ok()?.as_str() {
        "rtl" => Some(true),
        "ltr" => Some(false),
        _ => None,
    }
}

/// Measure every watched element and publish, with no borrow held while the
/// signal writes run app code.
fn refresh() {
    let (measured, viewports) = STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.frame_pending = false;
        let State {
            watched,
            viewports,
            installed,
            ..
        } = &mut *s;
        // Drop the documents whose viewport signals are all gone.
        viewports.retain(|&k| rinch_core::reactive::has_viewport_signals(k));
        let viewport_docs: Vec<u64> = viewports.iter().copied().collect();
        // Drop the elements whose signals of every kind are all gone.
        let mut live: HashMap<u64, Live> = HashMap::new();
        watched.retain(|&(doc_key, node_id), el| {
            let keep = live
                .entry(doc_key)
                .or_insert_with(|| Live::of(doc_key))
                .has(node_id);
            if !keep && let Some(i) = installed {
                i.resize.unobserve(el);
            }
            keep
        });
        if watched.is_empty() && viewport_docs.is_empty() {
            uninstall(installed.take());
            return (HashMap::new(), viewport_docs);
        }
        if let Some(i) = installed {
            i.follow_roots(watched.values());
        }
        let mut out: HashMap<u64, Measured> = HashMap::new();
        for (&(doc_key, node_id), el) in watched.iter() {
            if !el.is_connected() {
                continue;
            }
            let m = out.entry(doc_key).or_default();
            let Live {
                bounds,
                client,
                scroll,
                direction,
            } = &live[&doc_key];
            if bounds.contains(&node_id) {
                let r = el.get_bounding_client_rect();
                let rect = (
                    r.x() as f32,
                    r.y() as f32,
                    r.width() as f32,
                    r.height() as f32,
                );
                m.rects.insert(node_id, rect);
            }
            if client.contains(&node_id) {
                let size = (el.client_width() as f32, el.client_height() as f32);
                m.client_sizes.insert(node_id, size);
            }
            if scroll.contains(&node_id) {
                let size = (el.scroll_width() as f32, el.scroll_height() as f32);
                m.scroll_sizes.insert(node_id, size);
            }
            if direction.contains(&node_id)
                && let Some(rtl) = computed_rtl(el)
            {
                m.directions.insert(node_id, rtl);
            }
        }
        (out, viewport_docs)
    });
    for (doc_key, m) in measured {
        rinch_core::reactive::update_bounds_signals(doc_key, |node_id| {
            m.rects.get(&node_id).copied()
        });
        rinch_core::reactive::update_client_size_signals(doc_key, |node_id| {
            m.client_sizes.get(&node_id).copied()
        });
        rinch_core::reactive::update_scroll_size_signals(doc_key, |node_id| {
            m.scroll_sizes.get(&node_id).copied()
        });
        rinch_core::reactive::update_direction_signals(doc_key, |node_id| {
            m.directions.get(&node_id).copied()
        });
    }
    if let Some(size) = viewport_size() {
        for doc_key in viewports {
            rinch_core::reactive::update_viewport_signals(doc_key, size);
        }
    }
}

/// `documentElement.clientWidth/clientHeight`: what
/// `WebDocument::viewport_size` answers and the viewport signals carry.
pub(crate) fn viewport_size() -> Option<(f32, f32)> {
    let el = web_sys::window()?.document()?.document_element()?;
    let (w, h) = (el.client_width(), el.client_height());
    (w > 0 && h > 0).then_some((w as f32, h as f32))
}

/// How many elements are watched (test-only).
#[doc(hidden)]
pub fn __bounds_watch_count() -> usize {
    STATE.with(|s| s.borrow().watched.len())
}

/// Whether the observers and listeners are installed (test-only).
#[doc(hidden)]
pub fn __bounds_watch_installed() -> bool {
    STATE.with(|s| s.borrow().installed.is_some())
}
