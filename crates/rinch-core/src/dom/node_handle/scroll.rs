//! `NodeHandle`: Scrolling: offsets, extents, the client box and reveals.

use crate::dom::*;

impl NodeHandle {
    /// Set the vertical scroll position of this element.
    /// For elements with overflow: auto/scroll, this sets the vertical scroll offset.
    ///
    /// The offset stays inside the scroll range, as in a browser:
    /// `set_scroll_top(el.scroll_height())` goes to the end, and a negative
    /// value to the start. On desktop, a write made after a change that is
    /// not laid out yet is held to its range by the frame's layout; until
    /// then [`Self::scroll_top`] reads the value written. A `scroll_height`
    /// read since that change is the old one, and writing it still goes to
    /// the new end.
    pub fn set_scroll_top(&self, scroll_top: f64) {
        if let Some(doc) = self.accessed_doc() {
            doc.borrow_mut().set_scroll_top(self.node_id, scroll_top);
        }
    }

    /// Get the vertical scroll position of this element.
    /// Equivalent to `element.scrollTop` in the web DOM.
    pub fn scroll_top(&self) -> f64 {
        self.accessed_doc()
            .map(|doc| doc.borrow().scroll_top(self.node_id))
            .unwrap_or(0.0)
    }

    /// Get the horizontal scroll position of this element.
    /// Equivalent to `element.scrollLeft` in the web DOM.
    pub fn scroll_left(&self) -> f64 {
        self.accessed_doc()
            .map(|doc| doc.borrow().scroll_left(self.node_id))
            .unwrap_or(0.0)
    }

    /// Set the horizontal scroll position of this element.
    /// Equivalent to `element.scrollLeft = value` in the web DOM, and held to
    /// the scroll range as [`Self::set_scroll_top`] is (`0` down to a negative
    /// end in a `direction: rtl` element).
    pub fn set_scroll_left(&self, scroll_left: f64) {
        if let Some(doc) = self.accessed_doc() {
            doc.borrow_mut().set_scroll_left(self.node_id, scroll_left);
        }
    }

    /// Scroll this element to `left` / `top` (an axis given `None` stays
    /// where it is), as `element.scrollTo({left, top, behavior})` does
    /// (#2291). [`ScrollBehavior::Auto`] follows the element's computed
    /// `scroll-behavior` (what [`Self::set_scroll_top`] does);
    /// [`ScrollBehavior::Smooth`] animates and [`ScrollBehavior::Instant`]
    /// jumps whatever the stylesheet says.
    pub fn scroll_to(&self, left: Option<f64>, top: Option<f64>, behavior: ScrollBehavior) {
        if let Some(doc) = self.accessed_doc() {
            doc.borrow_mut()
                .scroll_to_with(self.node_id, left, top, behavior);
        }
    }

    /// `element.scrollHeight`: the height of this element's scrollable
    /// overflow, from the top of its padding box, never less than
    /// [`Self::client_height`]. `scroll_height() - client_height()` is the
    /// vertical scroll range on every backend.
    ///
    /// Every descendant that overflows the box counts, as in the browser
    /// (#2223; in a scroll container's range since #2054). Until #3212 the
    /// desktop backend measured it from the content box, and a box holding
    /// less than its size answered what it held. The end padding counts only
    /// in a box that scrolls, and a node with no CSS box answers 0; see
    /// [`DomScroll::scroll_height`].
    pub fn scroll_height(&self) -> f64 {
        self.accessed_doc()
            .map(|doc| doc.borrow().scroll_height(self.node_id))
            .unwrap_or(0.0)
    }

    /// `element.scrollWidth`: the width counterpart of
    /// [`Self::scroll_height`].
    pub fn scroll_width(&self) -> f64 {
        self.accessed_doc()
            .map(|doc| doc.borrow().scroll_width(self.node_id))
            .unwrap_or(0.0)
    }

    /// Reactive `(`[`Self::scroll_width`]`, `[`Self::scroll_height`]`)` of
    /// this element, in logical pixels (issue #3675), refreshed when its
    /// [`Self::bounds_signal`]s are: after each layout pass on desktop, and in
    /// the browser's bounds refresh on the web (the element resizing, any DOM
    /// write, a scroll, a window resize, an image or font load, the end of a
    /// transition or animation).
    ///
    /// A bounds signal wakes only when the element's box changes; this one
    /// wakes when what it holds changes extent inside a box that keeps its
    /// size: content that overflows a fixed width, or grows behind a
    /// `max-height`. Subscribers wake only when the size changed. It starts at
    /// the size the element has now. Calls from the same owner return the
    /// same signal, as [`Self::bounds_signal`]'s do; another owner gets its
    /// own, freed with its scope.
    pub fn scroll_size_signal(&self) -> crate::reactive::Signal<(f32, f32)> {
        let now = (self.scroll_width() as f32, self.scroll_height() as f32);
        let signal =
            crate::reactive::register_scroll_size_signal(self.doc_key(), self.node_id.0, now);
        // Watched as a bounds signal's node is (the browser refreshes both
        // from one set of observers); asked on every call, as
        // `bounds_signal` asks.
        if let Some(doc) = self.doc.upgrade()
            && let Ok(mut doc) = doc.try_borrow_mut()
        {
            doc.watch_bounds(self.node_id);
        }
        signal
    }

    /// Reactive `(`[`Self::client_width`]`, `[`Self::client_height`]`)` of
    /// this element, in logical pixels (issue #4021), refreshed when its
    /// [`Self::bounds_signal`]s are.
    ///
    /// A bounds signal carries the border box; this one also wakes when only
    /// the room inside it changes (a thicker border under `box-sizing:
    /// border-box`, a browser's classic scrollbar). Subscribers wake only when
    /// the size changed. It starts at the size the element has now, and is
    /// shared and freed as [`Self::scroll_size_signal`]'s are.
    pub fn client_size_signal(&self) -> crate::reactive::Signal<(f32, f32)> {
        let now = (self.client_width() as f32, self.client_height() as f32);
        let signal =
            crate::reactive::register_client_size_signal(self.doc_key(), self.node_id.0, now);
        if let Some(doc) = self.doc.upgrade()
            && let Ok(mut doc) = doc.try_borrow_mut()
        {
            doc.watch_bounds(self.node_id);
        }
        signal
    }

    /// `element.clientHeight`: the height of this element's **padding box**
    /// (its border box less the top and bottom borders) less a horizontal
    /// scrollbar that takes room. It is the height a scroll container shows
    /// of its content. Desktop scrollbars are overlays and take no room; a
    /// browser's classic scrollbar does.
    ///
    /// Until #3212 the desktop backend answered the content box (the padding
    /// left out too), where the browser answers the padding box.
    pub fn client_height(&self) -> f64 {
        self.accessed_doc()
            .map(|doc| doc.borrow().client_height(self.node_id))
            .unwrap_or(0.0)
    }

    /// `element.clientWidth`: the width of this element's padding box less a
    /// vertical scrollbar that takes room; see [`Self::client_height`].
    pub fn client_width(&self) -> f64 {
        self.accessed_doc()
            .map(|doc| doc.borrow().client_width(self.node_id))
            .unwrap_or(0.0)
    }

    /// `element.clientTop`: the top border's width, which is how far the
    /// padding box (where [`Self::client_height`] is measured and scroll
    /// offsets start) is below the border box's top edge.
    pub fn client_top(&self) -> f64 {
        self.accessed_doc()
            .map(|doc| doc.borrow().client_top(self.node_id))
            .unwrap_or(0.0)
    }

    /// `element.clientLeft`: the left border's width (plus a scrollbar a
    /// browser draws on the left); see [`Self::client_top`].
    pub fn client_left(&self) -> f64 {
        self.accessed_doc()
            .map(|doc| doc.borrow().client_left(self.node_id))
            .unwrap_or(0.0)
    }

    /// Whether a wheel moving `(dx, dy)` would scroll this element itself: it
    /// is a scroll container on an axis whose delta is non-zero (a computed
    /// `overflow` of `auto`/`scroll` with content overflowing its box), no
    /// `lock_scroll` overlay locks it out, and its offset is not yet at the end
    /// of its range in that direction. Only the signs count, the DOM's way
    /// round: positive scrolls down / right, as
    /// [`WheelEvent`](crate::events::WheelEvent)'s deltas do. Either axis
    /// answering yes is a yes. `false` once the document is gone.
    ///
    /// A wheel handler on an element that holds scrollable content (a canvas
    /// whose nodes hold lists) asks it of each element from
    /// [`WheelEvent::target`](crate::events::WheelEvent::target) up to its
    /// own, and declines the wheel when one can move, so that scroller
    /// scrolls — the browser's scroll chaining. See [`DomScroll::can_scroll_toward`].
    pub fn can_scroll_toward(&self, dx: f64, dy: f64) -> bool {
        self.accessed_doc()
            .is_some_and(|doc| doc.borrow().can_scroll_toward(self.node_id, dx, dy))
    }

    /// Scroll this element so its bottom content is visible.
    /// Convenience method: `scroll_top` ends at `scroll_height -
    /// client_height`, counting whatever this batch has changed so far.
    pub fn scroll_to_bottom(&self) {
        // Past any end, which every backend stops at: the height read here
        // could be from before a change this batch has made.
        self.set_scroll_top(f64::INFINITY);
    }

    /// Request that this element be scrolled into view — the minimal
    /// ("nearest") scroll: an element already in view does not move.
    ///
    /// Both backends move **every** scroll container the element is in,
    /// innermost first and the page last, on both axes, each just far enough to
    /// bring the element (as the scrollers inside it have placed it) into its
    /// padding box; nothing outside a `position: fixed` ancestor moves. They
    /// differ in when:
    /// - **desktop** (`rinch-dom`) defers the scroll until after the next layout
    ///   pass, since the element's position must be known relative to its scroll
    ///   containers (#842 made it move every one, as the web does).
    /// - **web** (`rinch-web`) scrolls immediately, with the browser's
    ///   `scrollIntoView({block: "nearest", inline: "nearest"})`. Until the
    ///   editor's caret scroll (#837) it was a silent no-op there.
    /// - the test `MockDomDocument` only queues the request.
    pub fn scroll_into_view(&self) {
        if let Some(doc) = self.accessed_doc() {
            doc.borrow_mut().request_scroll_into_view(self.node_id);
        }
    }

    /// Request that this element be scrolled to a set place in its scroll
    /// container: its top `fraction` of the way down the container's visible
    /// height (clamped to `0.0..=1.0`), kept at least `margin` px inside either
    /// edge, and the scroll clamped to what the content allows — so an element
    /// near the top of the content stays near the top. It moves even an element
    /// already in view.
    ///
    /// The place is in the nearest **vertical** scroll container (the page's, when
    /// no ancestor scrolls); every scroller further out, and the other axis, then
    /// bring the element into view the way [`Self::scroll_into_view`] does.
    /// The place is measured where the sideways scrollers inside that
    /// container have brought the element, clipped to their scrollports
    /// (#3652). The place itself reads neither the container's `scroll-padding` nor the
    /// element's `scroll-margin`; the `nearest` scrolls read both.
    /// - **desktop** (`rinch-dom`) defers it until after the next layout pass.
    /// - **web** (`rinch-web`) sets that scroller's `scrollTop` at once, then
    ///   has the browser's `scrollIntoView` do the rest without moving that
    ///   scroller's vertical offset again (#3631).
    /// - the test `MockDomDocument` only queues the request.
    pub fn scroll_to_fraction(&self, fraction: f32, margin: f32) {
        let fraction = if fraction.is_nan() {
            0.0
        } else {
            fraction.clamp(0.0, 1.0)
        };
        if let Some(doc) = self.accessed_doc() {
            doc.borrow_mut()
                .request_scroll_to_fraction(self.node_id, fraction, margin.max(0.0));
        }
    }
}
