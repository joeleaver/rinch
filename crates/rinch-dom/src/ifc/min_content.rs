//! Atomic inline min-content measures and invalidating the IFC an atomic inline sits in.

use super::*;

impl RinchDocument {
    /// Have IFC `root_id` measured and line-broken again: an atomic inline
    /// on its lines changed size, or what it contributes to a measure did.
    pub(super) fn invalidate_ifc_of_atomic_inline(&mut self, root_id: RawNodeId) {
        // One checked lookup for both (#723): a root that is gone has nothing
        // to re-measure, and its Taffy id must not be read off the slot's
        // next occupant.
        let Some(root) = self.tree.nodes.get_mut(root_id) else {
            return;
        };
        root.text_layout = None;
        let root_taffy = self.tree.taffy.taffy_of_node(root.id);
        self.tree.ifc.dirty_ifc_text_roots.insert(root_id);
        if let Some(root_taffy) = root_taffy {
            let _ = self.tree.taffy.mark_dirty(root_taffy);
        }
        // The measure may be cached on the root's measure leaf rather than
        // the root itself — dirty propagates up, not down (#466).
        self.mark_ifc_measure_dirty(root_id);
        // Measures cached under the stale size would be served straight
        // back. Only this root's: it used to clear the whole cache, which
        // re-shaped every IFC root in the document whenever one
        // percentage-sized chip moved by half a pixel. The signature goes
        // with them: it hashes the chip's old size.
        self.tree.forget_ifc_measures_and_signature(root_id);
    }

    /// Measure the min-content size of each `auto`-width atomic inline in
    /// `ids` that an IFC measure asked for and did not find (#1476; see
    /// [`AtomicContributions`]), and record it in
    /// `AtomicInlineCaches::atomic_min_content`. Returns whether any IFC has to be
    /// measured again — a box whose min-content width is narrower than the
    /// max-content width it was lined up at in its place.
    ///
    /// The compute of one box can ask for boxes inside it; those are
    /// measured first and the box again. Afterwards the box is measured as
    /// `auto` once more, which is the state every measure with no
    /// containing-block width leaves a box in: the min-content compute left
    /// its interior laid out at that width.
    ///
    /// Costs two computes of the box, once, until something inside it
    /// changes — and only for a box some line was too narrow for.
    ///
    /// `around`: also measure again, as `auto`, every atomic inline around a
    /// box whose answer changed. The IFC that lined the box up is inside
    /// each of them, in a detached compute the root compute does not reach.
    /// Not from inside the measure of one of those boxes
    /// (`resolve_root_width_keyword`), which is laying it out anyway.
    pub(super) fn measure_atomic_min_contents(
        &mut self,
        ids: Vec<RawNodeId>,
        around: bool,
    ) -> bool {
        let mut stack = ids;
        let mut changed = false;
        // Every round measures a box or puts strictly deeper ones ahead of
        // it, so this ends; the count is a guard, not a budget.
        let mut rounds_left = 100_000u32;
        while let Some(id) = stack.pop() {
            rounds_left -= 1;
            if rounds_left == 0 {
                break;
            }
            if self.tree.atomic.atomic_min_content.contains_key(&id) {
                continue;
            }
            let Some(node) = self.tree.nodes.get(id) else {
                continue;
            };
            let (Some(root_id), Some(taffy_id)) =
                (node.ifc_root, self.tree.taffy.taffy_of_node(node.id))
            else {
                continue;
            };
            if !node.display_mode.is_atomic_inline() || !keeps_min_content(&node.computed_style) {
                continue;
            }
            let Some(depth) = self.depth_if_connected(id) else {
                continue;
            };
            // The boxes inside this one that some measure has asked for
            // come first: Taffy holds answers made with their stand-ins (a
            // flex item's min-content size, from any compute of this box),
            // and the compute below would be served them and ask nothing.
            let inside: Vec<RawNodeId> = {
                let asked = self.tree.atomic.atomic_min_requests.borrow();
                let mut inside: Vec<RawNodeId> = stack
                    .iter()
                    .chain(asked.iter())
                    .copied()
                    .filter(|&r| r != id && self.wants_min_content(r) && self.is_inside(r, id))
                    .collect();
                inside.sort_unstable();
                inside.dedup();
                inside
            };
            if !inside.is_empty() {
                stack.push(id);
                stack.extend(inside);
                continue;
            }
            // A box inside that is lined up at the size it was resolved to
            // (a percentage width, a `fit-content` one) is measured as
            // `auto` first, as phase 1 of `resolve_percentage_inline_blocks`
            // does and for its reason; the next pass resolves it again.
            if !self
                .reset_resolved_atomic_inlines_inside(id, depth, false)
                .is_empty()
            {
                changed = true;
            }
            let before = {
                let n = &self.tree.nodes[id];
                (n.layout.width, n.layout.height)
            };
            let asked = self.tree.atomic.atomic_min_requests.borrow().len();
            let _ = self.tree.taffy.mark_dirty(taffy_id);
            Self::compute_atomic_inline_root(
                &mut self.tree,
                &mut self.font_cx,
                &mut self.layout_cx,
                taffy_id,
                taffy::Size {
                    width: taffy::AvailableSpace::MinContent,
                    height: taffy::AvailableSpace::MaxContent,
                },
            );
            let inner = self
                .tree
                .atomic
                .atomic_min_requests
                .borrow_mut()
                .split_off(asked);
            let min = self.tree.taffy.unrounded_layout(taffy_id).size.width;
            let _ = self.tree.taffy.mark_dirty(taffy_id);
            self.measure_inline_blocks(&[(taffy_id, None)]);
            // The boxes inside that it asked for first, then this one
            // again. Only the ones that will be measured: one that cannot
            // be would be asked for again by every compute of this box.
            let inner: Vec<RawNodeId> = inner
                .into_iter()
                .filter(|&r| r != id && self.wants_min_content(r) && self.is_inside(r, id))
                .collect();
            if !inner.is_empty() {
                stack.push(id);
                stack.extend(inner);
                continue;
            }
            self.tree.atomic.atomic_min_content.insert(id, min);
            let natural = self.tree.nodes[id].layout.width;
            let resized = self.atomic_inline_resized(id, root_id, before);
            // The `auto` measure above laid the box's interior out with no
            // containing block, so a percentage inside it lost its basis
            // (#662): the pass has to resolve the box again, whether or not
            // anything else about it changed (review of #1488).
            if self.tree.atomic.auto_inline_percent_content.contains(&id) {
                changed = true;
            }
            if !resized && min + 1.0 >= natural {
                continue;
            }
            if !resized {
                self.invalidate_ifc_of_atomic_inline(root_id);
            }
            changed = true;
            if around && let Some(parent) = self.tree.nodes[id].parent {
                self.mark_atomic_inline_dirty(parent);
            }
        }
        if around {
            self.remeasure_dirty_atomic_inlines();
        }
        changed
    }

    /// Whether `id` is a box [`Self::measure_atomic_min_contents`] measures
    /// and has not measured yet: a connected atomic inline in an IFC whose
    /// width is plain shrink-to-fit.
    pub(super) fn wants_min_content(&self, id: RawNodeId) -> bool {
        !self.tree.atomic.atomic_min_content.contains_key(&id)
            && self.tree.nodes.get(id).is_some_and(|n| {
                n.ifc_root.is_some()
                    && self.tree.taffy.taffy_of_node(n.id).is_some()
                    && n.display_mode.is_atomic_inline()
                    && keeps_min_content(&n.computed_style)
            })
            && self.depth_if_connected(id).is_some()
    }

    /// Whether `node` is a descendant of `ancestor`.
    fn is_inside(&self, node: RawNodeId, ancestor: RawNodeId) -> bool {
        let mut cur = self.tree.nodes.get(node).and_then(|n| n.parent);
        while let Some(p) = cur {
            if p == ancestor {
                return true;
            }
            cur = self.tree.nodes.get_live(p).and_then(|n| n.parent);
        }
        false
    }

    /// Queue every atomic inline above `id` for phase 2 of
    /// `resolve_percentage_inline_blocks`: the IFC `id` changed in is inside
    /// each of them, and the root compute does not reach them (each is a
    /// detached root of its own).
    pub(super) fn queue_atomic_inlines_around(
        &self,
        id: RawNodeId,
        around: &mut std::collections::BTreeSet<(usize, RawNodeId)>,
    ) {
        let mut cur = self.tree.nodes.get(id).and_then(|n| n.parent);
        while let Some(a) = cur {
            let Some(an) = self.tree.nodes.get(a) else {
                break;
            };
            if an.display_mode.is_atomic_inline()
                && an.ifc_root.is_some()
                && let Some(depth) = self.depth_if_connected(a)
            {
                around.insert((depth, a));
            }
            cur = an.parent;
        }
    }

    /// Lay a detached atomic inline out again at the width it already has
    /// (unrounded), so its interior and its height follow a change inside it
    /// while its width stays — see `resolve_percentage_inline_blocks`.
    pub(super) fn relayout_atomic_inline_at_its_width(&mut self, taffy_id: taffy::NodeId) {
        let Ok(declared) = self.tree.taffy.style(taffy_id).cloned() else {
            return;
        };
        let w = self.tree.taffy.unrounded_layout(taffy_id).size.width;
        let mut pinned = declared.clone();
        pinned.size.width =
            taffy::Dimension::length(self.sizing_box_width(taffy_id, &declared, w, None));
        let _ = self.tree.taffy.set_pinned_style(taffy_id, pinned);
        self.measure_inline_blocks_with(&[(taffy_id, Some(w))], true);
        let _ = self.tree.taffy.restore_pinned_style(taffy_id, declared);
    }

    /// The inner (content-box) width of the box an atomic inline in
    /// `root_id`'s IFC is laid out in, from the last root compute. The IFC
    /// root is that box's containing block by construction: an IFC root is a
    /// block container, which no inline-level box and no flex container is.
    pub(super) fn containing_block_inner_width(&self, root_id: RawNodeId) -> Option<f32> {
        let cb_taffy = self.tree.taffy.taffy_of_node(root_id)?;
        // Unrounded: a box whose max-content width is its containing
        // block's (an `inline-block` around one other) would be capped at a
        // whole-pixel rounding of it, and wrap.
        let cb = self.tree.taffy.unrounded_layout(cb_taffy);
        let inner_width =
            cb.size.width - cb.padding.left - cb.padding.right - cb.border.left - cb.border.right;
        inner_width.is_finite().then_some(inner_width.max(0.0))
    }
}
