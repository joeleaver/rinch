//! What a restyled node tells the document beyond its own box: the
//! paint and damage features it turns on, and the out-of-flow, table and
//! float work its restyle queues.

use crate::RinchDocument;
use crate::computed_style::{DimensionValue, TablePart};
use crate::node::RawNodeId;

use super::PriorStyle;

impl RinchDocument {
    /// Record what `node_id`'s assigned style turns on for the whole
    /// document: the features paint and damage skip until one node uses
    /// them, and its table host and cell height.
    #[inline(always)] // One call site: see the `taffy_sync` module doc.
    pub(super) fn note_style_features(
        &mut self,
        node_id: RawNodeId,
        old_table_part: TablePart,
        old_height: DimensionValue,
    ) {
        // Lets the read-back skip `html_align_dx` in documents that
        // never use the attribute (`OutOfFlowState::html_align_seen`).
        if self.tree.nodes[node_id].computed_style.html_align.is_some() {
            self.tree.out_of_flow.html_align_seen = true;
        }
        self.note_table_host(node_id);
        self.note_cell_height(node_id, old_table_part, old_height);

        // An inline element that casts a `text-shadow` other than its
        // parent's makes its IFC's runs cast more than one list (#1048);
        // until one does, paint skips looking for them.
        if !self.tree.paint_features.inline_text_shadows {
            self.note_inline_text_shadow(node_id);
        }
        // An inline element with an outline turns on paint's walk for
        // the outlines round inline fragments (#2973).
        if !self.tree.paint_features.inline_outlines {
            let cs = &self.tree.nodes[node_id].computed_style;
            if cs.display == crate::computed_style::DisplayValue::Inline
                && crate::ifc::has_outline(cs)
            {
                self.tree.paint_features.inline_outlines = true;
            }
        }
        // A filter that moves pixels anywhere turns on damage's walk for
        // the blur reach of a dirty node's ancestors (#2719).
        if self.tree.nodes[node_id].computed_style.has_raster_filter() {
            self.tree.paint_features.raster_filters = true;
        }
        // A `backdrop-filter` that changes something turns on paint's
        // backdrop-root stack and damage's growth for it (#2719).
        if self.tree.nodes[node_id]
            .computed_style
            .has_backdrop_effect()
        {
            self.tree.paint_features.backdrop_filters = true;
            if !self.tree.damage.backdrop_nodes.contains(&node_id) {
                self.tree.damage.backdrop_nodes.push(node_id);
            }
        }
        // `font-synthesis-weight: none` anywhere turns on paint's per-run
        // look-up of it (#2296).
        if !self.tree.nodes[node_id]
            .computed_style
            .font_synthesis_weight
        {
            self.tree.paint_features.font_synthesis_weight_off = true;
        }
        // A text fill, stroke or `background-clip: text` anywhere turns
        // on paint's per-run look-up of them (#2719).
        {
            let cs = &self.tree.nodes[node_id].computed_style;
            if !cs.text_paint.is_plain() || !cs.background_clip_text.is_empty() {
                self.tree.paint_features.text_paint_effects = true;
            }
        }
    }

    /// Mark `node_id` styled, and queue the re-placement, cell alignment,
    /// float and table work its restyle owes.
    #[inline(always)] // One call site: see the `taffy_sync` module doc.
    pub(super) fn note_restyled_boxes(&mut self, node_id: RawNodeId, prior: &PriorStyle) {
        let PriorStyle {
            was_inline_level,
            old_position,
            old_table_part,
            ..
        } = *prior;
        // Mark node as styled so future changes can trigger transitions —
        // once it has been rendered (`Node::styled_unrendered`).
        if !self.tree.nodes[node_id].has_been_styled {
            self.tree.nodes[node_id].styled_unrendered = true;
            self.tree.invalidation.styled_unrendered.push(node_id);
        }
        self.tree.nodes[node_id].has_been_styled = true;

        // An out-of-flow box that was inline-level keeps its static
        // position in its line, a block-level one below it (#634) — and
        // which it was is no Taffy value: `position` blockified both to
        // the same box. The read-back places it; ask for one.
        {
            let node = &self.tree.nodes[node_id];
            if (was_inline_level != node.computed_style.inline_level_before_blockify
                || old_position != node.computed_style.position)
                && node.is_out_of_flow()
            {
                self.tree.invalidation.layout_dirty = true;
            }
        }

        {
            // A restyle wrote the cascade's values back over what the
            // table's last rebuild left there, and any part's style can
            // move the table. The `vertical-align` padding went with it,
            // while the children keep their offset (`kids_shift`): the
            // cell is aligned again at the end of this layout even when
            // nothing reads it back — a colour change runs no compute,
            // and left its content at the top of the cell (#2144).
            let node = &mut self.tree.nodes[node_id];
            if let Some(c) = node.table_cell.as_mut() {
                c.base = None;
                c.shift = 0.0;
                self.tree.blocks.cells_to_align.push(node_id);
            }
            // The same for a cell in an anonymous inline-table's place (#2514).
            if let Some(c) = node.anon_cell.as_mut() {
                c.shift = 0.0;
                self.tree.blocks.cells_to_align.push(node_id);
            }
            if self.tree.nodes[node_id].computed_style.float.is_floated() {
                self.note_float(node_id);
            }
            let new = &self.tree.nodes[node_id].computed_style;
            if new.table_part != crate::computed_style::values::TablePart::None
                || old_table_part != new.table_part
            {
                let from = if new.table_part == crate::computed_style::values::TablePart::Table {
                    Some(node_id)
                } else {
                    self.tree.nodes[node_id].parent
                };
                if let Some(table) = from.and_then(|p| Self::table_of(&self.tree, p))
                    && self.tree.blocks.tables_owed.last() != Some(&table)
                {
                    self.tree.blocks.tables_owed.push(table);
                }
            }
        }
    }
}
