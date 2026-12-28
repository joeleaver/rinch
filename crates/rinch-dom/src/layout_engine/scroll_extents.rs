//! A `<textarea>`'s scroll extent, shaped after a layout or after its value
//! changed. The clamp that reads it is `crate::scroll_range`'s.

use crate::RinchDocument;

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
            if offset == 0.0 || self.tree.scroll_unsettled(id) {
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

    /// Bring every `<textarea>`'s scroll extent up to date with the layout
    /// just run, before `clamp_scroll_offsets` reads it.
    pub(super) fn refresh_textarea_extents(&mut self) {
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
    }
}
