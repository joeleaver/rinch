//! Marking nodes dirty: for layout, for paint (and the pixels a removed or
//! moved box leaves), and for restyle, with the attribute caches a write
//! refreshes.

use super::RinchDocument;
use crate::node::DirtyFlags;
use crate::node::RawNodeId;
use servo_arc::Arc as ServoArc;
use style::properties::PropertyDeclarationBlock;
use style::shared_lock::Locked;

impl RinchDocument {
    /// Mark a node and its ancestors as needing layout.
    fn mark_dirty_up(&mut self, node_id: RawNodeId, flags: DirtyFlags) {
        let mut current = Some(node_id);
        while let Some(id) = current {
            if let Some(node) = self.tree.nodes.get_mut(id) {
                node.dirty.insert(flags);
                current = node.parent;
            } else {
                break;
            }
        }
    }

    /// Forget the nodes mutated since the dirty list was last taken, as
    /// [`DomTree::take_dirty_nodes`](rinch_core::dom::DomTree::take_dirty_nodes)
    /// does, for a caller with no use for the list: the shell's layout pass
    /// takes it only to empty it. Emptied in place, it keeps its room, so the
    /// first write of the next frame does not allocate a new set (#3527).
    /// Room far beyond what this frame used (an app's first build marks
    /// every node) is given back, since walking the set costs its capacity.
    pub fn clear_dirty_nodes(&mut self) {
        // What a skipped sibling mark would have pushed again (#2627).
        crate::node::invalidate_sibling_marks();
        let dirty = &mut self.tree.invalidation.dirty_nodes;
        let used = dirty.len();
        dirty.clear();
        if dirty.capacity() > 1024 && used * 8 < dirty.capacity() {
            dirty.shrink_to(used * 2);
        }
    }

    /// Push a node to the dirty list with layout+paint flags.
    pub(crate) fn push_dirty(&mut self, node_id: RawNodeId) {
        self.push_dirty_flags(node_id, DirtyFlags::LAYOUT | DirtyFlags::PAINT);
    }

    /// Push a node to the dirty list with specific flags.
    pub(crate) fn push_dirty_flags(&mut self, node_id: RawNodeId, flags: DirtyFlags) {
        if self.tree.contains(node_id) {
            self.tree.nodes[node_id].dirty.insert(flags);
            self.tree.push_dirty(node_id);
            if flags.contains(DirtyFlags::LAYOUT) {
                // Don't set layout_dirty here — it's set by:
                // 1. apply_stylo_styles_to_taffy() when Taffy style actually changes
                // 2. Structural changes (append_child, remove_child, etc.)
                // This avoids full Taffy recompute for paint-only changes like transform.
                self.mark_dirty_up(node_id, DirtyFlags::LAYOUT);
            }
        }
    }

    /// Rebuild the node's presentational hints (#684) after a write or
    /// removal of attribute `name`; a no-op for any attribute or element HTML
    /// maps nothing for. The restyle that re-reads them is
    /// `note_attribute_change`'s.
    pub(crate) fn sync_presentational_hints(&mut self, node_id: RawNodeId, name: &str) {
        let node = &self.tree.nodes[node_id];
        let Some(tag) = node.tag() else {
            return;
        };
        // A cell's spans are read when its table is placed (`table_layout`),
        // which nothing else owes it when only they change.
        if matches!(tag, "td" | "th")
            && matches!(name, "colspan" | "rowspan")
            && let Some(parent) = node.parent
        {
            self.note_table_children_changed(parent);
            return;
        }
        let node = &self.tree.nodes[node_id];
        let Some(tag) = node.tag() else {
            return;
        };
        // SVG content: its hints are its presentation attributes' alone,
        // built into the block it holds, found again by those attributes
        // (#3527).
        if crate::svg_hints::hints_are_svg_alone(tag) {
            if !crate::svg_hints::maps_attribute(tag, name) {
                return;
            }
            let tree = &mut self.tree;
            let node = &tree.nodes[node_id];
            let hints = tree.declaration_blocks.get_or_build_hints(
                |key| crate::svg_hints::write_hints_key(node, key),
                || crate::svg_hints::hints_block(node),
                &tree.guard,
            );
            tree.nodes[node_id].presentational_hints = hints;
            return;
        }
        let replaced = crate::replaced::maps_dimension_attributes(tag);
        if !(replaced && matches!(name, "width" | "height"))
            && !crate::legacy_hints::maps_attribute(tag, name)
            && !crate::svg_hints::maps_attribute(tag, name)
        {
            return;
        }
        let mut css = crate::legacy_hints::hints_css(node).unwrap_or_default();
        // SVG's paint and geometry properties (#3308); no SVG element maps a
        // legacy one.
        if let Some(svg) = crate::svg_hints::hints_css(node) {
            css.push_str(&svg);
        }
        if replaced && let Some(dims) = crate::replaced::dimension_hints_css(node) {
            css.push_str(&dims);
        }
        let hints = (!css.is_empty()).then(|| {
            self.tree
                .declaration_blocks
                .get_or_parse(&css, &self.tree.guard)
        });
        self.tree.nodes[node_id].presentational_hints = hints;
    }

    /// Cache a parsed inline `style` block on the node for Stylo's next
    /// cascade of it: the document's one block for that text
    /// (`NodeTree::declaration_blocks`), so equal inline styles share it.
    pub(crate) fn cache_inline_style(
        &mut self,
        node_id: RawNodeId,
        block: ServoArc<Locked<PropertyDeclarationBlock>>,
    ) {
        self.tree.nodes[node_id].style_attribute_cache = Some(block);
        // The rule node the last match built names the old block (#2571).
        self.tree.nodes[node_id].inline_style_unmatched.set(true);
    }

    /// Mark a node and its entire subtree as paint-dirty for removal.
    ///
    /// Used before removing nodes so the dirty region includes the old layout
    /// positions, ensuring borders, backgrounds, and other visuals are cleared.
    /// Saves the absolute rect of each node because the nodes will be deleted
    /// from the tree before `compute_dirty_region` runs.
    pub(crate) fn mark_subtree_paint_dirty(&mut self, node_id: RawNodeId) {
        // The range of a scroll container above the subtree may shrink with
        // it gone, moving that container's bars with nothing of its own
        // dirty (`paint::bar_watch_scrollers`). Its root's parent only: the
        // boxes below leave with it.
        if let Some(parent) = self.tree.get(node_id).and_then(|n| n.parent) {
            self.tree.damage.bar_check_parents.push(parent);
        }
        // The scroll ranges' kept walks drop what they recorded of it, and
        // the walks of the scroll containers in it (#2054): put back, it is
        // recorded again where it is.
        self.tree
            .out_of_flow
            .deep_overflow
            .forget_detached(&self.tree, node_id);
        self.mark_subtree_paint_dirty_below(node_id);
    }

    /// [`Self::mark_subtree_paint_dirty`]'s walk.
    pub(crate) fn mark_subtree_paint_dirty_below(&mut self, node_id: RawNodeId) {
        if self.tree.contains(node_id) {
            // Save the rect the node's pixels are in before it leaves the
            // tree: compute_dirty_region won't be able to reach it after.
            //
            // That is the rect it was last *painted* in, with the ink it was
            // painted with (`previous_painted_rect`): not the box it is removed
            // from, which after a move since the last paint was never drawn,
            // and not its bare border box, which leaves an outset
            // `box-shadow` or `outline` behind. Placed from the painted state
            // of its whole chain, so a child removed after its parent moved
            // is cleared where it was drawn, and a transformed subtree leaves
            // no trail (#203).
            let painted = crate::paint::previous_painted_rect(&self.tree, node_id, 1.0);
            let r = match painted {
                Some(r) => Some(r),
                // Never painted since it was created (or removed): nothing of
                // it is on screen. Its current box is recorded anyway, as
                // before — over-repaint at worst, for a node a full repaint
                // drew without a paint ever consuming it.
                None if self.tree.nodes[node_id].painted.is_none() => {
                    let node = &self.tree.nodes[node_id];
                    (node.layout.width > 0.0 && node.layout.height > 0.0)
                        .then(|| crate::paint::painted_border_box(&self.tree, node_id, 1.0))
                }
                None => None,
            };
            // Only the part its clipping ancestors let through was ever on
            // screen (#909): a row a scroller had clipped away leaves nothing
            // to clear. Asked of the chain as it was painted, which is still
            // in place — the children below are recorded before this node's
            // painted state is forgotten, for the same reason.
            //
            // An ancestor's `filter` that moves pixels spread them past both
            // (#2719): grown by its reach, a clip below it included.
            let spread = crate::paint::filter::ancestor_reach(&self.tree, node_id, 1.0);
            let r = r.map(|r| {
                let mut steps = 1;
                let clip = crate::paint::clip_chain_bounds_counted(
                    &self.tree, node_id, 1.0, true, &mut steps,
                );
                self.tree
                    .perf
                    .add(crate::perf::Counter::RemovalDamageSteps, steps);
                let r = r.inflate(spread, spread);
                match clip {
                    Some(clip) => r.intersect(clip.inflate(spread, spread)),
                    None => r,
                }
            });
            if let Some(r) = r
                && r.width() > 0.0
                && r.height() > 0.0
            {
                self.tree.damage.paint_dirty_removed_rects.push((
                    r.x0,
                    r.y0,
                    r.width(),
                    r.height(),
                ));
            }
            // Children first: their painted rects are summed through this
            // node's painted state, which is forgotten below.
            let node = &self.tree.nodes[node_id];
            // Its anonymous boxes after what stands on their lines: a box is
            // no child, and its lines may reach past this node.
            let mut below = node.children.to_vec();
            below.extend(node.run_boxes.iter().copied());
            for id in below {
                self.mark_subtree_paint_dirty_below(id);
            }
            // Its old pixels are accounted for, and after the next paint it
            // has none: a detached node re-inserted later must not carry a
            // painted box it no longer occupies.
            let node = &mut self.tree.nodes[node_id];
            node.painted = None;
            node.prev_layout = node.layout;
            let scrolls = node.scrolls_x() || node.scrolls_y();
            // No hash in a document with no such box: a removal from an empty
            // map hashes its key too.
            let damage = &mut self.tree.damage;
            if !damage.painted_svg_ink.is_empty() {
                damage.painted_svg_ink.remove(&node_id);
            }
            if !damage.painted_image_tints.is_empty() {
                damage.painted_image_tints.remove(&node_id);
            }
            if !damage.painted_content_origins.is_empty() {
                damage.painted_content_origins.remove(&node_id);
            }
            if !damage.painted_effects.is_empty() {
                damage.painted_effects.remove(&node_id);
            }
            // Its own bars, if it is a scroll container, are forgotten with
            // the rest of its painted state.
            if scrolls {
                damage.painted_bars.remove(&node_id);
            }
        }
    }

    /// A node about to move from one parent to another leaves its pixels
    /// where it was painted, under the **old** parent's chain — which is the
    /// last moment that chain can be asked about. Recorded exactly as a
    /// removal records them (`mark_subtree_paint_dirty`), and the subtree's
    /// painted state is forgotten, so nothing later places its old rect along
    /// the new parents (review of #958: a row moved into a clipper had its
    /// old rect cut away by the new parent's clip and ghosted). Returns
    /// whether it did.
    ///
    /// A reorder within one parent pays nothing: the chain is the same. Nor
    /// does a node with no parent, or one that was never painted, which keeps
    /// building a tree (`rsx!` adopting a component site's children out of its
    /// scratch template) free. That is exact because every verb that takes a
    /// subtree out — `remove_node`, `remove_child`, `replace_node` for the node
    /// it displaces, `set_text_content` for the children it orphans,
    /// `set_inner_html` and the pseudo-element pruning for what they free, and
    /// the moves — records its pixels and forgets its painted state
    /// (`mark_subtree_paint_dirty`, #966), so an unpainted root has nothing
    /// painted below it.
    pub(crate) fn record_pixels_left_by_move(
        &mut self,
        child: RawNodeId,
        new_parent: RawNodeId,
    ) -> bool {
        let Some(node) = self.tree.nodes.get_live(child) else {
            return false;
        };
        let moves = node.parent.is_some_and(|old| old != new_parent) && node.painted.is_some();
        if moves {
            self.mark_subtree_paint_dirty(child);
        }
        moves
    }

    /// Mark a node and its entire subtree as paint-dirty for insertion.
    ///
    /// Adds node IDs to `paint_dirty_nodes` so `compute_dirty_region` can
    /// read their rects after layout. Unlike `mark_subtree_paint_dirty`,
    /// this doesn't save absolute rects (the nodes haven't been laid out yet).
    pub(crate) fn mark_subtree_paint_dirty_ids(&mut self, node_id: RawNodeId) {
        if self.tree.contains(node_id) {
            self.tree.damage.paint_dirty_nodes.push(node_id);
            let children = self.tree.nodes[node_id].children.clone();
            for child_id in children {
                self.mark_subtree_paint_dirty_ids(child_id);
            }
        }
    }

    /// Invalidate cached Stylo element data for all descendants of `node_id`.
    /// Used when a parent's class or interaction state changes, since descendant
    /// selectors (e.g. `.parent--active .child`) require descendants to be
    /// re-resolved against the updated ancestor.
    pub(crate) fn invalidate_descendant_styles(&mut self, node_id: RawNodeId) {
        // Collect children first to avoid borrow issues
        let children: Vec<RawNodeId> = self
            .tree
            .nodes
            .get(node_id)
            .map(|n| n.children.to_vec())
            .unwrap_or_default();

        for child_id in children {
            if let Some(node) = self.tree.nodes.get_live_mut(child_id) {
                // Drop the cached match result so the descendant re-resolves against
                // the new ancestor state (class / attribute).
                node.stylo_element_data.clear();
                // …and mark it paint-dirty: a re-resolved style that isn't repainted
                // leaves the software renderer's dirty-region cache showing the stale
                // pixels (e.g. a dark-mode toggle re-colored the tree but only the
                // toggled node repainted). Layout is driven by the ancestor's LAYOUT
                // flag (set by the caller), so STYLE | PAINT suffices here.
                node.dirty.insert(DirtyFlags::STYLE | DirtyFlags::PAINT);
            }
            self.tree.invalidation.dirty_nodes.insert(child_id);
            // No text layout is dropped here. Text colour and every other input
            // a Parley layout is built from are compared per node when the
            // descendant is re-cascaded (`apply_stylo_styles_to_taffy`, through
            // `ComputedStyle::same_text_layout_inputs`), and only a node whose
            // inputs really changed invalidates its IFC; a `display` or
            // `position` change is structural and the IFC pass's content
            // signature catches it. Dropping every layout under the node here
            // re-shaped all of its text on every hover, class toggle and
            // attribute write, whatever had changed (audit F1.1).
            self.invalidate_descendant_styles(child_id);
        }
    }
}
