//! [`PendingImages`], the `NodeTree::images` group of per-document state.

use crate::node::RawNodeId;

/// Image work queued for the host: background URLs to load and `<img>` errors
/// to report.
///
/// A field group of [`NodeTree`](crate::NodeTree), reached as `tree.images`.
pub struct PendingImages {
    /// `background-image` and `mask-image` URLs a cascade produced that were not in
    /// `image_cache` at the time, for `request_background_image_loads` to
    /// start. The cascade is the only producer of a
    /// `BackgroundValue::Image` (`from_stylo`, in `resolve_styles` and the
    /// pseudo-element path), so collecting there replaces a walk of every
    /// node in the slab on every layout — which was O(document) on a
    /// one-row hover. Kept (not drained) while `image_loader` is `None`,
    /// so a loader installed later still starts them.
    pub pending_background_urls: Vec<String>,
    /// `<img>` elements whose picture failed to load since the facade last
    /// drained them (#2202/#2203), for their `onerror` (`data-onerror`): the
    /// browser's `error` event. One entry per element per drain, however many
    /// times layout resolved; queued by the newly-failed drain and by a `src`
    /// written to a picture already known to have failed (a malformed `data:`
    /// URL fails in place). The facade fires the handlers after layout, with
    /// no document borrow held, as it does [`ScrollState::pending_scroll_clamps`](crate::ScrollState::pending_scroll_clamps).
    pub pending_img_errors: Vec<RawNodeId>,
}

impl PendingImages {
    /// The state of a new document.
    pub fn new() -> Self {
        Self {
            pending_background_urls: Vec::new(),
            pending_img_errors: Vec::new(),
        }
    }
}

impl Default for PendingImages {
    fn default() -> Self {
        Self::new()
    }
}
