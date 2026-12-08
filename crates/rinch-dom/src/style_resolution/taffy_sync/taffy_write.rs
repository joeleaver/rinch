//! The last step of a node's Taffy sync: its Taffy style, written only when
//! it changed, and the measure contexts no Taffy style carries.

use crate::RinchDocument;
use crate::node::RawNodeId;
use crate::style_resolution::taffy_base::TaffyStyleSync;

use super::TaffySyncPass;

impl RinchDocument {
    /// Write `node_id`'s Taffy style from its assigned computed style, when it
    /// changed, and re-sync the measure contexts no Taffy style carries.
    #[inline(always)] // One call site: see the `taffy_sync` module doc.
    pub(super) fn write_taffy_style(
        &mut self,
        node_id: RawNodeId,
        taffy_id: taffy::NodeId,
        pass: &mut TaffySyncPass,
    ) {
        match self.sync_composed_taffy_style(node_id, taffy_id) {
            TaffyStyleSync::Unchanged => {}
            TaffyStyleSync::Changed { structural } => {
                // Only set ifc_dirty when display or position changes —
                // that's what affects IFC structure. Display covers
                // inline/block mixing, display:contents and display:none;
                // position covers in-flow ↔ out-of-flow flips (Taffy's
                // `position` is Absolute exactly for CSS absolute/fixed),
                // which change whether a sibling run needs an anonymous
                // box and whether this node's parent needs a measure leaf
                // (#466) — a runtime `static → absolute` toggle would
                // otherwise never re-run IFC setup and the leaf decision
                // would go stale. Other layout changes (width, padding,
                // margin) don't need IFC rebuild.
                if structural {
                    self.tree
                        .seed_ifc(node_id, crate::ifc_scope::IfcSeed::Subtree);
                }
                self.tree.invalidation.layout_dirty = true;
                // A Taffy style change reaches this node's own box through
                // the compute — unless an atomic inline sits between it and
                // the compute root, which is every node inside one (#661).
                self.mark_atomic_inline_dirty(node_id);
                pass.taffy_style_changed_count += 1;
            }
            TaffyStyleSync::Fresh => {
                self.tree.invalidation.layout_dirty = true;
                self.tree
                    .seed_ifc(node_id, crate::ifc_scope::IfcSeed::Subtree);
                pass.taffy_style_changed_count += 1;
            }
        }

        // A text-entry control's content height is its line height times
        // its rows (#297), and the line height is no Taffy property — so the
        // measure context is re-synced from the new computed style here,
        // and a change is a layout change of its own.
        if crate::form_control::sync_form_control_measure(
            &mut self.tree,
            &mut self.font_cx,
            &mut self.layout_cx,
            node_id,
        ) {
            self.tree.invalidation.layout_dirty = true;
            self.mark_atomic_inline_dirty(node_id);
        }
        // A canvas's natural size is its `width`/`height` attributes
        // (#1173), which reach no Taffy style either.
        if crate::replaced::sync_replaced_measure(&mut self.tree, node_id) {
            self.tree.invalidation.layout_dirty = true;
            self.mark_atomic_inline_dirty(node_id);
        }
        // An `<img>` with no picture: whether it is sized, its font and
        // `--rinch-img-placeholder` are all computed style (#2309).
        self.sync_img_placeholder(node_id);
    }
}
