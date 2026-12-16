use super::*;
use crate::commands::build_table;
use crate::model::{Attrs, Fragment};
use crate::{AttrValue, Schema};

fn sk() -> Schema {
    Schema::starter_kit()
}

/// Wrap a table node in a doc so it has a real document position. Returns
/// `(doc, table_start)` where `table_start` is the table's content-start pos.
fn doc_with_table(s: &Schema, table: Node) -> (Node, usize) {
    let doc = s
        .branch("doc", Fragment::from_node(table))
        .expect("doc holds a table");
    // table is doc.child(0); doc content starts at 0, table open token at 0,
    // so the table's content starts at pos 1.
    (doc, 1)
}

#[test]
fn rectangular_grid_positions() {
    let s = sk();
    let table = build_table(&s, 2, 3).expect("3x2 table");
    let (_doc, table_start) = doc_with_table(&s, table.clone());
    let map = TableMap::compute(&table, table_start);
    assert_eq!(map.width(), 3);
    assert_eq!(map.height(), 2);
    // Every slot is a distinct cell; find_cell round-trips each.
    for row in 0..2 {
        for col in 0..3 {
            let pos = map.cell_at(row, col).expect("cell present");
            let rect = map.find_cell(pos).expect("cell rect");
            assert_eq!(
                rect,
                Rect {
                    left: col,
                    top: row,
                    right: col + 1,
                    bottom: row + 1
                }
            );
            assert_eq!(map.col_count(pos), Some(col));
        }
    }
}

#[test]
fn next_cell_walks_and_stops_at_edges() {
    let s = sk();
    let table = build_table(&s, 2, 2).unwrap();
    let map = TableMap::compute(&table, 1);
    let c00 = map.cell_at(0, 0).unwrap();
    let c01 = map.cell_at(0, 1).unwrap();
    let c10 = map.cell_at(1, 0).unwrap();
    assert_eq!(map.next_cell(c00, Axis::Horiz, 1), Some(c01));
    assert_eq!(map.next_cell(c00, Axis::Horiz, -1), None); // left edge
    assert_eq!(map.next_cell(c00, Axis::Vert, 1), Some(c10));
    assert_eq!(map.next_cell(c00, Axis::Vert, -1), None); // top edge
    assert_eq!(map.next_cell(c01, Axis::Horiz, 1), None); // right edge
}

/// A row whose first cell has colspan=2: that cell fills slots (0,0) and (0,1);
/// width is 2, and find_cell reports the span.
#[test]
fn colspan_fills_multiple_slots() {
    let s = sk();
    let para = || {
        s.create_node("paragraph", Attrs::new(), Fragment::empty())
            .unwrap()
    };
    let wide = s
        .create_node(
            "table_cell",
            Attrs::from_iter([("colspan", AttrValue::Int(2))]),
            Fragment::from_node(para()),
        )
        .unwrap();
    let row0 = s
        .create_node("table_row", Attrs::new(), Fragment::from_node(wide))
        .unwrap();
    let c1 = s
        .create_node("table_cell", Attrs::new(), Fragment::from_node(para()))
        .unwrap();
    let c2 = s
        .create_node("table_cell", Attrs::new(), Fragment::from_node(para()))
        .unwrap();
    let row1 = s
        .create_node(
            "table_row",
            Attrs::new(),
            Fragment::from_children(vec![c1, c2]),
        )
        .unwrap();
    let table = s
        .create_node(
            "table",
            Attrs::new(),
            Fragment::from_children(vec![row0, row1]),
        )
        .unwrap();
    let map = TableMap::compute(&table, 1);
    assert_eq!(map.width(), 2);
    assert_eq!(map.height(), 2);
    let wide_pos = map.cell_at(0, 0).unwrap();
    assert_eq!(map.cell_at(0, 1), Some(wide_pos), "colspan covers (0,1)");
    let rect = map.find_cell(wide_pos).unwrap();
    assert_eq!(
        rect,
        Rect {
            left: 0,
            top: 0,
            right: 2,
            bottom: 1
        }
    );
}

/// A cell with rowspan=2 in column 0 carries down into the next row; the second
/// row then has only one explicit cell (in column 1).
#[test]
fn rowspan_carries_into_next_row() {
    let s = sk();
    let para = || {
        s.create_node("paragraph", Attrs::new(), Fragment::empty())
            .unwrap()
    };
    let tall = s
        .create_node(
            "table_cell",
            Attrs::from_iter([("rowspan", AttrValue::Int(2))]),
            Fragment::from_node(para()),
        )
        .unwrap();
    let top_right = s
        .create_node("table_cell", Attrs::new(), Fragment::from_node(para()))
        .unwrap();
    let row0 = s
        .create_node(
            "table_row",
            Attrs::new(),
            Fragment::from_children(vec![tall, top_right]),
        )
        .unwrap();
    let bot_right = s
        .create_node("table_cell", Attrs::new(), Fragment::from_node(para()))
        .unwrap();
    let row1 = s
        .create_node("table_row", Attrs::new(), Fragment::from_node(bot_right))
        .unwrap();
    let table = s
        .create_node(
            "table",
            Attrs::new(),
            Fragment::from_children(vec![row0, row1]),
        )
        .unwrap();
    let map = TableMap::compute(&table, 1);
    assert_eq!(map.width(), 2);
    assert_eq!(map.height(), 2);
    let tall_pos = map.cell_at(0, 0).unwrap();
    assert_eq!(map.cell_at(1, 0), Some(tall_pos), "rowspan covers (1,0)");
    let rect = map.find_cell(tall_pos).unwrap();
    assert_eq!(
        rect,
        Rect {
            left: 0,
            top: 0,
            right: 1,
            bottom: 2
        }
    );
    // The bottom-right cell sits at (1,1) and is distinct.
    let br = map.cell_at(1, 1).unwrap();
    assert_ne!(br, tall_pos);
}

#[test]
fn rect_between_and_cells_in_rect() {
    let s = sk();
    let table = build_table(&s, 2, 2).unwrap();
    let map = TableMap::compute(&table, 1);
    let c00 = map.cell_at(0, 0).unwrap();
    let c11 = map.cell_at(1, 1).unwrap();
    let rect = map.rect_between(c00, c11).unwrap();
    assert_eq!(
        rect,
        Rect {
            left: 0,
            top: 0,
            right: 2,
            bottom: 2
        }
    );
    let cells = map.cells_in_rect(rect);
    assert_eq!(cells.len(), 4, "all four cells inside the rect");
}

#[test]
fn next_cell_walks_document_order() {
    // 2x2 table in a doc. Tab from a cursor inside each cell visits the cells in
    // row-major order; Shift-Tab reverses; edges return None.
    let s = sk();
    let table = build_table(&s, 2, 2).unwrap();
    let (doc, table_start) = doc_with_table(&s, table.clone());
    let map = TableMap::compute(&table, table_start);
    let cells: Vec<usize> = (0..2)
        .flat_map(|row| (0..2).map(move |col| (row, col)))
        .map(|(r, c)| map.cell_at(r, c).unwrap())
        .collect();
    // A cursor inside a cell's paragraph is at cell_pos + 2 (cell open, p open).
    let inside = |cell_pos: usize| Pos(cell_pos + 2);
    // Forward from (0,0) → (0,1) → (1,0) → (1,1) → None.
    assert_eq!(
        next_cell_in_table(&doc, inside(cells[0]), 1),
        Some(cells[1])
    );
    assert_eq!(
        next_cell_in_table(&doc, inside(cells[1]), 1),
        Some(cells[2]),
        "wraps to next row"
    );
    assert_eq!(
        next_cell_in_table(&doc, inside(cells[2]), 1),
        Some(cells[3])
    );
    assert_eq!(
        next_cell_in_table(&doc, inside(cells[3]), 1),
        None,
        "last cell forward → None"
    );
    // Backward mirrors.
    assert_eq!(
        next_cell_in_table(&doc, inside(cells[3]), -1),
        Some(cells[2])
    );
    assert_eq!(
        next_cell_in_table(&doc, inside(cells[2]), -1),
        Some(cells[1]),
        "wraps to previous row"
    );
    assert_eq!(
        next_cell_in_table(&doc, inside(cells[0]), -1),
        None,
        "first cell backward → None"
    );
}

#[test]
fn cell_and_table_around_resolve() {
    let s = sk();
    let table = build_table(&s, 1, 1).unwrap();
    let (doc, table_start) = doc_with_table(&s, table);
    // The single cell's paragraph content: doc 0[table 1[row 2[cell 3[p 4 ...
    // The cell starts at pos 2 (table_start=1, row open at 1, cell open at 2).
    let cell_pos = 2;
    // Resolve a position inside the cell's paragraph (pos 4 = inside the empty
    // paragraph's content boundary).
    let inside = doc.resolve(Pos(4)).expect("resolve inside cell");
    assert_eq!(cell_around(&inside), Some(cell_pos));
    let (t, ts) = table_around(&inside).expect("inside a table");
    assert!(is_table(&t));
    assert_eq!(ts, table_start);
}
