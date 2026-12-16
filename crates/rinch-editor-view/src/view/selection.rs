//! The selection overlays: text highlight rectangles, the cell selection and
//! the node selection.

use super::*;

impl RinchDomEditorView {
    /// Render (or clear) the text-selection highlight from `state.selection`.
    pub(super) fn render_selection(&mut self, state: &EditorState) {
        let sel = &state.selection;
        if sel.is_empty() {
            self.clear_selection_rects();
            return;
        }
        let key = (0u8, sel.from().0, sel.to().0);
        let doc_changed = std::mem::take(&mut self.selection_doc_changed);
        if self.last_selection == Some(key) && !doc_changed {
            return;
        }
        let targets = self.selection_targets(&state.doc, sel.from(), sel.to());
        let hosts: Vec<u64> = targets.iter().map(|t| t.0).collect();
        // The same range over the same hosts: the wash stands (a document
        // change elsewhere, or one that kept these blocks' hosts).
        if self.last_selection == Some(key) && hosts == self.selection_hosts {
            return;
        }
        self.last_selection = Some(key);
        self.selection_hosts = hosts;
        let Some(doc) = self.doc.upgrade() else {
            return;
        };
        // Each rect is drawn as a highlight of the textblock it covers (#2666).
        let rects: Vec<SelectionRect> = {
            let d = doc.borrow();
            let mut out = Vec::new();
            for (block_id, byte_a, byte_b, boxes) in targets {
                let (ox, oy) = self.block_offset_in_container(&*d, block_id);
                let rects = d.query_selection_rects_with_boxes(block_id, byte_a, byte_b, &boxes);
                let boxes: Rc<[u64]> = boxes.into();
                for (rx, ry, rw, rh) in rects {
                    out.push((
                        (ox + rx, oy + ry, rw, rh),
                        block_id,
                        Some((byte_a, byte_b, boxes.clone())),
                    ));
                }
            }
            out
        };
        self.set_selection_rects(&rects);
    }

    /// For each textblock overlapping `[from, to)`, the host element id, the
    /// flat UTF-8 byte range of the selection within that block, and the host
    /// element ids of the zero-byte inline leaves (images) the selection holds
    /// — which the byte range cannot say: an image has no bytes, so the bytes
    /// on its two sides are one number (#1120).
    #[allow(clippy::type_complexity)]
    fn selection_targets(
        &self,
        doc: &Node,
        from: Pos,
        to: Pos,
    ) -> Vec<(u64, usize, usize, Vec<u64>)> {
        let mut targets = Vec::new();
        doc.nodes_between(from.0, to.0, &mut |node, pos, _parent| {
            if node.is_textblock() {
                let content_start = pos + 1;
                let content_end = content_start + node.content().size();
                let a = from.0.max(content_start);
                let b = to.0.min(content_end);
                if a < b
                    && let Some((block_id, _)) = self.caret_address(doc, Pos(content_start))
                {
                    // The host's bytes, past its generated content (#891),
                    // which the host leaves out of the highlight.
                    let generated = self.generated_ranges(block_id);
                    let host = |off: usize| {
                        host_flat_byte(&generated, textblock_flat_byte(node, off, self.flat))
                    };
                    targets.push((
                        block_id,
                        host(a - content_start),
                        host(b - content_start),
                        self.selected_zero_byte_leaves(
                            doc,
                            content_start,
                            a - content_start,
                            b - content_start,
                        ),
                    ));
                }
                false // don't descend into the textblock's inline content
            } else {
                true
            }
        });
        targets
    }

    /// The host element ids of the zero-byte inline leaves (images) whose
    /// offsets in the textblock whose content starts at `content_start` are in
    /// `[a, b)` — the leaves a selection over those offsets holds (#1120).
    fn selected_zero_byte_leaves(
        &self,
        doc: &Node,
        content_start: usize,
        a: usize,
        b: usize,
    ) -> Vec<u64> {
        let mut out = Vec::new();
        let Ok(r) = doc.resolve(Pos(content_start)) else {
            return out;
        };
        let mut desc = &self.root;
        for d in 0..r.depth() {
            match desc.children.get(r.index(d)) {
                Some(c) => desc = c,
                None => return out,
            }
        }
        let block = &desc.node;
        let mut at = 0usize;
        for i in 0..block.child_count() {
            if at >= b {
                break;
            }
            let child = block.child(i);
            if at >= a
                && child.text().is_none()
                && leaf_flat_bytes(child, self.flat) == 0
                && let Some(c) = desc.children.get(i)
            {
                out.push(c.dom.node_id().0);
            }
            at += child.node_size();
        }
        out
    }

    /// Reconcile the selection-highlight divs (container children) to `rects`
    /// (container space), each drawn as a highlight of the host node it
    /// covers: over that node's backgrounds and under its text, where the host
    /// can (#2666, [`NodeHandle::set_highlight_owner`]).
    pub(super) fn set_selection_rects(&mut self, rects: &[SelectionRect]) {
        self.overlay_dirty = true;
        while self.selection_rects.len() < rects.len() {
            let Some(div) = create_element(&self.doc, "div") else {
                break;
            };
            div.set_attribute("data-pm-selection", "true");
            div.set_styles(&[
                ("position", "absolute"),
                // Anchored at the container's padding-box origin; the rect is
                // placed by `transform` (`overlay_translate`), which is paint-only.
                ("left", "0"),
                ("top", "0"),
                ("background-color", SELECTION_COLOR),
                ("pointer-events", "none"),
                // Behind the in-flow text (the container is a stacking
                // context). On a host that paints it with its owner (rinch-dom,
                // #2666) this is only its place when no owner paints it; the
                // browser paints its colour on the text or cell instead and
                // hides it (#2667, `set_highlight_text`).
                ("z-index", "-1"),
            ]);
            self.root.dom.append_child(&div);
            self.selection_rects.push(div);
        }
        while self.selection_rects.len() > rects.len() {
            if let Some(div) = self.selection_rects.pop() {
                // Out of the pool for good — discard (issue #719). The grow loop
                // above builds fresh divs, so no later pass wants this one.
                div.discard();
            }
        }
        for (div, ((x, y, w, h), owner, text)) in self.selection_rects.iter().zip(rects) {
            let owner = rinch_core::dom::NodeId(*owner);
            // The text first: a host that paints the text itself (the browser,
            // #2667) then takes the owner as the block the range is in, not as
            // a box to wash whole.
            let paints_text = div.set_highlight_text(text.as_ref().map(|(start, end, boxes)| {
                rinch_core::dom::HighlightText {
                    block: owner,
                    start: *start,
                    end: *end,
                    boxes,
                }
            }));
            self.host_paints_text |= paints_text;
            div.set_highlight_owner(Some(owner));
            let transform = overlay_translate(*x, *y);
            let (w, h) = overlay_size(*x, *y, *w, *h);
            let width = format!("{w}px");
            let height = format!("{h}px");
            div.set_styles(&[
                ("transform", &transform),
                ("width", &width),
                ("height", &height),
                ("display", "block"),
            ]);
        }
    }

    /// Remove all selection-highlight divs.
    pub(super) fn clear_selection_rects(&mut self) {
        if self.last_selection.is_none() && self.selection_rects.is_empty() {
            return;
        }
        self.overlay_dirty = true;
        self.last_selection = None;
        self.cell_anchor_rect = None;
        for div in self.selection_rects.drain(..) {
            div.discard();
        }
    }

    /// Render the wash for a [`Selection::Cell`] — one translucent rectangle over
    /// each selected cell's box (merged cells span via their grid placement, so
    /// their host box already covers the merged area). Reuses the text-selection
    /// rect pool, so the wash sits behind the cell content just like a text
    /// highlight. Clears the wash if the table can't be resolved.
    ///
    /// Returns whether the wash actually changed (the
    /// ["overlay moved" hint](Self::position_caret) for the cell-selection arm) and records
    /// the head cell's rectangle in [`Self::cell_anchor_rect`] as the scroll anchor.
    ///
    /// [`Selection::Cell`]: rinch_editor_core::Selection::Cell
    pub(super) fn render_cell_selection(&mut self, state: &EditorState) -> bool {
        use rinch_editor_core::Pos;
        let rinch_editor_core::Selection::Cell(cell) = &state.selection else {
            return false;
        };
        let key = (1u8, cell.anchor_cell.0, cell.head_cell.0);
        // After a document change the cells' hosts may be new (#2666): wash again.
        let doc_changed = std::mem::take(&mut self.selection_doc_changed);
        if self.last_selection == Some(key) && !doc_changed {
            return false;
        }
        let Some((map, _table, _start)) =
            rinch_editor_core::tables::map_around(&state.doc, cell.head_cell)
        else {
            self.clear_selection_rects();
            self.cell_anchor_rect = None;
            return false;
        };
        let Some(rect) = map.rect_between(cell.anchor_cell.0, cell.head_cell.0) else {
            self.clear_selection_rects();
            self.cell_anchor_rect = None;
            return false;
        };
        let Some(doc) = self.doc.upgrade() else {
            return false;
        };
        let head_cell = cell.head_cell.0;
        // `(is_head, rect)` per cell: the wash rectangles are built by a filter_map,
        // so the head cell's *index* among them can only be learnt as they are made.
        let measured: Vec<(bool, SelectionRect)> = {
            let d = doc.borrow();
            map.cells_in_rect(rect)
                .into_iter()
                .filter_map(|cell_pos| {
                    let node_id = self.node_host_at(&state.doc, Pos(cell_pos))?;
                    let (_, _, w, h) = d.query_node_layout(node_id)?;
                    let (ox, oy) = self.block_offset_in_container(&*d, node_id);
                    // The wash is a highlight of the cell (#2666).
                    Some((cell_pos == head_cell, ((ox, oy, w, h), node_id, None)))
                })
                .collect()
        };
        if measured.is_empty() {
            self.clear_selection_rects();
            self.cell_anchor_rect = None;
            return false;
        }
        self.cell_anchor_rect = measured
            .iter()
            .position(|(is_head, _)| *is_head)
            .or(Some(0));
        let rects: Vec<SelectionRect> = measured.into_iter().map(|(_, r)| r).collect();
        self.last_selection = Some(key);
        self.set_selection_rects(&rects);
        true
    }

    /// Outline the node a [`Selection::Node`] selects — resolve the node's host
    /// element, compute its box in container space, and position a translucent
    /// overlay over it. Clears the outline if the node can't be located or has no
    /// geometry yet (e.g. an off-screen / virtualized block).
    ///
    /// Returns whether the outline actually moved (the
    /// ["overlay moved" hint](Self::position_caret) for the node-selection arm).
    ///
    /// [`Selection::Node`]: rinch_editor_core::Selection::Node
    pub(super) fn render_node_selection(&mut self, state: &EditorState) -> bool {
        let Some(node_id) = self.node_host_at(&state.doc, state.selection.from()) else {
            self.clear_node_selection();
            return false;
        };
        let Some(doc) = self.doc.upgrade() else {
            return false;
        };
        let geometry = {
            let d = doc.borrow();
            d.query_node_layout(node_id).map(|(_, _, w, h)| {
                let (ox, oy) = self.block_offset_in_container(&*d, node_id);
                (ox, oy, w, h)
            })
        };
        match geometry {
            Some((x, y, w, h)) => self.position_node_outline(x, y, w, h),
            None => {
                self.clear_node_selection();
                false
            }
        }
    }

    /// Position the node-selection outline at the container-space box `(x, y, w, h)`.
    /// Reuses one overlay div (created lazily) and skips the writes when the box is
    /// unchanged, so a re-run doesn't re-dirty the tree (mirrors
    /// [`Self::position_caret`]). Returns whether the box actually moved.
    pub(super) fn position_node_outline(&mut self, x: f32, y: f32, w: f32, h: f32) -> bool {
        let key = (
            x.round() as i32,
            y.round() as i32,
            w.round() as i32,
            h.round() as i32,
        );
        if self.last_node_outline == Some(key) {
            return false;
        }
        self.overlay_dirty = true;
        self.last_node_outline = Some(key);
        if self.node_outline.is_none() {
            let Some(div) = create_element(&self.doc, "div") else {
                return false;
            };
            div.set_attribute("data-pm-selected", "true");
            div.set_styles(&[
                ("position", "absolute"),
                // Placed by `transform`, like the caret (`overlay_translate`).
                ("left", "0"),
                ("top", "0"),
                // Trace the node's box exactly (border drawn inside the box).
                ("box-sizing", "border-box"),
                ("border", NODE_OUTLINE),
                ("background-color", NODE_SELECTION_COLOR),
                ("pointer-events", "none"),
                // In front of the node content, like the caret.
                ("z-index", "1"),
            ]);
            self.root.dom.append_child(&div);
            self.node_outline = Some(div);
        }
        if let Some(div) = &self.node_outline {
            let transform = overlay_translate(x, y);
            let (w, h) = overlay_size(x, y, w, h);
            let width = format!("{w}px");
            let height = format!("{h}px");
            div.set_styles(&[
                ("transform", &transform),
                ("width", &width),
                ("height", &height),
                ("visibility", "visible"),
            ]);
        }
        true
    }

    /// Hide the node-selection outline (the selection is no longer a node selection,
    /// or its node went off-screen).
    pub(super) fn clear_node_selection(&mut self) {
        if self.last_node_outline.is_none() {
            return;
        }
        self.overlay_dirty = true;
        self.last_node_outline = None;
        // `visibility`, not `display`: see `set_caret_blink_visible`.
        if let Some(div) = &self.node_outline {
            div.set_style("visibility", "hidden");
        }
    }

    /// The host element id of the node *after* `pos` — the node a [`Selection::Node`]
    /// anchored at `pos` selects — navigating the descriptor tree by the resolved
    /// path. `None` if `pos` doesn't sit immediately before a child node.
    ///
    /// [`Selection::Node`]: rinch_editor_core::Selection::Node
    pub(super) fn node_host_at(&self, doc: &Node, pos: Pos) -> Option<u64> {
        let r = doc.resolve(pos).ok()?;
        let mut desc = &self.root;
        for d in 0..r.depth() {
            desc = desc.children.get(r.index(d))?;
        }
        let child = desc.children.get(r.index(r.depth()))?;
        // The *inner* leaf element (`dom`), not a mark wrapper: a node selection
        // outlines the image / hr box itself, even when the leaf carries marks
        // (e.g. a linked image, inside an `<a>`).
        Some(child.dom.node_id().0)
    }

    /// The model position immediately **before** the node whose placed host element
    /// is `target`, plus that node — the inverse of [`Self::node_host_at`], used to
    /// node-select a leaf (image / horizontal rule) the user clicks. Matches either
    /// the node's inner element (`dom`) or one of its mark wrappers (`wraps`), so a
    /// hit on a marked inline image still resolves. `None` if `target` isn't a placed
    /// node in this view.
    pub(crate) fn node_pos_for_host(&self, target: u64) -> Option<(usize, Node)> {
        find_node_by_host(&self.root, target, 0).map(|(pos, node)| (pos, node.clone()))
    }
}

/// Walk the descriptor tree for the block whose host node is `target`, returning
/// its model **content-start** position and its model node. `content_start` is the
/// position passed in for `desc`'s own content (0 for the root/doc).
pub(super) fn find_block(
    desc: &ViewDesc,
    target: u64,
    content_start: usize,
) -> Option<(usize, &Node)> {
    let mut pos = content_start; // the position just before the current child
    for child in &desc.children {
        if child.dom.node_id().0 == target {
            // The child's content begins just inside its opening boundary token.
            return Some((pos + 1, &child.node));
        }
        if let Some(found) = find_block(child, target, pos + 1) {
            return Some(found);
        }
        pos += child.node.node_size();
    }
    None
}

/// Walk the descriptor tree for the node whose placed host element is `target`
/// (matching its inner `dom`, a decoration segment, or a mark wrapper it sits
/// in — a wrapper shared by several runs resolves to the first, #1833),
/// returning its model **position-before** and the node. `content_start` is the
/// position just inside `desc`'s content (0 for the root/doc). The successor lookup
/// to [`find_block`] for *node* (not text-cursor) addressing.
pub(super) fn find_node_by_host(
    desc: &ViewDesc,
    target: u64,
    content_start: usize,
) -> Option<(usize, &Node)> {
    let mut pos = content_start; // the position just before the current child
    for child in &desc.children {
        // A decorated run is placed as a wrapper span holding `<span data-pm-deco>`
        // segments, so a hit that lands on a segment (or on any of its own mark
        // wrappers) has to resolve to the run just as a hit on the text node does.
        if child.dom.node_id().0 == target
            || child.wraps.iter().any(|(_, w)| w.node_id().0 == target)
            || child.segments.iter().any(|s| s.node_id().0 == target)
        {
            return Some((pos, &child.node));
        }
        if let Some(found) = find_node_by_host(child, target, pos + 1) {
            return Some(found);
        }
        pos += child.node.node_size();
    }
    None
}
