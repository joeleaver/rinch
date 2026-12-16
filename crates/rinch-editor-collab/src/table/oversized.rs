//! Tables too large to read: the freeze and its cure.

use yrs::{Array, ArrayRef, Map, MapRef, Out, ReadTxn, Transact};

use crate::projection::{CollabDoc, node_content};

use super::*;

// --- tables too large to read: the freeze and its cure -------------------------------

/// Lock the oversized-table list, recovering a poisoned lock (the list has no
/// invariant a panic could break).
pub(crate) fn lock_oversized(
    list: &std::sync::Mutex<Vec<OversizedTable>>,
) -> std::sync::MutexGuard<'_, Vec<OversizedTable>> {
    list.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The content array holding the table map named `id`, and its raw index there,
/// searching `list` and every container, table and cell below it. Walks the CRDT's
/// own shapes (rows, cell maps, content arrays) rather than the table read, so it
/// reaches a table inside a table too large to read too.
fn find_table<T: ReadTxn>(txn: &T, list: &ArrayRef, id: &str) -> Option<(ArrayRef, u32)> {
    for (raw, child) in list.iter(txn).enumerate() {
        let Out::YMap(map) = child else { continue };
        if is_table_map(txn, &map) {
            if map_id(&map) == id {
                return Some((list.clone(), raw as u32));
            }
            let Some(Out::YArray(rows)) = map.get(txn, ROWS) else {
                continue;
            };
            for row in rows.iter(txn) {
                let Out::YMap(row) = row else { continue };
                let Some(Out::YMap(cells)) = row.get(txn, CELLS) else {
                    continue;
                };
                for (_, cell) in cells.iter(txn) {
                    if let Out::YMap(cell) = cell
                        && let Some(content) = node_content(txn, &cell)
                        && let Some(found) = find_table(txn, &content, id)
                    {
                        return Some(found);
                    }
                }
            }
        } else if let Some(content) = node_content(txn, &map)
            && let Some(found) = find_table(txn, &content, id)
        {
            return Some(found);
        }
    }
    None
}

impl CollabDoc {
    /// The tables in the shared document too large to read, as the last model read
    /// found them (rule 5).
    pub fn oversized_tables(&self) -> Vec<OversizedTable> {
        lock_oversized(&self.oversized).clone()
    }

    /// Delete the table map named `id` (an [`OversizedTable::id`]) from wherever it is
    /// in the CRDT, without reading it. `false` when there is none (a peer deleted it
    /// first). The delete is a local change: it lands in the outbox for peers. The
    /// caller re-reads the model ([`CollabDoc::to_doc`]), which also refreshes
    /// [`CollabDoc::oversized_tables`].
    pub fn delete_table(&mut self, id: &str) -> bool {
        let found = {
            let txn = self.doc.transact();
            find_table(&txn, &self.content, id)
        };
        let Some((list, raw)) = found else {
            return false;
        };
        {
            let mut txn = self.doc.transact_mut();
            list.remove(&mut txn, raw);
        }
        // A container whose only child was the table is void now; at the top level the
        // diff must know (see `top_void`).
        self.top_void = crate::projection::holds_void(&self.doc.transact(), &self.content);
        true
    }
}

/// Every cell map a table stores, shown or not: the cells of rows marked deleted and
/// cells a span covers included (the read shows none of those). For the sticky-index
/// walk, which must tell such a cell (its blocks are gone from the model) from one
/// of a table too large to read (its blocks are there, behind a placeholder).
pub(crate) fn all_cell_maps<T: ReadTxn>(txn: &T, node: &MapRef) -> Vec<MapRef> {
    let Some(Out::YArray(rows)) = node.get(txn, ROWS) else {
        return Vec::new();
    };
    let mut cells = Vec::new();
    for row in rows.iter(txn) {
        let Out::YMap(row) = row else { continue };
        let Some(Out::YMap(row_cells)) = row.get(txn, CELLS) else {
            continue;
        };
        for (_, cell) in row_cells.iter(txn) {
            if let Out::YMap(cell) = cell {
                cells.push(cell);
            }
        }
    }
    cells
}
