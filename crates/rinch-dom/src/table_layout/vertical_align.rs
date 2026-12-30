//! A cell's `vertical-align`, and a row's cells aligned on one baseline.
//! See the `table_layout` module docs, *Vertical alignment*.

use super::captions::margin_px;
use crate::RinchDocument;
use crate::computed_style::values::DisplayValue;
use crate::computed_style::values::LengthPercentageValue;
use crate::computed_style::values::PositionValue;
use crate::computed_style::values::TablePart;
use crate::computed_style::values::VerticalAlignValue;
use crate::node::InlineFlowRole;
use crate::node::RawNodeId;

impl RinchDocument {
    /// Take back a cell's `vertical-align` as its box is read back, before its
    /// children are: the read resets them, one placed from the cell's lines
    /// included (it reads the cell's padding), and the cell's height may have
    /// moved. Whether [`Self::align_table_cells`] is to apply it again, once
    /// the cell's text is laid out.
    pub(crate) fn take_back_cell_shift(&mut self, id: RawNodeId) -> bool {
        let node = &mut self.tree.nodes[id];
        if node.table_cell.is_none()
            && node.anon_cell.is_none()
            && node.computed_style.anonymous_inline_table.is_some()
        {
            node.anon_cell = Some(Box::default());
        }
        let (shift, kids_shift) = match (node.table_cell.as_mut(), node.anon_cell.as_mut()) {
            (Some(c), _) => (&mut c.shift, &mut c.kids_shift),
            (None, Some(a)) => (&mut a.shift, &mut a.kids_shift),
            (None, None) => return false,
        };
        if node.computed_style.table_part == TablePart::Caption {
            return false;
        }
        *kids_shift = 0.0;
        let shift = std::mem::take(shift);
        if shift != 0.0 {
            let top = node.computed_style.padding_top.to_px() - shift;
            node.computed_style.make_mut().padding_top = if top == 0.0 {
                LengthPercentageValue::Zero
            } else {
                LengthPercentageValue::Length(top)
            };
            self.tree.taffy.note_moved_origin(id);
        }
        true
    }

    /// Apply `vertical-align` to every cell read back or restyled since the
    /// last call. See the module docs.
    ///
    /// Before anything measures the boxes: the layout's clamp of the scroll
    /// offsets asks how far a scroller's content reaches, and with a cell's
    /// content still at its top the answer is short by the shift, and the
    /// offset at the end was lost (#3935). Every path of a layout that clamps
    /// calls this first, and places the out-of-flow boxes again
    /// (`out_of_flow::replace_all`) where this moved a box.
    ///
    /// Returns whether it moved a box, or a cell's text.
    pub(crate) fn align_table_cells(&mut self) -> bool {
        if self.tree.blocks.cells_to_align.is_empty() {
            return false;
        }
        let pushed = self.tree.damage.paint_dirty_nodes.len();
        let mut baseline_tables: Vec<RawNodeId> = Vec::new();
        for id in std::mem::take(&mut self.tree.blocks.cells_to_align) {
            if self.tree.contains(id)
                && let Some(table) = self.align_table_cell(id)
                && !baseline_tables.contains(&table)
            {
                baseline_tables.push(table);
            }
        }
        for table in baseline_tables {
            self.align_row_baselines(table);
        }
        // What it moves it pushes.
        self.tree.damage.paint_dirty_nodes.len() != pushed
    }

    /// Whether `id`, a box placed in a table, is aligned by its row's
    /// baseline: a cell whose `vertical-align` is `baseline` (or any value
    /// but `top`, `middle` and `bottom`, which CSS 2.1 §17.5.4 applies as
    /// `baseline`), or a block standing in an anonymous cell (a `<td
    /// style="display: block">`), whose `vertical-align` is the initial
    /// `baseline`.
    pub(super) fn aligns_by_row_baseline(node: &crate::node::Node) -> bool {
        if node.table_cell.is_none() || node.table_box.is_some() {
            return false;
        }
        match node.computed_style.table_part {
            TablePart::Caption => false,
            TablePart::Cell => !matches!(
                node.computed_style.vertical_align,
                VerticalAlignValue::Top | VerticalAlignValue::Middle | VerticalAlignValue::Bottom
            ),
            _ => true,
        }
    }

    /// Align the baseline-aligned cells of each row of `table` on the row's
    /// baseline (#2359; CSS 2.1 §17.5.3, Blink's `RowBaselineTabulator`): the
    /// lowest of their baselines from the row's top, each cell's content
    /// moved down to it. A cell's baseline is its first in-flow line's, or
    /// with none the bottom of its content; a block in an anonymous cell
    /// counts its top margin. A row spanned from above is aligned in the row
    /// its cell starts in.
    ///
    /// The row has grown for the alignment already (#2598, the fork's
    /// `table_row_baseline`). A cell is still moved no further than its
    /// leftover height ([`Self::shift_room`]), so where the fork's measure
    /// and this one disagree its content stays in its row.
    fn align_row_baselines(&mut self, table: RawNodeId) {
        let Some(placed) = self
            .tree
            .nodes
            .get(table)
            .and_then(|n| n.table_box.as_ref().map(|b| b.placed.clone()))
        else {
            return;
        };
        // (row, cell, its baseline from the row's top)
        let mut rows: Vec<(i16, RawNodeId, f32)> = Vec::new();
        // Each row's height, from its cells of span 1 and its blocks.
        let mut heights: Vec<(i16, f32)> = Vec::new();
        for id in placed {
            let Some(node) = self.tree.nodes.get(id) else {
                continue;
            };
            let Some(c) = &node.table_cell else {
                continue;
            };
            let cs = &node.computed_style;
            if c.rowspan <= 1 && cs.table_part != TablePart::Caption {
                let h = if cs.table_part == TablePart::Cell {
                    node.layout.height
                } else {
                    margin_px(cs.margin_top) + node.layout.height + margin_px(cs.margin_bottom)
                };
                match heights.iter_mut().find(|r| r.0 == c.row) {
                    Some(r) => r.1 = r.1.max(h),
                    None => heights.push((c.row, h)),
                }
            }
            if !Self::aligns_by_row_baseline(node) {
                continue;
            }
            if let Some(b) = self.row_baseline_of(id) {
                rows.push((c.row, id, b));
            }
        }
        rows.sort_by_key(|r| r.0);
        for group in rows.chunk_by(|a, b| a.0 == b.0) {
            let line = group.iter().map(|r| r.2).fold(f32::MIN, f32::max);
            let row_height = heights
                .iter()
                .find(|r| r.0 == group[0].0)
                .map_or(0.0, |r| r.1);
            for &(_, id, b) in group {
                // No further than the room the cell has: the row grew for
                // the alignment (#2598), so this binds only where the fork's
                // measure of a baseline differs from this one, and a cell
                // moved past its bottom would draw its content over the next
                // row. A cell with no room keeps its content where `top`
                // puts it.
                let shift = (line - b).max(0.0).min(self.shift_room(id, row_height));
                if self.tree.nodes[id].computed_style.table_part == TablePart::Cell {
                    self.set_cell_shift(id, shift);
                } else {
                    // A block in an anonymous cell is moved itself, as the
                    // anonymous cell's content (`TableCell::kids_shift`
                    // holds what its own `y` carries).
                    let node = &mut self.tree.nodes[id];
                    let cell = node.table_cell.as_mut().unwrap();
                    let delta = shift - cell.kids_shift;
                    if delta != 0.0 {
                        cell.kids_shift = shift;
                        node.layout.y += delta;
                        self.tree.out_of_flow.abs_late_moves = true;
                        self.tree.damage.paint_dirty_nodes.push(id);
                    }
                }
            }
        }
    }

    /// How far `id`'s content can move down inside its row, `row_height`
    /// tall: a cell's leftover height (its height less its insets and its
    /// content), or what a block in an anonymous cell leaves of the row.
    fn shift_room(&self, id: RawNodeId, row_height: f32) -> f32 {
        let node = &self.tree.nodes[id];
        let cs = &node.computed_style;
        let room = if cs.table_part == TablePart::Cell {
            let old = node.table_cell.as_ref().map_or(0.0, |c| c.shift);
            node.layout.height
                - (cs.padding_top.to_px() - old)
                - cs.border_top_width.to_px()
                - cs.padding_bottom.to_px()
                - cs.border_bottom_width.to_px()
                - self.cell_content_height(id)
        } else {
            row_height - margin_px(cs.margin_top) - node.layout.height - margin_px(cs.margin_bottom)
        };
        room.max(0.0)
    }

    /// The baseline of `id`, a box [`Self::aligns_by_row_baseline`] says
    /// takes part, from its row's top, as if it were not moved yet.
    fn row_baseline_of(&self, id: RawNodeId) -> Option<f32> {
        let node = &self.tree.nodes[id];
        let cell = node.table_cell.as_ref()?;
        let cs = &node.computed_style;
        if cs.table_part == TablePart::Cell {
            // A cell starts at its row's top.
            let inset_top = cs.padding_top.to_px() - cell.shift + cs.border_top_width.to_px();
            let first = match &node.text_layout {
                Some(l) => Self::first_line_of(l).map(|b| inset_top + b),
                None => Self::first_baseline_below(&self.tree.nodes, id, cell.kids_shift, 0),
            };
            // A cell with nothing in it (no line, no box) takes no part (Blink's
            // `RowBaselineTabulator`, the fork's `table_row_baseline_extent`).
            if first.is_none()
                && self
                    .tree
                    .taffy
                    .taffy_of_node(id)
                    .is_none_or(|t| self.tree.taffy.children(t).is_ok_and(|c| c.is_empty()))
            {
                return None;
            }
            Some(first.unwrap_or_else(|| inset_top + self.cell_content_height(id)))
        } else {
            // A block in an anonymous cell: the cell starts at the row's top,
            // the block below its own top margin.
            let margin_top = match cs.margin_top {
                crate::computed_style::LengthPercentageAutoValue::Length(v) => v,
                _ => 0.0,
            };
            let own = Self::box_first_baseline(&self.tree.nodes, id, 0).unwrap_or(
                node.layout.height
                    + match cs.margin_bottom {
                        crate::computed_style::LengthPercentageAutoValue::Length(v) => v,
                        _ => 0.0,
                    },
            );
            Some(margin_top + own)
        }
    }

    /// The first line's baseline of an inline layout, from its top; `None`
    /// when it has no line box (CSS 2.1 §9.4.2: an IFC with no content).
    fn first_line_of(l: &crate::node::InlineLayout) -> Option<f32> {
        l.layout.first_baseline()
    }

    /// The first in-flow baseline among the boxes Taffy places in `id`, from
    /// `id`'s border-box top, their `y` less the `offset` they carry.
    fn first_baseline_below(
        nodes: &crate::node_slab::NodeSlab,
        id: RawNodeId,
        offset: f32,
        depth: usize,
    ) -> Option<f32> {
        if depth > 64 {
            return None;
        }
        for &c in Self::box_tree_children(nodes, id).iter() {
            let Some(n) = nodes.get(c) else {
                continue;
            };
            let cs = &n.computed_style;
            if cs.float.is_floated()
                || matches!(cs.position, PositionValue::Absolute | PositionValue::Fixed)
                || cs.display == DisplayValue::None
            {
                continue;
            }
            if let Some(b) = Self::box_first_baseline(nodes, c, depth + 1) {
                return Some(n.layout.y - offset + b);
            }
        }
        None
    }

    /// A block box's first in-flow line's baseline, from its border-box top.
    fn box_first_baseline(
        nodes: &crate::node_slab::NodeSlab,
        id: RawNodeId,
        depth: usize,
    ) -> Option<f32> {
        let n = nodes.get(id)?;
        let cs = &n.computed_style;
        let top = cs.padding_top.to_px() + cs.border_top_width.to_px();
        match &n.text_layout {
            Some(l) => Self::first_line_of(l).map(|b| top + b),
            None => Self::first_baseline_below(nodes, id, 0.0, depth),
        }
    }

    /// The boxes a cell's content is made of: its box-tree children, less what
    /// generates no box and keeps a zero rect whatever the cell's alignment (a
    /// `display: none` child, a comment), and with the boxes of a
    /// `display: contents` child in its place.
    fn cell_boxes(nodes: &crate::node_slab::NodeSlab, id: RawNodeId) -> Vec<RawNodeId> {
        let role = |c: RawNodeId| nodes.get_live(c).map(|n| n.inline_flow_role());
        let mut kids = Self::box_tree_children(nodes, id).into_owned();
        // `box_tree_children` flattens a wrapper only where the cell has a run
        // or a split inline. Without one the units are the boxes.
        if kids
            .iter()
            .any(|&c| role(c) == Some(InlineFlowRole::Contents))
        {
            kids.clear();
            Self::collect_run_units(nodes, id, &mut kids);
        }
        kids.retain(|&c| {
            !matches!(
                role(c),
                None | Some(InlineFlowRole::NoBox | InlineFlowRole::Comment)
            )
        });
        kids
    }

    /// The height of a cell's content as it lays out, before alignment: its
    /// lines (and the floats among them), or the in-flow boxes and floats
    /// Taffy places in it.
    fn cell_content_height(&self, id: RawNodeId) -> f32 {
        let node = &self.tree.nodes[id];
        let (old, kids_old) = node
            .table_cell
            .as_ref()
            .map_or((0.0, 0.0), |c| (c.shift, c.kids_shift));
        let cs = &node.computed_style;
        let inset_top = cs.padding_top.to_px() - old + cs.border_top_width.to_px();
        match &node.text_layout {
            Some(l) => l.content_height(),
            None => {
                Self::cell_boxes(&self.tree.nodes, id)
                    .iter()
                    .filter(|&&c| !self.tree.nodes[c].is_out_of_flow())
                    .map(|&c| {
                        // Its margin box: a cell holds its children's
                        // margins (it is a block formatting context root).
                        let n = &self.tree.nodes[c];
                        n.layout.y - kids_old
                            + n.layout.height
                            + margin_px(n.computed_style.margin_bottom)
                    })
                    .fold(0.0, f32::max)
                    - inset_top
            }
        }
        .max(0.0)
    }

    /// Apply a cell's `vertical-align`: its leftover height becomes extra top
    /// padding (`TableCell::shift`), which moves everything its own inline
    /// formatting context positions — text, and the atomic inlines in it, whose
    /// boxes are relative to its content box — and an offset on the `y` of
    /// each child Taffy places (`TableCell::kids_shift`).
    ///
    /// Idempotent, whatever a layout re-read: each half is applied as the
    /// difference from what it already carries. It used to add the whole shift
    /// to every child, on the assumption that the read-back had just reset
    /// them all. An atomic inline is not reset by a read (its place is its
    /// line's, `write_inline_positions`), so it took the shift once more per
    /// layout its line was not rebuilt in, on top of the padding that already
    /// moved it (#2144).
    ///
    /// A cell aligned by its row's baseline is left to
    /// [`Self::align_row_baselines`]: its table is returned.
    fn align_table_cell(&mut self, id: RawNodeId) -> Option<RawNodeId> {
        let node = &self.tree.nodes[id];
        // A table's cell, or one standing in an anonymous inline-table's
        // place (`wrap_cell_in_inline_table`), whose own `vertical-align`
        // aligns its content in its box as a table's cell's does (#2514).
        let (old, kids_old) = match (&node.table_cell, &node.anon_cell) {
            (Some(c), _) => (c.shift, c.kids_shift),
            (None, Some(a)) => (a.shift, a.kids_shift),
            (None, None) => return None,
        };
        if node.table_cell.is_none()
            && node.computed_style.anonymous_inline_table.is_none()
            && old == 0.0
            && kids_old == 0.0
        {
            self.tree.nodes[id].anon_cell = None;
            return None;
        }
        // A cell aligned by its row's baseline, or a block standing in an
        // anonymous cell (a `<td style="display: block">`), whose
        // `vertical-align` is the initial `baseline` whatever the `<td>`'s UA
        // `middle` says to the block (#2288, #2359).
        if Self::aligns_by_row_baseline(node) {
            return node.parent.and_then(|p| Self::table_of(&self.tree, p));
        }
        // A block that hosts a table in a cell's place ([`Self::note_table_host`])
        // is that table, which its cell is exactly as tall as. A caption is
        // not aligned. A box that stopped standing in an anonymous
        // inline-table aligns as `top`, which takes its shift back.
        if node.table_box.is_some()
            || (node.computed_style.table_part != TablePart::Cell && node.table_cell.is_some())
        {
            return None;
        }
        let align = match (&node.table_cell, node.computed_style.anonymous_inline_table) {
            (Some(_), _) => node.computed_style.vertical_align,
            (None, Some(a)) if node.computed_style.table_part == TablePart::Cell => a,
            (None, _) => VerticalAlignValue::Top,
        };
        let cs = &node.computed_style;
        let base_top = cs.padding_top.to_px() - old;
        let inset_top = base_top + cs.border_top_width.to_px();
        let inset_bottom = cs.padding_bottom.to_px() + cs.border_bottom_width.to_px();
        let avail = node.layout.height - inset_top - inset_bottom;
        let content = match &node.text_layout {
            // Its lines, and the floats among them: a cell is a block
            // formatting context root, so its content reaches the bottom of
            // its floats' margin boxes (CSS 2.2 §10.6.7). With the lines
            // alone, a cell whose text sits beside or below a float taller
            // than the text was aligned as if the float were not there, and
            // the float moved down by the shift (#2326: Chrome puts it at
            // the cell's top).
            // Its floats are those in its inline content, inside inline
            // elements too (`<span><div style="float:left">`): the IFC root's
            // own, laid out relative to it.
            Some(l) => {
                let nodes = &self.tree.nodes;
                let mut floats = 0.0f32;
                let mut stack: Vec<RawNodeId> = nodes[id].children.to_vec();
                while let Some(c) = stack.pop() {
                    let Some(n) = nodes.get(c) else {
                        continue;
                    };
                    if n.inline_flow_role() == InlineFlowRole::NoBox {
                        continue;
                    }
                    if n.computed_style.float != taffy::Float::None {
                        floats = floats.max(
                            n.layout.y - kids_old
                                + n.layout.height
                                + n.computed_style.margin_bottom.to_px()
                                - inset_top,
                        );
                    } else if n.display_mode == crate::node::DisplayMode::Inline {
                        stack.extend(n.children.iter().copied());
                    }
                }
                l.content_height().max(floats)
            }
            None => {
                let kids = Self::cell_boxes(&self.tree.nodes, id);
                // An out-of-flow box is no content of the cell's (Chrome 159).
                kids.iter()
                    .filter(|&&c| !self.tree.nodes[c].is_out_of_flow())
                    .map(|&c| {
                        let l = &self.tree.nodes[c].layout;
                        l.y - kids_old + l.height
                    })
                    .fold(0.0, f32::max)
                    - inset_top
            }
        };
        let room = (avail - content).max(0.0);
        let plain = matches!(
            cs.padding_top,
            LengthPercentageValue::Zero | LengthPercentageValue::Length(_)
        );
        let shift = match align {
            _ if !plain => 0.0,
            VerticalAlignValue::Middle => room / 2.0,
            VerticalAlignValue::Bottom => room,
            _ => 0.0,
        };
        self.set_cell_shift(id, shift);
        None
    }

    /// Move cell `id`'s content down by `shift` from where it lays out: as
    /// extra top padding (`TableCell::shift`), which moves everything its own
    /// inline formatting context positions, and an offset on the `y` of each
    /// child Taffy places (`TableCell::kids_shift`), each applied as the
    /// difference from what it carries. A percentage top padding takes none.
    /// A child with no box ([`Self::cell_boxes`]) is not moved: a read-back
    /// starts the others from their own place, one shown since included.
    ///
    /// An out-of-flow child is moved only where it keeps its static position,
    /// as in Chrome 159: an inset is from its containing block, which does not
    /// move (#3935).
    ///
    /// What moved on screen is pushed paint-dirty, which is also what tells
    /// the kept scroll ranges: a child whenever it is moved (the read pushed
    /// it only if it was not already where Taffy has it), the cell only when
    /// its shift is not the one it had, so that a layout leaving a cell as it
    /// was does not repaint it.
    fn set_cell_shift(&mut self, id: RawNodeId, shift: f32) {
        let node = &self.tree.nodes[id];
        let (old, kids_old) = match (&node.table_cell, &node.anon_cell) {
            (Some(c), _) => (c.shift, c.kids_shift),
            (None, Some(a)) => (a.shift, a.kids_shift),
            (None, None) => return,
        };
        let cs = &node.computed_style;
        let base_top = cs.padding_top.to_px() - old;
        let plain = matches!(
            cs.padding_top,
            LengthPercentageValue::Zero | LengthPercentageValue::Length(_)
        );
        let shift = if plain { shift } else { 0.0 };
        let node = &mut self.tree.nodes[id];
        let settled = match (node.table_cell.as_mut(), node.anon_cell.as_mut()) {
            (Some(c), _) => &mut c.settled,
            (None, Some(a)) => &mut a.settled,
            (None, None) => unreachable!("checked above"),
        };
        if *settled != shift {
            *settled = shift;
            self.tree.damage.paint_dirty_nodes.push(id);
        }
        if shift == old && shift == kids_old {
            return;
        }
        let children = Self::cell_boxes(&self.tree.nodes, id);
        let node = &mut self.tree.nodes[id];
        match (node.table_cell.as_mut(), node.anon_cell.as_mut()) {
            (Some(c), _) => (c.shift, c.kids_shift) = (shift, shift),
            (None, Some(a)) => (a.shift, a.kids_shift) = (shift, shift),
            (None, None) => unreachable!("checked above"),
        }
        if plain {
            let top = base_top + shift;
            node.computed_style.make_mut().padding_top = if top == 0.0 {
                LengthPercentageValue::Zero
            } else {
                LengthPercentageValue::Length(top)
            };
            self.tree.taffy.note_moved_origin(id);
        }
        let delta = shift - kids_old;
        // A box below the cell, placed against one above it, was placed with
        // the cell's content where it was.
        if delta != 0.0 {
            self.tree.out_of_flow.abs_late_moves = true;
        }
        // The in-flow ones first: an anonymous box's lines hold the static
        // position of the out-of-flow ones among them.
        let (out, flow): (Vec<_>, Vec<_>) = children
            .into_iter()
            .partition(|&c| self.tree.nodes[c].is_out_of_flow());
        for c in flow {
            if delta == 0.0 {
                break;
            }
            let child = &mut self.tree.nodes[c];
            // Placed by the cell's own lines, relative to its content box:
            // the padding above has moved it already. So is an inline
            // element, and moving it moved the boxes in it a second time (a
            // float inside a `<span>`, #2339 review).
            if child.ifc_root == Some(id)
                && (child.is_text()
                    || child.display_mode.is_atomic_inline()
                    || child.display_mode == crate::node::DisplayMode::Inline)
            {
                continue;
            }
            child.layout.y += delta;
            self.tree.damage.paint_dirty_nodes.push(c);
        }
        for c in out {
            self.shift_out_of_flow_child(c, delta);
        }
    }

    /// Move `c`, an out-of-flow child of a cell whose content has moved by
    /// `delta`, with it where it keeps its static position (both vertical
    /// insets `auto`).
    fn shift_out_of_flow_child(&mut self, c: RawNodeId, delta: f32) {
        let node = &self.tree.nodes[c];
        // One whose containing block is above the cell is placed again by
        // `out_of_flow::replace_all`, which adds the cell's shift itself; an
        // outside list marker is placed after the cells (`crate::list_marker`).
        if node.outside_marker.is_some()
            || !crate::out_of_flow::static_axes(&node.computed_style).1
            || crate::out_of_flow::out_of_flow_kind(&self.tree, c).is_some()
        {
            return;
        }
        if node.rare_layout().static_ifc_root.is_some() {
            // Its place is in lines, which the cell's padding or their
            // anonymous box has moved.
            crate::out_of_flow::place_static_after_lines(&mut self.tree, c);
        } else if delta != 0.0 {
            self.tree.nodes[c].layout.y += delta;
            self.tree.damage.paint_dirty_nodes.push(c);
        }
    }

    /// How far down `vertical-align` has moved the children of `id` that
    /// Taffy places: 0 for a box that is no cell.
    pub(crate) fn cell_kids_shift(node: &crate::node::Node) -> f32 {
        if node.computed_style.table_part != TablePart::Cell {
            // A block in an anonymous cell is moved itself.
            return 0.0;
        }
        match (&node.table_cell, &node.anon_cell) {
            (Some(c), _) => c.kids_shift,
            (None, Some(a)) => a.kids_shift,
            (None, None) => 0.0,
        }
    }
}
