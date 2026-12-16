//! The width of a table's grid and its bound, and the grid placement of each
//! cell: what a view needs to lay a table out on the grid the commands edit.

use super::*;

/// The number of columns in `table` (its grid width), honoring colspan/rowspan —
/// the value a CSS-grid view needs for `grid-template-columns`. Computable from the
/// table node alone (no document position required).
///
/// Capped so that `width × rows` is at most [`grid_slot_budget`] (#1176): a
/// table's width grows with the colspans that rowspans carry down, so without
/// the cap 1000 pasted rows of `colspan=1000 rowspan=65534` made a
/// 1,000,000-column grid, and the [`TableMap`] over it asked for 8 GB.
pub fn column_count(table: &Node) -> usize {
    let rows = table.child_count().max(1);
    let cap = (grid_slot_budget(table) / rows).max(1);
    // The cap is a `usize`, so the narrowing cannot truncate.
    find_width(table).min(cap as u64) as usize
}

/// The most slots a [`TableMap`] over `table` may hold: twice the number of
/// cells, and never less than [`GRID_SLOT_FLOOR`]. A rectangular table with
/// no spans fills `width × rows` slots with as many cells, so it always fits;
/// only a grid past 2^22 slots and past twice its cells (spans, ragged rows)
/// can be cut.
/// The map stays linear in the document whatever its spans claim.
pub fn grid_slot_budget(table: &Node) -> usize {
    let cells: usize = (0..table.child_count())
        .map(|r| table.child(r).child_count())
        .sum();
    cells.saturating_mul(2).max(GRID_SLOT_FLOOR)
}

/// The floor of [`grid_slot_budget`]: 2^22 slots (32 MB of map on a 64-bit
/// target), which any table may use whatever its cell count. It is the most a
/// table of fewer than 2^21 cells can make a [`TableMap`] allocate, however its
/// spans or ragged rows are shaped. It is sized so that a sparse ragged table
/// of modest size keeps every cell: a 1000-cell header over 1500 one-cell rows
/// (1.5 M slots for 2500 cells) is mapped whole, as Chrome draws it.
pub const GRID_SLOT_FLOOR: usize = 1 << 22;

/// Read a span attribute (`colspan`/`rowspan`), clamped to a minimum of 1.
pub(super) fn span_attr(cell: &Node, name: &str) -> usize {
    usize::try_from(cell.attrs().get_int(name).unwrap_or(1).max(1)).unwrap_or(usize::MAX)
}

/// The number of columns in `table` — the maximum row width once colspans are
/// summed and rowspans from earlier rows are carried down. Port of `findWidth`,
/// linear rather than quadratic in the rows: the columns a rowspan carries are
/// added to the rows below through a difference array (`ends[r]` holds what
/// stops being carried at row `r`). A span is the document's word and the
/// document can say `i64::MAX`, so the sums are `u64` over colspans cut to
/// `u32::MAX` — more than any [`column_count`], and no sum of them overflows,
/// on a 32-bit target (wasm) as on a 64-bit one.
pub(super) fn find_width(table: &Node) -> u64 {
    const SPAN_CAP: u64 = u32::MAX as u64;
    let height = table.child_count();
    let mut ends = vec![0u64; height + 1];
    let mut carried = 0u64;
    let mut width = 0u64;
    for row in 0..height {
        carried -= ends[row];
        let row_node = table.child(row);
        let mut row_width = carried;
        let mut starts = 0u64;
        for i in 0..row_node.child_count() {
            let cell = row_node.child(i);
            let colspan = (span_attr(cell, "colspan") as u64).min(SPAN_CAP);
            row_width += colspan;
            let rowspan = span_attr(cell, "rowspan");
            if rowspan > 1 && row + 1 < height {
                starts += colspan;
                ends[row.saturating_add(rowspan).min(height)] += colspan;
            }
        }
        carried += starts;
        width = width.max(row_width);
    }
    width.max(1)
}

/// How many grid slots of each row of `table` no cell covers: what a ragged
/// row is short by. Appending that many cells to each row fills the grid
/// (a row's own cells go in its uncovered slots, left to right).
pub fn row_holes(table: &Node) -> Vec<usize> {
    let map = TableMap::compute(table, 0);
    if map.width == 0 {
        return vec![0; map.height];
    }
    map.map
        .chunks(map.width)
        .map(|row| row.iter().filter(|slot| **slot == UNSET).count())
        .collect()
}

/// The grid rectangle of every cell of `table`, row by row and cell by cell in
/// document order: [`TableMap::cell_rect`] at the cell's first slot, or `None`
/// for a cell the bounded grid has no slot for (one past a capped width, or in
/// a row that rowspans from above already fill), which no table command treats
/// as a cell either. What the view places each cell by (#1182), so the grid a
/// host lays out is the grid the commands edit.
///
/// Linear in the map's slots (a binary search per slot run) plus the cells'
/// extents; the map is bounded by [`grid_slot_budget`].
pub fn cell_rects(table: &Node) -> Vec<Vec<Option<Rect>>> {
    // The map's positions are only compared with each other, so any start
    // does; 0 keeps them clear of the hole sentinel.
    let map = TableMap::compute(table, 0);
    let mut starts = Vec::new();
    let mut pos = 0usize;
    for r in 0..table.child_count() {
        let row = table.child(r);
        pos += 1;
        for i in 0..row.child_count() {
            starts.push(pos);
            pos += row.child(i).node_size();
        }
        pos += 1;
    }
    // Each cell's first slot in row-major order is its origin.
    let mut first = vec![UNSET; starts.len()];
    let mut last = UNSET;
    for (index, &p) in map.map().iter().enumerate() {
        if p == UNSET || p == last {
            continue;
        }
        last = p;
        if let Ok(k) = starts.binary_search(&p)
            && first[k] == UNSET
        {
            first[k] = index;
        }
    }
    let mut k = 0usize;
    (0..table.child_count())
        .map(|r| {
            (0..table.child(r).child_count())
                .map(|_| {
                    let rect = match first[k] {
                        UNSET => None,
                        index => map.cell_rect(index),
                    };
                    k += 1;
                    rect
                })
                .collect()
        })
        .collect()
}
