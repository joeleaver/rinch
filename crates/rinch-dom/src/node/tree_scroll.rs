//! Scrolling on a [`NodeTree`]: the scroll lock, scroll-offset snapping and
//! clamps, `scroll-behavior: smooth` requests ([`SmoothScrollRequest`]) and
//! marking a box scrolled.

use super::{DirtyFlags, NodeTree, RawNodeId, snap_to_device};

/// One programmatic scroll a `scroll-behavior: smooth` box asked for
/// ([`ScrollState::smooth_scroll_requests`](crate::ScrollState::smooth_scroll_requests), #2291).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SmoothScrollRequest {
    pub node: RawNodeId,
    /// The vertical offset (`scrollTop`), else the horizontal (`scrollLeft`).
    pub vertical: bool,
    /// The offset asked for, unclamped (the animator clamps it to the range).
    pub target: f64,
    /// When it was asked for, on the document's animation clock (ms): the
    /// animation starts there, as Chrome's starts at the write.
    pub at_ms: f64,
}

impl NodeTree {
    /// Whether a **scroll gesture** landing on `node_id` must be refused because
    /// an overlay holds a scroll lock (#474) and `node_id` is not inside it.
    ///
    /// `false` when nothing is locked, which is every frame of an ordinary app —
    /// the empty-`Vec` early return is the whole cost there.
    ///
    /// Inclusive of the locking root itself: an overlay that is its own scroller
    /// scrolls. A node carrying `data-scroll-lock-exempt`
    /// ([`rinch_core::events::SCROLL_LOCK_EXEMPT_ATTRIBUTE`], #701) ends the
    /// walk the same way, as does an entry of [`ScrollState::scroll_lock_exempt`](crate::ScrollState::scroll_lock_exempt): a
    /// scroll container outside every overlay that is not the page behind one.
    /// The attribute is read only here, so only while a lock is held, and a
    /// mark on a node that holds a locking root below it is ignored
    /// (`holds_scroll_lock_root`): marking `<body>` cannot unlock the
    /// page. The walk is up `parent`, so an anonymous block box or a split
    /// inline between the two does not break the chain — they carry parents like
    /// any other node.
    ///
    /// This gates **input only**. Programmatic scrolling
    /// (`NodeHandle::set_scroll_top`, the layout pass's own clamp) is untouched,
    /// deliberately: a lock is about what the user's gesture may move, and an app
    /// that scrolls a list behind a dialog on purpose still can.
    pub fn scroll_locked_out(&self, node_id: RawNodeId) -> bool {
        if self.scroll.scroll_lock_roots.is_empty() {
            return false;
        }
        let mut current = Some(node_id);
        while let Some(id) = current {
            if self.scroll.scroll_lock_roots.contains(&id)
                || self.scroll.scroll_lock_exempt.contains(&id)
            {
                return false;
            }
            let Some(node) = self.nodes.get(id) else {
                break;
            };
            if node
                .attributes
                .get(rinch_core::events::SCROLL_LOCK_EXEMPT_ATTRIBUTE)
                .is_some_and(|v| rinch_core::dom::data_attr_is_on(v))
                && !self.holds_scroll_lock_root(id)
            {
                return false;
            }
            current = node.parent;
        }
        true
    }

    /// Whether a locking root lies strictly below `ancestor`.
    ///
    /// A `data-scroll-lock-exempt` mark on such a node is **ignored** by
    /// [`Self::scroll_locked_out`]: the exemption is for a container outside
    /// the overlay, and a mark on `<body>` or on a wrapper around the overlay
    /// would otherwise reach the page behind it and switch the lock off
    /// (review of #1443). `ancestor` itself being a root never gets here — the
    /// walk returns at a root first.
    ///
    /// Asked only when the walk meets a mark while a lock is held; one parent
    /// walk per locking root, of which there are a handful.
    fn holds_scroll_lock_root(&self, ancestor: RawNodeId) -> bool {
        self.scroll.scroll_lock_roots.iter().any(|&root| {
            let mut current = self.nodes.get(root).and_then(|n| n.parent);
            while let Some(id) = current {
                if id == ancestor {
                    return true;
                }
                current = self.nodes.get_live(id).and_then(|n| n.parent);
            }
            false
        })
    }

    /// Exempt `node_id`'s subtree from every scroll lock — see
    /// [`ScrollState::scroll_lock_exempt`](crate::ScrollState::scroll_lock_exempt). Paired with
    /// [`Self::release_scroll_lock_exempt`] on the portal's teardown.
    pub fn push_scroll_lock_exempt(&mut self, node_id: RawNodeId) {
        self.scroll.scroll_lock_exempt.push(node_id);
    }

    /// Release one exemption taken by [`Self::push_scroll_lock_exempt`].
    ///
    /// Removes a single occurrence, from the back, for the reason the lock list
    /// does: two portals open at once must each release only their own. A
    /// release with no matching entry is ignored rather than panicking, so a
    /// teardown that runs twice is harmless.
    pub fn release_scroll_lock_exempt(&mut self, node_id: RawNodeId) {
        if let Some(i) = self
            .scroll
            .scroll_lock_exempt
            .iter()
            .rposition(|n| *n == node_id)
        {
            self.scroll.scroll_lock_exempt.remove(i);
        }
    }

    /// Queue `id`'s `onscroll` for a programmatic scroll that has just moved
    /// it: a `scrollTop`/`scrollLeft`/`scrollTo` write, a scroll into view,
    /// a smooth request landed at once. A browser fires `scroll` at a box
    /// whatever moved it, so a writer that is not the user's gesture calls
    /// this once it has moved the offset, and only then: a write that leaves
    /// the offset where it was fires nothing, as in a browser. It goes through
    /// the queue layout's clamps use ([`Self::queue_scroll_clamp`]), so the
    /// event reaches the app after the write, with no document borrow held,
    /// and a handler that scrolls again is heard on a later drain rather than
    /// re-entered.
    ///
    /// The gesture paths (the wheel, a scrollbar drag, drag auto-scroll, the
    /// smooth animator) fire their own `onscroll` as they move and do not
    /// come through here.
    pub fn queue_scroll_event(&mut self, id: RawNodeId) {
        let Some(top) = self.nodes.get(id).map(|n| n.scroll_offset.1) else {
            return;
        };
        self.queue_scroll_clamp(id, top);
    }

    /// Queue `id`'s `onscroll` for an offset the engine wrote itself — a
    /// clamp, a caret reveal — in [`ScrollState::pending_scroll_clamps`](crate::ScrollState::pending_scroll_clamps), coalesced
    /// per node (last value wins): layout can resolve more than once per
    /// frame, and a consumer must see one event per drain (#144).
    pub(crate) fn queue_scroll_clamp(&mut self, id: RawNodeId, offset: f64) {
        if let Some(pending) = self
            .scroll
            .pending_scroll_clamps
            .iter_mut()
            .find(|(n, _)| *n == id)
        {
            pending.1 = offset;
        } else {
            self.scroll.pending_scroll_clamps.push((id, offset));
        }
    }

    /// `v`, a scroll offset in CSS px, on this document's device pixel grid
    /// (#1543): the nearest multiple of `1 / device_scale` **at or nearer 0
    /// than** it (at or below a positive offset, at or above an rtl
    /// container's negative `scrollLeft`, #2546), so a snapped offset never
    /// passes the scroll range `v` was clamped to.
    ///
    /// The software painter places each glyph at a whole device pixel on its
    /// own, so content scrolled to a fractional device position re-spaced its
    /// glyphs and lines at every scroll step. On the grid, a scroll is a
    /// rigid move by whole device pixels, as in Chrome.
    ///
    /// Idempotent: a value already on the grid (within floating error) comes
    /// back unchanged rather than one pixel lower.
    pub fn snap_scroll_offset(&self, v: f64) -> f64 {
        snap_to_device(v, self.device_scale)
    }

    /// Put every scroll offset back on the grid after `device_scale`
    /// changed (a window moved to a display of another scale), through
    /// [`Self::mark_scrolled`] for each one that moves. One pass over the
    /// nodes, on a scale change only.
    pub fn resnap_scroll_offsets(&mut self) {
        let scale = self.device_scale;
        let moved: Vec<RawNodeId> = self
            .nodes
            .iter()
            .filter(|(_, n)| {
                let (x, y) = n.scroll_offset;
                snap_to_device(x, scale) != x || snap_to_device(y, scale) != y
            })
            .map(|(id, _)| id)
            .collect();
        for id in moved {
            self.mark_scrolled(id);
        }
    }

    /// Moves whenever a box may have moved on screen: by every layout pass
    /// that can move a rect (`layout_epoch`: a full or text-only layout, the
    /// placing of absolute boxes, a subtree's removal) and every scroll
    /// offset written ([`Self::mark_scrolled`]). Not by a paint-only restyle
    /// (a colour, a `:hover` background), a transition or animation tick, or
    /// a DOM write whose layout has not run yet. Two reads that agree bracket
    /// a span in which nothing under a resting pointer can have moved, which
    /// is how the shell decides whether to hit-test again at the pointer's
    /// last position after a frame (#2766).
    pub fn geometry_epoch(&self) -> u64 {
        self.invalidation
            .layout_epoch
            .wrapping_add(self.scroll.scroll_epoch)
    }

    /// Whether a programmatic scroll of `id` animates: its computed
    /// `scroll-behavior` is `smooth` (#2291). The page scroller (`<body>`,
    /// which stands for the viewport here) takes the root element's, as
    /// Chrome's viewport does; `<body>`'s own value does not apply to it.
    pub fn scroll_behavior_smooth(&self, id: RawNodeId) -> bool {
        if id == self.body_id {
            // `<html>`'s `computed_style` is not kept current (it has no
            // layout box of its own to sync), so read its Stylo style, as
            // the root font size is read.
            return self.get_live(self.html_id).is_some_and(|html| {
                let data = html.stylo_element_data.borrow();
                data.as_ref()
                    .and_then(|d| d.styles.get_primary())
                    .is_some_and(|cv| {
                        cv.get_box().clone_scroll_behavior()
                            == style::properties::longhands::scroll_behavior::computed_value::T::Smooth
                    })
            });
        }
        self.nodes
            .get(id)
            .is_some_and(|n| n.computed_style.scroll_behavior_smooth)
    }

    /// Ask for `id`'s offset on one axis to move to `target` smoothly
    /// (#2291), from `at_ms` on the animation clock, replacing a request not
    /// yet taken for the same box and axis.
    pub fn request_smooth_scroll(
        &mut self,
        id: RawNodeId,
        vertical: bool,
        target: f64,
        at_ms: f64,
    ) {
        self.scroll
            .smooth_scroll_requests
            .retain(|r| !(r.node == id && r.vertical == vertical));
        self.scroll
            .smooth_scroll_requests
            .push(SmoothScrollRequest {
                node: id,
                vertical,
                target,
                at_ms,
            });
    }

    /// The smooth scroll requests made since the last call, for the animator.
    pub fn take_smooth_scroll_requests(&mut self) -> Vec<SmoothScrollRequest> {
        std::mem::take(&mut self.scroll.smooth_scroll_requests)
    }

    /// Land every pending smooth scroll request at once, as an instant write
    /// would have: for a host that animates nothing. Each that moves its box
    /// queues its `onscroll` ([`Self::queue_scroll_event`]), as that write
    /// would have.
    pub fn flush_smooth_scroll_requests(&mut self) {
        for r in self.take_smooth_scroll_requests() {
            if let Some(n) = self.nodes.get_mut(r.node) {
                let before = n.scroll_offset;
                if r.vertical {
                    n.scroll_offset.1 = r.target;
                } else {
                    n.scroll_offset.0 = r.target;
                }
                self.mark_scrolled(r.node);
                if self
                    .nodes
                    .get(r.node)
                    .is_some_and(|n| n.scroll_offset != before)
                {
                    self.queue_scroll_event(r.node);
                }
            }
        }
    }

    /// `id`'s `scroll_offset` has just been written, and nothing else about
    /// it: mark it paint-dirty (the whole container repaints, as its content
    /// and its scrollbar thumb both moved) and tell the hit cache.
    ///
    /// This is [`Self::mark_paint_dirty`] with the hit cache's *scroll*
    /// invalidation in place of the blanket one — the generation still moves,
    /// but the extents inside the scroller survive (#911). Every
    /// scroll-offset write that changes nothing else should come through
    /// here; one that changes more (a layout, a style) must invalidate in
    /// full as well.
    ///
    /// It also puts the offset just written on the device pixel grid
    /// ([`Self::snap_scroll_offset`], #1543), before anything below reads it.
    /// So every reader — paint on both backends, hit testing, damage, the
    /// absolute boxes placed past the scroller, `scroll_top()` — sees one
    /// snapped offset, and scrolled content moves rigidly.
    pub fn mark_scrolled(&mut self, id: RawNodeId) {
        let scale = self.device_scale;
        if let Some(node) = self.nodes.get_mut(id) {
            self.scroll.scroll_epoch = self.scroll.scroll_epoch.wrapping_add(1);
            node.scroll_offset = (
                snap_to_device(node.scroll_offset.0, scale),
                snap_to_device(node.scroll_offset.1, scale),
            );
            // A writer that is not the wheel chose this offset: the
            // wheel's sub-pixel remainder is not part of it (the wheel
            // writes its own back after this call).
            node.scroll_remainder = (0.0, 0.0);
            node.dirty.insert(DirtyFlags::PAINT);
            // Per-axis (#535): `flow_extent` folds children into whichever
            // axis does not clip, so it reads this node's own scroll offset
            // whenever *either* axis is open, not only when both are —
            // `!clips_overflow()` (both clip) would under-invalidate a box
            // clipping on one axis alone.
            let (clip_x, clip_y) = node.clip_axes();
            let extent_reads_scroll = !clip_x || !clip_y;
            self.hit_cache.invalidate_scroll(extent_reads_scroll);
            self.invalidation.dirty_nodes.insert(id);
            self.damage.paint_dirty_nodes.push(id);
            // An absolute box whose containing block is above this scroller
            // is not its content and must not ride it (#386): its `layout`
            // is parent-relative, so it is written again against the new
            // offset. That moves a box, which a scroll otherwise does not —
            // and it needs no more of the hit cache than the scroll already
            // dropped: an absolute box is positioned, so no ancestor's flow
            // extent holds it, and the stacking sequences that hold its
            // offset went with `invalidate_scroll` above. One flag read when
            // this node is between no such box and its containing block.
            crate::out_of_flow::replace_after_scroll(self, id);
        }
    }
}
