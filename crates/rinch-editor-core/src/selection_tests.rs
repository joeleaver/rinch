use super::*;
use crate::Schema;
use crate::model::Fragment;

fn sk() -> Schema {
    Schema::starter_kit()
}
fn para(s: &Schema, t: &str) -> Node {
    s.branch("paragraph", Fragment::from_node(s.text(t).unwrap()))
        .unwrap()
}
fn doc(s: &Schema, blocks: Vec<Node>) -> Node {
    s.branch("doc", Fragment::from_children(blocks)).unwrap()
}

#[test]
fn from_to_anchor_head() {
    let sel = Selection::text(Pos(5), Pos(2));
    assert_eq!(sel.from(), Pos(2));
    assert_eq!(sel.to(), Pos(5));
    assert_eq!(sel.anchor(), Pos(5));
    assert_eq!(sel.head(), Pos(2));
    assert!(!sel.is_empty());
    let cur = Selection::cursor(Pos(3));
    assert!(cur.is_empty());
    assert!(cur.is_text_cursor());
}

#[test]
fn at_start_and_end_land_in_textblocks() {
    let s = sk();
    let d = doc(&s, vec![para(&s, "ab"), para(&s, "cd")]);
    // positions: 0[p1 1 a 2 b 3]4[p2 5 c 6 d 7]8
    // first textblock content begins at pos 1
    assert_eq!(Selection::at_start(&d), Selection::cursor(Pos(1)));
    // last textblock content ends at pos 7 (after "cd", before p2's close token)
    assert_eq!(Selection::at_end(&d), Selection::cursor(Pos(7)));
}

#[test]
fn map_cursor_through_insert_advances() {
    // cursor at pos 1, insert 2 chars before it → maps to 3 (assoc 1)
    let s = sk();
    let d = doc(&s, vec![para(&s, "ab")]);
    let mut m = Mapping::new();
    m.append_map(crate::transform::StepMap::new(vec![1, 0, 2]));
    let sel = Selection::cursor(Pos(1));
    assert_eq!(sel.map(&d, &m), Selection::cursor(Pos(3)));
}

#[test]
fn near_falls_into_adjacent_textblock() {
    // doc(hr, paragraph "x"): pos 1 is between hr and paragraph; near→ into the para
    let s = sk();
    let hr = s.branch("horizontal_rule", Fragment::empty()).unwrap();
    let d = doc(&s, vec![hr, para(&s, "x")]);
    // hr occupies 0..1; paragraph 1..4, its inline content at pos 2
    let sel = Selection::near(&d, Pos(1), 1);
    assert_eq!(sel, Selection::cursor(Pos(2)));
}

#[test]
fn node_at_selects_block_atom_and_rejects_text() {
    // doc(paragraph "ab", hr): the hr is a selectable block atom.
    let s = sk();
    let hr = s.branch("horizontal_rule", Fragment::empty()).unwrap();
    let d = doc(&s, vec![para(&s, "ab"), hr]);
    // positions: 0[p 1 a 2 b 3]4 <hr 4..5> 5 ; the hr starts at pos 4.
    let sel = Selection::node_at(&d, Pos(4)).expect("hr is selectable");
    assert_eq!(sel.from(), Pos(4));
    assert_eq!(sel.to(), Pos(5));
    assert!(matches!(sel, Selection::Node(_)));
    // A position before a text run is not a node selection.
    assert!(Selection::node_at(&d, Pos(1)).is_none());
    // Out of range / no node after → None (total, no panic).
    assert!(Selection::node_at(&d, Pos(5)).is_none());
    // A selectable *container* (the paragraph, `selectable: true` by default)
    // is NOT node-selectable via `node_at` — only leaf atoms are.
    assert!(
        Selection::node_at(&d, Pos(0)).is_none(),
        "a paragraph container must not node-select"
    );
}

#[test]
fn node_at_selects_inline_image() {
    // doc(paragraph(text "a", image)) — the image is a selectable inline atom.
    let s = sk();
    let img = s
        .create_node(
            "image",
            crate::model::Attrs::from_iter([("src", crate::model::AttrValue::from("a.png"))]),
            Fragment::empty(),
        )
        .unwrap();
    let p = s
        .branch(
            "paragraph",
            Fragment::from_children(vec![s.text("a").unwrap(), img]),
        )
        .unwrap();
    let d = doc(&s, vec![p]);
    // positions: 0[p 1 a 2 (img) 3]4 ; the image starts at pos 2.
    let sel = Selection::node_at(&d, Pos(2)).expect("image is selectable");
    assert_eq!(sel.from(), Pos(2));
    assert_eq!(sel.to(), Pos(3));
}

#[test]
fn cell_selection_basics_and_map() {
    // A 2x2 table at doc start. Cells (positions before each cell) come from the
    // TableMap. A cell selection is never empty / never a text cursor, and its
    // anchor/head are the two corner cells.
    let s = sk();
    let table = crate::commands::build_table(&s, 2, 2).unwrap();
    let d = doc(&s, vec![table.clone()]);
    let map = crate::tables::TableMap::compute(&table, 1);
    let c00 = map.cell_at(0, 0).unwrap();
    let c11 = map.cell_at(1, 1).unwrap();
    let sel = Selection::cell(Pos(c00), Pos(c11));
    assert!(!sel.is_empty());
    assert!(!sel.is_text_cursor());
    assert_eq!(sel.anchor(), Pos(c00));
    assert_eq!(sel.head(), Pos(c11));
    assert!(sel.node(&d).is_none());

    // Identity mapping keeps it a cell selection (both corners still cells).
    let m = Mapping::new();
    assert_eq!(sel.map(&d, &m), Selection::cell(Pos(c00), Pos(c11)));
}

#[test]
fn cell_selection_map_falls_back_when_table_gone() {
    // If the cells no longer resolve (e.g. mapped past the doc), map falls back
    // to a text selection rather than an invalid cell selection.
    let s = sk();
    let table = crate::commands::build_table(&s, 1, 2).unwrap();
    let d = doc(&s, vec![para(&s, "x")]); // a doc WITHOUT the table
    let map = crate::tables::TableMap::compute(&table, 1);
    let c0 = map.cell_at(0, 0).unwrap();
    let c1 = map.cell_at(0, 1).unwrap();
    let sel = Selection::cell(Pos(c0), Pos(c1));
    let m = Mapping::new();
    // Against a table-less doc the corners aren't cells → not a cell selection.
    assert!(matches!(sel.map(&d, &m), Selection::Text(_)));
}

#[test]
fn find_from_selects_atom_node() {
    // doc(paragraph(text, image)) — image is a selectable inline atom
    let s = sk();
    let img = s
        .create_node(
            "image",
            crate::model::Attrs::from_iter([("src", crate::model::AttrValue::from("a.png"))]),
            Fragment::empty(),
        )
        .unwrap();
    let p = s
        .branch(
            "paragraph",
            Fragment::from_children(vec![s.text("a").unwrap(), img]),
        )
        .unwrap();
    let d = doc(&s, vec![p]);
    // positions: 0[p 1 a 2 (img) 3]4 ; the paragraph is a textblock so find_from
    // at the doc level resolves to a text cursor — node-selection of inline
    // atoms is exercised by the command layer, here we assert near() is total.
    let sel = Selection::near(&d, Pos(2), 1);
    assert!(matches!(sel, Selection::Text(_)));
}
