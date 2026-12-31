//! Telling a document's code that a frame of it has been painted (#4011).
//!
//! A mount publishes the bounds of its first layout before any frame, at the
//! size the window asked for, which need not be the one it gets. Code that
//! acts once on a size (the graph canvas's `fit_on_mount`) waits for a frame.
//!
//! A host that paints calls [`report_frames`] before it builds a document and
//! [`note_frame`] after each frame. The web reports none: the browser lays a
//! page out at the size it has.

use crate::doc_keyed::DocMap;

type Waiting = DocMap<Vec<Box<dyn FnOnce()>>>;

crate::doc_keyed! {
    static FRAME_WAITERS: Waiting = DocMap::new();
}

/// `doc`'s frames are reported through [`note_frame`] from now on.
#[doc(hidden)]
pub fn report_frames(doc: u64) {
    FRAME_WAITERS.with_mut(|w| {
        w.get_or_insert_with(doc, Vec::new);
    });
}

/// Run `f` after `doc`'s next frame. `false`, with `f` dropped unrun, when no
/// frame of `doc` is reported: there is nothing to wait for.
///
/// `f` runs in the middle of the host's paint, so it must not write signals or
/// the DOM.
#[doc(hidden)]
pub fn on_next_frame(doc: u64, f: impl FnOnce() + 'static) -> bool {
    if !FRAME_WAITERS.with(|w| w.contains(doc)) {
        return false;
    }
    FRAME_WAITERS.with_mut(|w| {
        if let Some(waiting) = w.get_mut(doc) {
            waiting.push(Box::new(f));
        }
    });
    true
}

/// A frame of `doc` has been painted.
#[doc(hidden)]
pub fn note_frame(doc: u64) {
    if FRAME_WAITERS.with(|w| w.get(doc).is_none_or(Vec::is_empty)) {
        return;
    }
    let due = FRAME_WAITERS.with_mut(|w| w.get_mut(doc).map(std::mem::take));
    // Run with the registry free: `f` may ask for the frame after.
    for f in due.into_iter().flatten() {
        f();
    }
}
