//! The caret rectangle at a position, and the inline boxes and mark edges
//! beside it.

use super::*;

impl RinchDomEditorView {
    /// The on-screen caret for `pos` as `(x, y, height)`, in the host's popup
    /// frame ([`DomLayout::query_caret_rect_with_affinity`](rinch_core::dom::DomLayout::query_caret_rect_with_affinity)), drawn on
    /// `affinity`'s side of a soft wrap. `None` when `pos` is not in a
    /// textblock, the host document is gone or busy, or the block has no box.
    pub(crate) fn caret_rect(
        &self,
        doc: &Node,
        pos: Pos,
        affinity: CaretAffinity,
        stored: Option<&[Mark]>,
    ) -> Option<(f32, f32, f32)> {
        let (block, byte) = self.caret_target(doc, pos)?;
        let host = self.doc.upgrade()?;
        // A soft borrow: an app may ask from a callback while a runtime holds
        // the document; that answers "no geometry" rather than panicking.
        let host = host.try_borrow().ok()?;
        let block_id = block.node_id().0;
        for (leaf, after) in self
            .inline_boxes_beside(doc, pos, affinity)
            .into_iter()
            .flatten()
        {
            if let Some(rect) = host.query_inline_box_caret_rect(block_id, leaf, after) {
                // A downstream caret after an image that ends its line is
                // the next line's start, where the byte's own caret is
                // (Chrome: Home on that line lands there; #2527's batch).
                if after
                    && affinity == CaretAffinity::Downstream
                    && let Some(next) =
                        host.query_caret_rect_with_affinity(block_id, byte, affinity)
                    && next.1 >= rect.1 + rect.2 - 0.5
                {
                    return Some(next);
                }
                return Some(rect);
            }
        }
        let shift = self.shared_exit_width(&*host, doc, pos, block_id, stored);
        let shifted = |(x, y, h): (f32, f32, f32)| (x + shift, y, h);
        for (element, end, after) in self.mark_edges_beside(doc, pos, stored, affinity) {
            if let Some(rect) = host.query_inline_edge_caret_rect(block_id, element, end, after) {
                return Some(shifted(rect));
            }
        }
        host.query_caret_rect_with_affinity(block_id, byte, affinity)
            .map(shifted)
    }

    /// The inline leaves whose box a caret at `pos` can be drawn against, in
    /// the order to try them, as `(their host element id, after)`, when the
    /// flat byte offset cannot place it (#1104): for a `Downstream` caret the
    /// zero-byte leaf (an image) just after `pos` (the caret is before it),
    /// then the one just before `pos` (the caret after it); for an `Upstream`
    /// caret only the one before. Downstream tries the leaf after first
    /// because between two images a soft wrap separates, the caret before the
    /// second is the lower line's start (#1116); on one line the two edges
    /// are one x. The caller takes the first whose box the host answers for:
    /// the web answers a node view's host span and no `<img>`, so between a
    /// claimed image and an unclaimed one the caret is the span's right edge.
    ///
    /// The byte's own caret is the leading edge of whatever follows the
    /// image, so it is drawn after the image at a block's start, right after
    /// a hard break, and where the image starts a soft-wrapped line; on one
    /// line after text the image's left edge is the byte's caret anyway. An
    /// `Upstream` caret before an image at a wrap is the upper line's end,
    /// which the byte query draws. Both `None` anywhere else.
    ///
    /// Two images in a row share one byte with all four of their sides, which
    /// is why this names the leaf rather than a side of a byte.
    pub(crate) fn inline_boxes_beside(
        &self,
        doc: &Node,
        pos: Pos,
        affinity: CaretAffinity,
    ) -> [Option<(u64, bool)>; 2] {
        let none = [None, None];
        let Ok(r) = doc.resolve(pos) else {
            return none;
        };
        if !r.parent().is_textblock() {
            return none;
        }
        let mut desc = &self.root;
        for d in 0..r.depth() {
            match desc.children.get(r.index(d)) {
                Some(c) => desc = c,
                None => return none,
            }
        }
        let off = r.parent_offset();
        let block = &desc.node;
        let zero_byte_leaf = |n: &Node| n.text().is_none() && leaf_flat_bytes(n, self.flat) == 0;
        let leaf = |i: usize, after: bool| {
            zero_byte_leaf(block.child(i))
                .then(|| desc.children.get(i).map(|c| (c.dom.node_id().0, after)))
                .flatten()
        };
        // The child index at `off`, and the one before it.
        let mut at = 0usize;
        let mut before: Option<usize> = None;
        let mut next: Option<usize> = None;
        for i in 0..block.child_count() {
            if at == off {
                next = Some(i);
                break;
            }
            if at > off {
                return none; // inside a text run
            }
            at += block.child(i).node_size();
            before = Some(i);
        }
        if next.is_none() && at != off {
            return none;
        }
        let after_leaf = next
            .filter(|_| affinity == CaretAffinity::Downstream)
            .and_then(|i| leaf(i, false));
        let before_leaf = before.and_then(|i| leaf(i, true));
        match after_leaf {
            Some(a) => [Some(a), before_leaf],
            None => [before_leaf, None],
        }
    }

    /// The mark wrapper edges a caret at `pos` is drawn against, as `(the
    /// wrapper's host element id, end, after)` in the order to try them
    /// (#1426): the caret goes on the `after` (trailing) or leading side of
    /// that wrapper's start or end edge. Empty when the byte's caret stands.
    ///
    /// A mark wrapper's horizontal padding, border and margin take room on
    /// the line but hold no flat bytes, so at a run boundary one byte names
    /// every side of them. The caret is drawn **where the next typed
    /// character lands**, which is decided by the marks it takes — `stored`
    /// when the caret has stored marks, else [`ResolvedPos::marks`]:
    ///
    /// - the same marks as the text run before `pos`: it joins that run, so
    ///   the caret is inside its wrappers — before their end edges (the
    ///   innermost first) — or, with none, before the run after's start
    ///   edges;
    /// - else the same marks as the text run after `pos`: it joins that one,
    ///   so the caret is past the run after's start edges (the innermost
    ///   last), or with none past the run before's end edges;
    /// - else it makes a run of its own between them: past the run before's
    ///   end edges, before the run after's start edges.
    ///
    /// A wrapper with no padding has no edge and the host answers `None` for
    /// it, so each side lists every wrapper, the one to use first.
    /// An `Upstream` caret (the upper line's end at a soft wrap) is never
    /// placed against the run after's start edges, which are on the lower
    /// line.
    ///
    /// [`ResolvedPos::marks`]: rinch_editor_core::ResolvedPos::marks
    pub(crate) fn mark_edges_beside(
        &self,
        doc: &Node,
        pos: Pos,
        stored: Option<&[Mark]>,
        affinity: CaretAffinity,
    ) -> Vec<(u64, bool, bool)> {
        let Some((desc, before, next, marks_here)) = self.seam(doc, pos) else {
            return Vec::new();
        };
        let block = &desc.node;
        // A child's wrapper elements, innermost first — only the ones that
        // end (`before`) or start (`next`) at this seam: a wrapper the two
        // runs share (#1833) has its edges elsewhere, around both.
        let wraps_of = |i: Option<usize>| -> &[(Mark, NodeHandle)] {
            i.and_then(|i| desc.children.get(i))
                .map_or(&[], |c| c.wraps.as_slice())
        };
        let wrappers = |i: Option<usize>, other: Option<usize>| -> Vec<u64> {
            let shared = wraps_of(other);
            wraps_of(i)
                .iter()
                .rev()
                .map(|(_, w)| w.node_id().0)
                .filter(|id| !shared.iter().any(|(_, s)| s.node_id().0 == *id))
                .collect()
        };
        // An `Upstream` caret is the upper line's end at a soft wrap: the
        // run after's start edges are on the lower line, so only the run
        // before's end edges can place it.
        let starts = if affinity == CaretAffinity::Upstream {
            Vec::new()
        } else {
            wrappers(next, before)
        };
        let typed = stored.map_or(marks_here, <[Mark]>::to_vec);
        let joins = |i: Option<usize>| {
            i.map(|i| block.child(i))
                .is_some_and(|n| n.is_text() && n.marks() == typed.as_slice())
        };
        let ends = wrappers(before, next);
        // Leading side of the run before's end edges, innermost first.
        let inside_before = ends.iter().map(|&e| (e, true, false));
        // Trailing side of its end edges, outermost first.
        let past_before = ends.iter().rev().map(|&e| (e, true, true));
        // Leading side of the run after's start edges, outermost first.
        let before_after = starts.iter().rev().map(|&e| (e, false, false));
        // Trailing side of its start edges, innermost first.
        let inside_after = starts.iter().map(|&e| (e, false, true));
        if joins(before) {
            inside_before.chain(before_after).collect()
        } else if joins(next) {
            inside_after.chain(past_before).collect()
        } else {
            past_before.chain(before_after).collect()
        }
    }

    /// The textblock descriptor holding `pos`, the children before and after
    /// it when `pos` is between two children (or at an end), and the marks a
    /// caret there carries ([`ResolvedPos::marks`]). `None` inside a text run
    /// or outside a textblock.
    ///
    /// [`ResolvedPos::marks`]: rinch_editor_core::ResolvedPos::marks
    #[allow(clippy::type_complexity)]
    fn seam(
        &self,
        doc: &Node,
        pos: Pos,
    ) -> Option<(&ViewDesc, Option<usize>, Option<usize>, Vec<Mark>)> {
        let r = doc.resolve(pos).ok()?;
        if !r.parent().is_textblock() {
            return None;
        }
        let mut desc = &self.root;
        for d in 0..r.depth() {
            desc = desc.children.get(r.index(d))?;
        }
        let off = r.parent_offset();
        let block = &desc.node;
        let mut at = 0usize;
        let mut before: Option<usize> = None;
        let mut next: Option<usize> = None;
        for i in 0..block.child_count() {
            if at == off {
                next = Some(i);
                break;
            }
            if at > off {
                return None; // inside a text run
            }
            at += block.child(i).node_size();
            before = Some(i);
        }
        if next.is_none() && at != off {
            return None;
        }
        Some((desc, before, next, r.marks()))
    }

    /// The wrappers the runs on both sides of `pos` share (#1833) whose mark a
    /// character typed at `pos` would not carry (`stored`, else the marks
    /// there): the typed character makes a run of its own outside them, past
    /// their end edges, though at the seam no edge of theirs stands yet. The
    /// caret is drawn that far further on (review of #1862), so it stays where
    /// a typed character lands, as it did when each run had wrappers of its
    /// own. Inside one run the same toggle is not handled (#1426's caret
    /// stands at the byte there).
    pub(crate) fn shared_wrappers_left(
        &self,
        doc: &Node,
        pos: Pos,
        stored: Option<&[Mark]>,
    ) -> Vec<u64> {
        let Some((desc, Some(before), Some(next), marks_here)) = self.seam(doc, pos) else {
            return Vec::new();
        };
        let typed = stored.map_or(marks_here, <[Mark]>::to_vec);
        let (Some(b), Some(n)) = (desc.children.get(before), desc.children.get(next)) else {
            return Vec::new();
        };
        b.wraps
            .iter()
            .filter(|(m, w)| {
                !typed.contains(m) && n.wraps.iter().any(|(_, x)| x.node_id() == w.node_id())
            })
            .map(|(_, w)| w.node_id().0)
            .collect()
    }

    /// How far past the seam a caret at `pos` is drawn for
    /// [`Self::shared_wrappers_left`]: the width of each such wrapper's end
    /// edge (its padding, border and margin), as the host measures it.
    pub(super) fn shared_exit_width(
        &self,
        d: &dyn DomDocument,
        doc: &Node,
        pos: Pos,
        block_id: u64,
        stored: Option<&[Mark]>,
    ) -> f32 {
        self.shared_wrappers_left(doc, pos, stored)
            .into_iter()
            .filter_map(|w| {
                let lead = d.query_inline_edge_caret(block_id, w, true, false)?;
                let trail = d.query_inline_edge_caret(block_id, w, true, true)?;
                Some(trail.0 - lead.0)
            })
            .sum()
    }

    /// The first of [`Self::inline_boxes_beside`]: the leaf a host that
    /// answers every leaf's box (rinch-dom) draws the caret against.
    pub(crate) fn inline_box_beside(
        &self,
        doc: &Node,
        pos: Pos,
        affinity: CaretAffinity,
    ) -> Option<(u64, bool)> {
        self.inline_boxes_beside(doc, pos, affinity)[0]
    }
}
