//! Measuring atomic inlines: measure roots, scoped measures, inline-block layouts and their dirty
//! marks.

use super::*;

impl RinchDocument {
    /// The Taffy nodes a layout pass computes from **besides the document
    /// root** — every **atomic inline** that belongs to an IFC
    /// ([`DisplayMode::is_atomic_inline`]: `inline-block`, `inline-flex` and
    /// `inline-grid`).
    ///
    /// Such a node is detached from its parent's Taffy tree (the parent
    /// measures through `InlineRoot` instead) and
    /// [`Self::measure_inline_blocks`] computes it as a **root** of its own, so
    /// its whole subtree is laid out by a real compute pass while being
    /// unreachable from the document root's Taffy node.
    ///
    /// It is a function rather than a repeated `if` because two callers need
    /// the same answer and a drift between them would be invisible:
    /// `compute_inline_block_layouts` uses it to decide what to measure, and
    /// `taffy_tree_violations`' reachability rule uses it to decide which
    /// unreachable subtrees are legitimate. If they disagreed, the validator
    /// would either exempt a subtree nothing computes (blind) or report one
    /// that is computed correctly (noise) — the two failure modes the rule
    /// exists to avoid. Same list, one definition.
    ///
    /// Note what it reads: `ifc_root` and [`crate::node::DisplayMode`], the
    /// same two fields the measure pass reads. **Not**
    /// `DisplayValue::to_taffy`, which is not injective —
    /// `inline`/`block`/`inline-block` all give `taffy::Display::Block` (#592),
    /// `flex`/`inline-flex`/`contents` all give `Flex`, and `grid`/`inline-grid`
    /// both give `Grid` (#607). That aliasing is the whole of
    /// #597's second mechanism, and it is the classic way an exemption ends up
    /// wider than its author believes. This seed set cannot acquire it,
    /// because there is nothing to keep in step: one expression, two readers.
    ///
    /// It reads `IfcState::atomic_inline_registry` rather than the slab: every
    /// node the marking pass ever gave an `ifc_root` to while it was atomic is
    /// registered, and the predicate below is applied to each entry exactly as
    /// it was applied to each slab node, so the answer is the same set at
    /// O(atomic inlines) instead of O(document).
    pub(crate) fn inline_block_measure_roots(&self) -> Vec<taffy::NodeId> {
        let mut out: Vec<(usize, taffy::NodeId)> = Vec::new();
        for &id in &self.tree.ifc.atomic_inline_registry {
            let Some(node) = self.tree.nodes.get(id) else {
                continue;
            };
            // A box outside the document is not measured (#1040): nothing
            // paints it, and attaching it again seeds a structural pass that
            // sizes it then. A detach clears the subtree's marks (#1073), but
            // this is the whole-document pass, which walks the slab and marks
            // detached subtrees again, so the registry names their atomic
            // inlines again.
            if node.ifc_root.is_some()
                && node.display_mode.is_atomic_inline()
                && let Some(taffy_id) = self.tree.taffy.taffy_of_node(node.id)
                && let Some(depth) = self.depth_if_connected(id)
            {
                out.push((depth, taffy_id));
            }
        }
        // **Deepest first**, and that is a correctness order rather than a
        // preference (#592). An atomic inline nested inside another is measured
        // as a root of its own, and the outer one's Parley layout sizes the
        // `InlineBox` it pushes for it from `Node::layout` — which is whatever
        // the last pass left there, `0x0` on a first layout. Slab order is
        // creation order, so `<span ib><i ib></i></span>` from one
        // `set_inner_html` measured the outer box first and gave it its padding
        // and nothing else: 14x14 where Chrome says 54x34.
        //
        // Sorting rather than recursing keeps the one-expression/two-readers
        // property below: `taffy_tree_violations` consumes this list as a *set*
        // and does not care about the order, so the two callers still cannot
        // drift.
        out.sort_by_key(|a| std::cmp::Reverse(a.0));
        out.into_iter().map(|(_, t)| t).collect()
    }

    /// The scoped pass's share of [`Self::compute_inline_block_layouts`]
    /// (`crate::ifc_scope`): size the atomic inlines the pass placed — the
    /// stop nodes of its regions that sit in an IFC — whose Taffy node is
    /// dirty. One that is clean was measured before and nothing inside it has
    /// changed since (any change inside it marks it: its subtree is a Taffy
    /// tree of its own), so its detached compute would be a cache hit.
    ///
    /// Queued first, for `remeasure_dirty_atomic_inlines` at the end of the
    /// pass: every atomic inline **at or above** a container of the scope —
    /// a change inside a container can resize every one around it, and the
    /// IFC that lines such a box up is outside this scope, so only the
    /// before/after comparison that function makes will re-measure that IFC.
    /// Measured here, a box is taken off that queue: its IFC is in this
    /// scope and its signature carries the new size.
    pub(crate) fn measure_scoped_atomic_inlines(&mut self, scope: &crate::ifc_scope::IfcScope) {
        for &c in &scope.containers {
            self.mark_atomic_inline_dirty(c);
        }
        let mut targets: Vec<(usize, RawNodeId, taffy::NodeId)> = Vec::new();
        for &(id, _, stop) in &scope.region {
            if !stop {
                continue;
            }
            let Some(node) = self.tree.nodes.get(id) else {
                continue;
            };
            let (Some(_), Some(taffy_id)) = (node.ifc_root, self.tree.taffy.taffy_of_node(node.id))
            else {
                continue;
            };
            if !node.display_mode.is_atomic_inline() {
                continue;
            }
            // Not dirty: measured already — unless it never was as an atomic
            // inline, and so has no baseline to line it up by (#663).
            if node.atomic_baseline_known && !self.tree.taffy.dirty(taffy_id).unwrap_or(true) {
                continue;
            }
            let mut depth = 0usize;
            let mut cur = node.parent;
            while let Some(p) = cur {
                depth += 1;
                cur = self.tree.nodes.get_live(p).and_then(|n| n.parent);
            }
            targets.push((depth, id, taffy_id));
        }
        if targets.is_empty() {
            return;
        }
        // Innermost first, as `inline_block_measure_roots` orders them: an
        // outer box's compute reads an inner one's size.
        targets.sort_by_key(|t| std::cmp::Reverse(t.0));
        let measure: Vec<(taffy::NodeId, Option<f32>)> =
            targets.iter().map(|&(_, _, t)| (t, None)).collect();
        self.measure_inline_blocks(&measure);
        for &(_, id, _) in &targets {
            self.tree.ifc.dirty_atomic_inlines.remove(&id);
        }
    }

    /// Pre-compute layout for inline-block children that were detached from Taffy.
    ///
    /// Inline-block children are removed from their parent's Taffy tree (so the parent
    /// uses InlineRoot measurement), but they still need their own subtree computed
    /// so `walk_inline_children` can read their width/height for Parley InlineBox.
    pub(crate) fn compute_inline_block_layouts(&mut self) {
        // Anything recorded before this pass has a *stale* Taffy measure, and
        // this pass measures against Taffy's cache — so "measure everything"
        // is not enough on its own (#784). A node can land in the set before
        // `ifc_dirty` is set: the cascade records it while resolving one node's
        // style and only then reaches the `display` change that sets the flag.
        // The take is also the clear: a mark made *during* the measure below
        // would be news, and clearing the set afterwards — which is what this
        // did before #784 — would throw it away. Nothing records one today
        // (`measure_inline_blocks` reaches none of `mark_atomic_inline_dirty`'s
        // callers), so this is a statement about what the set means rather than
        // a fix.
        for id in std::mem::take(&mut self.tree.ifc.dirty_atomic_inlines) {
            if let Some(taffy_id) = self.tree.taffy.taffy_of_node(id) {
                let _ = self.tree.taffy.mark_dirty(taffy_id);
            }
        }
        // Every box is measured again: none of the min-content sizes stands.
        self.tree.atomic.atomic_min_content.clear();
        // And the line around a box that lost one is measured again, as
        // `remeasure_dirty_atomic_inlines` has it for the boxes it measures.
        for id in std::mem::take(&mut self.tree.atomic.atomic_min_dropped) {
            if let Some(root_id) = self.tree.nodes.get(id).and_then(|n| n.ifc_root) {
                self.invalidate_ifc_of_atomic_inline(root_id);
            }
        }
        let ib_taffy_ids: Vec<(taffy::NodeId, Option<f32>)> = self
            .inline_block_measure_roots()
            .into_iter()
            .map(|t| (t, None))
            .collect();
        self.measure_inline_blocks(&ib_taffy_ids);
    }

    /// Record that `node_id`'s content or style changed, so every atomic inline
    /// that contains it — itself included — needs re-measuring (issue #661).
    ///
    /// An atomic inline is detached from its parent's Taffy child list, so the
    /// root compute cannot reach it and `run_taffy_compute` cannot notice that
    /// anything below it moved. **Three** functions size one, all of them
    /// through [`Self::measure_inline_blocks`]:
    /// [`Self::compute_inline_block_layouts`] on an `ifc_dirty` pass,
    /// [`Self::remeasure_dirty_atomic_inlines`] off this set, and
    /// [`Self::resolve_percentage_inline_blocks`] after the root compute for a
    /// box with a percentage inline size. The third is easy to forget and is
    /// the one #661 itself proposed as the hook: measured, a
    /// `display: inline-block; width: 50%` span tracks a **viewport** resize
    /// with no `ifc_dirty` pass and an **empty** `dirty_atomic_inlines` — the
    /// re-cascade a viewport change forces produces identical computed styles,
    /// so nothing marks anything. `frozen_box_remeasure_tests::
    /// a_percentage_atomic_inline_tracks_a_viewport_resize` asserts the empty
    /// set as a positive control, so it cannot start passing for this set's
    /// sake if that ever changes.
    ///
    /// **The walk does not stop at the first atomic inline it finds**, because
    /// they nest: `<span ib><i ib>…</i></span>` sizes the outer box from the
    /// inner one's `Node::layout`, so a change inside the inner box moves both.
    /// It is the same reason `inline_block_measure_roots` sorts deepest-first.
    /// `frozen_box_remeasure_tests::nested_atomic_inlines_both_regrow` is the
    /// pin on both halves — deleting the sort left the whole suite green until
    /// it existed.
    ///
    /// O(depth) per call, and called only for the two *kinds* of change that can
    /// dirty a measure without dirtying the IFC structure — a restyle that
    /// changed something, and `set_text_content` — which between them are five
    /// call sites (`dom_impl/mod.rs` twice, `style_resolution/taffy_sync/layout_effects.rs`,
    /// `dom_impl/content.rs`, `layout_engine/invalidation.rs`). A *structural* mutation
    /// seeds a structural pass instead (`crate::ifc_scope`), which sizes what
    /// it placed and calls this itself for every container it set up (the
    /// atomic inlines around a changed container are outside its scope, and
    /// this set is how they get re-measured) — so the mutation verbs must not
    /// call it too, where it would cost an ancestor walk per `append_child` on
    /// first build and buy nothing. Only a pending **whole-document** pass
    /// (`ifc_dirty`) takes the other arm below, since that pass sizes every
    /// atomic inline anyway.
    pub(crate) fn mark_atomic_inline_dirty(&mut self, node_id: RawNodeId) {
        self.mark_atomic_inline_dirty_for(node_id, true);
    }

    /// [`Self::mark_atomic_inline_dirty`], saying whether the change can
    /// move a **size**. `sizes: false` is a change that re-shapes text
    /// without re-wrapping it — a colour — after which each box is measured
    /// again (its interior's glyphs are new) but its min-content width
    /// stands (#1476): dropping it sent a colour-only hover on a chip in a
    /// flex item through the min-content compute and a second root compute.
    pub(crate) fn mark_atomic_inline_dirty_for(&mut self, node_id: RawNodeId, sizes: bool) {
        // On an `ifc_dirty` pass there is nothing to accumulate — that pass
        // measures every atomic inline in the document — but **measuring is not
        // re-measuring** (#784). `measure_inline_blocks` asks Taffy, and an
        // atomic inline's measure is cached against a root detached from its
        // parent's child list, which the root compute never reaches; so a box
        // whose content changed in this very pass is "measured" straight out of
        // the cache, at the font it last had. That is the freeze a panel
        // crossing `none` → rendered shows: the crossing is always an
        // `ifc_dirty` pass. Marking the Taffy node instead of returning is what
        // makes the pass re-measure it.
        let ifc_dirty = self.tree.ifc.ifc_dirty;
        let mut cur = Some(node_id);
        while let Some(id) = cur {
            let Some(node) = self.tree.nodes.get(id) else {
                break;
            };
            if node.display_mode.is_atomic_inline() {
                if ifc_dirty {
                    if let Some(taffy_id) = self.tree.taffy.taffy_of_node(node.id) {
                        let _ = self.tree.taffy.mark_dirty(taffy_id);
                    }
                } else {
                    self.tree.ifc.dirty_atomic_inlines.insert(id);
                }
                // Its min-content size is no longer what was measured (#1476).
                if sizes
                    && !self.tree.atomic.atomic_min_content.is_empty()
                    && self.tree.atomic.atomic_min_content.remove(&id).is_some()
                {
                    self.tree.atomic.atomic_min_dropped.insert(id);
                }
            }
            cur = node.parent;
        }
    }

    /// Re-measure the atomic inlines recorded by [`Self::mark_atomic_inline_dirty`]
    /// (issue #661).
    ///
    /// Runs on a pass that computes Taffy **without** rebuilding the IFC
    /// structure, which is where the freeze lived: a `font-size` change or a
    /// `set_text_content` re-shapes the text inside an `inline-block` and leaves
    /// the box that is supposed to contain it at the size it was first measured
    /// at — measured, `225 x 20` while paint drew six lines.
    ///
    /// Must run **before** the root compute, for the same reason
    /// `compute_inline_block_layouts` does: the enclosing IFC line-breaks
    /// against `Node::layout` of the `InlineBox` it pushes for this box, so a
    /// box re-measured afterwards would be one pass behind.
    ///
    /// Returns whether anything moved, which is only used for the perf log — the
    /// invalidation the caller would otherwise do with it is done here, per
    /// affected root, rather than globally.
    pub(crate) fn remeasure_dirty_atomic_inlines(&mut self) -> bool {
        if self.tree.ifc.dirty_atomic_inlines.is_empty() {
            return false;
        }
        let dirty = std::mem::take(&mut self.tree.ifc.dirty_atomic_inlines);

        // A worklist keyed (depth, id), popped deepest first — an outer atomic
        // inline sizes its `InlineBox` from the inner one's `Node::layout`.
        // Same order, same reason, as `inline_block_measure_roots`.
        //
        // The input order this undoes is ascending node id, i.e. creation
        // order, i.e. shallowest-first for a tree built parent-first — which is
        // why `dirty_atomic_inlines` is a `BTreeSet` and must stay one. Under a
        // `HashSet` the order was per-process random and the fixture that pins
        // this line killed a sort-deleted mutant only **8** times in 25 runs —
        // it missed it the other 17. It now kills it 25 times in 25. See that
        // field's doc.
        //
        // A box no longer in the document is dropped, not measured (#1040):
        // nothing paints what it holds. A detach clears the subtree's marks
        // (#1073), so such an entry is usually skipped below for its missing
        // `ifc_root` anyway — but a whole-document pass in the same layout
        // marks a detached subtree again. Dropping the entry loses nothing: attaching
        // the box again seeds a structural pass that sizes it.
        // `a_detached_atomic_inline_is_sized_again_when_reattached` pins that
        // for a box whose content changed before the detach with no layout in
        // between, with and without a change while it was out, under a scoped
        // and a whole-document pass.
        let mut pending: std::collections::BTreeSet<(usize, RawNodeId)> = dirty
            .into_iter()
            .filter_map(|id| self.depth_if_connected(id).map(|depth| (depth, id)))
            .collect();

        // One box at a time, and each box's IFC invalidated — and every atomic
        // inline around that IFC queued — **before** the next box is measured.
        // An outer atomic inline lays its own IFC out around the inner one,
        // and that IFC's measure is cached on a Taffy node inside the outer
        // box's subtree: sized in one batch, the outer box read the measure its
        // IFC had cached against the inner box's *old* size and kept the old
        // width, and one sized earlier in the pass for another reason was never
        // sized again (both found by the scoped pass's random differential).
        let mut changed = false;
        while let Some((depth, id)) = pending.pop_last() {
            // The predicate is `inline_block_measure_roots`' — a node may have
            // been removed, or have stopped being an atomic inline, since it
            // was marked.
            let Some(node) = self.tree.nodes.get(id) else {
                continue;
            };
            let (Some(root_id), Some(taffy_id)) =
                (node.ifc_root, self.tree.taffy.taffy_of_node(node.id))
            else {
                continue;
            };
            if !node.display_mode.is_atomic_inline() {
                continue;
            }
            let before = (node.layout.width, node.layout.height);
            // Where the box lines up on its line (#896): an edit inside it can
            // move its baseline and leave its size alone — an `inline-flex`
            // whose first item lost the only line it had takes its baseline
            // from the next item.
            let baseline_before = node.atomic_baseline;
            // A box inside that was resolved against its containing block
            // (a percentage width) is lined up at the size that gave it, so
            // this box's `auto` size would depend on what its containing
            // block was before the change. Measured as `auto` first — what
            // a fresh layout has when it measures this box — and resolved
            // again after the compute, as every such box is.
            self.reset_resolved_atomic_inlines_inside(id, depth, false);
            // Taffy caches a measure per (node, available space), and the
            // previous pass measured this box at exactly the available space
            // this one will ask for — so without a mark the stale size is
            // served straight back.
            let _ = self.tree.taffy.mark_dirty(taffy_id);
            self.measure_inline_blocks(&[(taffy_id, None)]);
            let now = {
                let n = &self.tree.nodes[id];
                (n.layout.width, n.layout.height)
            };
            // A box whose min-content width was dropped contributes
            // something else to a narrower line even at the size it had
            // (review 2 of #1488): a text edit that kept the box's size left
            // the flex item around it at its old width for good, Taffy
            // serving the item's min-content answer made from the old text.
            let dropped = !self.tree.atomic.atomic_min_dropped.is_empty()
                && self.tree.atomic.atomic_min_dropped.remove(&id);
            let baseline_moved = match (baseline_before, self.tree.nodes[id].atomic_baseline) {
                (Some(a), Some(b)) => (a - b).abs() > 0.01,
                (a, b) => a.is_some() != b.is_some(),
            };
            if !dropped
                && !baseline_moved
                && (now.0 - before.0).abs() <= 0.5
                && (now.1 - before.1).abs() <= 0.5
            {
                continue;
            }
            // An IFC root that line-broke against the stale box has to break
            // again. `resolve_percentage_inline_blocks` does the same three
            // things for the same reason; the fourth, clearing the whole
            // `ifc_measure_cache`, is deliberately narrowed to the affected
            // roots here — this pass runs for an ordinary text edit, where
            // flushing every root's cached measure is the cost the dirty set
            // exists to avoid.
            changed = true;
            if let Some(root) = self.tree.nodes.get_mut(root_id) {
                root.text_layout = None;
            }
            self.tree.ifc.dirty_ifc_text_roots.insert(root_id);
            // The root's signature hashes the box's size, which has just moved
            // with no structural pass to sign it.
            self.tree.forget_ifc_measures_and_signature(root_id);
            if let Some(root_taffy) = self.tree.taffy.taffy_of_node(root_id) {
                let _ = self.tree.taffy.mark_dirty(root_taffy);
            }
            // The measure may live on the root's measure leaf, which a mark on
            // the root does not reach — dirty propagates up, not down (#466).
            self.mark_ifc_measure_dirty(root_id);
            // That IFC is inside every atomic inline above the box, whose sizes
            // it feeds: those are measured again, after it.
            let mut cur = self.tree.nodes.get(id).and_then(|n| n.parent);
            while let Some(a) = cur {
                let Some(an) = self.tree.nodes.get(a) else {
                    break;
                };
                // `a` is an ancestor of a connected box, so it is connected:
                // `depth_if_connected` is asked for its depth here, not used
                // as a filter, and has no `None` to give.
                if an.display_mode.is_atomic_inline()
                    && let Some(depth) = self.depth_if_connected(a)
                {
                    pending.insert((depth, a));
                }
                cur = an.parent;
            }
        }
        changed
    }
}
