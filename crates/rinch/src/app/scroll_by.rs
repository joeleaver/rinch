//! Moving a scroll container by a distance: the one primitive the wheel, the
//! keyboard, a drag's auto-scroll and the editor's paging share.

use super::*;

impl RinchApp {
    /// Move `id`'s vertical scroll offset by `dy` content pixels (positive
    /// scrolls down), clamped to its range: the vertical scroll write of a
    /// gesture, the wheel's and a drag's auto-scroll alike. The offset is kept
    /// on the device pixel grid (#1543); what a delta leaves below it is kept
    /// too, so sub-pixel deltas still add up.
    ///
    /// Answers whether the offset moved and, with it, the container's
    /// `data-onscroll` handler, which the caller fires once no borrow of the
    /// document is held.
    pub(crate) fn scroll_vertically_by(
        doc_mut: &mut RinchDocument,
        id: u64,
        dy: f64,
    ) -> (bool, Option<usize>) {
        let nid = rinch_core::dom::NodeId(id);
        let content_height = doc_mut.scroll_height(nid);
        let visible_height = doc_mut.client_height(nid);
        let max_scroll = (content_height - visible_height).max(0.0);

        // Read handler ID before mutable borrow
        let handler_id = doc_mut
            .tree
            .nodes
            .get(id)
            .and_then(|n| n.attributes().get("data-onscroll"))
            .and_then(|s| s.parse::<usize>().ok());
        let old_y = doc_mut.scroll_top(nid);
        let remainder = doc_mut
            .tree
            .nodes
            .get(id)
            .map_or((0.0, 0.0), |n| n.scroll_remainder);
        let precise = (old_y + remainder.1 + dy).clamp(0.0, max_scroll);
        let new_y = doc_mut.tree.snap_scroll_offset(precise);
        let mut moved = false;
        if new_y != old_y {
            if let Some(node) = doc_mut.tree.nodes.get_mut(id) {
                node.scroll_offset.1 = new_y;
                doc_mut.tree.mark_scrolled(id);
                moved = true;
            }
            doc_mut.tree.invalidation.dirty_nodes.insert(id);
        }
        // After `mark_scrolled`, which zeroes the remainder every other writer
        // leaves stale.
        if let Some(node) = doc_mut.tree.nodes.get_mut(id) {
            node.scroll_remainder = (remainder.0, precise - new_y);
        }
        (moved, handler_id.filter(|_| moved))
    }

    /// Move `id`'s horizontal scroll offset by `dx` content pixels (positive
    /// scrolls right), clamped to its range — `-range..=0` for a container
    /// that scrolls from its right edge (`scrollbar::scroll_bounds`, #2546):
    /// the horizontal twin of
    /// [`Self::scroll_vertically_by`], the wheel's and a drag's auto-scroll
    /// alike. On the device pixel grid, keeping what falls below it (#1543);
    /// the vertical remainder is kept.
    pub(crate) fn scroll_horizontally_by(
        doc_mut: &mut RinchDocument,
        id: u64,
        dx: f64,
    ) -> (bool, Option<usize>) {
        let (min_scroll, max_scroll) = rinch_dom::paint::scrollbar::scroll_bounds(
            &doc_mut.tree,
            id,
            rinch_dom::paint::scrollbar::ScrollbarAxis::Horizontal,
        );
        let handler_id = doc_mut
            .tree
            .nodes
            .get(id)
            .and_then(|n| n.attributes().get("data-onscroll"))
            .and_then(|s| s.parse::<usize>().ok());
        let device_scale = doc_mut.tree.device_scale;
        let mut moved = false;
        if let Some(node) = doc_mut.tree.nodes.get_mut(id) {
            let precise =
                (node.scroll_offset.0 + node.scroll_remainder.0 + dx).clamp(min_scroll, max_scroll);
            let new_x = rinch_dom::node::snap_to_device(precise, device_scale);
            let remainder = (precise - new_x, node.scroll_remainder.1);
            if new_x != node.scroll_offset.0 {
                node.scroll_offset.0 = new_x;
                doc_mut.tree.mark_scrolled(id);
                moved = true;
            }
            // After `mark_scrolled`, which zeroes both: this axis keeps its new
            // remainder, the vertical one is kept.
            if let Some(node) = doc_mut.tree.nodes.get_mut(id) {
                node.scroll_remainder = remainder;
            }
        }
        (moved, handler_id.filter(|_| moved))
    }

    /// Scroll `s` by `dy` for a page key and fire its `onscroll`, as the wheel
    /// does. Returns how far it actually moved.
    #[cfg(feature = "windowing")]
    pub(super) fn page_scroll_by(
        &mut self,
        doc: &Rc<RefCell<RinchDocument>>,
        s: u64,
        dy: f64,
    ) -> f64 {
        use rinch_core::dom::NodeId;
        let (scrolled, fired) = {
            let mut d = doc.borrow_mut();
            let before = d.scroll_top(NodeId(s));
            let (moved, handler) = Self::scroll_vertically_by(&mut d, s, dy);
            if moved {
                self.scene_dirty = true;
                // A snap container settles from where the page left it
                // (`scroll_snap`), on the next frame.
                let now = d.animation_now_ms();
                self.snap_owe_settle(&mut d, s, super::scroll_snap::Wait::At(now));
                d.snap_track(s);
            }
            (
                d.scroll_top(NodeId(s)) - before,
                handler.map(|h| (h, Self::scroll_event_for(&d.tree, s))),
            )
        };
        if let Some((h, event)) = fired {
            rinch_core::events::dispatch_scroll_event(rinch_core::events::EventHandlerId(h), event);
        }
        scrolled
    }
}
