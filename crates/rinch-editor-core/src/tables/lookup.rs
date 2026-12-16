//! Finding a table and its cells from a document position: the enclosing
//! table and cell, the cached map, the cells of a cell selection, and the
//! Tab/Shift-Tab target.

use super::*;

/// Walk up from `r` to the nearest enclosing `table`, returning the table node and
/// the document position just inside it (where its first row begins). `None` if
/// `r` is not inside a table.
pub fn table_around(r: &ResolvedPos) -> Option<(Node, usize)> {
    for d in (0..=r.depth()).rev() {
        if is_table(r.node(d)) {
            return Some((r.node(d).clone(), r.start(d)));
        }
    }
    None
}

/// A cached [`TableMap`]: the table node (kept, so its identity cannot be
/// reused while cached), its content start, the map, and the document it was
/// last found in through [`selected_cells`] (so a lookup in that same
/// document needs no resolve).
struct CachedMap {
    table: Node,
    start: usize,
    map: std::rc::Rc<TableMap>,
    doc: Option<Node>,
}

thread_local! {
    /// The last [`table_map`].
    static MAP_CACHE: std::cell::RefCell<Option<CachedMap>> =
        const { std::cell::RefCell::new(None) };
}

/// The [`TableMap`] of `table` with its content at `table_start`, computed
/// once per table node: the last one asked for is kept, keyed by the node's
/// identity (an edit makes a new node) and the start. prosemirror-tables
/// caches its maps per table node the same way. A toolbar asks whether
/// each mark is active over a cell selection on every update
/// ([`Selection::ranges`](crate::Selection::ranges)), and each ask computed
/// the whole map (1.36M instructions at 1000×10 cells).
pub fn table_map(table: &Node, table_start: usize) -> std::rc::Rc<TableMap> {
    MAP_CACHE.with(|cache| {
        if let Some(c) = cache.borrow().as_ref()
            && c.table.same_ref(table)
            && c.start == table_start
        {
            return c.map.clone();
        }
        let map = std::rc::Rc::new(TableMap::compute(table, table_start));
        *cache.borrow_mut() = Some(CachedMap {
            table: table.clone(),
            start: table_start,
            map: map.clone(),
            doc: None,
        });
        map
    })
}

/// The cells of the cell selection from `anchor_cell` to `head_cell` (the
/// positions before its corner cells), as `(position, cell)` in document
/// order: the cells whose origin is in the rectangle between the corners.
///
/// What a command walks to touch every selected cell, so it costs in the
/// selected cells, not the table: in the document [`table_map`] last
/// answered for, the table is the cached one (no resolve, which walks every
/// row before the position), the corners are found by row
/// ([`TableMap::find_cell_in_row`]), and each cell's node is read off its
/// row. A new document resolves once and reuses the table's map while the
/// table node is unchanged. Empty when the corners are not cells of one
/// table.
pub fn selected_cells(doc: &Node, anchor_cell: usize, head_cell: usize) -> Vec<(usize, Node)> {
    let cached = MAP_CACHE.with(|cache| {
        let c = cache.borrow();
        let c = c.as_ref()?;
        let in_doc = c.doc.as_ref().is_some_and(|d| d.same_ref(doc));
        let within = |p: usize| p >= c.start && p < c.start + c.table.content_size();
        (in_doc && within(head_cell) && c.map.find_cell_in_row(head_cell).is_some())
            .then(|| (c.table.clone(), c.map.clone()))
    });
    let (table, map) = match cached {
        Some(hit) => hit,
        None => {
            let Some((table, start)) = doc
                .resolve(Pos(head_cell + 1))
                .ok()
                .and_then(|r| table_around(&r))
            else {
                return Vec::new();
            };
            let map = table_map(&table, start);
            MAP_CACHE.with(|cache| {
                if let Some(c) = cache.borrow_mut().as_mut() {
                    c.doc = Some(doc.clone());
                }
            });
            (table, map)
        }
    };
    let (Some(a), Some(h)) = (
        map.find_cell_in_row(anchor_cell),
        map.find_cell_in_row(head_cell),
    ) else {
        return Vec::new();
    };
    let rect = Rect {
        left: a.left.min(h.left),
        top: a.top.min(h.top),
        right: a.right.max(h.right),
        bottom: a.bottom.max(h.bottom),
    };
    let mut cells = map.cells_in_rect(rect);
    cells.sort_unstable();
    cells
        .into_iter()
        .filter_map(|p| {
            let row = map.row_of(p)?;
            let mut at = map.row_starts[row] + 1;
            for cell in table.child(row).content().children() {
                if at == p {
                    return Some((p, cell.clone()));
                }
                at += cell.node_size();
            }
            None
        })
        .collect()
}

/// The [`TableMap`] of the table enclosing `pos`, with the table node and its
/// content-start position. `None` if `pos` is not inside a table.
pub fn map_around(doc: &Node, pos: Pos) -> Option<(TableMap, Node, usize)> {
    let r = doc.resolve(pos).ok()?;
    let (table, table_start) = table_around(&r)?;
    let map = TableMap::compute(&table, table_start);
    Some((map, table, table_start))
}

/// The document position immediately before the cell enclosing `r` (the anchor a
/// cell selection / node selection uses). `None` if `r` is not inside a cell. Port
/// of `cellAround`.
pub fn cell_around(r: &ResolvedPos) -> Option<usize> {
    for d in (0..=r.depth()).rev() {
        if is_cell(r.node(d)) {
            return r.before(d);
        }
    }
    None
}

/// The document position before the cell enclosing `pos`, or `None` if `pos` is not
/// inside a cell. The position helper for the pointer/keyboard layers.
pub fn cell_at_pos(doc: &Node, pos: Pos) -> Option<usize> {
    cell_around(&doc.resolve(pos).ok()?)
}

/// True if `a` and `b` resolve into the same table (compared by the table's
/// content-start position, unique per table). Used to gate a cross-cell drag into a
/// cell selection.
pub fn same_table(doc: &Node, a: Pos, b: Pos) -> bool {
    let start = |p: Pos| {
        doc.resolve(p)
            .ok()
            .and_then(|r| table_around(&r).map(|(_, s)| s))
    };
    matches!((start(a), start(b)), (Some(x), Some(y)) if x == y)
}

/// The position before the **next** (`dir > 0`) or **previous** (`dir < 0`) cell in
/// document order from the cell enclosing `pos` — the Tab/Shift-Tab target. Moves to
/// the adjacent cell in the same row, else wraps to the first/last cell of the next
/// non-empty row. `None` at the table's first/last cell (or if `pos` isn't in a
/// table). A faithful port of ProseMirror's `findNextCell`.
pub fn next_cell_in_table(doc: &Node, pos: Pos, dir: i32) -> Option<usize> {
    let r = doc.resolve(pos).ok()?;
    // The cell depth (and thus its row at `cd-1`, table at `cd-2`).
    let cd = (0..=r.depth()).rev().find(|&d| is_cell(r.node(d)))?;
    if cd < 2 {
        return None;
    }
    let row = r.node(cd - 1);
    let table = r.node(cd - 2);
    let cell_index = r.index(cd - 1);
    let row_index = r.index(cd - 2);

    if dir > 0 {
        if cell_index + 1 < row.child_count() {
            // The next cell starts right where this one ends.
            return r.after(cd);
        }
        // Last cell in the row → first cell of the next non-empty row.
        let mut row_start = r.after(cd - 1)?;
        for ri in (row_index + 1)..table.child_count() {
            let rnode = table.child(ri);
            if rnode.child_count() > 0 {
                return Some(row_start + 1);
            }
            row_start += rnode.node_size();
        }
        None
    } else {
        if cell_index > 0 {
            let before = row.child(cell_index - 1);
            return Some(r.before(cd)? - before.node_size());
        }
        // First cell in the row → last cell of the previous non-empty row.
        let mut row_end = r.before(cd - 1)?;
        for ri in (0..row_index).rev() {
            let rnode = table.child(ri);
            if let Some(last) = rnode.content().children().last() {
                return Some(row_end - 1 - last.node_size());
            }
            row_end -= rnode.node_size();
        }
        None
    }
}
