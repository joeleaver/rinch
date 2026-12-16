//! [`DomScroll`] for [`RinchDocument`]: scroll offsets, extents and requests,
//! and the page scroll lock.

use rinch_core::dom::{DomScroll, NodeId};

use super::RinchDocument;

impl DomScroll for RinchDocument {
    fn set_scroll_top(&mut self, node: NodeId, scroll_top: f64) {
        self.scroll_to_with(
            node,
            None,
            Some(scroll_top),
            rinch_core::dom::ScrollBehavior::Auto,
        );
    }

    /// A scroll write on either axis (#2291). `Auto` follows the box's
    /// computed `scroll-behavior`; a smooth write becomes a request the app
    /// animates ([`crate::NodeTree::request_smooth_scroll`]) and leaves the
    /// offset where it is for now, as `scrollTop` reads in a browser right
    /// after a smooth write. An instant write replaces a pending request.
    ///
    /// An instant write that moves the box queues its `onscroll`
    /// ([`crate::NodeTree::queue_scroll_event`]), which the runtime fires
    /// after the frame's layout with the clamps' events; a smooth one is heard
    /// from the animator as it moves.
    fn scroll_to_with(
        &mut self,
        node: NodeId,
        left: Option<f64>,
        top: Option<f64>,
        behavior: rinch_core::dom::ScrollBehavior,
    ) {
        use rinch_core::dom::ScrollBehavior;
        // #723: an id that names no live node is a no-op, as on the web.
        if !self.tree.nodes.contains(node.0) {
            return;
        }
        let smooth = match behavior {
            ScrollBehavior::Smooth => true,
            ScrollBehavior::Instant => false,
            ScrollBehavior::Auto => self.tree.scroll_behavior_smooth(node.0),
        };
        let mut wrote = false;
        let before = self.tree.nodes[node.0].scroll_offset;
        let now = self.animation_now_ms();
        // A snap container's scroll ends at a snap position, chosen now from
        // where it was written to (`crate::scroll_snap`, design §3); with a
        // layout owed, the re-snap after it chooses.
        let (mut left, mut top) = (left, top);
        let intended = (left.unwrap_or(before.0), top.unwrap_or(before.1));
        let choice = self.snap_programmatic(node.0, intended, (left.is_some(), top.is_some()));
        let snapped = choice.is_some();
        if let Some(choice) = choice {
            left = left.map(|_| choice.offset.0);
            top = top.map(|_| choice.offset.1);
        }
        for (vertical, value) in [(false, left), (true, top)] {
            let Some(value) = value else { continue };
            if smooth {
                self.tree
                    .request_smooth_scroll(node.0, vertical, value, now);
                continue;
            }
            self.tree
                .scroll
                .smooth_scroll_requests
                .retain(|r| !(r.node == node.0 && r.vertical == vertical));
            if let Some(n) = self.tree.nodes.get_mut(node.0) {
                if vertical {
                    n.scroll_offset.1 = value;
                } else {
                    n.scroll_offset.0 = value;
                }
                wrote = true;
            }
        }
        if wrote {
            // Paint-dirty, and the hit cache's scroll invalidation: the
            // extents inside the scroller survive (#911).
            self.tree.mark_scrolled(node.0);
            // `onscroll`, as a browser fires `scroll` after a `scrollTop`
            // write that moved the box, and only then: compared after
            // `mark_scrolled`'s device snap, so a write that lands where the
            // box already was (a handler writing back the offset it was told)
            // fires nothing and cannot loop.
            if self.tree.nodes[node.0].scroll_offset != before {
                self.tree.queue_scroll_event(node.0);
            }
            // A snapped write is where the container rests: a later layout
            // follows the areas it chose.
            if snapped {
                self.snap_gesture_ended(node.0);
            }
        }
    }

    /// Desktop's half of `lock_scroll` (#474): record the locking overlay's root
    /// so the wheel and scrollbar paths can refuse a gesture outside it.
    ///
    /// Nothing is restyled. Setting `overflow: hidden` on the body would be the
    /// browser's move, but rinch's scrollbars are overlays with no gutter, so the
    /// only thing it would buy is a reflow — and the body's retained
    /// `scroll_offset` would then be sitting behind a fresh clip. Gating the
    /// gesture leaves the page exactly where it was.
    ///
    /// The unlock removes **one** occurrence, from the back: two overlays holding
    /// locks means two entries, and the inner one closing must leave the outer's
    /// behind. An unlock with no matching entry is ignored rather than panicking
    /// — an overlay's `on_cleanup` releases a lock its `opened_fn` effect may
    /// already have released.
    fn set_scroll_locked(&mut self, locked: bool, root: NodeId) {
        if locked {
            self.tree.scroll.scroll_lock_roots.push(root.0);
        } else if let Some(i) = self
            .tree
            .scroll
            .scroll_lock_roots
            .iter()
            .rposition(|n| *n == root.0)
        {
            self.tree.scroll.scroll_lock_roots.remove(i);
        }
    }

    // ── Scroll query API ─────────────────────────────────────────────────

    fn scroll_top(&self, node: NodeId) -> f64 {
        self.tree
            .nodes
            .get(node.0)
            .map(|n| n.scroll_offset.1)
            .unwrap_or(0.0)
    }

    fn scroll_left(&self, node: NodeId) -> f64 {
        self.tree
            .nodes
            .get(node.0)
            .map(|n| n.scroll_offset.0)
            .unwrap_or(0.0)
    }

    fn set_scroll_left(&mut self, node: NodeId, scroll_left: f64) {
        self.scroll_to_with(
            node,
            Some(scroll_left),
            None,
            rinch_core::dom::ScrollBehavior::Auto,
        );
    }

    /// `element.scrollHeight`: the box's scrollable overflow measured from
    /// the top of its **padding box**, never less than
    /// [`Self::client_height`] — the browser's definition (#3212).
    ///
    /// css-overflow-3 §2.2 makes the scrollable overflow the union of two
    /// things, and Chrome 156 measures both: a scroll container's in-flow
    /// content **extended by its end padding**, and every box's border box
    /// where it is drawn (an absolute, offset or transformed box, a
    /// descendant overflowing its parent), which no padding extends. A box
    /// that is no scroll container has only the second kind plus its
    /// in-flow content as it is: the 300x200 fixture padded 7 / 11 / 13 / 17
    /// holding a 600x500 block answers 617x507 at `overflow: visible`,
    /// 628x520 at `hidden` or `auto`, and 600x500 for an absolute child at
    /// `left: 0; top: 0` either way.
    ///
    /// [`crate::paint::scrollbar::scroll_extents`] measures it in the
    /// content-box frame, for the padding added here: both paddings for a
    /// scroll container (`hidden`, `scroll` or `auto` on either axis), the
    /// top one alone otherwise. For a box that scrolls it is the extent the
    /// scrollbar is painted and hit-tested from, so the wheel (which clamps
    /// to it) and the bar cannot disagree about what is content (issue
    /// #396), and `scroll_height - client_height` is that range unchanged. A
    /// box holding less than its size answers its client height, as Chrome
    /// does. A box with no CSS box answers 0 (see [`Self::client_height`]).
    fn scroll_height(&self, node: NodeId) -> f64 {
        let Some(pad) = self.padding_of_box(node) else {
            return 0.0;
        };
        let (_, content) = crate::paint::scrollbar::scroll_extents(&self.tree, node.0);
        let (_, visible) = crate::paint::scrollbar::visible_extents(&self.tree, node.0);
        let client = visible + pad.top + pad.bottom;
        if pad.scroll_container {
            content.max(visible) + pad.top + pad.bottom
        } else {
            (content + pad.top).max(client)
        }
    }

    /// `element.scrollWidth`; see [`Self::scroll_height`]. A box that is no
    /// scroll container adds its inline-start padding: the right one in
    /// `direction: rtl` (Chrome 156 answers 611 for the visible box above in
    /// rtl).
    fn scroll_width(&self, node: NodeId) -> f64 {
        let Some(pad) = self.padding_of_box(node) else {
            return 0.0;
        };
        let (content, _) = crate::paint::scrollbar::scroll_extents(&self.tree, node.0);
        let (visible, _) = crate::paint::scrollbar::visible_extents(&self.tree, node.0);
        let client = visible + pad.left + pad.right;
        if pad.scroll_container {
            content.max(visible) + pad.left + pad.right
        } else {
            let start = if pad.rtl { pad.right } else { pad.left };
            (content + start).max(client)
        }
    }

    /// `element.clientHeight`: the box's **padding box** height, less a
    /// scrollbar that takes room — and rinch-dom's bars are overlays, which
    /// take none (#3212). It is the content-box height
    /// [`crate::paint::scrollbar::visible_extents`] answers (the extent
    /// `scrollbars()` compares the content against, #769) plus the padding.
    /// Until #3212 it answered the content box, where a browser answers the
    /// padding box.
    ///
    /// A node with no CSS box answers 0, as CSSOM View says and the
    /// browsers do, for all six getters (#3212): a `display: none` node or
    /// one inside a `display: none` subtree (whose styles rinch still
    /// resolves, padding included, #703), a `display: contents` node, a
    /// non-atomic inline box, a text node and a detached one. Callers read 0
    /// as "not laid out" (`VirtualList`, the Tree's window).
    fn client_height(&self, node: NodeId) -> f64 {
        self.padding_of_box(node).map_or(0.0, |pad| {
            crate::paint::scrollbar::visible_extents(&self.tree, node.0).1 + pad.top + pad.bottom
        })
    }

    /// `element.clientWidth`; see [`Self::client_height`].
    fn client_width(&self, node: NodeId) -> f64 {
        self.padding_of_box(node).map_or(0.0, |pad| {
            crate::paint::scrollbar::visible_extents(&self.tree, node.0).0 + pad.left + pad.right
        })
    }

    /// `element.clientTop`: the top border's width. (A browser adds nothing
    /// else: no scrollbar is drawn along the top.) 0 with no CSS box.
    fn client_top(&self, node: NodeId) -> f64 {
        if self.padding_of_box(node).is_none() {
            return 0.0;
        }
        f64::from(
            self.tree.nodes[node.0]
                .computed_style
                .border_top_width
                .to_px(),
        )
    }

    /// `element.clientLeft`: the left border's width. A browser adds a
    /// classic vertical scrollbar drawn on the left (a `direction: rtl` box
    /// in some engines); rinch-dom's bars are overlays and take no room. 0
    /// with no CSS box.
    fn client_left(&self, node: NodeId) -> f64 {
        if self.padding_of_box(node).is_none() {
            return 0.0;
        }
        f64::from(
            self.tree.nodes[node.0]
                .computed_style
                .border_left_width
                .to_px(),
        )
    }

    /// [`crate::paint::scrollbar::can_scroll_toward`]: the rule the desktop
    /// wheel picks its container by, so the answer is what the default scroll
    /// will do.
    fn can_scroll_toward(&self, node: NodeId, dx: f64, dy: f64) -> bool {
        crate::paint::scrollbar::can_scroll_toward(&self.tree, node.0, dx, dy)
    }

    fn request_scroll_into_view(&mut self, node: NodeId) {
        self.tree.scroll.scroll_into_view_requests.push(node.0);
    }

    fn request_scroll_to_fraction(&mut self, node: NodeId, fraction: f32, margin: f32) {
        self.tree
            .scroll
            .scroll_to_fraction_requests
            .push((node.0, fraction, margin));
    }

    fn drain_scroll_to_fraction_requests(&mut self) -> Vec<(NodeId, f32, f32)> {
        std::mem::take(&mut self.tree.scroll.scroll_to_fraction_requests)
            .into_iter()
            .map(|(n, f, m)| (NodeId(n), f, m))
            .collect()
    }

    fn drain_scroll_into_view_requests(&mut self) -> Vec<NodeId> {
        std::mem::take(&mut self.tree.scroll.scroll_into_view_requests)
            .into_iter()
            .map(NodeId)
            .collect()
    }

    fn drain_scroll_clamps(&mut self) -> Vec<(NodeId, f64)> {
        std::mem::take(&mut self.tree.scroll.pending_scroll_clamps)
            .into_iter()
            .map(|(id, offset)| (NodeId(id), offset))
            .collect()
    }
}

/// A box's padding and what decides which of it `scroll_*` count: what
/// [`RinchDocument::padding_of_box`] answers.
struct BoxPadding {
    top: f64,
    right: f64,
    bottom: f64,
    left: f64,
    /// `overflow` is `hidden`, `scroll` or `auto` on either axis: the end
    /// padding extends its in-flow content, and `scroll_extents` measures
    /// for both paddings.
    scroll_container: bool,
    rtl: bool,
}

impl RinchDocument {
    /// The padding of `node`'s CSS box, in logical pixels: what takes the
    /// content-box frame of [`crate::paint::scrollbar::visible_extents`] and
    /// `scroll_extents` to the padding-box frame the DOM's `client*` /
    /// `scroll*` answer in. `None` when the node has no CSS box (see
    /// [`DomScroll::client_height`]), for which the DOM answers 0.
    fn padding_of_box(&self, node: NodeId) -> Option<BoxPadding> {
        use crate::computed_style::DisplayValue;
        use crate::node::DisplayMode;
        use rinch_core::dom::DomTree;
        if !self.is_connected(node) {
            return None;
        }
        let n = self.tree.get(node.0)?;
        if !n.is_element()
            || n.computed_style.display == DisplayValue::Contents
            || n.display_mode == DisplayMode::Inline
        {
            return None;
        }
        let mut current = Some(node.0);
        while let Some(id) = current {
            let a = self.tree.get(id)?;
            if a.computed_style.display == DisplayValue::None {
                return None;
            }
            current = a.parent;
        }
        let cs = &n.computed_style;
        Some(BoxPadding {
            top: f64::from(cs.padding_top.to_px()),
            right: f64::from(cs.padding_right.to_px()),
            bottom: f64::from(cs.padding_bottom.to_px()),
            left: f64::from(cs.padding_left.to_px()),
            scroll_container: crate::out_of_flow::is_scroll_container(n),
            rtl: cs.direction_rtl,
        })
    }
}
