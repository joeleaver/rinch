//! `NodeHandle`: Content and geometry: inner HTML, queries, layout boxes and text.

use crate::dom::*;

impl NodeHandle {
    /// Replace this element's children by parsing an HTML string.
    ///
    /// This atomically removes all existing children and replaces them with
    /// the DOM tree produced by parsing `html`. The underlying document
    /// implementation handles parsing and insertion: the browser's parser on
    /// the web, and on desktop rinch-dom's, which decodes character
    /// references in text and attribute values as the HTML standard does
    /// (`&#8203;`, `&#x200B;`, every named one; [`crate::html_entities`],
    /// #2239) and leaves the text of HTML's raw text elements (`<style>`,
    /// `<script>`, `<xmp>`, …) as written, but not in SVG or MathML.
    ///
    /// The existing children are **gone for good**, as after
    /// [`discard`](Self::discard). An [`on_child_removed`] observer above this
    /// node is told they left, and observers registered on them are dropped
    /// (issue #1440), as is a focus target registered on one (#1509); the
    /// parsed nodes are not reported to [`on_child_inserted`].
    pub fn set_inner_html(&self, html: &str) {
        // The replaced children are gone from the backend's point of view; so
        // are their ownership records (issue #732).
        render_scope::purge_descendants(self);
        if let Some(doc) = self.accessed_doc() {
            release_focus_within(&doc, self.node_id, true, |_| true);
            // Read before the write frees them: the children that are about to
            // leave, and any observer registered on one (issue #1440).
            let at_stake = late_child::children_at_stake(self);
            late_child::forget_descendants(self);
            // And the registries outside this crate keyed by node id (#1509).
            freed_nodes::forget_descendants(self);
            doc.borrow_mut().set_inner_html(self.node_id, html);
            // Not compared with the list afterwards, as `set_text` does: the
            // children there were are freed, and `rinch-dom` hands their ids
            // straight to the nodes it parses.
            if at_stake.is_some() {
                late_child::notify_removed(self);
            }
        }
    }

    /// Stop the app's style sheets (its theme, component and own CSS)
    /// matching this node's descendants, as a shadow root does in a browser
    /// (#2357). Below this node only the user-agent sheet, presentational
    /// attributes and `style` attributes apply; inherited properties
    /// (`color`, `font-*`, `line-height`, …) still inherit from it, and the
    /// node itself is styled as before. `rinch_html::HtmlView` does this for
    /// a document someone else wrote.
    ///
    /// One-way. Give the node its rendered children afterwards: on the web
    /// this attaches a shadow root and children added later go into it,
    /// while children it already has stay in the light tree, unrendered (a
    /// `<style>` among them still applies, to the document).
    pub fn isolate_styles(&self) {
        if let Some(doc) = self.accessed_doc() {
            doc.borrow_mut().isolate_styles(self.node_id);
        }
    }

    /// The first element under this node matching the CSS `selector`, as
    /// `Element.querySelector`: descendants only, in document order, the
    /// selector matched against the whole tree, `:scope` this node (#1796).
    /// Any selector the backend parses works — combinators, compounds, lists,
    /// `:not()`, attribute operators, the pseudo-classes it matches. An invalid
    /// selector answers `None` (a browser throws a `SyntaxError`) and logs one
    /// `tracing::warn!` per distinct string.
    ///
    /// Until #1796 this searched the whole document whatever the node.
    pub fn query_selector(&self, selector: &str) -> Option<NodeHandle> {
        let doc = self.accessed_doc()?;
        let node_id = doc.borrow().query_selector_in(self.node_id, selector)?;
        Some(NodeHandle::new(node_id, self.doc.clone()))
    }

    /// Every element under this node matching the CSS `selector`, in
    /// document order, as `Element.querySelectorAll`; see
    /// [`query_selector`](Self::query_selector). Empty for an invalid selector.
    pub fn query_selector_all(&self, selector: &str) -> Vec<NodeHandle> {
        if let Some(doc) = self.accessed_doc() {
            doc.borrow()
                .query_selector_all_in(self.node_id, selector)
                .into_iter()
                .map(|id| NodeHandle::new(id, self.doc.clone()))
                .collect()
        } else {
            Vec::new()
        }
    }

    /// Query the screen position of a text caret at the given byte offset.
    ///
    /// Returns the (x, y) coordinates where a text cursor would be rendered
    /// at the specified byte offset within this node's text content.
    ///
    /// # Returns
    /// Some((x, y)) if the node has text layout and the offset is valid, None otherwise
    pub fn query_caret_position(&self, byte_offset: usize) -> Option<(f32, f32)> {
        let doc = self.accessed_doc()?;
        doc.borrow()
            .query_caret_position(self.node_id.0, byte_offset)
    }

    /// Query the bounding box of a glyph cluster at the given byte offset.
    ///
    /// Returns the bounding box of the glyph cluster containing the specified
    /// byte offset within this node's text content.
    ///
    /// # Returns
    /// Some(GlyphBounds) if the node has text layout and the offset is valid, None otherwise
    pub fn query_glyph_bounds(&self, byte_offset: usize) -> Option<GlyphBounds> {
        let doc = self.accessed_doc()?;
        doc.borrow().query_glyph_bounds(self.node_id.0, byte_offset)
    }

    /// Get the layout bounds of this node relative to its parent.
    ///
    /// Returns (x, y, width, height) if the node has been laid out.
    /// For where the node is on screen, use [`Self::bounding_rect`].
    pub fn get_layout_bounds(&self) -> Option<(f32, f32, f32, f32)> {
        let doc = self.accessed_doc()?;
        doc.borrow().query_node_layout(self.node_id.0)
    }

    /// Where this element is **now**: the box it is painted in, in
    /// viewport-relative logical pixels — the frame of
    /// [`crate::events::ClickContext::element_x`] and of
    /// [`Self::bounds_signal`], so a CSS transform on the element or an
    /// ancestor moves and scales it, and a `position: fixed` element reports
    /// its viewport box (issue #1779).
    ///
    /// Synchronous, for an event handler: on the web it is the element's
    /// `getBoundingClientRect()`; on desktop it is the box as of the **last
    /// layout** (a style the same handler just wrote is reflected from the next
    /// frame on, where a browser lays out to answer). Any effects the handler
    /// queued run first, as for every `NodeHandle` operation.
    ///
    /// An inline element (`<span>`, `<a>`, `<strong>`) answers the union of
    /// the fragments it has on its lines — a wrapped one, the box around all
    /// of them — as `getBoundingClientRect()` does. `None` for a text node, a
    /// node no longer in the document, or one whose document is gone. An
    /// element under `display: none`, or one that is `display: contents`,
    /// generates no box and answers a zero rect. On desktop an inline that
    /// holds a block-level child, or sits in a line cut by
    /// `text-overflow: ellipsis`, answers its own (zero-size) box instead.
    pub fn bounding_rect(&self) -> Option<crate::reactive::ElementBounds> {
        let doc = self.accessed_doc()?;
        doc.borrow_mut().bounding_rect(self.node_id)
    }

    /// This element's border box as laid out, before any CSS transform, in
    /// `container`'s padding-box frame: where an absolutely positioned child
    /// of `container` (a positioned ancestor) goes to cover it
    /// ([`DomLayout::layout_box_in`]). On desktop, as of the last layout, as
    /// [`Self::bounding_rect`]. `None` when `container` is not such an
    /// ancestor, or the host has no geometry.
    pub fn layout_box_in(&self, container: &NodeHandle) -> Option<crate::reactive::ElementBounds> {
        let doc = self.accessed_doc()?;
        doc.borrow().layout_box_in(self.node_id, container.node_id)
    }

    /// The viewport's size in logical pixels, in the frame of
    /// [`Self::bounding_rect`] (issue #1764). On desktop it is the size of the
    /// last layout; on the web `documentElement.clientWidth/clientHeight`.
    /// `None` when the document is gone, before its first layout, or for a
    /// host with no geometry.
    pub fn viewport_size(&self) -> Option<(f32, f32)> {
        let doc = self.accessed_doc()?;
        doc.borrow().viewport_size()
    }

    /// Whether this node's document has changes its geometry does not show
    /// yet ([`DomLayout::layout_pending`]): when `true`, what
    /// [`Self::bounding_rect`] answers is the box before those changes. The
    /// browser lays out on demand and always answers `false`.
    pub fn layout_pending(&self) -> bool {
        self.accessed_doc()
            .map(|doc| doc.borrow().layout_pending())
            .unwrap_or(false)
    }

    /// Reactive bounds signal for this element, refreshed by the runtime after
    /// each layout pass — including pure window resizes (#145).
    ///
    /// The signal carries absolute viewport-relative pixel bounds — the same
    /// frame [`crate::events::ClickContext::element_x`] uses, not the
    /// parent-relative values from [`Self::get_layout_bounds`]. Subscribers
    /// only re-run when the rect changes (uses `set_if_changed` internally).
    ///
    /// "The same frame" means the box the element is **painted** in, so a CSS
    /// transform on the element or any ancestor moves and resizes it, and a
    /// `position: fixed` element reports its viewport box (#203).
    ///
    /// There is no separate resize event: the root element's `bounds_signal()`
    /// is the supported way to observe viewport size changes — a full-size
    /// element's signal reports the new geometry as soon as the resize's
    /// layout pass completes.
    ///
    /// Initial value is `ElementBounds::default()` (zero rect). The first real
    /// bounds arrive after the next layout pass — on the web, the next frame:
    /// rinch-web refreshes the signal from `getBoundingClientRect()` when the
    /// element resizes, the DOM changes, something scrolls, the window resizes,
    /// an image or font loads, or a transition or animation ends (issue #1781).
    ///
    /// Calls for this node from the same owner (the component rendering, the
    /// effect running, or none) return the **same** signal, so asking per event
    /// costs nothing after the first call; another owner gets its own, freed
    /// with its own scope. To ask where the element is once — from an event
    /// handler, say — use [`Self::bounding_rect`].
    ///
    /// Typical use: derive zoom / scroll / domain-coordinate math from a
    /// strip's measured pixel width without hand-rolling a polling thread.
    ///
    /// ```ignore
    /// let strip = __scope.create_element("div");
    /// // ... attach strip to DOM, etc.
    /// let strip_bounds = strip.bounds_signal();
    /// rsx! {
    ///     // child positioned at `bar_index / total_bars` of strip width,
    ///     // automatically updating when the strip resizes.
    ///     div {
    ///         style: {move || format!("left: {}px", bar_index as f32 / total_bars as f32 * strip_bounds.get().width)},
    ///     }
    /// }
    /// ```
    pub fn bounds_signal(&self) -> crate::reactive::Signal<crate::reactive::ElementBounds> {
        // Scope the registration to this node's document — node ids collide
        // across documents (issue #134). A handle whose document is already
        // gone registers under key 0 (matches no live document), yielding a
        // signal that simply keeps its zero rect.
        let signal = crate::reactive::register_bounds_signal(self.doc_key(), self.node_id.0);
        // Asked on every call, not only for a new entry: a call made while the
        // document is borrowed cannot reach the backend, and the next one must
        // still start the watch (a backend ignores a node it already watches).
        if let Some(doc) = self.doc.upgrade()
            && let Ok(mut doc) = doc.try_borrow_mut()
        {
            doc.watch_bounds(self.node_id);
        }
        signal
    }

    /// Reactive viewport size of this node's document, in logical pixels:
    /// the frame of [`Self::viewport_size`] and [`Self::bounding_rect`]
    /// (issue #3662).
    ///
    /// Desktop refreshes it after each layout pass, a window resize's
    /// included; the browser refreshes it from
    /// `documentElement.clientWidth/clientHeight` in the animation frame
    /// after a window `resize` event, or a `visualViewport` one (a classic
    /// page scrollbar appearing or going, which fires no window `resize`,
    /// #3675). Subscribers wake only when the size
    /// changed. It starts at the size [`Self::viewport_size`] answers now,
    /// `(0, 0)` before the first layout or on a host with no geometry.
    ///
    /// A [`Self::bounds_signal`] wakes only when its element's box changes,
    /// so it misses a resize that moves nothing; this one sees every resize.
    /// Calls from the same owner return the same signal, as
    /// [`Self::bounds_signal`]'s do; another owner gets its own, freed with
    /// its scope.
    pub fn viewport_signal(&self) -> crate::reactive::Signal<(f32, f32)> {
        let now = self.viewport_size().unwrap_or((0.0, 0.0));
        let signal = crate::reactive::register_viewport_signal(self.doc_key(), now);
        // Asked on every call, as `bounds_signal` asks: a call made while the
        // document is borrowed cannot reach the backend.
        if let Some(doc) = self.doc.upgrade()
            && let Ok(mut doc) = doc.try_borrow_mut()
        {
            doc.watch_viewport();
        }
        signal
    }

    /// Get the tag name of this node (if it's an element).
    pub fn tag_name(&self) -> Option<String> {
        let doc = self.accessed_doc()?;
        doc.borrow().tag_name(self.node_id)
    }

    /// Get the node type (1 = element, 3 = text, 8 = comment).
    pub fn node_type(&self) -> Option<u16> {
        let doc = self.accessed_doc()?;
        doc.borrow().node_type(self.node_id)
    }

    /// Get the text content of this node.
    ///
    /// For text nodes: returns the text. For elements: returns concatenated descendant text.
    pub fn text_content(&self) -> Option<String> {
        let doc = self.accessed_doc()?;
        doc.borrow().text_content(self.node_id)
    }
}
