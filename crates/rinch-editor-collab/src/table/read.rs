//! Reading a table: from the model, and from the CRDT (total and always rectangular).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use yrs::{Any, Array, ArrayRef, Map, MapRef, Out, ReadTxn};

use rinch_editor_core::{AttrValue, Attrs, Node};

use rinch_editor_core::tables::GRID_SLOT_FLOOR;

use crate::error::{CollabError, Result};
use crate::projection::{
    CONTENT, NodeData, node_attrs, node_content, node_type, read_children, read_node,
};

use super::*;

// --- model → TableData ---------------------------------------------------------

/// Read a model `table` node into [`TableData`], validating that it is one the
/// projection carries: rows of `table_row`, cells of the two cell types, every cell
/// holding projectable blocks, and the cells tiling the grid exactly.
pub(crate) fn read_model_table(node: &Node) -> Result<TableData> {
    // A placeholder stands for a table this replica could not read (rule 5): writing
    // it would put one empty cell where the real table is. Only its deletion is a
    // change the projection can make, and a deletion never reads the node.
    if is_placeholder(node) {
        return Err(CollabError::unsupported(
            "a table too large to read from the shared document cannot be written \
             while collaborating",
        ));
    }
    // The grid a hostile paste can declare is bounded the way `TableMap`'s is: in
    // lines (#1248 — the projection writes one per row and column, so a single
    // `colspan = 3_000_000` cell would write three million) and in slots.
    let height = node.child_count();
    let width = rinch_editor_core::tables::column_count(node);
    let cells: usize = (0..height).map(|r| node.child(r).child_count()).sum();
    if width.saturating_add(height) > line_budget(cells) {
        return Err(not_a_tiling(
            "its spans declare more rows and columns than it has cells for",
        ));
    }
    if (width as u128) * (height as u128)
        > rinch_editor_core::tables::grid_slot_budget(node) as u128
    {
        return Err(not_a_tiling(
            "its spans declare more slots than it has cells for",
        ));
    }
    let mut rows = Vec::with_capacity(height);
    for i in 0..height {
        let row = node.child(i);
        if row.type_name() != ROW {
            return Err(CollabError::unsupported(format!(
                "a table holding a `{}` where a `{ROW}` belongs",
                row.type_name()
            )));
        }
        let mut cells = Vec::with_capacity(row.child_count());
        for k in 0..row.child_count() {
            let cell = row.child(k);
            if !CELL_TYPES.contains(&cell.type_name()) {
                return Err(CollabError::unsupported(format!(
                    "a table row holding a `{}`, which is not a table cell",
                    cell.type_name()
                )));
            }
            if cell.child_count() == 0 {
                return Err(CollabError::schema(format!(
                    "a `{}` with no blocks; a cell holds at least one",
                    cell.type_name()
                )));
            }
            let mut children = Vec::with_capacity(cell.child_count());
            for b in 0..cell.child_count() {
                children.push(read_node(cell.child(b))?);
            }
            cells.push(CellData {
                type_name: cell.type_name().to_string(),
                attrs: cell.attrs().clone(),
                children,
            });
        }
        rows.push(RowData {
            attrs: row.attrs().clone(),
            cells,
        });
    }
    let data = TableData {
        attrs: node.attrs().clone(),
        width,
        rows,
    };
    layout(&data)?;
    Ok(data)
}

// --- CRDT → TableData ------------------------------------------------------------

/// Whether a node map is a projected table (it carries the `rows` array).
pub(crate) fn is_table_map<T: ReadTxn>(txn: &T, node: &MapRef) -> bool {
    matches!(node.get(txn, ROWS), Some(Out::YArray(_)))
}

/// One row or column of the CRDT table, in its array.
#[derive(Debug, Clone)]
pub(super) struct Line {
    pub(super) raw: u32,
    pub(super) id: String,
    deleted: bool,
    pub(super) map: MapRef,
}

fn read_lines<T: ReadTxn>(txn: &T, list: &ArrayRef, what: &str) -> Result<Vec<Line>> {
    let mut out = Vec::with_capacity(list.len(txn) as usize);
    let mut seen = HashSet::new();
    // One sequential pass: `ArrayRef::get` walks the array from its start, so reading
    // each line by index cost O(lines²) — 70,000 lines took minutes.
    for (raw, line) in list.iter(txn).enumerate() {
        let raw = raw as u32;
        let Out::YMap(map) = line else {
            return Err(CollabError::schema(format!(
                "a table {what} that is not a map"
            )));
        };
        let Some(Out::Any(Any::String(id))) = map.get(txn, ID) else {
            return Err(CollabError::schema(format!("a table {what} with no id")));
        };
        // Ids are minted unique (client id and clock); a repeat could only come from a
        // foreign writer, and the later one is read as deleted so the read stays total.
        let deleted = matches!(map.get(txn, DELETED), Some(Out::Any(Any::Bool(true))))
            || !seen.insert(id.to_string());
        out.push(Line {
            raw,
            id: id.to_string(),
            deleted,
            map,
        });
    }
    Ok(out)
}

/// The live lines in order, and for every line (live or not) the index of the last
/// live line at or before it (`None` when no live line comes that early), keyed by id.
fn resolve_index(lines: &[Line]) -> (Vec<Line>, HashMap<String, Option<usize>>) {
    let mut live = Vec::new();
    let mut at_or_before = HashMap::with_capacity(lines.len());
    for line in lines {
        if !line.deleted {
            live.push(line.clone());
        }
        at_or_before
            .entry(line.id.clone())
            .or_insert(live.len().checked_sub(1));
    }
    (live, at_or_before)
}

/// A cell of the read grid: its place, and the CRDT map behind it (`None` for a
/// filler, which has none).
#[derive(Debug, Clone)]
pub(crate) struct ReadCell {
    pub(super) col: usize,
    pub(super) cs: usize,
    pub(super) rs: usize,
    pub map: Option<MapRef>,
}

/// A table read back from the CRDT: the model's view of it ([`TableData`]) and the
/// ids and maps behind each row, column and cell, which the writes and the sticky-index
/// walk address.
pub(crate) struct TableRead {
    pub data: TableData,
    pub(super) rows: Vec<Line>,
    pub(super) cols: Vec<Line>,
    /// Per live row, its cells in model order.
    pub cells: Vec<Vec<ReadCell>>,
    pub(super) rows_array: ArrayRef,
    pub(super) cols_array: ArrayRef,
}

/// Read a table node map back as the model sees it — see the module docs for the
/// rules that make the grid rectangular whatever concurrent edits left. A table past
/// the read's budget (rule 5) is an `Unsupported` error.
pub(crate) fn read_table<T: ReadTxn>(txn: &T, node: &MapRef) -> Result<TableRead> {
    read_table_or_budget(txn, node)?.map_err(over_budget)
}

thread_local! {
    /// The tables read as a [`placeholder`] so far, while [`placeholder_reads`] is
    /// held (`None` outside it: a table past the read's budget is then an error).
    static PLACEHOLDER_READS: RefCell<Option<Vec<OversizedTable>>> = const { RefCell::new(None) };
}

/// While the returned guard lives, a table past the read's budget reads as a
/// [`placeholder`] (rule 5), and is recorded. Held by the reads that build the model
/// (`CollabDoc::to_doc`, the join gate); every read a write depends on stays strict.
pub(crate) fn placeholder_reads() -> PlaceholderReads {
    PlaceholderReads(PLACEHOLDER_READS.with(|c| c.replace(Some(Vec::new()))))
}

/// The guard [`placeholder_reads`] returns; restores the previous setting on drop.
pub(crate) struct PlaceholderReads(Option<Vec<OversizedTable>>);

impl PlaceholderReads {
    /// End the scope and return the tables it read as placeholders, in read order.
    pub(crate) fn finish(mut self) -> Vec<OversizedTable> {
        let prev = self.0.take();
        PLACEHOLDER_READS
            .with(|c| c.replace(prev))
            .unwrap_or_default()
    }
}

impl Drop for PlaceholderReads {
    fn drop(&mut self) {
        let prev = self.0.take();
        PLACEHOLDER_READS.with(|c| *c.borrow_mut() = prev);
    }
}

/// What the model sees of a table past the read's budget: one empty cell, with the
/// table's own attrs and [`PLACEHOLDER_ATTR`]. A pure function of the CRDT, so every
/// replica reads the same, and marked, so no write path can put it in the CRDT.
pub(super) fn placeholder(attrs: Attrs, id: &str) -> TableData {
    TableData {
        attrs: attrs.with(PLACEHOLDER_ATTR, AttrValue::Str(id.into())),
        width: 1,
        rows: vec![RowData {
            attrs: Attrs::new(),
            cells: vec![filler()],
        }],
    }
}

/// [`read_table`]'s data, or — inside [`placeholder_reads`] — a [`placeholder`] for a
/// table past the read's budget.
pub(crate) fn read_table_data<T: ReadTxn>(txn: &T, node: &MapRef) -> Result<TableData> {
    match read_table_or_budget(txn, node)? {
        Ok(read) => Ok(read.data),
        Err(detail) => PLACEHOLDER_READS.with(|c| match c.borrow_mut().as_mut() {
            Some(read) => {
                let id = map_id(node);
                let data = placeholder(node_attrs(txn, node), &id);
                read.push(OversizedTable { id, detail });
                Ok(data)
            }
            None => Err(over_budget(detail)),
        }),
    }
}

/// [`read_table`], with a table past the read's budget as `Ok(Err(detail))`.
fn read_table_or_budget<T: ReadTxn>(
    txn: &T,
    node: &MapRef,
) -> Result<std::result::Result<TableRead, String>> {
    // The table, its row and its cell are three levels above a cell's blocks
    // (`crate::depth`), whichever route reads the table.
    let _level = crate::depth::Level::enter(3, TABLE)?;
    let (Some(Out::YArray(rows_array)), Some(Out::YArray(cols_array))) =
        (node.get(txn, ROWS), node.get(txn, COLS))
    else {
        return Err(CollabError::schema(
            "a table without its `rows` and `cols` arrays",
        ));
    };
    let attrs = node_attrs(txn, node);
    let (cols, col_index) = resolve_index(&read_lines(txn, &cols_array, "column")?);
    let (rows, row_index) = resolve_index(&read_lines(txn, &rows_array, "row")?);
    let (width, height) = (cols.len(), rows.len());

    // Every live row's cell map, and how many cells the CRDT stores in them: what the
    // budgets below measure against.
    let row_maps: Vec<Option<MapRef>> = rows
        .iter()
        .map(|row| match row.map.get(txn, CELLS) {
            Some(Out::YMap(m)) => Some(m),
            _ => None,
        })
        .collect();
    let stored: usize = row_maps.iter().flatten().map(|m| m.len(txn) as usize).sum();
    // The line budget (#1248) and the slot budget, before anything is allocated: the
    // model's own (`line_budget`, `grid_slot_budget`), so the read never yields a table
    // the model would refuse to project an edit of.
    if width.saturating_add(height) > line_budget(stored) {
        return Ok(Err(format!(
            "{width} columns and {height} rows for {stored} stored cells"
        )));
    }
    let slots = width as u128 * height as u128;
    if slots > stored.saturating_mul(2).max(GRID_SLOT_FLOOR) as u128 {
        return Ok(Err(format!(
            "{width}×{height} slots for {stored} stored cells"
        )));
    }
    let slots = slots as usize;
    let col_pos: HashMap<&str, usize> = cols
        .iter()
        .enumerate()
        .map(|(j, c)| (c.id.as_str(), j))
        .collect();

    let mut cells: Vec<Vec<ReadCell>> = vec![Vec::new(); height];
    let mut row_cells_data: Vec<Vec<(usize, CellData)>> = vec![Vec::new(); height];
    let mut taken = vec![false; slots];
    let mut covered = 0usize;
    for (i, cell_map) in row_maps.iter().enumerate() {
        let Some(cell_map) = cell_map else {
            continue;
        };
        // This row's anchors in a live column, left to right: walking the stored cells
        // rather than every column keeps the read proportional to what the CRDT holds.
        let mut anchors: Vec<(usize, MapRef)> = cell_map
            .iter(txn)
            .filter_map(|(key, value)| match (col_pos.get(key), value) {
                (Some(&j), Out::YMap(cell)) => Some((j, cell)),
                _ => None,
            })
            .collect();
        anchors.sort_by_key(|(j, _)| *j);
        for (j, cell) in anchors {
            if taken[i * width + j] {
                continue;
            }
            let end = |key: &str, index: &HashMap<String, Option<usize>>, from: usize| match cell
                .get(txn, key)
            {
                Some(Out::Any(Any::String(id))) => match index.get(&*id) {
                    Some(Some(e)) => (*e).max(from),
                    _ => from,
                },
                _ => from,
            };
            let (je, ie) = (end(COL_END, &col_index, j), end(ROW_END, &row_index, i));
            // Clip along the row to the slots still free. No clip downwards is needed:
            // cells are placed in row-major order, so a slot below one of these that an
            // earlier cell covers is in a rectangle that also covers the slot above it
            // in this row, where the clip has already stopped.
            let mut jx = j;
            while jx < je && !taken[i * width + jx + 1] {
                jx += 1;
            }
            for r in i..=ie {
                for c in j..=jx {
                    debug_assert!(!taken[r * width + c], "a slot below the row clip is free");
                    taken[r * width + c] = true;
                }
            }
            let (cs, rs) = (jx - j + 1, ie - i + 1);
            covered += cs * rs;
            row_cells_data[i].push((j, read_cell(txn, &cell, cs, rs)?));
            cells[i].push(ReadCell {
                col: j,
                cs,
                rs,
                map: Some(cell),
            });
        }
    }
    // The filler budget: a filler costs no wire bytes (a line costs about 20, and
    // `n` rows and `n` columns make `n²` slots), so it is bounded by what the CRDT
    // stores, with a floor for small tables that honest concurrent row and column
    // adds can fill (each pair of a new row and a new column makes one filler).
    let fillers = slots - covered;
    if fillers > stored.max(FILLER_FLOOR) {
        return Ok(Err(format!(
            "{fillers} filler cells for {stored} stored cells in a {width}×{height} grid"
        )));
    }
    // Fillers for the slots no cell covers.
    for i in 0..height {
        for j in 0..width {
            if !taken[i * width + j] {
                row_cells_data[i].push((j, filler()));
                cells[i].push(ReadCell {
                    col: j,
                    cs: 1,
                    rs: 1,
                    map: None,
                });
            }
        }
        row_cells_data[i].sort_by_key(|(j, _)| *j);
        cells[i].sort_by_key(|c| c.col);
    }
    let data = TableData {
        attrs,
        width,
        rows: rows
            .iter()
            .zip(row_cells_data)
            .map(|(row, cells)| RowData {
                attrs: node_attrs(txn, &row.map),
                cells: cells.into_iter().map(|(_, c)| c).collect(),
            })
            .collect(),
    };
    Ok(Ok(TableRead {
        data,
        rows,
        cols,
        cells,
        rows_array,
        cols_array,
    }))
}

/// The CRDT map behind every cell of a table node, per row and per cell in model
/// order (`None` for a filler, which has none): how the sticky-index walk crosses a
/// table, whose rows and cells are not content arrays.
pub(crate) fn cell_maps<T: ReadTxn>(txn: &T, node: &MapRef) -> Result<Vec<Vec<Option<MapRef>>>> {
    Ok(read_table(txn, node)?
        .cells
        .into_iter()
        .map(|row| row.into_iter().map(|c| c.map).collect())
        .collect())
}

/// One cell map read back, with the extent the read gave it written into its span
/// attrs wherever that differs from what the attrs say.
fn read_cell<T: ReadTxn>(txn: &T, cell: &MapRef, cs: usize, rs: usize) -> Result<CellData> {
    let type_name =
        node_type(txn, cell).ok_or_else(|| CollabError::schema("a cell with no type"))?;
    if !CELL_TYPES.contains(&type_name.as_str()) {
        return Err(CollabError::unsupported(format!(
            "a `{type_name}` keyed as a table cell in the CRDT"
        )));
    }
    let mut attrs = node_attrs(txn, cell);
    for (key, extent) in [(COLSPAN, cs), (ROWSPAN, rs)] {
        if span(&attrs, key) != extent {
            attrs = attrs.with(key, AttrValue::Int(extent as i64));
        }
    }
    Ok(CellData {
        type_name,
        attrs,
        children: read_cell_blocks(txn, cell)?,
    })
}

/// A cell map's blocks as the read gives them: its visible children, or one empty
/// paragraph when it has none (rule 3).
pub(crate) fn read_cell_blocks<T: ReadTxn>(txn: &T, cell: &MapRef) -> Result<Vec<NodeData>> {
    let mut children: Vec<NodeData> = match node_content(txn, cell) {
        Some(content) => read_children(txn, &content)?
            .into_iter()
            .map(|(_, nd)| nd)
            .collect(),
        None => return Err(CollabError::schema("a cell with no `content` array")),
    };
    if children.is_empty() {
        children.push(empty_block());
    }
    Ok(children)
}

/// Where the changes at `paths` (each a path from a table's node map down, as yrs
/// reports it: `rows`, the row's index in the `rows` array, `cells`, the column id,
/// `content`, …) are: inside the blocks of the cells anchored at these `(row index,
/// column id)` keys, distinct, in the order met. `None` when any path changed
/// anything else — the table's attrs, its lines, a row, a row's cell map, a cell's
/// own keys — which may move the grid.
pub(crate) fn changed_cells(paths: &[&[yrs::types::PathSegment]]) -> Option<Vec<(u32, String)>> {
    use yrs::types::PathSegment::{Index, Key};
    let mut cells: Vec<(u32, String)> = Vec::new();
    for path in paths {
        let [
            Key(rows_key),
            Index(r),
            Key(cells_key),
            Key(col),
            Key(content),
            ..,
        ] = path
        else {
            return None;
        };
        if &**rows_key != ROWS || &**cells_key != CELLS || &**content != CONTENT {
            return None;
        }
        if !cells.iter().any(|(rr, c)| rr == r && **c == **col) {
            cells.push((*r, col.to_string()));
        }
    }
    Some(cells)
}

/// The cell map a path from the table node map `node` down leads into (as
/// [`changed_cells`] has it), and the path on from there. `None` when it leads to
/// anything else of the table.
pub(crate) fn cell_on_path<'p, T: ReadTxn>(
    txn: &T,
    node: &MapRef,
    path: &'p [yrs::types::PathSegment],
) -> Option<(MapRef, &'p [yrs::types::PathSegment])> {
    use yrs::types::PathSegment::{Index, Key};
    let [
        Key(rows_key),
        Index(row),
        Key(cells_key),
        Key(col),
        rest @ ..,
    ] = path
    else {
        return None;
    };
    if &**rows_key != ROWS || &**cells_key != CELLS {
        return None;
    }
    let Some(Out::YArray(rows)) = node.get(txn, ROWS) else {
        return None;
    };
    let Some(Out::YMap(row)) = rows.get(txn, *row) else {
        return None;
    };
    let Some(Out::YMap(cells)) = row.get(txn, CELLS) else {
        return None;
    };
    match cells.get(txn, col) {
        Some(Out::YMap(cell)) => Some((cell, rest)),
        _ => None,
    }
}

/// Whether a table node map is void: no live row, or no live column. Read off the
/// tombstones alone.
pub(crate) fn table_map_is_void<T: ReadTxn>(txn: &T, node: &MapRef) -> bool {
    let live = |key: &str| match node.get(txn, key) {
        Some(Out::YArray(list)) => list.iter(txn).any(|line| match line {
            Out::YMap(m) => !matches!(m.get(txn, DELETED), Some(Out::Any(Any::Bool(true)))),
            _ => false,
        }),
        _ => false,
    };
    !(live(ROWS) && live(COLS))
}
