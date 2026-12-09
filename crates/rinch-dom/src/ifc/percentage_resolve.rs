//! Resolving percentage-sized inline blocks against their containing block.

use super::*;

impl RinchDocument {
    /// Size the atomic inlines whose width needs their containing block's —
    /// a percentage (#120), a `fit-content`/`stretch` keyword (#691), or
    /// `auto`, which is shrink-to-fit (#658) — now that the containing block
    /// has a computed width.
    ///
    /// `compute_inline_block_layouts` runs *before* the root Taffy compute, so
    /// such a width has nothing to resolve against (a percentage collapses to
    /// min-content, `auto` comes out at max-content). This runs *after* that
    /// compute, when the containing block's width is real, and re-measures
    /// against it.
    ///
    /// Returns `true` if any atomic inline changed size — the caller must then
    /// re-run the root compute so the enclosing IFCs line-break against the
    /// corrected boxes. **It looks at every `auto`-width atomic inline on
    /// every pass**: one measured as `auto` that fits its block (the
    /// overwhelmingly common case — a button, a badge) costs a
    /// containing-block lookup and one comparison, and is not measured.
    ///
    /// A box with a block-axis size of its own resolved against the
    /// containing block's height (a percentage, a `calc()`, `stretch`) or a
    /// percentage padding is measured here too, never skipped by the fit
    /// test: [`Self::pin_containing_block_sizes`] resolves those against the
    /// IFC's containing block, its height only where the last layout took it
    /// as definite (#1277, #1420, #1480). Its record carries that height
    /// (`AtomicInlineCaches::atomic_cb_height`).
    ///
    /// Last, it measures the min-content size of every `auto` box a measure
    /// asked for since the last pass (`AtomicInlineCaches::atomic_min_requests`,
    /// #1476 — see [`AtomicContributions`]) and says so in
    /// `AtomicInlineCaches::atomic_contributions_changed`: the caller then runs this
    /// pass once more after the compute, because a container sized from
    /// that box can come out narrower than the box, which is only then too
    /// wide for it.
    pub(crate) fn resolve_percentage_inline_blocks(&mut self) -> bool {
        // The boxes to resolve, keyed (depth, id): popped outermost first,
        // one at a time (see the two phases below).
        let mut pending: std::collections::BTreeSet<(usize, RawNodeId)> =
            std::collections::BTreeSet::new();

        // The registry, not the slab (layout audit F8/F12): this runs after
        // every root compute, and only an atomic inline in an IFC qualifies.
        // Entries that no longer qualify are dropped here — a node only gains
        // an `ifc_root` from the marking pass, which registers it again.
        {
            let nodes = &self.tree.nodes;
            self.tree.ifc.atomic_inline_registry.retain(|&id| {
                nodes
                    .get(id)
                    .is_some_and(|n| n.ifc_root.is_some() && n.display_mode.is_atomic_inline())
            });
        }
        // Whether any percentage-sized atomic inline is in the registry.
        let mut any_percent = false;
        let percent_content = !self.tree.atomic.auto_inline_percent_content.is_empty();
        let any_keyword = !self.tree.atomic.keyword_inline_cb_width.is_empty();
        for &id in &self.tree.ifc.atomic_inline_registry {
            let Some(node) = self.tree.nodes.get(id) else {
                continue;
            };
            let (Some(root_id), Some(_)) = (node.ifc_root, self.tree.taffy.taffy_of_node(node.id))
            else {
                continue;
            };
            let style = &node.computed_style;
            // A box with a value of its own resolved against its containing
            // block's height or (a padding) width is never skipped by the
            // fit test below: measured as `auto` it had no basis for them.
            let pins = Self::pins_containing_block_sizes(style);
            if !node.display_mode.is_atomic_inline()
                || !(pins || Self::needs_containing_block_width(style))
            {
                continue;
            }
            let percent = Self::has_percentage_inline_size(style);
            any_percent |= percent;
            let Some(inner_width) = self.containing_block_inner_width(root_id) else {
                continue;
            };
            // An `auto` width measured as `auto` since it was last resolved
            // (no `keyword_inline_cb_width` entry) is at its max-content
            // width, and one that fits is already its shrink-to-fit width
            // (#658): nothing to measure, and nothing to record — a narrower
            // containing block later finds it too wide here and resolves it
            // then. Not when a percentage inside the box needs the width it
            // has as its basis (#662). This is the path every ordinary
            // atomic inline (a `<button>`, a badge) takes on every pass, so
            // it is asked first and as cheaply as it can be: the box's own
            // margins from its computed style when they are lengths.
            if !percent
                && !pins
                && matches!(style.width, crate::computed_style::DimensionValue::Auto)
                && !(any_keyword && self.tree.atomic.keyword_inline_cb_width.contains_key(&id))
                && !(percent_content && self.tree.atomic.auto_inline_percent_content.contains(&id))
            {
                use crate::computed_style::LengthPercentageAutoValue as M;
                let margin = |m: M| match m {
                    M::Auto => Some(0.0),
                    M::Length(px) => Some(px),
                    _ => None,
                };
                let margins = match (margin(style.margin_left), margin(style.margin_right)) {
                    (Some(l), Some(r)) => l + r,
                    _ => {
                        use taffy::ResolveOrZero;
                        let Ok(s) = self
                            .tree
                            .taffy
                            .style(self.tree.taffy.taffy_of_node(node.id).unwrap())
                        else {
                            continue;
                        };
                        let m = s.margin.resolve_or_zero(Some(inner_width), |_, _| 0.0);
                        m.left + m.right
                    }
                };
                if node.layout.width <= inner_width - margins + 0.5 {
                    continue;
                }
            }
            // A box that needs the width only for a `fit-content`/`stretch`
            // keyword (#691) or an `auto` width (#658) is sized from that
            // width and its own content alone. Its content changing
            // re-measures it as `auto` first, which drops this entry, so an
            // entry at the same width means nothing moved: skip the two or
            // three computes. A percentage size is the same (#2136): its
            // own record, at the same width, means it was resolved there and
            // nothing inside it or about it has been measured since.
            let resolved_at = if percent {
                &self.tree.atomic.percent_inline_cb_width
            } else {
                &self.tree.atomic.keyword_inline_cb_width
            };
            // And, for a block-axis size, at the same containing-block
            // height (or one as indefinite).
            if !resolved_at.is_empty()
                && resolved_at
                    .get(&id)
                    .is_some_and(|&w| (w - inner_width).abs() < 0.01)
                && (!Self::needs_containing_block_height(style)
                    || self
                        .tree
                        .atomic
                        .atomic_cb_height
                        .get(&id)
                        .is_some_and(|&h| {
                            let now = self.containing_block_inner_height(root_id);
                            match (h, now) {
                                (Some(a), Some(b)) => (a - b).abs() < 0.01,
                                (a, b) => a.is_none() && b.is_none(),
                            }
                        }))
            {
                continue;
            }
            // Asked last: it walks the ancestors. A box outside the document
            // is not measured (#1040).
            if let Some(depth) = self.depth_if_connected(id) {
                pending.insert((depth, id));
            }
        }
        // A fitting box that holds a box sized against its containing block
        // — one recorded in `keyword_inline_cb_width`, or one with a
        // percentage size — is resolved after all. Measured as `auto`, it
        // was lined up with that box at the size it was resolved to, not at
        // its natural contribution, so its max-content width is not its
        // natural one and the fit test proves nothing (the box inside is
        // reset first, see phase 1). Without this a capped box kept the
        // `inline-flex` around it as narrow as the cap had made it, where a
        // whole-document pass widened both again. Built only when there can
        // be such a box: usually there is none, and it costs a walk up from
        // each.
        if any_percent || any_keyword {
            let mut holds_resolved: std::collections::HashSet<RawNodeId> =
                std::collections::HashSet::new();
            {
                let nodes = &self.tree.nodes;
                let inner =
                    self.tree
                        .atomic
                        .keyword_inline_cb_width
                        .keys()
                        .copied()
                        .chain(self.tree.ifc.atomic_inline_registry.iter().copied().filter(
                            |&id| {
                                any_percent
                                    && nodes.get(id).is_some_and(|n| {
                                        Self::has_percentage_inline_size(&n.computed_style)
                                    })
                            },
                        ));
                for id in inner {
                    let mut cur = nodes.get(id).and_then(|n| n.parent);
                    while let Some(a) = cur {
                        let Some(an) = nodes.get(a) else {
                            break;
                        };
                        if an.display_mode.is_atomic_inline() && !holds_resolved.insert(a) {
                            break;
                        }
                        cur = an.parent;
                    }
                }
            }
            for id in holds_resolved {
                // The boxes the fit test can have left alone: an `auto`
                // width with no entry of its own. (One already queued is
                // queued once.)
                let Some(n) = self.tree.nodes.get(id) else {
                    continue;
                };
                if n.ifc_root.is_none()
                    || self.tree.taffy.taffy_of_node(n.id).is_none()
                    || !matches!(
                        n.computed_style.width,
                        crate::computed_style::DimensionValue::Auto
                    )
                    || Self::has_percentage_inline_size(&n.computed_style)
                    || self.tree.atomic.keyword_inline_cb_width.contains_key(&id)
                {
                    continue;
                }
                if let Some(depth) = self.depth_if_connected(id) {
                    pending.insert((depth, id));
                }
            }
        }

        // Two phases.
        //
        // 1. Resolve the boxes against their containing blocks **outermost
        //    first**: a box's containing block is laid out inside every
        //    atomic inline around it, so its width is only known once those
        //    are resolved. Before an outer box is resolved, every box inside
        //    it that is resolved here is measured again as `auto` (no
        //    containing-block width), so the outer box's min- and max-content
        //    probes see their natural contributions — what a fresh layout,
        //    which measures every atomic inline that way before the root
        //    compute, shows them — and not whatever an earlier pass resolved
        //    them to. Without that the answer depended on history, and the
        //    scoped and whole-document passes disagreed (#1327).
        // 2. Lay the boxes **around** a box that changed size out again,
        //    innermost first, at the width each already has (see below).
        let mut around: std::collections::BTreeSet<(usize, RawNodeId)> =
            std::collections::BTreeSet::new();
        let mut changed = false;
        // A measure that lined a box up at a stand-in size (#1476, see the
        // end of this function) left that answer in Taffy's cache and the
        // IFC's own. A box resolved below is sized by computes that would be
        // served it — the min-content width of a box around the asked one
        // came out as wide as the stand-in — so those answers go first; the
        // measures that replace them ask again, and are answered there.
        let asked: Vec<RawNodeId> = self.tree.atomic.atomic_min_requests.borrow().clone();
        for id in asked {
            if self.tree.atomic.atomic_min_content.contains_key(&id) {
                continue;
            }
            let Some(root_id) = self.tree.nodes.get(id).and_then(|n| n.ifc_root) else {
                continue;
            };
            if let Some(root_taffy) = self.tree.taffy.taffy_of_node(root_id) {
                let _ = self.tree.taffy.mark_dirty(root_taffy);
            }
            self.mark_ifc_measure_dirty(root_id);
            self.tree.forget_ifc_measures(root_id);
        }
        while let Some((depth, id)) = pending.pop_first() {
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
            let keyword_only = !Self::has_percentage_inline_size(&node.computed_style);
            for (inner_depth, inner) in self.reset_resolved_atomic_inlines_inside(id, depth, true) {
                pending.insert((inner_depth, inner));
            }
            let Some(available) = self.containing_block_inner_width(root_id) else {
                continue;
            };
            let before = {
                let n = &self.tree.nodes[id];
                (n.layout.width, n.layout.height)
            };
            // Taffy caches per (node, available space); the first pass
            // measured these under MaxContent, so mark them dirty to force a
            // real re-measure.
            let _ = self.tree.taffy.mark_dirty(taffy_id);
            // Not resolved since it was last measured as `auto`: the size
            // it has is its natural one (#1476, `Node::natural_inline_size`).
            // A percentage box's too: a max-content measure lines it up there
            // (regress-017).
            let resolved = if keyword_only {
                &self.tree.atomic.keyword_inline_cb_width
            } else {
                &self.tree.atomic.percent_inline_cb_width
            };
            if !resolved.contains_key(&id) {
                self.tree.nodes[id].natural_inline_size = before;
            }
            self.measure_inline_blocks(&[(taffy_id, Some(available))]);
            if keyword_only {
                self.tree
                    .atomic
                    .keyword_inline_cb_width
                    .insert(id, available);
            } else {
                self.tree
                    .atomic
                    .percent_inline_cb_width
                    .insert(id, available);
            }
            if Self::needs_containing_block_height(&self.tree.nodes[id].computed_style) {
                let height = self.containing_block_inner_height(root_id);
                self.tree.atomic.atomic_cb_height.insert(id, height);
            }
            if self.atomic_inline_resized(id, root_id, before) {
                changed = true;
                self.queue_atomic_inlines_around(id, &mut around);
            }
        }
        // Phase 2. **At the width each already has**, not sized again: the
        // box inside was sized against a containing block inside them, so
        // its new width is a cyclic contribution, which CSS takes as `auto` —
        // what they were sized with (css-sizing-3 §5.2.1). Sized again, an
        // `inline-block` around a `width: 50%` child shrank to half, and
        // Chrome's does not (#662). Before #658 they were not laid out again
        // at all, and kept the height they had with the box's old size — an
        // `inline-flex` around a capped box stayed one line tall on a fresh
        // layout while a scoped pass, re-measuring it for an unrelated
        // change, got it right.
        while let Some((_, id)) = around.pop_last() {
            let Some(node) = self.tree.nodes.get(id) else {
                continue;
            };
            let (Some(root_id), Some(taffy_id)) =
                (node.ifc_root, self.tree.taffy.taffy_of_node(node.id))
            else {
                continue;
            };
            let before = (node.layout.width, node.layout.height);
            let _ = self.tree.taffy.mark_dirty(taffy_id);
            self.relayout_atomic_inline_at_its_width(taffy_id);
            if self.atomic_inline_resized(id, root_id, before) {
                changed = true;
                self.queue_atomic_inlines_around(id, &mut around);
            }
        }
        // The boxes a measure — in the root compute, or in one of the
        // computes above — lined up at their max-content size for want of a
        // min-content one (#1476). One capped above has it by now.
        let asked = std::mem::take(&mut *self.tree.atomic.atomic_min_requests.borrow_mut());
        // Asked at all: some measure used a stand-in, whether its box was
        // measured here or by the capping above, so the pass has to look
        // again after the compute that uses the real size.
        self.tree.atomic.atomic_contributions_changed = !asked.is_empty();
        let measured = !asked.is_empty() && self.measure_atomic_min_contents(asked, true);
        changed || measured
    }

    /// Phase 1's reset (see `resolve_percentage_inline_blocks`): measure
    /// again as `auto`, innermost first, every atomic inline inside `outer`
    /// that is sized against its containing block, and return them (with
    /// their depths) to be resolved after `outer`. Walks `outer`'s subtree,
    /// which is only done for a box that is being resolved anyway.
    ///
    /// With `plain` false, only the boxes an IFC measure lines up at the size
    /// they have — not the plain shrink-to-fit ones, which it lines up at
    /// their own min- and max-content sizes whatever they were resolved to
    /// ([`AtomicContributions`]).
    pub(super) fn reset_resolved_atomic_inlines_inside(
        &mut self,
        outer: RawNodeId,
        outer_depth: usize,
        plain: bool,
    ) -> Vec<(usize, RawNodeId)> {
        let mut found: Vec<(usize, RawNodeId)> = Vec::new();
        let mut stack: Vec<(RawNodeId, usize)> = self
            .tree
            .nodes
            .get(outer)
            .map(|n| n.children.iter().map(|&c| (c, outer_depth + 1)).collect())
            .unwrap_or_default();
        while let Some((id, depth)) = stack.pop() {
            let Some(n) = self.tree.nodes.get(id) else {
                continue;
            };
            if n.display_mode.is_atomic_inline()
                && n.ifc_root.is_some()
                && self.tree.taffy.taffy_of_node(n.id).is_some()
                && (Self::needs_containing_block_width(&n.computed_style)
                    || Self::pins_containing_block_sizes(&n.computed_style))
                && (plain || plain_shrink_to_fit_margins(&n.computed_style).is_none())
            {
                found.push((depth, id));
            }
            stack.extend(n.children.iter().map(|&c| (c, depth + 1)));
        }
        found.sort_by_key(|&(d, _)| std::cmp::Reverse(d));
        for &(_, id) in &found {
            let n = &self.tree.nodes[id];
            let (Some(root_id), Some(taffy_id)) = (n.ifc_root, self.tree.taffy.taffy_of_node(n.id))
            else {
                continue;
            };
            let before = (n.layout.width, n.layout.height);
            let _ = self.tree.taffy.mark_dirty(taffy_id);
            // Drops its `keyword_inline_cb_width` entry, so it is resolved
            // again below.
            self.measure_inline_blocks(&[(taffy_id, None)]);
            self.atomic_inline_resized(id, root_id, before);
        }
        found
    }

    /// Whether the atomic inline `id` came out at another size than
    /// `before`; if so, the IFC `root_id` it is laid out in, which line-broke
    /// against the stale box, is invalidated.
    pub(super) fn atomic_inline_resized(
        &mut self,
        id: RawNodeId,
        root_id: RawNodeId,
        before: (f32, f32),
    ) -> bool {
        let now = {
            let n = &self.tree.nodes[id];
            (n.layout.width, n.layout.height)
        };
        if (now.0 - before.0).abs() <= 0.5 && (now.1 - before.1).abs() <= 0.5 {
            return false;
        }
        self.invalidate_ifc_of_atomic_inline(root_id);
        true
    }
}
