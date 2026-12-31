//! One cell edited, the keystroke's path (#1241), and the per-document cell index.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use yrs::{MapRef, ReadTxn};

use rinch_editor_core::Node;

use crate::projection::{identity_runs, node_attrs};

use super::*;

// --- one cell edited: the keystroke's path (#1241) ------------------------------------

/// The one cell an edit of a table changed, when it changed nothing else: the table's
/// attrs, every row but one and every cell of that row but one are the same `Rc`s
/// before and after, and that cell keeps its type and attrs (its spans included) and
/// holds a block. The grid is then the same before and after, so the cell is the same
/// cell of the CRDT, and the edit is a change of its blocks alone.
pub(crate) struct CellEdit<'a> {
    /// The row and the cell's index in it, in model order.
    pub row: usize,
    pub cell: usize,
    /// The cell before and after the edit.
    pub before: &'a Node,
    pub after: &'a Node,
}

/// The [`CellEdit`] that takes the table `b` to `a`, if the edit is one. Compares
/// `Rc`s down one row and across one row, never a cell's content.
pub(crate) fn one_changed_cell<'a>(b: &'a Node, a: &'a Node) -> Option<CellEdit<'a>> {
    if b.type_name() != TABLE
        || a.type_name() != TABLE
        || is_placeholder(b)
        || is_placeholder(a)
        || b.child_count() != a.child_count()
        || b.attrs() != a.attrs()
    {
        return None;
    }
    // Exactly one changed row, exactly one changed cell in it.
    let one = |b: &Node, a: &Node| {
        let (prefix, suffix) = identity_runs(b, a);
        (prefix + suffix + 1 == b.child_count()).then_some(prefix)
    };
    let row = one(b, a)?;
    let (rb, ra) = (b.child(row), a.child(row));
    if rb.type_name() != ra.type_name()
        || rb.attrs() != ra.attrs()
        || rb.child_count() != ra.child_count()
    {
        return None;
    }
    let cell = one(rb, ra)?;
    let (before, after) = (rb.child(cell), ra.child(cell));
    if before.type_name() != after.type_name()
        || before.attrs() != after.attrs()
        || after.child_count() == 0
    {
        return None;
    }
    Some(CellEdit {
        row,
        cell,
        before,
        after,
    })
}

/// Where the cells of one table are in the CRDT: what [`locate_cell`] keeps between
/// keystrokes so that the next one in the table finds its cell without reading the
/// table, and what an integrate keeps so that a peer's keystroke in a cell is read
/// back from that cell alone (#1241).
struct CellIndex {
    /// The document's [`CollabDoc::epoch`](crate::projection::CollabDoc::epoch) when the index was last true.
    epoch: u64,
    /// The model table the index describes ([`Node::same_ref`]). A `Node` is `!Send`,
    /// so the index lives in a thread-local rather than on the `Send` `CollabDoc`.
    table: Node,
    /// The table's node map.
    map: MapRef,
    /// Per row, per cell in model order, its cell map (`None` for a filler).
    cells: Grid,
    /// The other way round: the place of each cell the read shows, by where it is
    /// keyed in the CRDT — the index of its anchor row's line in the `rows` array and
    /// its anchor column's id — which is how yrs names a change inside it.
    places: HashMap<(u32, String), (usize, usize)>,
}

/// The cells of a table read that an index holds: per row, per cell in model order,
/// its cell map (`None` for a filler), and the place of each shown cell by its key in
/// the CRDT (see [`CellIndex::places`]).
pub(crate) struct IndexedCells {
    cells: Grid,
    places: HashMap<(u32, String), (usize, usize)>,
}

impl CellIndex {
    fn new(epoch: u64, table: Node, map: MapRef, cells: IndexedCells) -> CellIndex {
        CellIndex {
            epoch,
            table,
            map,
            cells: cells.cells,
            places: cells.places,
        }
    }
}

/// The cell map of every cell of a table, per row, in model order (`None` for a filler).
pub(crate) type Grid = Rc<Vec<Vec<Option<MapRef>>>>;

/// An epoch, and the grids of the tables read at it.
type KnownGrids = (u64, Vec<(MapRef, Grid)>);

/// How many tables' indexes one document keeps: the tables its last keystrokes (and
/// its peers') were in. The oldest goes first.
const CELL_INDEXES: usize = 8;

thread_local! {
    /// The [`CellIndex`]es of each document (`CollabDoc::uid`), newest last, at most
    /// [`CELL_INDEXES`]. A `CollabDoc` used from another thread finds
    /// nothing here and builds its own there; one dropped on another thread than the
    /// one it indexed on leaves its entry on that one (`forget_cell_index` runs where
    /// the drop does), never used again (its uid is unique) and holding its tables
    /// until that thread ends — as the atom cache does (`crate::atom_cache`).
    static CELL_INDEX: RefCell<HashMap<u64, Vec<CellIndex>>> = RefCell::new(HashMap::new());
    /// The grids of each document that [`grid`] read, and the epoch they are true at.
    static GRIDS: RefCell<HashMap<u64, KnownGrids>> = RefCell::new(HashMap::new());
    /// How many times [`locate_cell`] read a whole table to build an index, and how
    /// many cell edits it located; see [`crate::testing::table_cell_edits`].
    static CELL_INDEX_COUNTS: std::cell::Cell<(u64, u64)> = const { std::cell::Cell::new((0, 0)) };
    /// Whether the cell path is taken at all ([`crate::testing::set_table_cell_path`]).
    static CELL_PATH: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

/// Whether [`one_changed_cell`]'s path is on (always, but in a test comparing it with
/// the whole-table reconcile).
pub(crate) fn cell_path_enabled() -> bool {
    CELL_PATH.with(|c| c.get())
}

/// Turn [`one_changed_cell`]'s path off (`false`) or back on, on this thread.
#[cfg_attr(not(feature = "test-util"), allow(dead_code))]
pub(crate) fn set_cell_path(on: bool) {
    CELL_PATH.with(|c| c.set(on));
}

/// The counts behind `crate::testing::table_cell_edits`: index builds, cells located.
#[cfg_attr(not(feature = "test-util"), allow(dead_code))]
pub(crate) fn cell_index_counts() -> (u64, u64) {
    CELL_INDEX_COUNTS.with(|c| c.get())
}

/// Forget document `uid`'s indexes (it is dropped).
pub(crate) fn forget_cell_index(uid: u64) {
    let _ = CELL_INDEX.try_with(|c| c.borrow_mut().remove(&uid));
    let _ = GRIDS.try_with(|c| c.borrow_mut().remove(&uid));
}

/// The cells of the table node map `node` of document `uid`, if they are known at `epoch`.
/// As for an index, the epoch is compared first: a map known at another may be gone.
fn known_grid(uid: u64, epoch: u64, node: &MapRef) -> Option<Grid> {
    let indexed = CELL_INDEX.try_with(|c| {
        let c = c.borrow();
        let mut list = c.get(&uid)?.iter();
        let index = list.find(|x| x.epoch == epoch && same_map(&x.map, node))?;
        Some(index.cells.clone())
    });
    let read = || {
        GRIDS.try_with(|c| {
            let c = c.borrow();
            let (_, grids) = c.get(&uid).filter(|(at, _)| *at == epoch)?;
            let (_, cells) = grids.iter().find(|(map, _)| same_map(map, node))?;
            Some(cells.clone())
        })
    };
    indexed.ok().flatten().or_else(|| read().ok().flatten())
}

fn keep_grid(uid: u64, epoch: u64, node: &MapRef, cells: Grid) {
    let _ = GRIDS.try_with(|c| {
        let mut c = c.borrow_mut();
        let (at, grids) = c.entry(uid).or_insert((epoch, Vec::new()));
        if *at != epoch || grids.len() >= CELL_INDEXES {
            grids.clear();
            *at = epoch;
        }
        grids.push((node.clone(), cells));
    });
}

/// [`cell_maps`] of the table node map `node` of document `uid`, read once per `epoch`, and
/// not at all while an index of the table is true. One update asks for it several times: both
/// ends of a selection in the table before it and after it, and what it did to their cell.
pub(crate) fn grid<T: ReadTxn>(txn: &T, uid: u64, epoch: u64, node: &MapRef) -> Result<Grid> {
    if let Some(cells) = known_grid(uid, epoch, node) {
        return Ok(cells);
    }
    let cells: Grid = Rc::new(cell_maps(txn, node)?);
    keep_grid(uid, epoch, node, cells.clone());
    Ok(cells)
}

/// The update that took the document from epoch `from` to `to` changed nothing of the table
/// node map `node` but its cells' blocks: its cells are the ones known before. (Its index
/// follows once the model has the table, [`carry_cell_indexes`].)
pub(crate) fn carry_grid(uid: u64, from: u64, to: u64, node: &MapRef) {
    if let Some(cells) = known_grid(uid, from, node) {
        keep_grid(uid, to, node, cells);
    }
}

/// The table node map `node` was read whole at `epoch`, with `cells`: they are what [`grid`]
/// answers until the table is indexed with them ([`install_cell_index`]).
pub(crate) fn note_grid(uid: u64, epoch: u64, node: &MapRef, cells: &IndexedCells) {
    keep_grid(uid, epoch, node, cells.cells.clone());
}

/// Keep `index` for document `uid`, in place of any index of the same table map. An
/// index true at another epoch is dropped unread: a map it holds may be gone (a later
/// transaction deleted it and yrs collected it), so nothing of it may be touched.
fn keep_index(uid: u64, index: CellIndex) {
    let _ = CELL_INDEX.try_with(|c| {
        let mut c = c.borrow_mut();
        let list = c.entry(uid).or_default();
        list.retain(|x| x.epoch == index.epoch && !same_map(&x.map, &index.map));
        if list.len() >= CELL_INDEXES {
            list.remove(0);
        }
        list.push(index);
    });
}

/// The CRDT cell map of [`CellEdit`] `e` in the table node map `node`, whose model
/// before the edit is `table`: `None` when the cell is a filler (it has no map yet) or
/// the CRDT's table does not read as `table`, both of which the whole-table reconcile
/// handles.
///
/// An index of document `uid` answers when it was made at `epoch` (no transaction
/// has changed the CRDT since, or every one since is known to have left the table's
/// grid alone: [`rekey_cell_index`], [`carry_cell_indexes`]) for this very model table
/// and node map. Otherwise the table is read once ([`read_table`]) and checked against
/// the model's read of `table` before it is indexed: the cell found is then the cell
/// the whole-table reconcile would write, which pairs the cells of a grid that did not
/// change by their place. The epoch is compared **first**: a map an index holds may
/// have been deleted by a later transaction, and only an unchanged epoch says none was.
pub(crate) fn locate_cell<T: ReadTxn>(
    txn: &T,
    uid: u64,
    epoch: u64,
    node: &MapRef,
    table: &Node,
    e: &CellEdit<'_>,
) -> Option<MapRef> {
    let cached = CELL_INDEX
        .try_with(|c| {
            c.borrow()
                .get(&uid)?
                .iter()
                .find(|x| x.epoch == epoch && x.table.same_ref(table) && same_map(&x.map, node))
                .map(|x| x.cells.get(e.row)?.get(e.cell)?.clone())
        })
        .ok()
        .flatten();
    let found = match cached {
        Some(found) => found,
        None => {
            CELL_INDEX_COUNTS.with(|c| c.set((c.get().0 + 1, c.get().1)));
            let cells = index_table(txn, uid, epoch, node, table)?;
            cells.get(e.row)?.get(e.cell)?.clone()
        }
    };
    CELL_INDEX_COUNTS.with(|c| c.set((c.get().0, c.get().1 + 1)));
    found
}

/// Read the table node map `node` and index it as `table`, if that is how it reads.
fn index_table<T: ReadTxn>(
    txn: &T,
    uid: u64,
    epoch: u64,
    node: &MapRef,
    table: &Node,
) -> Option<Grid> {
    let read = read_table(txn, node).ok()?;
    if read.data != read_model_table(table).ok()? {
        return None;
    }
    let index = CellIndex::new(
        epoch,
        table.clone(),
        node.clone(),
        indexable_cells(txn, read)?,
    );
    let cells = index.cells.clone();
    keep_index(uid, index);
    Some(cells)
}

/// Have an index of the table node map `node` of the top level, which the model has as
/// `table`, for as long as no update changes its grid: a selection in it is looked for at
/// every update.
pub(crate) fn have_cell_index<T: ReadTxn>(
    txn: &T,
    uid: u64,
    epoch: u64,
    node: &MapRef,
    table: &Node,
) {
    if known_grid(uid, epoch, node).is_none() {
        index_table(txn, uid, epoch, node, table);
    }
}

/// The cells of a table `read` an index holds, when the table may be indexed: when
/// every cell is stored as it reads ([`stored_as_read`]).
pub(crate) fn indexable_cells<T: ReadTxn>(txn: &T, read: TableRead) -> Option<IndexedCells> {
    if !stored_as_read(txn, &read) {
        return None;
    }
    let mut places = HashMap::new();
    for (i, row) in read.cells.iter().enumerate() {
        for (k, cell) in row.iter().enumerate() {
            if cell.map.is_some() {
                places.insert((read.rows[i].raw, read.cols[cell.col].id.clone()), (i, k));
            }
        }
    }
    Some(IndexedCells {
        cells: Rc::new(
            (read.cells.into_iter())
                .map(|row| row.into_iter().map(|c| c.map).collect())
                .collect(),
        ),
        places,
    })
}

/// The place (row, and cell in it, in model order) and the cell map of each cell
/// anchored at the `keys` (see [`changed_cells`]) of the table node map `node`, by
/// document `uid`'s index of it, when that index is true at `epoch` for the model
/// table `table`: what lets an integrate read a peer's change of a cell back from
/// that cell alone. `None` when there is no such index, or when a key is no cell it
/// shows (a cell a span hides, a cell keyed in a deleted column).
pub(crate) fn places_of(
    uid: u64,
    epoch: u64,
    node: &MapRef,
    table: &Node,
    keys: &[(u32, String)],
) -> Option<Vec<((usize, usize), MapRef)>> {
    CELL_INDEX
        .try_with(|c| {
            let c = c.borrow();
            let x = c
                .get(&uid)?
                .iter()
                .find(|x| x.epoch == epoch && x.table.same_ref(table) && same_map(&x.map, node))?;
            keys.iter()
                .map(|key| {
                    let &(r, k) = x.places.get(key)?;
                    Some(((r, k), x.cells.get(r)?.get(k)?.clone()?))
                })
                .collect()
        })
        .ok()
        .flatten()
}

/// Index the table node map `map`, read with `cells`, as the model table `table` at
/// `epoch`: an integrate that read the whole table back keeps what it read.
pub(crate) fn install_cell_index(
    uid: u64,
    epoch: u64,
    table: Node,
    map: MapRef,
    cells: IndexedCells,
) {
    keep_index(uid, CellIndex::new(epoch, table, map, cells));
}

/// After a transaction that changed the CRDT from `from` to `to` (epochs): carry each
/// of document `uid`'s indexes true at `from` over to `to` as `carry` says for its
/// table map — the model table it now describes (the same one, or the table after a
/// change of its cells' blocks alone, whose grid and cell maps are unchanged), or
/// `None` when the transaction may have changed its grid, which drops it. An index
/// true at another epoch is dropped unread (see [`keep_index`]); `carry` is called
/// only for ones true at `from`, whose maps the transaction did not collect as long
/// as it deleted no top-level block.
pub(crate) fn carry_cell_indexes(
    uid: u64,
    from: u64,
    to: u64,
    mut carry: impl FnMut(&MapRef, &Node) -> Option<Node>,
) {
    if from == to {
        return;
    }
    let _ = CELL_INDEX.try_with(|c| {
        if let Some(list) = c.borrow_mut().get_mut(&uid) {
            list.retain_mut(|x| {
                if x.epoch != from {
                    return false;
                }
                match carry(&x.map, &x.table) {
                    Some(table) => {
                        x.table = table;
                        x.epoch = to;
                        true
                    }
                    None => false,
                }
            });
        }
    });
}

/// Whether every cell the read placed stores the extent it was read with: its attrs as
/// read (the read writes a clipped extent into the span attrs, rule 1) and the
/// `col_end`/`row_end` of that extent. A cell two concurrent merges left clipped
/// stores more than it reads as, and the whole-table reconcile writes the clip into
/// the CRDT on the table's next edit, whatever that edit is ([`reconcile_table`]'s
/// `unchanged`). Such a table is left to it: the cell path writes the edited cell
/// alone, so it is taken only where that is all the whole-table reconcile writes too.
fn stored_as_read<T: ReadTxn>(txn: &T, read: &TableRead) -> bool {
    let col_ids: Vec<String> = read.cols.iter().map(|c| c.id.clone()).collect();
    let row_ids: Vec<String> = read.rows.iter().map(|r| r.id.clone()).collect();
    read.cells.iter().enumerate().all(|(i, row)| {
        row.iter().zip(&read.data.rows[i].cells).all(|(c, data)| {
            let Some(map) = &c.map else {
                return true;
            };
            let placed = Placed {
                col: c.col,
                cs: c.cs,
                rs: c.rs,
            };
            node_attrs(txn, map) == data.attrs
                && stored_ends(txn, map) == ends_of(placed, i, &col_ids, &row_ids)
        })
    })
}

/// After [`locate_cell`]'s cell was written, in the transaction that took the document
/// from epoch `before` to `epoch`: the index describes the table after the edit (its
/// grid and cells' maps are the ones it had), and every other index true before it
/// still is (the write changed one cell's blocks and nothing else).
pub(crate) fn rekey_cell_index(uid: u64, from: &Node, to: &Node, before: u64, epoch: u64) {
    carry_cell_indexes(uid, before, epoch, |_, table| {
        Some(if table.same_ref(from) {
            to.clone()
        } else {
            table.clone()
        })
    });
}

/// Whether two maps are one (the same yrs branch).
pub(crate) fn same_map(a: &MapRef, b: &MapRef) -> bool {
    AsRef::<yrs::branch::Branch>::as_ref(a).id() == AsRef::<yrs::branch::Branch>::as_ref(b).id()
}
