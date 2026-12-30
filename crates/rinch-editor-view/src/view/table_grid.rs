//! Table cells' grid placement: the lines and spans written on each cell's
//! host so a table lays out as its model says.

use super::*;

/// Where a table cell sits in its table's CSS grid, as the view writes it: its
/// [`TableMap`] rectangle in each axis, or [`Self::Outside`] for a cell the
/// bounded grid has no slot for. Two placements are equal exactly when they
/// write the same `grid-column` / `grid-row`, so a cell whose placement did not
/// change is not written (#1226).
///
/// [`TableMap`]: rinch_editor_core::tables::TableMap
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GridPlacement {
    /// The rectangle: `(columns, rows)`, each on definite grid lines or as a
    /// span of tracks auto-placement puts where the map does.
    At(GridAxis, GridAxis),
    /// A cell no grid slot holds (past the capped width, or in a row the
    /// rowspans from above fill). No table command treats it as a cell; it is
    /// laid out as a band across the whole grid (`grid-column: 1 / -1`) on a
    /// row of its own, so its content stays visible without adding a column.
    /// Among cells placed by lines it is the first row the grid leaves empty —
    /// normally one after its last.
    Outside,
}

/// One axis of a [`GridPlacement::At`]: `Lines(start, end)` is `start + 1 /
/// end + 1`, `Span(n)` is `span n` (`auto` for one track).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GridAxis {
    Lines(usize, usize),
    Span(usize),
}

impl GridAxis {
    fn of(definite: bool, start: usize, end: usize) -> GridAxis {
        if definite {
            GridAxis::Lines(start, end)
        } else {
            GridAxis::Span(end - start)
        }
    }

    fn css(self) -> String {
        match self {
            GridAxis::Lines(start, end) => format!("{} / {}", start + 1, end + 1),
            GridAxis::Span(n) if n > 1 => format!("span {n}"),
            GridAxis::Span(_) => "auto".to_string(),
        }
    }
}

/// The most tracks a table's grid may have in an axis for its cells to be
/// placed on definite grid lines in that axis ([`GridLines`]): Stylo clamps a
/// grid line number to 10000 (`MAX_GRID_LINE`), so a cell starting past line
/// 10000 would be laid out on it, on top of its neighbours. A grid this size
/// has lines 1 to 10000. Past it the cells are placed in that axis by their
/// spans and auto-placement, as before #1209.
pub(super) const MAX_DEFINITE_GRID_TRACKS: usize = 9999;

/// Which axes of a table's grid its cells are placed in by definite lines:
/// columns when there are at most [`MAX_DEFINITE_GRID_TRACKS`] of them, so a
/// table past 9999 rows keeps its cells in their columns; rows when both axes
/// are within it, because row lines over auto-placed columns can grow the
/// grid past Taffy's lines (see [`ViewDesc::sync_table_spans`]), and only when
/// auto-placement would put some cell in another row than the map does
/// ([`auto_rows_match_map`], #1226).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct GridLines {
    rows: bool,
    columns: bool,
}

impl GridPlacement {
    /// The `grid-column` / `grid-row` values that place a cell so.
    fn css(self) -> (String, String) {
        match self {
            GridPlacement::At(columns, rows) => (columns.css(), rows.css()),
            GridPlacement::Outside => ("1 / -1".to_string(), "auto".to_string()),
        }
    }
}

/// True when every cell of a table, placed on its map columns' definite lines
/// with its rows left to CSS grid auto-placement (`grid-row: span n`, in
/// document order, `grid-auto-flow: row`), lands in the rows the map gives it
/// (#1226). Row lines are then not needed, and they are worth leaving out: a
/// line names a row index, so a row inserted or deleted at the top of the table
/// would rewrite (and restyle) every cell below it; a span does not move.
///
/// `rects` is [`rinch_editor_core::tables::cell_rects`]. False for a table
/// with a cell outside the grid. This is css-grid-1 §8.5 step 4 for items
/// with a definite column position, which is every item here: the cursor's
/// column becomes the item's start line, its row moves down one when that is
/// before the previous item's, then down to the first row where the item
/// overlaps no item placed before it. It diverges from the map where a row a
/// rowspan from above leaves short holds a hole the cell would rise into, or a
/// ragged row lets the next row's cells move up.
///
/// Linear in the map's slots plus the rows each cell's search passes over.
pub(super) fn auto_rows_match_map(rects: &[Vec<Option<rinch_editor_core::tables::Rect>>]) -> bool {
    let mut cells = Vec::new();
    for rect in rects.iter().flatten() {
        match rect {
            Some(r) => cells.push(*r),
            None => return false,
        }
    }
    let width = cells.iter().map(|r| r.right).max().unwrap_or(0);
    let height = cells.iter().map(|r| r.bottom).max().unwrap_or(0);
    // The first cell (in document order) covering each slot; a later cell
    // covering it too is placed elsewhere by auto-placement, which the walk
    // below finds.
    let mut owner = vec![usize::MAX; width * height];
    for (k, r) in cells.iter().enumerate() {
        for y in r.top..r.bottom {
            for x in r.left..r.right {
                let slot = &mut owner[y * width + x];
                if *slot == usize::MAX {
                    *slot = k;
                }
            }
        }
    }
    // Whether cell `k`'s columns are free of every cell before it over the
    // rows `top..top + h`.
    let free = |k: usize, r: &rinch_editor_core::tables::Rect, top: usize| {
        (top..top + (r.bottom - r.top))
            .all(|y| y >= height || (r.left..r.right).all(|x| owner[y * width + x] >= k))
    };
    let (mut row, mut column) = (0usize, 0usize);
    for (k, r) in cells.iter().enumerate() {
        if r.left < column {
            row += 1;
        }
        column = r.left;
        if row > r.top {
            return false;
        }
        while row < r.top {
            if free(k, r, row) {
                return false;
            }
            row += 1;
        }
        if !free(k, r, row) {
            return false;
        }
    }
    true
}

/// True when `a` and `b` give every cell the same [`GridPlacement`] because they
/// agree on everything a `TableMap` is computed from: the rows, each row's
/// cells, and each cell's `colspan` / `rowspan`.
pub(super) fn same_table_spans(a: &Node, b: &Node) -> bool {
    let span = |c: &Node, name: &str| c.attrs().get_int(name);
    a.child_count() == b.child_count()
        && (0..a.child_count()).all(|r| {
            let (ra, rb) = (a.child(r), b.child(r));
            // An edit shares every row it did not touch by reference, so a
            // keystroke in a cell compares one row's cells, not the table's.
            ra.same_ref(rb)
                || ra.child_count() == rb.child_count()
                    && (0..ra.child_count()).all(|i| {
                        let (ca, cb) = (ra.child(i), rb.child(i));
                        span(ca, "colspan") == span(cb, "colspan")
                            && span(ca, "rowspan") == span(cb, "rowspan")
                    })
        })
}

impl ViewDesc {
    /// Place every cell of this `table` descriptor in the table's CSS grid by its
    /// rectangle in the table's [`TableMap`] — the bounded grid every table
    /// command edits — rather than by its raw `colspan` / `rowspan` (#1182). A
    /// table reaching the model by an app's own transaction can say
    /// `colspan = 3_000_000` or `rowspan = i64::MAX` (a load caps `colspan` at
    /// 1000 and `rowspan` at 65534, #1214, #1244); written raw, that
    /// asked the host for that many implicit grid tracks, and on the desktop a
    /// few such cells stacked past the `i16` lines Taffy 0.12 numbered a grid with,
    /// and layout panicked. The map cuts a span at the grid's edge and has no
    /// slot for a cell past its capped width, so no cell asks for more columns
    /// than the map has or more rows than the table has, and a cell with no
    /// slot is a [`GridPlacement::Outside`] band. A cell whose placement did
    /// not change is not written.
    ///
    /// [`TableMap`]: rinch_editor_core::tables::TableMap
    pub(super) fn sync_table_spans(&mut self) {
        #[cfg(test)]
        table_span_tests::SYNCS.with(|n| n.set(n.get() + 1));
        let rects = rinch_editor_core::tables::cell_rects(&self.node);
        let columns =
            rinch_editor_core::tables::column_count(&self.node) <= MAX_DEFINITE_GRID_TRACKS;
        let lines = GridLines {
            // Row lines need column lines too: a cell locked to its row is
            // placed beside the cells before it, so a wide row of wide cells
            // (four of `colspan = 20000`, each span clamped to 10000 tracks)
            // grows the implicit grid past the 32767 lines Taffy 0.12 numbered
            // it with, and layout panicked; Taffy 0.14 (#1236) clamps the axis
            // at 10000 tracks and overlaps the cells past it instead.
            // Auto-placed, those cells wrap. And only where auto-placement
            // would not put every cell in its own row (#1226).
            rows: columns
                && self.node.child_count() <= MAX_DEFINITE_GRID_TRACKS
                && !auto_rows_match_map(&rects),
            columns,
        };
        for (row, row_rects) in self.children.iter_mut().zip(&rects) {
            for (cell, rect) in row.children.iter_mut().zip(row_rects) {
                let placement = match rect {
                    Some(r) => GridPlacement::At(
                        GridAxis::of(lines.columns, r.left, r.right),
                        GridAxis::of(lines.rows, r.top, r.bottom),
                    ),
                    None => GridPlacement::Outside,
                };
                if cell.grid_placement == Some(placement) {
                    continue;
                }
                let (column, grid_row) = placement.css();
                cell.host_decos.lift_attrs(&cell.dom);
                cell.dom.set_style("grid-column", &column);
                cell.dom.set_style("grid-row", &grid_row);
                cell.grid_placement = Some(placement);
            }
        }
    }
}
