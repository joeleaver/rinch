//! Geometry read from the host's layout: block offsets, caret geometry,
//! reveals, margin anchors and line measurement.

use super::*;

impl RinchDomEditorView {
    /// The textblock's offset in container coordinates — the sum of parent-relative
    /// layouts from the block up to (excluding) the container.
    pub(super) fn block_offset_in_container(
        &self,
        d: &dyn DomDocument,
        block_id: u64,
    ) -> (f32, f32) {
        let container_id = self.root.dom.node_id().0;
        let (mut x, mut y) = (0.0f32, 0.0f32);
        let mut cur = Some(block_id);
        while let Some(id) = cur {
            if id == container_id {
                break;
            }
            if let Some((nx, ny, _, _)) = d.query_node_layout(id) {
                x += nx;
                y += ny;
            }
            cur = d.parent_node(rinch_core::dom::NodeId(id)).map(|n| n.0);
        }
        // The overlays are absolutely-positioned children of the container, so they
        // anchor to its *padding* box; the summed offsets are border-box-relative.
        // Subtract the container's border inset once so caret/selection land on glyphs
        // (both renderers report it).
        let (ix, iy) = d.content_origin_inset(container_id);
        (x - ix, y - iy)
    }

    /// The caret overlay's container-space `x`, kept inside textblock
    /// `block_id`'s border box with the caret's whole [`CARET_WIDTH`] (#1041).
    ///
    /// Preserved spaces that overflow a line hang past its end (#1018), and
    /// the caret after them is at their true x, past the block: clipped away
    /// under the editor's `overflow: auto`, painted outside the editor
    /// without it. Chrome 155 draws its caret there at the block's border-box
    /// edge less the caret's width (padding and border included), whatever
    /// the block's `overflow` (measured with headless screenshots; a block
    /// that clips at its padding box hides a caret clamped into its right
    /// border, which the overlay, a child of the editor and not of the block,
    /// does not). Only the overlay is kept in:
    /// [`EditorHandle::caret_rect`](crate::EditorHandle::caret_rect), the
    /// reveal probes and the vertical motions keep the text's own x, as a
    /// collapsed `Range`'s rect does in the browser, so Up then Down from a
    /// line's end comes back to it. The selection highlight is not clamped
    /// either, in Chrome or here.
    ///
    /// [`CARET_WIDTH`]: rinch_core::dom::CARET_WIDTH
    pub(super) fn keep_caret_in_block(&self, d: &dyn DomDocument, block_id: u64, x: f32) -> f32 {
        let Some((_, _, w, _)) = d.query_node_layout(block_id) else {
            return x;
        };
        if w <= 0.0 {
            return x;
        }
        let (left, _) = self.block_offset_in_container(d, block_id);
        let right = left + w - rinch_core::dom::CARET_WIDTH;
        if (left..=right).contains(&x) {
            return x;
        }
        // The left arm is for right-to-left text hanging its spaces past the
        // start edge (Chrome 155 keeps that caret at the border-box left). Not
        // reachable yet: rinch-dom reads no CSS `direction`, so no editor line
        // hangs to the left, and nothing tests it.
        if x > right { right.max(left) } else { left }
    }

    /// The caret for `pos` — in textblock `block_id` at `flat_byte`, as
    /// [`Self::caret_target`] resolved it — as `(x, y, height)` in the
    /// container's coordinate space: Parley's caret, or an empty block's content
    /// origin. `None` when the block has no layout yet (desktop: edited since the
    /// last layout, or collapsed by virtualization). The caret overlay and the
    /// reveal probes ([`Self::position_reveal`]) are both placed from this.
    ///
    /// Beside text, with `over_glyphs` (the drawn caret and the composition
    /// overlay), it covers that
    /// text's content area, as Chrome draws a caret
    /// ([`DomLayout::query_caret_box_with_affinity`](rinch_core::dom::DomLayout::query_caret_box_with_affinity)): under a tall
    /// `line-height` shorter than the line and below its top. Without it
    /// (the reveal probes, the drop caret, a line's extent) it is the line's
    /// top, as tall as the glyph bounds there.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn caret_geometry(
        &self,
        d: &dyn DomDocument,
        doc: &Node,
        pos: Pos,
        block_id: u64,
        flat_byte: usize,
        affinity: CaretAffinity,
        stored: Option<&[Mark]>,
        over_glyphs: bool,
    ) -> Option<(f32, f32, f32)> {
        for (leaf, after) in self
            .inline_boxes_beside(doc, pos, affinity)
            .into_iter()
            .flatten()
        {
            if let Some((x, y, height)) = d.query_inline_box_caret(block_id, leaf, after) {
                let (ox, oy) = self.block_offset_in_container(d, block_id);
                return Some((ox + x, oy + y, height));
            }
        }
        // #1833: past the end edges of the shared wrappers a typed
        // character would leave.
        let shift = self.shared_exit_width(d, doc, pos, block_id, stored);
        // #1426: past a mark wrapper's padding, on the side its marks say.
        for (element, end, after) in self.mark_edges_beside(doc, pos, stored, affinity) {
            if let Some((x, y, height)) = d.query_inline_edge_caret(block_id, element, end, after) {
                let (ox, oy) = self.block_offset_in_container(d, block_id);
                return Some((ox + x + shift, oy + y, height));
            }
        }
        let local = if over_glyphs {
            d.query_caret_box_with_affinity(block_id, flat_byte, affinity)
        } else {
            d.query_caret_position_with_affinity(block_id, flat_byte, affinity)
                .map(|(x, y)| {
                    let height = d
                        .query_glyph_bounds(block_id, flat_byte)
                        .map_or(18.0, |g| g.height);
                    (x, y, height)
                })
        };
        let from_parley = local.map(|(local_x, local_y, height)| {
            let (ox, oy) = self.block_offset_in_container(d, block_id);
            (ox + local_x + shift, oy + local_y, height)
        });
        from_parley.or_else(|| self.empty_block_caret(d, doc, pos, block_id))
    }

    /// Place the reveal probes over `from..to` and answer them in the order to
    /// scroll them into view: the end first, then the start. Each is a hidden,
    /// 1px-wide box over the caret line at that position, grown by
    /// [`REVEAL_MARGIN`] above and below.
    ///
    /// Two "nearest" scrolls in that order leave the start in view and as much
    /// of the range after it as fits: the first brings the end in, and the
    /// second moves only if that pushed the start out, in which case the start
    /// lands at the top edge. One box around the whole range would not do it —
    /// a "nearest" scroll to a box taller than the scroller aligns its *bottom*
    /// when it lies above, which hides the start.
    ///
    /// A position between blocks is revealed at the nearest text position. The
    /// margin is clamped to the document's own extent (the container's top and
    /// the last block's bottom), so a probe never makes the scroller's content
    /// taller than the document.
    ///
    /// With [`ScrollAlign::Fraction`] there is one probe, over the start's
    /// caret line and not grown: the scroll places that box itself
    /// ([`NodeHandle::scroll_to_fraction`]), margin included.
    ///
    /// `None`, leaving the probes where they were, when either end has no
    /// geometry yet — a block edited since the last layout, or never laid out.
    pub(crate) fn position_reveal(
        &mut self,
        doc: &Node,
        from: Pos,
        to: Pos,
        align: ScrollAlign,
    ) -> Option<Vec<NodeHandle>> {
        let size = doc.content_size();
        let (from, to) = (Pos(from.0.min(size)), Pos(to.0.min(size)));
        let placed = matches!(align, ScrollAlign::Fraction(_));
        let ends: &[(Pos, i32)] = if from == to || placed {
            &[(from, 1)]
        } else {
            &[(to, -1), (from, 1)]
        };
        let margin = if placed { 0.0 } else { REVEAL_MARGIN };
        let host = self.doc.upgrade()?;
        let boxes: Vec<(f32, f32, f32)> = {
            let d = host.try_borrow().ok()?;
            let bottom = self
                .root
                .children
                .last()
                .and_then(|last| {
                    let id = last.dom.node_id().0;
                    let (_, _, _, h) = d.query_node_layout(id)?;
                    let (_, y) = self.block_offset_in_container(&*d, id);
                    Some(y + h)
                })
                .unwrap_or(f32::INFINITY);
            let mut out = Vec::with_capacity(ends.len());
            for (i, &(pos, bias)) in ends.iter().enumerate() {
                let geometry = (|| {
                    let (block, byte, pos) = match self.caret_target(doc, pos) {
                        Some((block, byte)) => (block, byte, pos),
                        None => {
                            let near = Selection::near_text(doc, pos, bias)?.head();
                            let (block, byte) = self.caret_target(doc, near)?;
                            (block, byte, near)
                        }
                    };
                    self.caret_geometry(
                        &*d,
                        doc,
                        pos,
                        block.node_id().0,
                        byte,
                        CaretAffinity::Downstream,
                        None,
                        false,
                    )
                })();
                // The start (always last) is required. The end of a range is
                // not: in a virtualized editor it can sit in a block that is
                // still collapsed to its estimated height, with no caret to
                // measure, and waiting for it would leave the reveal pending
                // for good (#922's review, D3). The start alone is revealed
                // then — the start is what a reveal promises first anyway.
                let Some((x, y, h)) = geometry else {
                    if i + 1 < ends.len() {
                        continue;
                    }
                    return None;
                };
                let top = (y - margin).max(0.0).min(y);
                let end = (y + h + margin).min(bottom).max(y + h);
                out.push((x, top, end - top));
            }
            out
        };
        while self.reveal_probes.len() < boxes.len() {
            let probe = create_element(&self.doc, "div")?;
            probe.set_attribute("data-pm-reveal", "true");
            probe.set_attribute("aria-hidden", "true");
            probe.set_styles(&[
                ("position", "absolute"),
                ("width", "1px"),
                ("visibility", "hidden"),
                ("pointer-events", "none"),
            ]);
            self.root.dom.append_child(&probe);
            self.reveal_probes.push(probe);
        }
        for (probe, (x, top, height)) in self.reveal_probes.iter().zip(&boxes) {
            let left = format!("{x}px");
            let top = format!("{top}px");
            let height = format!("{height}px");
            probe.set_styles(&[("left", &left), ("top", &top), ("height", &height)]);
        }
        Some(self.reveal_probes[..boxes.len()].to_vec())
    }

    /// Whether the host document has changes its geometry does not show yet
    /// ([`DomLayout::layout_pending`](rinch_core::dom::DomLayout::layout_pending)); `None` when it is gone or busy.
    pub(crate) fn layout_pending(&self) -> Option<bool> {
        let host = self.doc.upgrade()?;
        let d = host.try_borrow().ok()?;
        Some(d.layout_pending())
    }

    /// What an anchor at `pos` is measured on: a caret in a textblock (the
    /// block's host id, the caret's flat byte, and the position the caret
    /// target resolved for), or a leaf block's host (`pos` right before a
    /// rule, an embed, a node view). Anywhere else between blocks, the
    /// nearest text position after it. `None` when nothing there.
    fn margin_target(&self, doc: &Node, pos: Pos) -> Option<MarginTarget> {
        let pos = Pos(pos.0.min(doc.content_size()));
        if let Some((block, byte)) = self.caret_target(doc, pos) {
            return Some(MarginTarget::Text(block.node_id().0, byte, pos));
        }
        let r = doc.resolve(pos).ok()?;
        if r.node_after().is_some_and(|n| n.is_leaf() && n.is_block()) {
            return self.node_host_at(doc, pos).map(MarginTarget::Leaf);
        }
        let near = Selection::near_text(doc, pos, 1)?.head();
        let (block, byte) = self.caret_target(doc, near)?;
        Some(MarginTarget::Text(block.node_id().0, byte, near))
    }

    /// What the margin pass's lines for `positions` are read from, hashed so
    /// a later pass can compare: for every block an anchor is measured on, its
    /// offset in the container, its box, its padding and border, and — where
    /// the host keeps one ([`DomLayout::text_layout_generation`](rinch_core::dom::DomLayout::text_layout_generation)) — the
    /// stamp of its text layout; and the first top-level block's box (the
    /// column edge). Equal keys for the same document mean no anchor's line
    /// can have moved, so the pass measures nothing: a layout of anything
    /// else (a spinner, a hover, a label's text, another editor) costs this
    /// key, `O(anchored blocks × depth)`, not a measure per anchor. A line in
    /// a nested block (a table cell's paragraph) is covered: its offset is
    /// summed up the chain. On a host with no stamps (the browser) a rewrap
    /// that moves no anchored block's box is not seen until the next change
    /// that does. `None` when the host is gone or busy.
    pub(crate) fn margin_key(&self, doc: &Node, positions: &[Pos]) -> Option<u64> {
        use std::hash::{Hash, Hasher};
        let host = self.doc.upgrade()?;
        let d = host.try_borrow().ok()?;
        let d: &dyn DomDocument = &*d;
        let mut ids: Vec<u64> = positions
            .iter()
            .filter_map(|&p| match self.margin_target(doc, p)? {
                MarginTarget::Text(id, _, _) | MarginTarget::Leaf(id) => Some(id),
            })
            .collect();
        ids.sort_unstable();
        ids.dedup();
        if let Some(first) = self.root.children.first() {
            ids.push(first.dom.node_id().0);
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for id in ids {
            id.hash(&mut h);
            let (x, y) = self.block_offset_in_container(d, id);
            let (_, _, w, bh) = d.query_node_layout(id).unwrap_or_default();
            let (l, t, r, b) = d.content_box_inset(id);
            for v in [x, y, w, bh, l, t, r, b] {
                v.to_bits().hash(&mut h);
            }
            d.text_layout_generation(id).hash(&mut h);
        }
        Some(h.finish())
    }

    /// The line box `(top, height)` each of `positions` sits in, in the frame
    /// the overlays are placed in (the container's padding box, unscrolled),
    /// and the text column's right edge in the same frame: the right edge of
    /// the first laid-out top-level block. What
    /// [`EditorHandle::set_margin_anchors`](crate::EditorHandle::set_margin_anchors)
    /// reports, in one pass over the anchors.
    ///
    /// A position in a textblock is measured on the line a caret there is
    /// drawn on (its downstream side at a soft wrap): the block's carets go to
    /// [`DomLayout::query_line_boxes`](rinch_core::dom::DomLayout::query_line_boxes) together, so a backend reads each
    /// block's lines once per pass; a caret it cannot answer gets the caret's
    /// rect grown to the block's [`line_box_height`](rinch_core::dom::DomLayout::line_box_height)
    /// about its middle. A position right before a leaf block (a horizontal
    /// rule, an embed, a node view's host) is that block's box; anywhere else
    /// between blocks, the nearest text position after it. Positions in one
    /// textblock whose boxes overlap are one line and get one box (their
    /// union). `None` for a position with no geometry: its block is not laid
    /// out (virtualized), or the host is gone or busy.
    pub(crate) fn measure_lines(
        &self,
        doc: &Node,
        positions: &[Pos],
    ) -> (Vec<Option<(f32, f32)>>, Option<f32>) {
        let mut out: Vec<Option<(f32, f32)>> = vec![None; positions.len()];
        let Some(host) = self.doc.upgrade() else {
            return (out, None);
        };
        let Ok(d) = host.try_borrow() else {
            return (out, None);
        };
        let d: &dyn DomDocument = &*d;
        // (index, block id, top, height), merged per block below.
        let mut found: Vec<(usize, u64, f32, f32)> = Vec::with_capacity(positions.len());
        // The carets, grouped by their textblock.
        let mut by_block: HashMap<u64, Vec<(usize, usize, Pos)>> = HashMap::new();
        for (i, &pos) in positions.iter().enumerate() {
            match self.margin_target(doc, pos) {
                Some(MarginTarget::Text(block, byte, at)) => {
                    by_block.entry(block).or_default().push((i, byte, at));
                }
                Some(MarginTarget::Leaf(id)) => {
                    if let Some((_, _, w, h)) = d.query_node_layout(id)
                        && (w != 0.0 || h != 0.0)
                    {
                        let (_, oy) = self.block_offset_in_container(d, id);
                        found.push((i, id, oy, h));
                    }
                }
                None => {}
            }
        }
        for (block, carets) in by_block {
            let (_, oy) = self.block_offset_in_container(d, block);
            let asked: Vec<(usize, CaretAffinity)> = carets
                .iter()
                .map(|&(_, byte, _)| (byte, CaretAffinity::Downstream))
                .collect();
            let boxes = d.query_line_boxes(block, &asked);
            let mut line_height: Option<Option<f32>> = None;
            for (&(i, byte, at), line) in carets.iter().zip(boxes) {
                let geometry = match line {
                    Some((top, h)) => Some((oy + top, h)),
                    None => self
                        .caret_geometry(
                            d,
                            doc,
                            at,
                            block,
                            byte,
                            CaretAffinity::Downstream,
                            None,
                            false,
                        )
                        .map(|(_, y, h)| {
                            let lh = *line_height.get_or_insert_with(|| d.line_box_height(block));
                            match lh {
                                Some(lh) if lh > h => (y - (lh - h) / 2.0, lh),
                                _ => (y, h),
                            }
                        }),
                };
                if let Some((top, h)) = geometry {
                    found.push((i, block, top, h));
                }
            }
        }
        // One line, one box: in each block, boxes that overlap are merged.
        found.sort_by(|a, b| a.1.cmp(&b.1).then(a.2.total_cmp(&b.2)));
        let mut start = 0;
        while start < found.len() {
            let (block, mut top, h) = (found[start].1, found[start].2, found[start].3);
            let mut bottom = top + h;
            let mut end = start + 1;
            while end < found.len() && found[end].1 == block && found[end].2 < bottom - 0.5 {
                top = top.min(found[end].2);
                bottom = bottom.max(found[end].2 + found[end].3);
                end += 1;
            }
            for f in &found[start..end] {
                out[f.0] = Some((top, bottom - top));
            }
            start = end;
        }
        let right = self.root.children.iter().find_map(|c| {
            let id = c.dom.node_id().0;
            let (_, _, w, h) = d.query_node_layout(id)?;
            if w == 0.0 && h == 0.0 {
                return None;
            }
            let (x, _) = self.block_offset_in_container(d, id);
            Some(x + w)
        });
        (out, right)
    }
}
