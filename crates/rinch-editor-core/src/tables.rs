//! Table geometry — [`TableMap`] resolves a `table` node into a rectangular grid
//! of cell positions, honoring `colspan`/`rowspan`. It is the load-bearing piece
//! every table command, the cell selection, and the cell-navigation layer build
//! on (you cannot reason about "the cell to the right" or "the column under the
//! cursor" without it once cells can span).
//!
//! A faithful port of ProseMirror's `prosemirror-tables/src/tablemap.ts`, with one
//! deliberate change: where PM stores cell offsets **relative to the table's
//! content start** (so the map can be cached per-node), this port stores
//! **absolute document positions**. Everything else in this editor speaks absolute
//! [`Pos`], so absolute positions keep the consumers (selection, commands, the
//! desktop view) free of `table_start` bookkeeping. We recompute the map on demand
//! rather than caching it.
//!
//! Positions stored in [`TableMap::map`] are the document position **immediately
//! before** each cell (its open-token position) — the same anchor a
//! [`crate::selection::NodeSelection`] would use, and what `cell_around` returns.

use crate::model::{AttrValue, Fragment, Node};
use crate::pos::{Pos, ResolvedPos};

mod grid;
mod lookup;
mod map;
mod problems;
mod spans;

pub use grid::{GRID_SLOT_FLOOR, cell_rects, column_count, grid_slot_budget, row_holes};
use grid::{find_width, span_attr};
pub use lookup::{
    cell_around, cell_at_pos, map_around, next_cell_in_table, same_table, selected_cells,
    table_around, table_map,
};
pub use problems::{TableProblem, table_problems};
pub use spans::{MAX_COLSPAN, MAX_ROWSPAN, cap_spans};

/// The schema type name of the table container.
pub const TABLE: &str = "table";
/// The schema type name of a table row.
pub const TABLE_ROW: &str = "table_row";
/// The schema group shared by `table_cell` and `table_header_cell`.
pub const CELL_GROUP: &str = "cell";

/// True if `node` is a table container.
pub fn is_table(node: &Node) -> bool {
    node.type_name() == TABLE
}

/// True if `node` is a table row.
pub fn is_row(node: &Node) -> bool {
    node.type_name() == TABLE_ROW
}

/// True if `node` is a table cell (`table_cell` or `table_header_cell`), i.e. a
/// member of the `cell` group.
pub fn is_cell(node: &Node) -> bool {
    node.node_type().group() == Some(CELL_GROUP)
}

/// A rectangle of grid coordinates: `[left, right) × [top, bottom)` with `right`
/// and `bottom` **exclusive**. Coordinates are 0-based column/row indices in the
/// table grid, *not* document positions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    /// Leftmost column (inclusive).
    pub left: usize,
    /// Topmost row (inclusive).
    pub top: usize,
    /// One past the rightmost column (exclusive).
    pub right: usize,
    /// One past the bottommost row (exclusive).
    pub bottom: usize,
}

/// Which way [`TableMap::next_cell`] steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// Move left/right (columns).
    Horiz,
    /// Move up/down (rows).
    Vert,
}

/// Sentinel for a grid slot that no cell covers (a ragged/malformed table). A
/// well-formed table built by [`crate::commands::build_table`] never leaves one.
const UNSET: usize = usize::MAX;

/// A resolved table grid: `width × height` slots, each pointing at the document
/// position before the cell that covers it. A merged cell (colspan/rowspan > 1)
/// fills several adjacent slots, all holding its single position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableMap {
    width: usize,
    height: usize,
    /// `width * height` entries in row-major order; each is the absolute document
    /// position immediately before the covering cell (or [`UNSET`] for a hole).
    map: Vec<usize>,
    /// `height + 1` entries: `row_starts[r]` is the document position immediately
    /// before row `r`; `row_starts[height]` is the position after the last row's
    /// content (before the table's close token). Lets [`Self::position_at`] find a
    /// row's inner end without re-walking the table.
    row_starts: Vec<usize>,
}

/// [`cap_spans`], under its name from before it capped `rowspan` too.
#[deprecated(note = "renamed to `cap_spans`, which also caps `rowspan` (#1244)")]
pub fn cap_colspans(doc: &Node) -> Node {
    cap_spans(doc)
}

#[cfg(test)]
mod tests;

/// #1176: the grid a [`TableMap`] allocates is bounded, whatever the table's
/// `colspan`/`rowspan` attributes say. A table reaches the model by paste, by
/// `load_doc`, by an app's own transaction and by the table commands, and only
/// the paste route normalises spans, so the map has to hold the line itself.
#[cfg(test)]
mod grid_bound_tests;
