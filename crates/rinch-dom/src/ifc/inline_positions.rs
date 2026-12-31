//! Copying cached text layouts, resolving relative spans, and writing inline positions back to
//! nodes.

use super::*;

impl RinchDocument {
    /// Copy cached text layouts from measurement to nodes.
    ///
    /// Uses the exact layouts built during Taffy measurement to ensure
    /// paint uses identical text shaping results.
    ///
    /// No `text-overflow: ellipsis` is built here. A text leaf is the text of
    /// a flex or grid container (behind any `display: contents` wrappers),
    /// which is an anonymous item that does not clip — Chrome 153 draws no
    /// "…" there (#904) — and a box that does clip its text with an ellipsis
    /// is an IFC root, whose "…" is built in `build_ifc_layouts`
    /// (`ellipsis_route_tests.rs`). This site had its own rebuild until #982.
    pub(crate) fn copy_cached_text_layouts(
        &mut self,
        cache: HashMap<(RawNodeId, u32), parley::layout::Layout<Brush>>,
    ) {
        // First collect node IDs and their layouts to apply. Only a node the
        // compute measured can have an entry, so walk the cache's nodes rather
        // than the slab (layout audit F12): a node absent from the cache was
        // skipped by every arm below anyway. Ascending, as the slab walk was.
        let mut measured: Vec<RawNodeId> = cache.keys().map(|&(id, _)| id).collect();
        measured.sort_unstable();
        measured.dedup();
        let updates: Vec<(RawNodeId, parley::layout::Layout<Brush>)> = measured
            .into_iter()
            .filter_map(|id| self.tree.nodes.get(id).map(|node| (id, node)))
            .filter_map(|(id, node)| {
                if node.ifc_root.is_some() {
                    return None;
                } // Skip IFC-managed nodes
                if !matches!(&node.kind, NodeKind::Text(_)) {
                    return None;
                }

                // The final width the measure was called with is the box's
                // **unrounded** width: Taffy rounds `layout` to whole pixels,
                // and a 45.34px min-content grid column rounded to 45 missed its
                // own layout and fell through to the unwrapped max-content one
                // below — one line painted across a box laid out for seven
                // (#904's review, found on an `inline-grid`).
                let unrounded = self
                    .tree
                    .taffy
                    .taffy_of_node(node.id)
                    .and_then(|t| self.tree.taffy.unrounded_layout(t).size.width.into())
                    .filter(|w: &f32| *w > 0.0);
                if let Some(layout) = unrounded.and_then(|w| cache.get(&(id, w.to_bits()))) {
                    return Some((id, layout.clone()));
                }

                let width = node.layout.width;
                let wrap_bits = if width > 0.0 {
                    width.to_bits()
                } else {
                    u32::MAX
                };

                // Try to find a cached layout for this node with the final width
                if let Some(layout) = cache.get(&(id, wrap_bits)) {
                    return Some((id, layout.clone()));
                }

                // Fallback: prefer the MaxContent layout (wrap_bits = u32::MAX) which has natural width.
                // This avoids picking a MinContent layout that was wrapped to 0 width.
                if let Some(layout) = cache.get(&(id, u32::MAX)) {
                    return Some((id, layout.clone()));
                }
                // Last resort: find any cached layout for this node (prefer widest/tallest ratio)
                let mut best: Option<&parley::layout::Layout<Brush>> = None;
                for ((nid, _), layout) in &cache {
                    if *nid == id {
                        // Prefer single-line layouts (lower height) over wrapped ones
                        if best.is_none() || layout.height() < best.unwrap().height() {
                            best = Some(layout);
                        }
                    }
                }
                best.map(|layout| (id, layout.clone()))
            })
            .collect();

        // Apply the updates with alignment
        for (id, mut layout) in updates {
            // The parent's text-align, and the letter-spacing the text was
            // shaped with
            let (alignment, letter_spacing) = self.tree.nodes[id]
                .parent
                .and_then(|p| self.tree.nodes.get_live(p))
                .map(|p| &p.computed_style)
                .map(|cs| (cs.text_align.to_parley(), cs.letter_spacing))
                .unwrap_or((parley::layout::Alignment::Start, 0.0));
            layout.align(alignment, parley::layout::AlignmentOptions::default());
            self.tree.nodes[id].cached_text_parley = Some(Box::new(crate::node::LeafLines::new(
                layout,
                letter_spacing,
            )));
            self.tree.ifc.text_layout_epoch += 1;
            let stamp = self.tree.ifc.text_layout_epoch;
            self.tree.ifc.text_layout_stamps.insert(id, stamp);
            // New glyphs are a paint change whether or not the leaf's box
            // moved, as for an IFC root (`shape_ifc_root_paint_layout`): a
            // `line-height` set on a flex box of a fixed height moves the
            // lines of its text and restyles only the box (#3955).
            self.tree.damage.paint_dirty_nodes.push(id);
        }
    }

    /// Resolve each relative inline element's and atomic inline's offset
    /// (#1425, #2346, #3956; CSS 2.1 §9.4.3) against its containing block, and
    /// set the spans that move nothing aside
    /// (`InlineLayout::relative_spans_resting`), so an IFC whose
    /// relative spans are only containing blocks (a tooltip's anchor) pays
    /// nothing at paint. Run when the lines are built and again, over the
    /// spans kept and set aside alike, whenever kept lines may owe a new
    /// offset ([`Self::refresh_relative_spans`]); the out-of-flow marks are
    /// moved by the difference, so a second resolve does not add twice.
    ///
    /// The containing block is the block container holding the line: the
    /// root, or the element an anonymous block box stands in. A percentage
    /// `left`/`right` is of its content width; a percentage `top`/`bottom` of
    /// its content height when that is definite (as layout took it,
    /// [`note_containing_block_height`]), and otherwise
    /// computes to `auto` (CSS 2.1 §9.3.2) — measured in Chrome 156. Of an
    /// over-constrained pair, `top` wins, and `left` in a left-to-right
    /// containing block (`right` in a right-to-left one).
    pub(crate) fn resolve_relative_spans(&self, root_id: RawNodeId, inline: &mut InlineLayout) {
        if inline.relative_spans.is_empty() && inline.relative_spans_resting.is_empty() {
            return;
        }
        let nodes = &self.tree.nodes;
        let root = &nodes[root_id];
        let cb = root
            .parent
            .filter(|_| root.is_anonymous_block_box)
            .and_then(|p| nodes.get_live(p))
            .unwrap_or(root);
        let cs = &cb.computed_style;
        let width = cb.layout.width
            - cs.padding_left.to_px()
            - cs.padding_right.to_px()
            - cs.border_left_width.to_px()
            - cs.border_right_width.to_px();
        let height = root.containing_block_height_definite.get().then(|| {
            cb.layout.height
                - cs.padding_top.to_px()
                - cs.padding_bottom.to_px()
                - cs.border_top_width.to_px()
                - cs.border_bottom_width.to_px()
        });
        let ltr = element_is_ltr(cb);
        // Where each out-of-flow box's static position was moved to by the
        // offsets resolved so far, to move it by the change alone.
        // The marks and spans are kept with the root's lines across layouts,
        // so their ids are looked up checked (#2748).
        let mark_offset = |inline: &InlineLayout, mark: &crate::node::OutOfFlowMark| {
            nodes
                .get(mark.id)
                .and_then(|n| n.parent)
                .map_or((0.0, 0.0), |parent| {
                    inline.element_relative_offset(parent, |id| nodes.get(id))
                })
        };
        let before: Vec<(f32, f32)> = if inline.relative_spans.is_empty() {
            Vec::new()
        } else {
            inline
                .out_of_flow
                .iter()
                .map(|m| mark_offset(inline, m))
                .collect()
        };
        let mut spans = std::mem::take(&mut inline.relative_spans);
        spans.append(&mut inline.relative_spans_resting);
        spans.retain_mut(|span| {
            let Some(owner) = nodes.get(span.owner) else {
                return false;
            };
            // A static stacking-context span (#2869) is kept for its range
            // and moves nothing: its insets do not apply. Nor does a `sticky`
            // one: its insets are no offset.
            (span.dx, span.dy) = if owner.computed_style.position
                == crate::computed_style::PositionValue::Relative
            {
                relative_inset_offset(&owner.computed_style, width, height, ltr)
            } else {
                (0.0, 0.0)
            };
            true
        });
        // In the order they were met, which nothing reads but a comparison.
        spans.sort_by_key(|s| (s.start, s.end, s.owner));
        let (moving, resting): (Vec<_>, Vec<_>) =
            spans.into_iter().partition(|s| s.dx != 0.0 || s.dy != 0.0);
        inline.relative_spans = moving;
        inline.relative_spans_resting = resting;
        if before.is_empty() && inline.relative_spans.is_empty() {
            return;
        }
        // An out-of-flow box's static position is where it would be in the
        // line, which the relative inline elements around it move too:
        // Chrome 156 puts an `auto`-inset box in a `left: 5px; top: 3px` span
        // 5px right of and 3px below where it stands without the offset.
        let mut marks = std::mem::take(&mut inline.out_of_flow);
        for (i, mark) in marks.iter_mut().enumerate() {
            let (bx, by) = before.get(i).copied().unwrap_or((0.0, 0.0));
            let (ax, ay) = mark_offset(inline, mark);
            let (dx, dy) = (ax - bx, ay - by);
            mark.inline = (mark.inline.0 + dx, mark.inline.1 + dy);
            mark.block_x += dx;
            mark.block_y += dy;
        }
        inline.out_of_flow = marks;
    }

    /// Resolve the relative inline offsets of `root_id`'s **kept** lines
    /// again (#2457, #2412), and when one moved, move what follows it: the
    /// atomic inlines (`write_inline_positions`), the out-of-flow boxes whose
    /// static position the lines hold, the fragments a box hung from a span
    /// is placed against, and the root's paint. Its lines are not rebuilt:
    /// an offset sizes nothing and breaks no line. Asked by
    /// [`Self::build_ifc_layouts`] of every root it keeps that has a
    /// relative span: the containing block's size or definiteness may have
    /// changed since the offsets were resolved, or an inset of a span
    /// (the cascade keeps the lines for that, `same_relative_offset_inputs`).
    /// Answers whether anything moved.
    pub(crate) fn refresh_relative_spans(&mut self, root_id: RawNodeId) -> bool {
        let Some(mut inline) = self.tree.nodes[root_id].text_layout.take() else {
            return false;
        };
        let before = inline.relative_spans.clone();
        self.resolve_relative_spans(root_id, &mut inline);
        if inline.relative_spans == before {
            self.tree.nodes[root_id].text_layout = Some(inline);
            return false;
        }
        self.tree
            .perf
            .bump(crate::perf::Counter::RelativeSpanRefreshes);
        self.write_inline_positions(root_id, &inline);
        // Measured again from the moved lines when a box asks.
        inline.span_fragments.clear();
        let marked: Vec<RawNodeId> = inline.out_of_flow.iter().map(|m| m.id).collect();
        self.tree.nodes[root_id].text_layout = Some(inline);
        // The lines are drawn elsewhere: whoever measured them by stamp
        // (the editor's margin pass) looks again.
        self.tree.ifc.text_layout_epoch += 1;
        let stamp = self.tree.ifc.text_layout_epoch;
        self.tree.ifc.text_layout_stamps.insert(root_id, stamp);
        for id in marked {
            crate::out_of_flow::place_static_after_lines(&mut self.tree, id);
        }
        // Text, backgrounds and decorations read the spans at paint, and the
        // ink past the lines moves with them.
        self.tree.damage.paint_dirty_nodes.push(root_id);
        true
    }

    /// Mark paint-dirty the atomic inlines on `root_id`'s **kept** lines when
    /// the content origin they are placed from has moved since they were
    /// painted: a new padding moves them and changes no `layout` (#3956).
    /// Built lines are asked by [`Self::write_inline_positions`].
    ///
    /// Asked only of a root whose left or top padding or border was written
    /// since the last build (`LayoutTree::take_moved_origins`), so a layout
    /// that changes none pays nothing. Once is enough: a box found moved stays
    /// paint-dirty until a paint records the origin.
    ///
    /// One origin places them all, so the first painted one answers for them.
    pub(super) fn mark_boxes_of_a_moved_origin(&mut self, root_id: RawNodeId) {
        let tree = &mut self.tree;
        let Some(root) = tree.nodes.get_live(root_id) else {
            return;
        };
        let Some(inline) = root.text_layout.as_ref() else {
            return;
        };
        if tree.damage.painted_content_origins.is_empty()
            && crate::paint::ifc_root_content_origin(root) == (0.0, 0.0)
        {
            return;
        }
        // Read from the positions, which lines let go of
        // (`crate::text_residency`) keep.
        let boxes: Vec<RawNodeId> = inline
            .child_positions
            .iter()
            .filter_map(|&(id, _)| tree.get_live(id))
            .filter(|n| n.display_mode.is_atomic_inline())
            .map(|n| n.id)
            .collect();
        let painted = boxes
            .iter()
            .filter_map(|&id| tree.get_live(id))
            .find(|n| n.painted.is_some());
        if !painted.is_some_and(|n| crate::paint::content_origin_moved(tree, n)) {
            return;
        }
        tree.damage.paint_dirty_nodes.extend(boxes);
        // As a box the lines moved: an absolute box placed past one of these
        // is owed a second look.
        tree.out_of_flow.abs_late_moves = true;
    }

    /// Write computed positions from an InlineLayout back into child node layout fields.
    pub(crate) fn write_inline_positions(
        &mut self,
        root_id: RawNodeId,
        inline_layout: &InlineLayout,
    ) {
        let root_layout = self.tree.nodes[root_id].layout;

        // Walk Parley layout lines to find positioned items
        for line in inline_layout.layout.lines() {
            for item in line.items() {
                match item {
                    parley::layout::PositionedLayoutItem::GlyphRun(_) => {
                        // Text runs don't map to individual child nodes
                    }
                    parley::layout::PositionedLayoutItem::InlineBox(positioned_box) => {
                        if is_edge_box(positioned_box.id) {
                            continue;
                        }
                        let child_id = positioned_box.id as RawNodeId;
                        // Moved by its own `position: relative` offset
                        // (#3956) and by every relatively positioned inline
                        // element around it (#2346): its line placed it where
                        // it would be without them.
                        let (dx, dy) = inline_layout
                            .inline_box_relative_offset(positioned_box.id, |id| {
                                self.tree.nodes.get(id)
                            });
                        if let Some(child) = self.tree.nodes.get_live_mut(child_id) {
                            // The inline box is its margin box on the block
                            // axis ([`atomic_vertical_margins`]).
                            let x = positioned_box.x + dx;
                            let y = positioned_box.y
                                + atomic_vertical_margins(&child.computed_style).0
                                + dy;
                            // A move is a move, whoever makes it: push the box
                            // paint-dirty like any other layout change, so the
                            // region clears where it was painted and draws where
                            // it went — its own box *and* anything it carries
                            // outside the IFC root's box (an absolute child),
                            // which the root's own rect does not reach. Its
                            // `prev_layout` stays the painted box until a paint
                            // consumes it. Review of #880, probe N: unpushed, the
                            // chip's absolute kid was neither drawn at its new
                            // spot nor cleared from its old one.
                            let moved = child.layout.x != x || child.layout.y != y;
                            child.layout.x = x;
                            child.layout.y = y;
                            // Or the content origin it is placed from moved.
                            if moved
                                || self.tree.nodes.get_live(child_id).is_some_and(|c| {
                                    crate::paint::content_origin_moved(&self.tree, c)
                                })
                            {
                                self.tree.damage.paint_dirty_nodes.push(child_id);
                                // An absolute box placed past this one is
                                // owed a second look (`out_of_flow`).
                                self.tree.out_of_flow.abs_late_moves = true;
                            }
                        }
                    }
                }
            }
        }

        // For text nodes that are direct children, set their layout to reflect
        // the actual IFC content extent (not the constrained container height).
        // A scroll container's range no longer reads these boxes:
        // `paint::scrollbar::content_extents` measures an IFC root's inline
        // layout itself (#396), because a text node under a `display: contents`
        // wrapper or an inline span gets no box here at all, and a skipped
        // root never rewrites this one (#873).
        let ifc_content_height = inline_layout.layout.height();
        let children: Vec<RawNodeId> = self.tree.nodes[root_id].children.to_vec();
        for child_id in children {
            if let Some(child) = self.tree.nodes.get_live(child_id)
                && child.is_text()
                && child.ifc_root == Some(root_id)
                && let Some(child) = self.tree.nodes.get_live_mut(child_id)
            {
                child.layout.x = 0.0;
                child.layout.y = 0.0;
                child.layout.width = root_layout.width;
                child.layout.height = ifc_content_height;
            }
        }
    }
}
