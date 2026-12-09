//! Scroll fix-ups after layout: a value-changed `<textarea>`'s extent, and the
//! clamp that holds every scroll container's offset inside its range.

use crate::RinchDocument;
use crate::node::RawNodeId;

impl RinchDocument {
    /// The `<textarea>`s whose value changed since the last resolve
    /// (`Invalidation::textarea_extent_dirty`), on a resolve that runs no layout:
    /// shape each one's text for its scroll range, so `scroll_height`, the
    /// wheel and the bars read the new value's height right after the write,
    /// and hold its scroll offset inside that range — a value that shrank to
    /// fit scrolls back to 0, as Chrome's does — with its `onscroll` queued
    /// like layout's clamp (review of #2023). A value that grew moves
    /// nothing: Chrome keeps the offset.
    pub(super) fn refresh_value_changed_textareas(&mut self) {
        let ids = std::mem::take(&mut self.tree.invalidation.textarea_extent_dirty);
        for id in ids {
            if !self
                .tree
                .nodes
                .get(id)
                .is_some_and(|n| n.tag() == Some("textarea"))
            {
                continue;
            }
            crate::form_control::refresh_textarea_extent(
                &self.tree,
                &mut self.font_cx,
                &mut self.layout_cx,
                id,
            );
            let offset = self.tree.nodes[id].scroll_offset.1;
            if offset == 0.0 {
                continue;
            }
            // The range `clamp_scroll_offsets` holds every scroll container
            // in: one extent walk, against the content box the bars use.
            let content = crate::paint::scrollbar::content_extents(&self.tree, id).1;
            let visible = crate::paint::scrollbar::visible_extents(&self.tree, id).1;
            let max = self.tree.snap_scroll_offset((content - visible).max(0.0));
            if offset > max {
                self.tree.nodes[id].scroll_offset.1 = max;
                // Repaints the field and re-places any absolute box that
                // summed the old offset, as the wheel's scroll does.
                self.tree.mark_scrolled(id);
                self.tree.queue_scroll_clamp(id, max);
            }
        }
    }

    /// Clamp scroll offsets for all scroll containers to their valid range.
    /// After layout changes (e.g., viewport resize), a container's content or
    /// visible area may have changed, making the old scroll offset too large.
    pub(super) fn clamp_scroll_offsets(&mut self) {
        // A `<textarea>`'s extent is its text (#827), shaped at its new width
        // before it is read — below, and by the wheel, the bars and
        // `scroll_height` until the next layout. Shaped only when its text,
        // caret, width or font changed (`form_control::displayed_metrics`).
        // A document that never made a textarea scans nothing.
        //
        // Its text column is first set to the unrounded width this layout
        // gave it (`form_control::text_column`), and a textarea whose column
        // moved without its rounded box moving is repainted: its lines may
        // break differently.
        if self.tree.counts.textarea_elements > 0 {
            for (id, node) in self.tree.nodes.iter() {
                if node.tag() == Some("textarea") {
                    let width = self
                        .tree
                        .taffy
                        .node_unrounded_layout(node)
                        .map(crate::form_control::unrounded_content_width);
                    let caches = node.form_caches_or_init();
                    if caches.textarea_content_width.replace(width) != width {
                        self.tree.damage.paint_dirty_nodes.push(id);
                    }
                    crate::form_control::refresh_textarea_extent(
                        &self.tree,
                        &mut self.font_cx,
                        &mut self.layout_cx,
                        id,
                    );
                }
            }
        }
        // Collect (node_id, max_scroll) for nodes that need clamping
        let mut clamps: Vec<(RawNodeId, f64)> = Vec::new();
        for (node_id, _) in self.tree.nodes.iter() {
            let node = &self.tree.nodes[node_id];
            if !node.scrolls_y() {
                continue;
            }
            if node.scroll_offset == (0.0, 0.0) {
                continue;
            }
            // The one extent walk (#995): the range the wheel, the bars and
            // `scroll_height - client_height` answer. A walk of its own here — it was the
            // direct `children` only — took back on every layout pass the
            // range that one grants: an anonymous box's lines, a `display:
            // contents` wrapper's children, an IFC root's inline content.
            //
            // The content box `scrollbars` and the wheel's finders measure
            // against (`client_height` is it plus the padding, #3212) (#769) — one computation, not a copy.
            let visible_h = crate::paint::scrollbar::visible_extents(&self.tree, node_id).1;
            // First without the absolute boxes listed for this container
            // from below its children (#770): they only add to the range, so
            // an offset inside the rest needs no clamp and the walk measures
            // none of them — the common case, a long list scrolled anywhere
            // but its end, whose layout would otherwise measure every row's
            // badge.
            //
            // And first from the rounded rects alone (#2116): an offset more
            // than their slack inside that range is inside the whole-pixel
            // one, so a layout measures no container unrounded for this.
            let rounded_flow =
                crate::paint::scrollbar::content_extents_in_flow_rounded(&self.tree, node_id).1;
            let slack = crate::paint::scrollbar::ROUNDED_RANGE_SLACK;
            if node.scroll_offset.1 <= (rounded_flow - visible_h - slack).max(0.0) {
                continue;
            }
            let flow_height =
                crate::paint::scrollbar::content_extents_in_flow(&self.tree, node_id).1;
            if node.scroll_offset.1 <= (flow_height - visible_h).max(0.0) {
                continue;
            }
            let content_height = crate::paint::scrollbar::content_extents(&self.tree, node_id).1;
            let max_scroll = (content_height - visible_h).max(0.0);
            if node.scroll_offset.1 > max_scroll {
                // On the device pixel grid, at or below the range (#1543),
                // so the clamped offset is not clamped again next pass.
                clamps.push((node_id, self.tree.snap_scroll_offset(max_scroll)));
            }
        }
        for (node_id, max_scroll) in clamps {
            self.tree.nodes[node_id].scroll_offset.1 = max_scroll;
            self.tree.nodes[node_id].scroll_remainder = (0.0, 0.0);
            // An absolute box placed past this scroller summed the old
            // offset (`out_of_flow::replace_all`).
            self.tree.out_of_flow.abs_late_moves = true;
            // Queue a deferred scroll notification so the clamp isn't a silent
            // mutation (#144).
            self.tree.queue_scroll_clamp(node_id, max_scroll);
        }
    }
}
