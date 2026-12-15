//! Up and Down in the rich-text editor: the next line's caret, kept at the
//! goal column, across textblocks.

use super::*;

impl RinchApp {
    /// One vertical cursor step (Up / Down), as a text cursor. Inside one
    /// textblock it reads the line above or below from the layout
    /// ([`Self::line_step_in_textblock`], no hit test, #1121); off the
    /// textblock's first or last line it hit-tests the point above or below
    /// the caret; when that is **stuck** — the
    /// caret would stay on the same visual line because a block atom (a horizontal
    /// rule) or a large gap blocks the way — it steps **over** the atom to the
    /// next/previous textblock (`Selection::near_text`, which skips atoms). `None`
    /// when there is nowhere to go. Vertical movement never node-selects an atom;
    /// the horizontal arrows and clicks do that.
    pub(super) fn vertical_step(
        &self,
        handle: &crate::editor::EditorHandle,
        head: rinch_editor_core::Pos,
        down: bool,
        goal_x: Option<f32>,
    ) -> Option<(rinch_editor_core::Selection, rinch_core::dom::CaretAffinity)> {
        use rinch_core::dom::CaretAffinity;
        use rinch_editor_core::{Pos, Selection};
        let doc = handle.doc();
        // A line above or below the caret's in the same textblock is read from
        // its layout, with no hit test: a clipping scroller hides a line
        // scrolled out of view, where a hit test found nothing and the step
        // jumped to the next block (#1121). Only a step out of the caret's
        // first or last line hit-tests its way into another block.
        if let Some((p, affinity)) = self.line_step_in_textblock(handle, head, down, goal_x) {
            return Some((Selection::cursor(p), affinity));
        }
        if let Some((cx, cy, ch)) = self.editor_caret_point(handle, head)
            && let ty = if down { cy + ch * 1.5 } else { cy - ch * 0.5 }
            && let Some(hit) = {
                // Hit-test at the goal column (preserved across consecutive
                // Up/Down), falling back to the live caret x for the first step.
                let tx = goal_x.unwrap_or(cx);
                self.editor_point(tx, ty)
            }
            && let Some(p) = hit.pos(handle)
        {
            // A goal column past the target line's end lands on its wrap
            // point, which is drawn on that line only upstream (#301).
            let (affinity, rect) = self.editor_hit_affinity(handle, p, ty);
            // A move into a *different* textblock is always a real line change.
            let head_tb = handle.caret_address(head).map(|(t, _)| t);
            let p_tb = handle.caret_address(p).map(|(t, _)| t);
            if p_tb != head_tb {
                return Some((Selection::cursor(p), affinity));
            }
            // Same textblock: accept only if the caret actually advanced to a
            // different visual line (a wrapped paragraph) — otherwise the target
            // point snapped back to the current line (a block atom is in the way).
            if let Some((_, py, _)) = rect {
                let advanced = if down {
                    py > cy + ch * 0.5
                } else {
                    py < cy - ch * 0.5
                };
                if advanced {
                    return Some((Selection::cursor(p), affinity));
                }
            }
        }
        // Stuck (or an empty target with no Parley geometry) — step over any block
        // atom(s) to the next/previous textblock. Probe from just outside the
        // current block (for a cursor in a textblock) or from `head` itself (a
        // doc-level boundary, e.g. coming from a node selection).
        let r = doc.resolve(head).ok()?;
        let probe = if r.parent().is_textblock() {
            let content_start = head.0 - r.parent_offset();
            if down {
                content_start + r.parent().content().size() + 1
            } else {
                content_start.checked_sub(1)?
            }
        } else {
            head.0
        };
        let target = Selection::near_text(
            &doc,
            Pos(probe.min(doc.content_size())),
            if down { 1 } else { -1 },
        )?;
        // Into a table from outside it: the cell under the goal column, not
        // the table's last (first) cell in document order (#1847).
        let goal = goal_x.or_else(|| self.editor_caret_point(handle, head).map(|(x, _, _)| x));
        let entry = goal.and_then(|gx| {
            handle.vertical_table_entry(target.head(), down, gx, |p| {
                self.editor_caret_point(handle, p).map(|(x, _, _)| x)
            })
        });
        Some((
            entry.map_or(target, Selection::cursor),
            CaretAffinity::Downstream,
        ))
    }

    /// Where Up (`down = false`) or Down puts a caret at `head` when the line
    /// above or below the caret's is in the same textblock: the position at
    /// the goal column (`goal_x`, window px, else the caret's own x) on that
    /// line, and the side of a soft wrap it is drawn on there (#301). All
    /// read from the textblock's Parley layout by LINE INDEX, with no hit
    /// test and no y coordinate: the caret's line is the one it is drawn on
    /// (an image's box's beside an image, #1116), the target is the next or
    /// previous index, and the column is resolved on that line as a press
    /// would be ([`rinch_dom::text_query::caret_on_line`]: grapheme clusters,
    /// an image and its half). So it answers for a line scrolled out of view
    /// (#1121), and where line boxes overlap — a y there can name another
    /// line. `None` on the textblock's first (up) or last (down) line, with
    /// no layout, or when the answer is not drawn on the target line on
    /// either side; the caller then hit-tests.
    pub(super) fn line_step_in_textblock(
        &self,
        handle: &crate::editor::EditorHandle,
        head: rinch_editor_core::Pos,
        down: bool,
        goal_x: Option<f32>,
    ) -> Option<(rinch_editor_core::Pos, rinch_core::dom::CaretAffinity)> {
        use rinch_core::dom::CaretAffinity;
        use rinch_dom::text_query::{LineOf, caret_on_line, line_index_of};
        let (tb, _) = handle.caret_address(head)?;
        let affinity = handle.caret_affinity_at(head);
        let (cx, cy, ch) = self.editor_caret_point(handle, head)?;
        let doc = self.doc.clone()?;
        // The line a caret at `pos` with `aff` is drawn on, in `tb`'s layout:
        // beside an image the image's line (#1116), when the layout holds it.
        let line_of = |pos: rinch_editor_core::Pos, aff: CaretAffinity| -> Option<usize> {
            let (t, flat) = handle.caret_address(pos)?;
            if t != tb {
                return None;
            }
            let leaf = handle
                .caret_inline_box(pos, aff)
                .filter(|&(leaf_tb, _, _)| leaf_tb == tb)
                .map(|(_, leaf, _)| leaf);
            let d = doc.borrow();
            rinch_dom::text_residency::ensure_shaped(&d.tree, tb);
            let layout = &d.tree.get(tb)?.text_layout.as_ref()?.layout;
            leaf.and_then(|leaf| line_index_of(layout, LineOf::InlineBox(leaf)))
                .or_else(|| line_index_of(layout, LineOf::Caret(flat, aff)))
        };
        let own = line_of(head, affinity)?;
        let target = if down { own + 1 } else { own.checked_sub(1)? };
        let (byte, inline_box) = {
            let d = doc.borrow();
            rinch_dom::text_residency::ensure_shaped(&d.tree, tb);
            let node = d.tree.get(tb)?;
            let layout = node.text_layout.as_ref()?;
            if target >= layout.layout.len() {
                return None;
            }
            // The goal column in the layout's own space, as
            // `editor_point_address_in` maps a press, taken at the caret's
            // height (a transform can couple x and y).
            let (local_x, _) = pointer_in_node(&d.tree, tb, goal_x.unwrap_or(cx), cy + ch * 0.5);
            let rel_x =
                local_x - node.computed_style.padding_left.to_px() + node.scroll_offset.0 as f32;
            caret_on_line(&layout.layout, &layout.text_content, target, rel_x)?
        };
        let p = inline_box
            .and_then(|(leaf, after)| handle.pos_beside_inline_leaf(leaf, after))
            .or_else(|| handle.pos_at(tb, byte))?;
        // The side of a soft wrap that is on the target line; neither means
        // the column resolved somewhere else, and the hit test decides.
        [CaretAffinity::Downstream, CaretAffinity::Upstream]
            .into_iter()
            .find(|&aff| line_of(p, aff) == Some(target))
            .map(|aff| (p, aff))
    }

    /// The model position at the start (`end = false`) or end (`end = true`) of the
    /// caret's current **visual** line — so Home/End land at the wrapped line's edge,
    /// not the whole block's. Read from the caret's Parley layout
    /// ([`rinch_dom::text_query::visual_line_edges_for_node`]): the line the
    /// caret is drawn on, with the caret's affinity hint choosing the upper line
    /// at a soft wrap (#301) and an image's box the image's line (#1116), so it answers
    /// the same for a line scrolled out of view — where it used to hit-test a point
    /// on the line, which a clipping scroller hides (#1107). `None` when the caret
    /// has no Parley layout (an empty block); the caller falls back to the
    /// block-level `rinch_editor_core::motion::line_boundary`.
    pub(super) fn visual_line_bound(
        &self,
        handle: &crate::editor::EditorHandle,
        head: rinch_editor_core::Pos,
        end: bool,
    ) -> Option<rinch_editor_core::Pos> {
        let (tb, flat) = handle.caret_address(head)?;
        let affinity = handle.caret_affinity_at(head);
        let edges = {
            use rinch_dom::text_query::{LineOf, visual_line_edges_for_node};
            let doc = self.doc.clone()?;
            let d = doc.borrow();
            let id = tb;
            // The line the caret is DRAWN on: beside an image that is the
            // image's line, which the byte query cannot tell (between two
            // images a soft wrap separates, the byte's caret is on the upper
            // line and a downstream caret before the second image on the
            // lower one, #1116).
            handle
                .caret_inline_box(head, affinity)
                .filter(|&(leaf_tb, _, _)| leaf_tb == tb)
                .and_then(|(_, leaf, _)| {
                    visual_line_edges_for_node(&d, id, LineOf::InlineBox(leaf))
                })
                .or_else(|| visual_line_edges_for_node(&d, id, LineOf::Caret(flat, affinity)))?
        };
        let range = edges.range.clone();
        // An image has no bytes, so the edge byte is the byte of both sides of
        // an image at the line's edge, and of one at that byte on the
        // neighbouring line, and `pos_at` picks a side by where the text runs
        // are (#1116). An image that is the line's first item is the line's
        // start, one that is its last item its end; any other image at the
        // edge byte is on the neighbouring line. `pos_at` answers the position
        // before the images at a text run's end, which is right for the end of
        // a line that ends in text; at a line's start it can answer before an
        // image that ends the line above (`bravo` / image / `charlie`), so
        // Home steps past every position at the start byte. Items are in
        // visual order, so a line holding right-to-left text keeps `pos_at`'s
        // answer.
        let edge_box = if !edges.ltr {
            None
        } else if end {
            edges.last_box
        } else {
            edges.first_box
        };
        if let Some(p) = edge_box.and_then(|id| handle.pos_beside_inline_leaf(id, end)) {
            return Some(p);
        }
        // At a soft wrap the end-of-line position is the same model position as
        // the start of the next visual line. End draws it at the end of this line
        // by setting the caret-affinity hint (#301).
        let byte = if end { range.end } else { range.start };
        let mut p = handle.pos_at(tb, byte)?;
        if !end && edges.ltr {
            while handle.caret_address(rinch_editor_core::Pos(p.0 + 1)) == Some((tb, byte)) {
                p.0 += 1;
            }
        }
        Some(p)
    }
}
