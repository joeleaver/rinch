//! The fixpoints run between root computes: the size check of boxes whose
//! containing block is a non-parent ancestor
//! ([`RinchDocument::resolve_ancestor_absolutes`]) and of boxes shrunk to fit
//! from their static position
//! ([`RinchDocument::resolve_static_shrink_to_fit`]).

use super::place::replace_all;
use super::size::{
    apply_out_of_flow_size_overrides, copy_baked_fields, fit_in_layout_parent,
    fits_from_static_position, same_baked_fields, sizes_from_static_position, unbake,
};
use super::static_anchor::{StaticAnchor, static_anchors};
use super::{ContainingBox, OutOfFlowKind, has_inline_containing_block, out_of_flow_kind};
use crate::RinchDocument;
use crate::computed_style::PositionValue;
use crate::node::{OverrideSource, RawNodeId};

impl RinchDocument {
    /// Bring every absolute box that is **shrunk to fit from its static
    /// position** (#1404; `OutOfFlowState::abs_static_fits`, the ones the read-back
    /// placed) into agreement with where that position is now: the box's
    /// room is what that position leaves of its containing block
    /// ([`static_anchors`]). Returns whether any Taffy style was
    /// rewritten; the caller then goes round — compute, read-back, lines.
    ///
    /// Called once the lines are built, because that is when the position is
    /// final: it may be a place in a line (#632, #634), and a box on the way
    /// to the containing block may be an atomic inline its own line has just
    /// placed. So the boxes the late writes moved are placed first
    /// ([`replace_all`]).
    ///
    /// The anchor is kept on the node (`RareLayout::abs_static_anchor`), where every
    /// bake of the box reads it, so a layout in which it did not move
    /// rewrites nothing: one extra compute when such a box is first laid out
    /// away from its containing block's start edge, and one when it moves.
    /// A box resolved by Taffy itself carries a length from its parent's
    /// last layout, which is compared here every layout: one more compute
    /// per resize of that parent. A box's own width does not move its static
    /// position (an out-of-flow box sizes nothing above it), so one round
    /// settles it.
    ///
    /// One `is_empty` in a document with no such box.
    pub(crate) fn resolve_static_shrink_to_fit(&mut self) -> bool {
        if self.tree.out_of_flow.abs_static_fits.is_empty() {
            return false;
        }
        replace_all(&mut self.tree);
        let fits = std::mem::take(&mut self.tree.out_of_flow.abs_static_fits);
        self.tree
            .perf
            .add(crate::perf::Counter::AbsBoxesVisited, fits.len() as u64);
        let mut changed = false;
        for &(id, kind) in &fits {
            let cs = &self.tree.nodes[id].computed_style;
            let (statics_x, statics_y) = match kind {
                Some(_) => sizes_from_static_position(cs),
                None => (fits_from_static_position(cs), false),
            };
            let (anchor, anchor_y) = if statics_x || statics_y {
                match static_anchors(&mut self.tree, id, kind) {
                    Some((x, y)) => (
                        if statics_x { x } else { StaticAnchor::EDGE },
                        if statics_y { y } else { StaticAnchor::EDGE },
                    ),
                    None => continue,
                }
            } else {
                (StaticAnchor::EDGE, StaticAnchor::EDGE)
            };
            let node = &self.tree.nodes[id];
            let rare = node.rare_layout();
            let moved =
                !rare.abs_static_anchor.same(anchor) || !rare.abs_static_anchor_y.same(anchor_y);
            // A box resolved against a block Taffy does not know is kept in
            // step with that block's size by the bake sites and
            // `resolve_ancestor_absolutes`, which read the offset: only a
            // move is this pass's. One Taffy resolves itself carries a size
            // baked from its parent's last layout, which this pass alone
            // checks against the size the compute just gave the parent.
            if kind.is_some() && !moved {
                continue;
            }
            let Some(taffy_id) = self.tree.taffy.taffy_of_node(node.id) else {
                continue;
            };
            // Neither has a size built from its computed values.
            if node.estimated_height.is_some() || node.taffy_style_owned_by_contents_splice() {
                continue;
            }
            self.tree.nodes[id].set_rare_layout(|r| &mut r.abs_static_anchor, anchor);
            self.tree.nodes[id].set_rare_layout(|r| &mut r.abs_static_anchor_y, anchor_y);
            let node = &self.tree.nodes[id];
            let Ok(current) = self.tree.taffy.style(taffy_id) else {
                continue;
            };
            let mut next = current.clone();
            unbake(&node.computed_style, false, &mut next);
            match kind {
                Some(kind) => {
                    let Some(cb) = ContainingBox::of(&self.tree, kind) else {
                        continue;
                    };
                    apply_out_of_flow_size_overrides(node, (cb.width, cb.height), &mut next);
                }
                None => fit_in_layout_parent(&self.tree, node, &mut next),
            }
            if !same_baked_fields(&next, current) {
                let _ = self
                    .tree
                    .taffy
                    .override_style(taffy_id, OverrideSource::OutOfFlow, next);
                // The root compute does not reach a box inside an atomic
                // inline (#661).
                self.mark_atomic_inline_dirty(id);
                self.tree.perf.bump(crate::perf::Counter::TaffyStyleChanges);
                changed = true;
            }
        }
        self.tree.out_of_flow.abs_static_fits = fits;
        changed
    }

    /// Bring every absolute box whose containing block is a non-parent
    /// ancestor (#386) into agreement with that ancestor's size **as the
    /// compute that just ran left it**. Returns whether any Taffy style was
    /// rewritten — the caller re-runs the compute until this answers `false`
    /// (see `resolve_layout` and the module doc).
    ///
    /// Each box is compared, not assumed: the fields a bake writes are
    /// rebuilt from the computed values and the ancestor's padding box and
    /// the style written only where one differs, so a box a style site
    /// already baked correctly, and one whose size does not depend on its
    /// containing block at all, cost a compare and no compute. A box that
    /// **was** baked against an ancestor and no longer has one — an
    /// intermediate box became `display: contents`, or the hoisting changed —
    /// is put back the same way.
    ///
    /// Iterates [`OutOfFlowState::ancestor_absolutes`](crate::OutOfFlowState::ancestor_absolutes) and nothing else: a document
    /// whose absolute boxes are all Taffy's own answer pays one `is_empty`.
    ///
    /// With `inline_only`, only the boxes whose containing block is an
    /// inline span (#631) are looked at: the call `resolve_layout` makes
    /// after the lines are built, which is when such a block has the size
    /// this layout gives it. For those boxes, and only in that call, a block
    /// that cannot be measured (the span became a split inline) takes a bake
    /// back, so the box is Taffy's again.
    pub(crate) fn resolve_ancestor_absolutes(&mut self, inline_only: bool) -> bool {
        if self.tree.out_of_flow.ancestor_absolutes.is_empty() {
            return false;
        }
        let mut ids: Vec<RawNodeId> = self
            .tree
            .out_of_flow
            .ancestor_absolutes
            .iter()
            .copied()
            .collect();
        if inline_only {
            ids.retain(|&id| {
                has_inline_containing_block(&self.tree, out_of_flow_kind(&self.tree, id))
            });
        }
        self.tree
            .perf
            .add(crate::perf::Counter::AbsBoxesVisited, ids.len() as u64);
        let mut changed = false;
        // The fields a bake touches, rebuilt here per box; the rest of a
        // style is only cloned for a box that is actually rewritten.
        let mut next = taffy::Style::DEFAULT;
        for id in ids {
            let live = self
                .tree
                .nodes
                .get(id)
                .is_some_and(|n| n.box_position() == PositionValue::Absolute);
            if !live {
                // Freed, or no longer absolute: a superset entry to drop.
                self.tree.out_of_flow.ancestor_absolutes.remove(&id);
                if let Some(node) = self.tree.nodes.get_mut(id) {
                    node.abs_ancestor_recorded = false;
                    node.abs_ancestor_baked = false;
                }
                continue;
            }
            let node = &self.tree.nodes[id];
            let Some(taffy_id) = self.tree.taffy.taffy_of_node(node.id) else {
                continue;
            };
            // Neither has a size built from its computed values to compare.
            if node.estimated_height.is_some() || node.taffy_style_owned_by_contents_splice() {
                continue;
            }
            let kind = out_of_flow_kind(&self.tree, id);
            let was_baked = node.abs_ancestor_baked;
            let Ok(current) = self.tree.taffy.style(taffy_id) else {
                continue;
            };
            copy_baked_fields(&mut next, current);
            // Whether the box stays in the set although it carries no bake.
            let mut keep = false;
            let baked = match kind {
                Some(OutOfFlowKind::AncestorAbsolute(cb)) => {
                    match ContainingBox::of_ancestor(&self.tree, cb) {
                        Some(cb) => {
                            unbake(&node.computed_style, false, &mut next);
                            apply_out_of_flow_size_overrides(
                                node,
                                (cb.width, cb.height),
                                &mut next,
                            );
                            true
                        }
                        // The lines are built and the span has no box in
                        // them: a size baked from the box it had is stale.
                        None if inline_only && was_baked => {
                            unbake(&node.computed_style, true, &mut next);
                            keep = true;
                            false
                        }
                        None => continue,
                    }
                }
                // Baked against an ancestor it no longer resolves against.
                _ if was_baked => {
                    unbake(&node.computed_style, true, &mut next);
                    match kind {
                        Some(_) => {
                            let vp = self.tree.viewport;
                            apply_out_of_flow_size_overrides(
                                node,
                                (vp.width, vp.height),
                                &mut next,
                            );
                        }
                        // Taffy's own answer again, as a style site would
                        // have written it.
                        None => fit_in_layout_parent(&self.tree, node, &mut next),
                    }
                    false
                }
                // Neither ancestor-resolved nor carrying an ancestor's size:
                // nothing here is this pass's business any more.
                _ => {
                    self.tree.out_of_flow.ancestor_absolutes.remove(&id);
                    self.tree.nodes[id].abs_ancestor_recorded = false;
                    continue;
                }
            };
            let rewritten = (!same_baked_fields(&next, current)).then(|| {
                let mut full = current.clone();
                copy_baked_fields(&mut full, &next);
                full
            });
            let node = &mut self.tree.nodes[id];
            node.abs_ancestor_baked = baked;
            if !baked && !keep {
                node.abs_ancestor_recorded = false;
                self.tree.out_of_flow.ancestor_absolutes.remove(&id);
            }
            if let Some(full) = rewritten {
                let _ = self
                    .tree
                    .taffy
                    .override_style(taffy_id, OverrideSource::OutOfFlow, full);
                // The root compute does not reach a box inside an atomic
                // inline (#661).
                self.mark_atomic_inline_dirty(id);
                self.tree.perf.bump(crate::perf::Counter::TaffyStyleChanges);
                changed = true;
            }
        }
        changed
    }
}
