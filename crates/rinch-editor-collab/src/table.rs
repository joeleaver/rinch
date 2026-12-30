//! Tables in the projection: rows and columns with identities, cells keyed by them,
//! and a deterministic read that always yields a rectangular grid.
//!
//! ## Why not an array of rows of cells
//!
//! The model's table is `table > table_row+ > cell*`, each cell `block+`, with
//! `colspan`/`rowspan`. Projected as nested arrays (rows, each an array of cells) the
//! obvious concurrent edits break the grid: one peer adds a row while another adds a
//! column, and the new row has no cell in the new column; two peers each add a column
//! and every row grows by two cells, but the rows each peer added grow by one. The
//! CRDT converges, on a table whose rows are ragged, and a cell's column is just its
//! index in a row, so one missing cell shifts every cell after it into the wrong
//! column.
//!
//! ## The wire shape
//!
//! A table node carries neither `text` nor `content`: it carries two arrays naming its
//! columns and its rows, and every cell is keyed by the column it starts in.
//!
//! ```text
//! Node (Map):
//!   "type"  -> "table"
//!   "attrs" -> Map
//!   "cols"  -> Array<Map>          // the column order
//!     "id"      -> string         // unique, minted by the peer that added it
//!     "deleted" -> true           // present once the column is deleted (a tombstone)
//!   "rows"  -> Array<Map>          // the row order
//!     "id"      -> string
//!     "deleted" -> true
//!     "attrs"   -> Map            // the table_row's attrs
//!     "cells"   -> Map<column id, Cell>
//!   Cell (Map):                   // the cell whose top-left slot is (this row, that column)
//!     "type"    -> "table_cell" | "table_header_cell"
//!     "attrs"   -> Map            // as the model has them, colspan/rowspan included
//!     "content" -> Array<Node>    // the cell's blocks, any projected node
//!     "col_end" -> column id      // the last column it spans, when more than one
//!     "row_end" -> row id         // the last row it spans, when more than one
//! ```
//!
//! A cell's place is its `(row id, column id)` key, never an index, so a column
//! inserted by one peer and a row inserted by another meet at a key no one wrote, and
//! that slot is simply empty (below). A span names its last row and column by id, so a
//! column inserted inside a merged cell's span is inside it on every replica, which is
//! what `addColumn` does to a span locally too. Deleted rows and columns stay as
//! tombstones so that a span ending on one still has an order to resolve against.
//!
//! ## The read is total and rectangular ([`read_table`])
//!
//! The live columns, in order, and the live rows, in order, make a `height × width`
//! grid. Cells are placed in row-major order of their anchors; a cell's rectangle runs
//! from its anchor to the last live row and column at or before its `row_end` and
//! `col_end`. Every rule is a pure function of the converged CRDT, so every replica
//! reads the same table:
//!
//! 1. **The earlier anchor wins.** A cell whose anchor slot an earlier cell already
//!    covers is hidden (it stays in the CRDT, inert). A cell whose rectangle would run
//!    into an earlier one is clipped along its row to the slots still free; the rows
//!    below need no clip, because cells are placed in row-major order and so a slot
//!    below a free one is never taken yet. Two concurrent merges that overlap
//!    therefore converge on the earlier one whole and what is left of the other.
//! 2. **Every slot left uncovered gets a filler**: a 1×1 `table_cell` holding one empty
//!    paragraph, which exists in the model and not in the CRDT. That is the cell of a
//!    row one peer added in a column another peer added at the same time. A local edit
//!    that changes a filler writes it into the CRDT; one that leaves it alone leaves it
//!    virtual, so a filler never races a peer's edit of the same cell by accident.
//! 3. **A cell with no blocks reads as one empty paragraph** (two peers each deleting
//!    one of its two paragraphs). Typing into it inserts the paragraph.
//! 4. **A table with no live row or no live column is void** and reads as absent, like
//!    any emptied container (`projection::is_void`).
//! 5. **A table too large for what the CRDT stores is not built.** A row or column
//!    line costs about 20 bytes on the wire and a filler none, so `n` rows and `n`
//!    columns appended by a foreign writer would read as `n²` fillers (90 KB of
//!    update, 2.3 GB on every replica, measured). The read refuses more rows plus
//!    columns than `line_budget` (`max(2 × stored cells, LINE_FLOOR = 2^16)`, #1248)
//!    and more slots than the model's own `grid_slot_budget` allows (both checked
//!    before the grid is allocated), and more fillers than `max(stored cells, FILLER_FLOOR)`
//!    (2^16 — room for the fillers honest concurrent row and column adds make: a
//!    256 × 256 block of them; honest peers reach it by adding hundreds of rows on
//!    one replica and hundreds of columns on another at once). The model sees such a
//!    table as a **placeholder** — one empty cell, the table's attrs plus
//!    [`PLACEHOLDER_ATTR`] holding its yrs item id, so two are never equal — built only
//!    by the model's reads (`CollabDoc::to_doc` and the join gate, under
//!    [`placeholder_reads`], which also record it as an [`OversizedTable`]); every CRDT
//!    read a write depends on is strict.
//!
//!    **No diff ever runs against a placeholder.** While the shared document holds a
//!    table too large to read, `CollabSession::record_local` refuses every local
//!    change (`CollabError::OversizedTable`), and an editor refuses the edit itself, as
//!    read-only does, so the model never runs ahead of the CRDT: outbound is frozen,
//!    inbound keeps integrating. Every narrower rule was a route the next review found around — a
//!    position-paired middle, two equal placeholders matched by value, an app export
//!    (HTML, markdown, `DocNode`) loaded back, which cannot carry the mark — each of
//!    which deleted the real table for every peer with `Ok`. The cure is
//!    `CollabSession::delete_oversized_table` by id ([`CollabDoc::delete_table`](crate::projection::CollabDoc::delete_table) removes
//!    the map wherever it is, without reading it; an id not listed now is refused),
//!    or a peer deleting or shrinking the table. No backlog of frozen edits exists, so
//!    nothing is re-based and nothing is lost when it lifts (review round 5: a kept
//!    backlog was wiped by any inbound change, and its re-base turned a peer's delete
//!    into the delete of another block — #1263, #1264 for the #220 stall's own). [`read_model_table`] still refuses a marked table (an
//!    undo, a paste of a copy), so a placeholder is never written either. It was a
//!    poison (#196) at first, which no peer that had seen the table could cure: a
//!    poisoned session sends nothing.
//!
//! The model side is held to the same shape: a table whose cells do not tile a
//! rectangle exactly (a ragged row, overlapping spans, a span past the edge), or whose
//! spans declare more rows plus columns than `line_budget` allows for its cells (one
//! `colspan = 3_000_000` cell would write three million column lines, #1248), is
//! [`CollabError::Unsupported`]. The editor's own table commands never make one; a
//! pasted ragged table can, and stalls outbound until it is fixed or removed.
//!
//! ## Local edits ([`reconcile_table`])
//!
//! The editor hands the projection the table after a command, not the command. The
//! rows and columns of the table before (the CRDT's read, with ids) and after (the
//! model) are matched the way a child list is: a common leading and trailing run of
//! **unchanged** rows (columns) keeps its ids, the changed middle is paired by index,
//! and the rest is inserted (fresh ids) or deleted (tombstoned).
//!
//! Unchanged means the model edit kept it, which is a question of **identity**, not
//! value (#1240): a row is unchanged when the model's row node before and after is the
//! same `Rc`, and a column when, in every row kept on both sides, the same model cell
//! covers it at the same offset from its anchor. By value, equal rows were
//! interchangeable: in a fresh `insertTable`, whose rows are all empty, a `deleteRow`
//! on the first tombstoned the *last*, and a peer's concurrent typing there went with
//! it. A column added or deleted changes every row node, so the rows fall in the
//! middle and pair by index; a merge changes the master cell, so the columns it spans
//! fall in the middle and pair by index too. A row also matches a row that shares one
//! of its cells: deleting a row a rowspan starts in moves that cell one row down,
//! which rebuilds the row below, and that row is still the same row. In the column
//! check, a row whose cell there changed abstains rather than vetoes, for the same
//! reason with a colspan.
//!
//! Identity is used only where the before and after are **related** — they share a
//! row or a cell. A load while collaborating (`load_doc`/`load_html`) and the re-base
//! of a stalled outbound on the CRDT's read-back hand the projection two documents that
//! share nothing; there the match falls back to values — the rows' and columns'
//! **slots** with spans left out (the anchored cell's type, attrs and content, or
//! "covered") — and the model is still passed down, since a level below may be related.
//!
//! Then every anchor of the new grid is written at its key: unchanged cells are left
//! alone, changed ones reconciled in place (their blocks diffed like any child list,
//! by identity too, so a peer's typing in another paragraph of the cell merges), new
//! ones inserted, and cells that are no longer anchors (merged away) deleted.
//!
//! ## One cell edited ([`one_changed_cell`], #1241)
//!
//! For an edit that changes one cell and nothing else of the grid — a keystroke — all
//! of the above pairs every row and column with itself, leaves every other cell alone
//! and reconciles that cell's blocks. `CollabDoc::project_cell_edit` makes that one call
//! directly, on the cell map [`locate_cell`] finds through an index kept between
//! keystrokes, so the keystroke reads and writes the cell and not the table. It declines
//! wherever the whole-table reconcile would write more than the cell (a filler, a cell
//! left clipped by concurrent merges), and the table is reconciled whole.
//!
//! The same index lets an integrate read a peer's change of a cell's blocks back from
//! that cell alone (`CollabDoc::read_changed`, by the cell's key in the CRDT:
//! [`changed_cells`], [`places_of`]), and is carried through every transaction known to
//! leave the table's grid alone — a cell write, a change of other blocks, local or a
//! peer's — so neither side reads the table again until its grid may have changed
//! ([`carry_cell_indexes`]).
//!
//! ## What concurrency can still lose
//!
//! Convergence holds for every interleaving; these are the edits that lose to another:
//!
//! * Typing in a row or column a peer deletes, or in a cell a peer merges away.
//! * Two peers changing the same **filler** at once: both write a cell at one key, and
//!   one of the two cells wins whole (a yrs map key is last-writer-wins).
//! * Two overlapping merges: the content the later one moved is in a cell the earlier
//!   one deleted.
//! * Deleting the row or column a merged cell is anchored in: the editor moves the cell
//!   to the next row or column, which the projection writes as a new cell there, so a
//!   peer's concurrent typing in it lands in the old one.

use yrs::MapRef;

use rinch_editor_core::{Attrs, Node};

use crate::error::{CollabError, Result};
use crate::projection::{BlockData, NodeData};

mod cell_edit;
mod oversized;
mod read;
mod write;

pub(crate) use self::cell_edit::*;
pub(crate) use self::oversized::*;
pub(crate) use self::read::*;
pub(crate) use self::write::*;

/// The table node type, and its row type.
pub(crate) const TABLE: &str = "table";
const ROW: &str = "table_row";
/// The cell types a row may hold.
const CELL_TYPES: [&str; 2] = ["table_cell", "table_header_cell"];
/// The type of a filler cell, and of the paragraph in it.
const FILLER_CELL: &str = "table_cell";
const FILLER_BLOCK: &str = "paragraph";

pub(crate) const COLS: &str = "cols";
pub(crate) const ROWS: &str = "rows";
pub(crate) const CELLS: &str = "cells";
pub(crate) const ID: &str = "id";
const DELETED: &str = "deleted";
const COL_END: &str = "col_end";
const ROW_END: &str = "row_end";
const COLSPAN: &str = "colspan";
const ROWSPAN: &str = "rowspan";

/// A projectable table: its attrs, its grid width, and its rows of cells in model order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TableData {
    pub attrs: Attrs,
    /// The number of grid columns (the width every row's slots add up to).
    pub width: usize,
    pub rows: Vec<RowData>,
}

/// One table row: its attrs and the cells anchored in it, left to right.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RowData {
    pub attrs: Attrs,
    pub cells: Vec<CellData>,
}

/// One cell: its type, its attrs (colspan/rowspan included, as the model holds them)
/// and its blocks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CellData {
    pub type_name: String,
    pub attrs: Attrs,
    pub children: Vec<NodeData>,
}

/// A cell's place in the grid: the column of its anchor and its extent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Placed {
    col: usize,
    cs: usize,
    rs: usize,
}

/// Where every cell of a table sits: per row, per cell in model order.
struct Layout {
    width: usize,
    height: usize,
    cells: Vec<Vec<Placed>>,
}

fn span(attrs: &Attrs, key: &str) -> usize {
    usize::try_from(attrs.get_int(key).unwrap_or(1).max(1)).unwrap_or(usize::MAX)
}

/// How many rows plus columns a table may have for `cells` cells, on both sides
/// (#1248): `max(2 × cells, LINE_FLOOR)`. A rectangle of 1×1 cells has `w + h ≤
/// cells + 1`, so only spans can pass it; a line costs a CRDT map on the wire.
fn line_budget(cells: usize) -> usize {
    cells.saturating_mul(2).max(LINE_FLOOR)
}

/// The floor of [`line_budget`].
/// 2^16 lines is about 1.3 MB of row and column maps on the wire: it admits a cell
/// spanning thousands of columns that an app's own transaction made (a host holding
/// `colspan = 5000` must reach its guests whole, `colspan_cap_collab_guest`, #1214),
/// and refuses one of `colspan = 3_000_000`.
pub(crate) const LINE_FLOOR: usize = 1 << 16;

/// The attr that marks a [`placeholder`] in the model, holding the id of the CRDT
/// table it stands for ([`OversizedTable::id`]), so two placeholders are never equal
/// and the model's one can be found by it. No HTML, markdown or table command
/// produces it; the projection refuses to write a table carrying it.
pub(crate) const PLACEHOLDER_ATTR: &str = "rinch-collab-unreadable-table";

/// A table in the shared document too large to read (rule 5): the model holds a
/// `placeholder` for it, and while any exists, a session refuses every local change
/// (see `CollabSession::record_local`). The cure is deleting it by its `id`
/// (`CollabSession::delete_oversized_table`), or a peer shrinking or deleting it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OversizedTable {
    /// The table's identity in the CRDT (its yrs item id, `"{client}:{clock}"`), the
    /// same on every replica; also the value of `PLACEHOLDER_ATTR` on its placeholder.
    pub id: String,
    /// What made it too large, for a message.
    pub detail: String,
}

/// The id [`OversizedTable::id`] names a CRDT node map by.
pub(crate) fn map_id(map: &MapRef) -> String {
    match AsRef::<yrs::branch::Branch>::as_ref(map).id() {
        yrs::branch::BranchID::Nested(id) => format!("{}:{}", id.client.get(), id.clock),
        yrs::branch::BranchID::Root(name) => name.to_string(),
    }
}

/// Whether `node` is a [`placeholder`].
pub(crate) fn is_placeholder(node: &Node) -> bool {
    node.type_name() == TABLE && node.attrs().get(PLACEHOLDER_ATTR).is_some()
}

/// How many filler cells a read may make for a table whose CRDT stores fewer cells
/// than that (see [`read_table`]): 2^16, about 36 MB of read and model at their cost
/// today, and a 256 × 256 table's worth of concurrently added rows and columns.
pub(crate) const FILLER_FLOOR: usize = 1 << 16;

/// A remote table too large to read (rule 5): the `Unsupported` error every strict read
/// of it fails with. The model's own read sees a [`placeholder`] instead.
fn over_budget(detail: String) -> CollabError {
    CollabError::unsupported(format!(
        "a table of {detail} is past the read's budget and is not built \
         (a filler cell costs no bytes on the wire, so the read bounds them)"
    ))
}

fn not_a_tiling(detail: &str) -> CollabError {
    CollabError::unsupported(format!(
        "a table whose cells do not tile a rectangle ({detail}) cannot be projected; \
         the editor's table commands never make one, a pasted ragged table can"
    ))
}

/// Lay out a table's cells on its grid, as `TableMap` does, and check they **tile** it
/// exactly: every slot covered by one cell, no span past an edge. The projection only
/// carries tables of that shape (see the module docs).
fn layout(t: &TableData) -> Result<Layout> {
    let (width, height) = (t.width, t.rows.len());
    if width == 0 || height == 0 {
        return Err(not_a_tiling("no columns or no rows"));
    }
    let mut taken = vec![false; width * height];
    let mut cells = Vec::with_capacity(height);
    for (r, row) in t.rows.iter().enumerate() {
        let mut col = 0usize;
        let mut placed = Vec::with_capacity(row.cells.len());
        for cell in &row.cells {
            while col < width && taken[r * width + col] {
                col += 1;
            }
            let (cs, rs) = (span(&cell.attrs, COLSPAN), span(&cell.attrs, ROWSPAN));
            if col >= width || cs > width - col || rs > height - r {
                return Err(not_a_tiling("a cell runs past the table's edge"));
            }
            for rr in r..r + rs {
                for c in col..col + cs {
                    let slot = &mut taken[rr * width + c];
                    if *slot {
                        return Err(not_a_tiling("two cells overlap"));
                    }
                    *slot = true;
                }
            }
            placed.push(Placed { col, cs, rs });
            col += cs;
        }
        cells.push(placed);
    }
    if taken.iter().any(|t| !t) {
        return Err(not_a_tiling("a row leaves a slot with no cell"));
    }
    Ok(Layout {
        width,
        height,
        cells,
    })
}

/// A copy of `attrs` without the span keys.
fn without_spans(attrs: &Attrs) -> Attrs {
    attrs.without(COLSPAN).without(ROWSPAN)
}

/// The empty paragraph a filler cell holds, and that an emptied cell reads as.
fn empty_block() -> NodeData {
    NodeData::Block(BlockData {
        atom_idents: Vec::new(),
        id: None,
        type_name: FILLER_BLOCK.into(),
        attrs: Attrs::new(),
        text: String::new(),
        marks: Vec::new(),
    })
}

/// The filler cell for an uncovered slot.
fn filler() -> CellData {
    CellData {
        type_name: FILLER_CELL.into(),
        attrs: Attrs::new(),
        children: vec![empty_block()],
    }
}
