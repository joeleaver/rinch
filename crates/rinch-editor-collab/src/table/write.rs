//! Writing a table: a fresh write, and the reconcile of a local edit by rows and columns.

use std::collections::{BTreeSet, HashMap, HashSet};

use yrs::{
    Any, Array, ArrayPrelim, ArrayRef, Map, MapPrelim, MapRef, Out, ReadTxn, TransactionMut,
};

use rinch_editor_core::{Attrs, Node};

use crate::attr_value::{reconcile_attrs, write_attrs};
use crate::error::{CollabError, Result};
use crate::projection::{
    ATTRS, CONTENT, Model, NodeData, TYPE, common_runs, insert_node, node_attrs, node_content,
    node_type, reconcile_child_list,
};

use super::*;

// --- writes ----------------------------------------------------------------------

/// A row or column id no other peer can mint: this replica's client id and its clock
/// at the moment, which every insert advances (so mint one, then insert, then mint the
/// next).
fn fresh_id(txn: &TransactionMut) -> String {
    let client = txn.doc().client_id();
    format!("{:x}.{}", client.get(), txn.state_vector().get(&client))
}

fn insert_line(
    txn: &mut TransactionMut,
    list: &ArrayRef,
    at: u32,
    row: Option<&Attrs>,
) -> (String, MapRef) {
    let id = fresh_id(txn);
    let map = list.insert(txn, at, MapPrelim::default());
    map.insert(txn, ID, Any::String(id.as_str().into()));
    if let Some(attrs) = row {
        let attrs_obj = map.insert(txn, ATTRS, MapPrelim::default());
        write_attrs(txn, &attrs_obj, attrs);
        map.insert(txn, CELLS, MapPrelim::default());
    }
    (id, map)
}

fn write_cell(
    txn: &mut TransactionMut,
    cells: &MapRef,
    key: &str,
    cell: &CellData,
    ends: (Option<&str>, Option<&str>),
) -> Result<()> {
    let map = cells.insert(txn, key, MapPrelim::default());
    map.insert(txn, TYPE, Any::String(cell.type_name.as_str().into()));
    let attrs_obj = map.insert(txn, ATTRS, MapPrelim::default());
    write_attrs(txn, &attrs_obj, &cell.attrs);
    let content = map.insert(txn, CONTENT, ArrayPrelim::default());
    for (i, child) in cell.children.iter().enumerate() {
        insert_node(txn, &content, i as u32, child)?;
    }
    set_ends(txn, &map, ends);
    Ok(())
}

/// Write a cell's `col_end`/`row_end` where they differ from what it holds.
fn set_ends(
    txn: &mut TransactionMut,
    map: &MapRef,
    (col_end, row_end): (Option<&str>, Option<&str>),
) {
    for (key, want) in [(COL_END, col_end), (ROW_END, row_end)] {
        let have = match map.get(txn, key) {
            Some(Out::Any(Any::String(s))) => Some(s.to_string()),
            _ => None,
        };
        match want {
            Some(id) if have.as_deref() != Some(id) => {
                map.insert(txn, key, Any::String(id.into()));
            }
            None if have.is_some() => {
                map.remove(txn, key);
            }
            _ => {}
        }
    }
}

/// Write a fresh table into its (already-inserted, typed) node map: new ids for every
/// row and column, a cell at every anchor.
pub(crate) fn write_table(txn: &mut TransactionMut, node: &MapRef, t: &TableData) -> Result<()> {
    let grid = layout(t)?;
    let cols_array = node.insert(txn, COLS, ArrayPrelim::default());
    let rows_array = node.insert(txn, ROWS, ArrayPrelim::default());
    let mut col_ids = Vec::with_capacity(grid.width);
    for j in 0..grid.width {
        col_ids.push(insert_line(txn, &cols_array, j as u32, None).0);
    }
    let mut row_ids = Vec::with_capacity(grid.height);
    let mut row_maps = Vec::with_capacity(grid.height);
    for (i, row) in t.rows.iter().enumerate() {
        let (id, map) = insert_line(txn, &rows_array, i as u32, Some(&row.attrs));
        row_ids.push(id);
        row_maps.push(map);
    }
    for (i, row) in t.rows.iter().enumerate() {
        let Some(Out::YMap(cells)) = row_maps[i].get(txn, CELLS) else {
            return Err(CollabError::schema("a fresh row without its cells map"));
        };
        for (cell, p) in row.cells.iter().zip(&grid.cells[i]) {
            let ends = ends_of(*p, i, &col_ids, &row_ids);
            write_cell(
                txn,
                &cells,
                &col_ids[p.col],
                cell,
                (ends.0.as_deref(), ends.1.as_deref()),
            )?;
        }
    }
    Ok(())
}

/// The `col_end`/`row_end` ids a cell placed at `p` in row `i` names: its last column
/// and row, when it spans more than one.
pub(super) fn ends_of(
    p: Placed,
    i: usize,
    col_ids: &[String],
    row_ids: &[String],
) -> (Option<String>, Option<String>) {
    (
        (p.cs > 1).then(|| col_ids[p.col + p.cs - 1].clone()),
        (p.rs > 1).then(|| row_ids[i + p.rs - 1].clone()),
    )
}

/// A slot's signature for matching rows and columns: the anchored cell without its
/// spans, or "covered".
#[derive(PartialEq)]
enum Slot<'a> {
    Anchor(&'a str, Attrs, &'a [NodeData]),
    Covered,
}

fn slots<'a>(t: &'a TableData, grid: &Layout) -> Vec<Vec<Slot<'a>>> {
    let mut out: Vec<Vec<Slot<'a>>> = (0..grid.height)
        .map(|_| (0..grid.width).map(|_| Slot::Covered).collect())
        .collect();
    for (r, row) in t.rows.iter().enumerate() {
        for (cell, p) in row.cells.iter().zip(&grid.cells[r]) {
            out[r][p.col] =
                Slot::Anchor(&cell.type_name, without_spans(&cell.attrs), &cell.children);
        }
    }
    out
}

/// Match a sequence before and after an edit, the way a child list is diffed: a
/// common leading and trailing run under `same`, the changed middle paired by index.
/// Returns, for every `after` index, the `before` index it keeps (`None` for a new
/// one), and the `before` indices no `after` index keeps.
fn match_lines(
    bn: usize,
    an: usize,
    same: impl Fn(usize, usize) -> bool,
) -> (Vec<Option<usize>>, Vec<usize>) {
    let (prefix, suffix) = common_runs(bn, an, same);
    let (bm, am) = (bn - prefix - suffix, an - prefix - suffix);
    let common = bm.min(am);
    let mut keep = Vec::with_capacity(an);
    for a in 0..an {
        keep.push(if a < prefix + common {
            Some(a)
        } else if a < prefix + am {
            None
        } else {
            Some(a + bn - an)
        });
    }
    (keep, (prefix + common..prefix + bm).collect())
}

/// For every slot of a grid, the model cell covering it and the column that cell is
/// anchored in: a column's identity, slot by slot ([`reconcile_table`]).
fn cover<'a>(
    table: &'a Node,
    cells: &[Vec<Placed>],
    width: usize,
) -> Vec<Vec<Option<(&'a Node, usize)>>> {
    let mut out = vec![vec![None; width]; cells.len()];
    for (r, row) in cells.iter().enumerate() {
        for (k, p) in row.iter().enumerate() {
            let cell = table.child(r).child(k);
            for slots in out.iter_mut().skip(r).take(p.rs) {
                for slot in &mut slots[p.col..p.col + p.cs] {
                    *slot = Some((cell, p.col));
                }
            }
        }
    }
    out
}

/// Whether the edit kept any cell of the table: a before and after with nothing in
/// common (a load, a re-base on the CRDT's read-back) carries no identity.
fn shares_a_cell(b: &Node, a: &Node) -> bool {
    (0..a.child_count()).any(|i| {
        let ar = a.child(i);
        (0..ar.child_count()).any(|j| {
            let c = ar.child(j);
            (0..b.child_count()).any(|k| {
                let br = b.child(k);
                br.same_ref(ar) || (0..br.child_count()).any(|l| br.child(l).same_ref(c))
            })
        })
    })
}

/// Whether a model table's rows and cells line up with a grid's placed cells.
fn lines_up(table: &Node, cells: &[Vec<Placed>]) -> bool {
    table.child_count() == cells.len()
        && cells
            .iter()
            .enumerate()
            .all(|(r, row)| table.child(r).child_count() == row.len())
}

/// Bring the CRDT's lines (rows or columns) in step with `keep`: tombstone the dropped
/// ones and insert the new ones right before the next kept line (after any tombstones
/// in between, so a span ending on one of those does not grow over the new line).
/// Returns every after line's id and map.
fn write_lines(
    txn: &mut TransactionMut,
    list: &ArrayRef,
    before: &[Line],
    keep: &[Option<usize>],
    dropped: &[usize],
    row_attrs: Option<&[Attrs]>,
) -> Vec<(String, MapRef)> {
    for &b in dropped {
        before[b].map.insert(txn, DELETED, Any::Bool(true));
    }
    let mut out: Vec<Option<(String, MapRef)>> = keep
        .iter()
        .map(|k| k.map(|b| (before[b].id.clone(), before[b].map.clone())))
        .collect();
    // Insert from the last new line backwards, so the raw index of every kept line
    // still to be used is unchanged by the inserts after it, and new lines that share
    // a place land in order (each goes in before the one inserted just now). The end
    // of the array is measured once, before any insert, for the same reason.
    let end = list.len(txn);
    let mut a = keep.len();
    while a > 0 {
        a -= 1;
        if keep[a].is_some() {
            continue;
        }
        let at = keep[a + 1..]
            .iter()
            .find_map(|k| k.map(|b| before[b].raw))
            .unwrap_or(end);
        out[a] = Some(insert_line(txn, list, at, row_attrs.map(|r| &r[a])));
    }
    out.into_iter()
        .map(|o| o.expect("every line is kept or new"))
        .collect()
}

/// Reconcile a table node map to `target` (see the module docs).
pub(crate) fn reconcile_table(
    txn: &mut TransactionMut,
    node: &MapRef,
    target: &TableData,
    model: Model<'_>,
    per_char: &BTreeSet<String>,
) -> Result<()> {
    let before = read_table(txn, node)?;
    // Equal by value is no change, except that under an editor's proof a picture an
    // edit replaced by an equal fresh copy is a change (`equal_under_proof`; the
    // round-3 review of #1595, F5).
    if before.data == *target
        && model.is_none_or(|(b, a)| crate::projection::equal_under_proof(b, a))
    {
        return Ok(());
    }
    if before.data.attrs != target.attrs {
        reconcile_attrs(txn, node, &before.data.attrs, &target.attrs);
    }
    let grid = layout(target)?;
    let before_grid = Layout {
        width: before.data.width,
        height: before.data.rows.len(),
        cells: before
            .cells
            .iter()
            .map(|row| {
                row.iter()
                    .map(|c| Placed {
                        col: c.col,
                        cs: c.cs,
                        rs: c.rs,
                    })
                    .collect()
            })
            .collect(),
    };
    // Rows and columns are matched by model identity when the model's before and
    // after line up with the two grids (they always do: the model is the projection),
    // and by their slots' values otherwise (see the module docs).
    let model = model.filter(|(b, a)| lines_up(b, &before_grid.cells) && lines_up(a, &grid.cells));
    let identity = model.filter(|(b, a)| shares_a_cell(b, a));
    let (bn, an) = (before_grid.height, grid.height);
    let ((row_keep, row_drop), (col_keep, col_drop)) = match identity {
        Some((old, new)) => {
            // A row is kept when the edit kept its `Rc`.
            let rows = match_lines(bn, an, |b, a| {
                let (x, y) = (old.child(b), new.child(a));
                x.same_ref(y)
                    || (0..x.child_count())
                        .any(|i| (0..y.child_count()).any(|j| x.child(i).same_ref(y.child(j))))
            });
            // A column is kept when, in every row kept on both sides, the same model
            // cell covers it at the same offset from its anchor. (Every row of the
            // shorter side is paired, so some row always vouches. The offset is what
            // "the same column" means; no case is known where it decides a match the
            // cell alone would not — a kept cell keeps its span, so runs walked from
            // one end meet it at one offset — and dropping it fails no test.)
            let (bc, ac) = (
                cover(old, &before_grid.cells, before_grid.width),
                cover(new, &grid.cells, grid.width),
            );
            let kept: Vec<(usize, usize)> = rows
                .0
                .iter()
                .enumerate()
                .filter_map(|(i, k)| k.map(|k| (k, i)))
                .collect();
            let cols = match_lines(before_grid.width, grid.width, |b, a| {
                let mut yes = false;
                for &(k, i) in &kept {
                    // A row whose cell here changed abstains: it cannot say.
                    if let (Some((x, xc)), Some((y, yc))) = (bc[k][b], ac[i][a])
                        && x.same_ref(y)
                    {
                        if b - xc != a - yc {
                            return false;
                        }
                        yes = true;
                    }
                }
                yes
            });
            (rows, cols)
        }
        None => {
            let (b_slots, a_slots) = (slots(&before.data, &before_grid), slots(target, &grid));
            let rows = match_lines(bn, an, |b, a| b_slots[b] == a_slots[a]);
            let cols = match_lines(before_grid.width, grid.width, |b, a| {
                b_slots
                    .iter()
                    .map(|row| &row[b])
                    .eq(a_slots.iter().map(|row| &row[a]))
            });
            (rows, cols)
        }
    };

    let row_attrs: Vec<Attrs> = target.rows.iter().map(|r| r.attrs.clone()).collect();
    let cols = write_lines(
        txn,
        &before.cols_array,
        &before.cols,
        &col_keep,
        &col_drop,
        None,
    );
    let rows = write_lines(
        txn,
        &before.rows_array,
        &before.rows,
        &row_keep,
        &row_drop,
        Some(&row_attrs),
    );
    let col_ids: Vec<String> = cols.iter().map(|(id, _)| id.clone()).collect();
    let row_ids: Vec<String> = rows.iter().map(|(id, _)| id.clone()).collect();

    // The before anchors, by (row id, column id): what each one was, so an unchanged
    // cell is left alone and one that is no longer an anchor is deleted.
    let mut was: HashMap<(String, String), (&CellData, &ReadCell, Option<&Node>)> = HashMap::new();
    for (b, row) in before.cells.iter().enumerate() {
        for (k, cell) in row.iter().enumerate() {
            was.insert(
                (before.rows[b].id.clone(), before.cols[cell.col].id.clone()),
                (
                    &before.data.rows[b].cells[k],
                    cell,
                    model.map(|(old, _)| old.child(b).child(k)),
                ),
            );
        }
    }
    let mut anchors = HashSet::new();
    for (i, row) in target.rows.iter().enumerate() {
        // A kept row's attrs are reconciled; a new one was written with them.
        if row_keep[i].is_some() {
            let current = node_attrs(txn, &rows[i].1);
            if current != row.attrs {
                reconcile_attrs(txn, &rows[i].1, &current, &row.attrs);
            }
        }
        let cells_map = match rows[i].1.get(txn, CELLS) {
            Some(Out::YMap(m)) => m,
            _ => rows[i].1.insert(txn, CELLS, MapPrelim::default()),
        };
        for (k, (cell, p)) in row.cells.iter().zip(&grid.cells[i]).enumerate() {
            let key = (row_ids[i].clone(), col_ids[p.col].clone());
            let ends = ends_of(*p, i, &col_ids, &row_ids);
            let ends = (ends.0.as_deref(), ends.1.as_deref());
            let unchanged = match was.get(&key) {
                // A filler that is still exactly a filler stays virtual.
                Some((data, ReadCell { map: None, .. }, _)) => {
                    *data == cell && p.cs == 1 && p.rs == 1
                }
                Some((data, ReadCell { map: Some(m), .. }, _)) => {
                    *data == cell
                        && stored_ends(txn, m)
                            == (ends.0.map(str::to_string), ends.1.map(str::to_string))
                }
                None => false,
            };
            // And, under an editor's proof, the cell's atoms are the ones it had.
            let unchanged = unchanged
                && match (was.get(&key), model) {
                    (Some((_, _, Some(old))), Some((_, new))) => {
                        crate::projection::equal_under_proof(old, new.child(i).child(k))
                    }
                    _ => true,
                };
            anchors.insert(key.clone());
            if unchanged {
                continue;
            }
            // The cell's blocks are matched by identity too, when this key held it before.
            let pair = match (was.get(&key), model) {
                (Some((_, _, Some(old))), Some((_, new))) => Some((*old, new.child(i).child(k))),
                _ => None,
            };
            match cells_map.get(txn, &key.1) {
                Some(Out::YMap(existing)) => {
                    reconcile_cell(txn, &existing, cell, ends, pair, per_char)?
                }
                _ => write_cell(txn, &cells_map, &key.1, cell, ends)?,
            }
        }
    }
    // Cells that were anchors and are not any more (merged away), in a row and a
    // column that are still there: delete them. One in a deleted row or column goes
    // with its tombstone.
    let live_rows: HashSet<&String> = row_ids.iter().collect();
    let live_cols: HashSet<&String> = col_ids.iter().collect();
    for (b, row) in before.cells.iter().enumerate() {
        let row_id = &before.rows[b].id;
        if !live_rows.contains(row_id) {
            continue;
        }
        for cell in row {
            let col_id = &before.cols[cell.col].id;
            if cell.map.is_none()
                || !live_cols.contains(col_id)
                || anchors.contains(&(row_id.clone(), col_id.clone()))
            {
                continue;
            }
            if let Some(Out::YMap(cells_map)) = before.rows[b].map.get(txn, CELLS) {
                cells_map.remove(txn, col_id);
            }
        }
    }
    Ok(())
}

pub(super) fn stored_ends<T: ReadTxn>(txn: &T, map: &MapRef) -> (Option<String>, Option<String>) {
    let get = |key: &str| match map.get(txn, key) {
        Some(Out::Any(Any::String(s))) => Some(s.to_string()),
        _ => None,
    };
    (get(COL_END), get(ROW_END))
}

/// Reconcile one existing cell map to `target`: its type, its attrs per key, its blocks
/// as a child list (so a peer's edit in another of its paragraphs merges), its ends.
fn reconcile_cell(
    txn: &mut TransactionMut,
    map: &MapRef,
    target: &CellData,
    ends: (Option<&str>, Option<&str>),
    model: Model<'_>,
    per_char: &BTreeSet<String>,
) -> Result<()> {
    if node_type(txn, map).as_deref() != Some(target.type_name.as_str()) {
        map.insert(txn, TYPE, Any::String(target.type_name.as_str().into()));
    }
    let current = node_attrs(txn, map);
    if current != target.attrs {
        reconcile_attrs(txn, map, &current, &target.attrs);
    }
    let content = match node_content(txn, map) {
        Some(c) => c,
        None => map.insert(txn, CONTENT, ArrayPrelim::default()),
    };
    reconcile_child_list(txn, &content, &target.children, model, per_char)?;
    set_ends(txn, map, ends);
    Ok(())
}
