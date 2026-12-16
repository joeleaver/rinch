use super::*;

thread_local! {
    /// How many times a table computed its map and placed its cells.
    pub(super) static SYNCS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
use rinch_core::dom::NodeId;
use rinch_core::dom::mock::MockDomDocument;
use rinch_editor_core::model::{Attrs, Fragment};
use rinch_editor_core::{AttrValue, EditorState, Schema, default_plugins};
use std::cell::RefCell;
use std::rc::Rc;

struct Rig {
    doc: Rc<RefCell<dyn DomDocument>>,
    container: NodeHandle,
    container_id: NodeId,
}

fn rig() -> Rig {
    let mock = Rc::new(RefCell::new(MockDomDocument::new()));
    let doc: Rc<RefCell<dyn DomDocument>> = mock;
    let container_id = doc.borrow_mut().create_element("div");
    let container = NodeHandle::new(container_id, Rc::downgrade(&doc));
    Rig {
        doc,
        container,
        container_id,
    }
}

fn cell_of(s: &Schema, ty: &str, colspan: i64, rowspan: i64, text: &str) -> Node {
    let p = s
        .create_node(
            "paragraph",
            Attrs::new(),
            Fragment::from_node(s.text(text).unwrap()),
        )
        .unwrap();
    s.create_node(
        ty,
        Attrs::from_iter([
            ("colspan", AttrValue::Int(colspan)),
            ("rowspan", AttrValue::Int(rowspan)),
        ]),
        Fragment::from_node(p),
    )
    .unwrap()
}

fn row(s: &Schema, cells: &[(i64, i64)]) -> Node {
    let cells = cells
        .iter()
        .enumerate()
        .map(|(i, &(c, r))| cell_of(s, "table_cell", c, r, &format!("c{i}")))
        .collect();
    s.create_node("table_row", Attrs::new(), Fragment::from_children(cells))
        .unwrap()
}

fn table(s: &Schema, rows: &[Vec<(i64, i64)>]) -> Node {
    let rows = rows.iter().map(|r| row(s, r)).collect();
    s.create_node("table", Attrs::new(), Fragment::from_children(rows))
        .unwrap()
}

fn state_with(s: &Rc<Schema>, t: Node) -> EditorState {
    let doc = s.branch("doc", Fragment::from_node(t)).unwrap();
    EditorState::create(s.clone(), doc, default_plugins())
}

/// Every cell host in document order.
fn cells(r: &Rig) -> Vec<NodeId> {
    fn walk(d: &dyn DomDocument, id: NodeId, out: &mut Vec<NodeId>) {
        if matches!(
            d.get_attribute(id, "data-pm-type").as_deref(),
            Some("table_cell" | "table_header_cell")
        ) {
            out.push(id);
        }
        for c in d.get_children(id) {
            walk(d, c, out);
        }
    }
    let mut out = Vec::new();
    walk(&*r.doc.borrow(), r.container_id, &mut out);
    out
}

/// `(grid-column, grid-row)` as the view wrote them inline.
fn placement(r: &Rig, id: NodeId) -> (String, String) {
    let style = r
        .doc
        .borrow()
        .get_attribute(id, "style")
        .unwrap_or_default();
    let decls = rinch_core::dom::split_declarations(&style);
    let get = |p: &str| {
        decls
            .iter()
            .find(|(k, _)| k == p)
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| format!("<no {p}>"))
    };
    (get("grid-column"), get("grid-row"))
}

fn p(c: &str, r: &str) -> (String, String) {
    (c.to_string(), r.to_string())
}

/// An ordinary table's cells are written at their map rectangles' column
/// lines (#1209) and as row spans (#1226): auto-placement puts each in its
/// map row, so a row line would only make the cell's style depend on its
/// row index.
#[test]
fn an_ordinary_tables_cells_are_written_at_their_column_lines_and_row_spans() {
    let r = rig();
    let s = Rc::new(Schema::starter_kit());
    let st = state_with(&s, table(&s, &[vec![(2, 1), (1, 2)], vec![(1, 1), (1, 1)]]));
    let _view = RinchDomEditorView::new(r.container.clone(), Rc::downgrade(&r.doc), &st);
    let got: Vec<_> = cells(&r).into_iter().map(|c| placement(&r, c)).collect();
    assert_eq!(
        got,
        vec![
            p("1 / 3", "auto"),
            p("3 / 4", "span 2"),
            p("1 / 2", "auto"),
            p("2 / 3", "auto"),
        ]
    );
}

/// A rowspan past the last row is cut at it, as the map cuts it: a
/// two-row table's `rowspan = i64::MAX` cell spans two grid rows. Off the
/// fixed point: the colspan is 2, so a writer that swapped the axes, or
/// wrote the raw colspan and the rect's rowspan, is caught too.
#[test]
fn an_overlong_rowspan_is_written_cut_at_the_last_row() {
    let r = rig();
    let s = Rc::new(Schema::starter_kit());
    let st = state_with(&s, table(&s, &[vec![(2, i64::MAX), (1, 1)], vec![(1, 1)]]));
    let _view = RinchDomEditorView::new(r.container.clone(), Rc::downgrade(&r.doc), &st);
    let got: Vec<_> = cells(&r).into_iter().map(|c| placement(&r, c)).collect();
    assert_eq!(
        got,
        vec![p("1 / 3", "span 2"), p("3 / 4", "auto"), p("3 / 4", "auto")]
    );
}

/// A colspan past the capped grid is cut at the grid's right edge, and a
/// cell the capped grid has no slot for is written as a band across the
/// whole grid rather than as one more track. Two rows under a 3,000,000-
/// column cell whose rowspan carries it down: the map's width is capped at
/// `2^22 / 2` columns, the big cell spans all of them and both rows, and
/// the second row's own cell finds its row full.
#[test]
fn a_colspan_past_the_capped_grid_is_cut_and_a_cell_outside_it_is_a_band() {
    let r = rig();
    let s = Rc::new(Schema::starter_kit());
    let t = table(&s, &[vec![(3_000_000, i64::MAX)], vec![(1, 1)]]);
    let width = rinch_editor_core::tables::column_count(&t);
    assert_eq!(width, (1 << 22) / 2, "control: the grid is capped");
    let st = state_with(&s, t);
    let _view = RinchDomEditorView::new(r.container.clone(), Rc::downgrade(&r.doc), &st);
    let got: Vec<_> = cells(&r).into_iter().map(|c| placement(&r, c)).collect();
    assert_eq!(
        got,
        vec![p(&format!("span {width}"), "span 2"), p("1 / -1", "auto")]
    );
}

/// The rectangle depends on the whole table, not on the cell: a row added
/// below a `rowspan = i64::MAX` cell lengthens it by one though its own
/// attributes did not change, and the view re-writes it.
#[test]
fn a_row_added_under_an_overlong_rowspan_lengthens_it() {
    let r = rig();
    let s = Rc::new(Schema::starter_kit());
    let t = table(&s, &[vec![(1, i64::MAX)], vec![(1, 1)]]);
    let st = state_with(&s, t.clone());
    let mut view = RinchDomEditorView::new(r.container.clone(), Rc::downgrade(&r.doc), &st);
    assert_eq!(placement(&r, cells(&r)[0]), p("1 / 2", "1 / 3"), "control");
    // The table's inner end: after its open token and its content.
    let end = 1 + t.content_size();
    let mut tr = st.tr();
    tr.replace_with(end, end, Fragment::from_node(row(&s, &[(1, 1)])))
        .unwrap();
    let next = st.apply(tr);
    view.update_dom(&st, &next);
    assert_eq!(placement(&r, cells(&r)[0]), p("1 / 2", "1 / 4"));
}

/// A row removed from under an overlong rowspan shortens it, and a cell's
/// own colspan or rowspan changed in place re-places it: none of them builds
/// a cell host, so only the table's span comparison can see them.
#[test]
fn a_removed_row_and_a_changed_colspan_re_place_cells_patched_in_place() {
    let r = rig();
    let s = Rc::new(Schema::starter_kit());
    let t = table(
        &s,
        &[vec![(1, i64::MAX), (1, 1)], vec![(1, 1)], vec![(1, 1)]],
    );
    let st = state_with(&s, t.clone());
    let mut view = RinchDomEditorView::new(r.container.clone(), Rc::downgrade(&r.doc), &st);
    let c = cells(&r);
    assert_eq!(placement(&r, c[0]), p("1 / 2", "span 3"), "control");
    assert_eq!(placement(&r, c[1]), p("2 / 3", "auto"), "control");
    // Remove the last row: it ends one before the table's inner end.
    let last = t.child(2).node_size();
    let end = 1 + t.content_size();
    let mut tr = st.tr();
    tr.delete(end - last, end).unwrap();
    let st2 = st.apply(tr);
    view.update_dom(&st, &st2);
    let c2 = cells(&r);
    assert_eq!(&c2[..3], &c[..3], "control: no cell host rebuilt");
    assert_eq!(placement(&r, c[0]), p("1 / 2", "span 2"));
    // The second cell of the first row: after the row open and cell one.
    let second = 2 + t.child(0).child(0).node_size();
    let mut tr = st2.tr();
    tr.set_node_attr(second, "colspan", AttrValue::Int(2))
        .unwrap();
    let st3 = st2.apply(tr);
    view.update_dom(&st2, &st3);
    assert_eq!(cells(&r), c2, "control: no cell host rebuilt");
    assert_eq!(placement(&r, c[1]), p("2 / 4", "auto"));
    // And its rowspan: the second row's one cell then sits beside the two,
    // in row 1 with a hole above it that auto-placement would lift it into,
    // so the table is placed by row lines from here on (#1226).
    let mut tr = st3.tr();
    tr.set_node_attr(second, "rowspan", AttrValue::Int(2))
        .unwrap();
    let st4 = st3.apply(tr);
    view.update_dom(&st3, &st4);
    assert_eq!(cells(&r), c2, "control: no cell host rebuilt");
    assert_eq!(placement(&r, c[1]), p("2 / 4", "1 / 3"));
    assert_eq!(placement(&r, c[0]), p("1 / 2", "1 / 3"));
}

/// Typing in a cell computes no map and places no cell: only a change to
/// what the map is computed from does. (A table computing its whole map on
/// every keystroke would give each placement the same answer, so no
/// placement assertion can see it; the count does.)
#[test]
fn typing_in_a_cell_places_no_cell() {
    let r = rig();
    let s = Rc::new(Schema::starter_kit());
    let t = table(&s, &[vec![(2, 1)], vec![(1, 1), (1, 1)]]);
    let st = state_with(&s, t.clone());
    SYNCS.with(|n| n.set(0));
    let mut view = RinchDomEditorView::new(r.container.clone(), Rc::downgrade(&r.doc), &st);
    assert_eq!(
        SYNCS.with(|n| n.get()),
        1,
        "control: the build placed the cells"
    );
    // Inside the second row's first cell's paragraph: table open 0, row 1,
    // the first row, then row open, cell open, paragraph open.
    let inside = 1 + t.child(0).node_size() + 3;
    let mut tr = st.tr();
    tr.set_selection(rinch_editor_core::Selection::cursor(
        rinch_editor_core::Pos(inside),
    ));
    tr.insert_text("x").unwrap();
    let st2 = st.apply(tr);
    view.update_dom(&st, &st2);
    assert_eq!(
        st2.doc.child(0).child(1).child(0).child(0).child(0).text(),
        Some("xc0"),
        "control: the text landed in the cell"
    );
    assert_eq!(
        SYNCS.with(|n| n.get()),
        1,
        "a keystroke re-placed the cells"
    );
    // Control: a span change does place them.
    let mut tr = st2.tr();
    tr.set_node_attr(2, "colspan", AttrValue::Int(1)).unwrap();
    let st3 = st2.apply(tr);
    view.update_dom(&st2, &st3);
    assert_eq!(
        SYNCS.with(|n| n.get()),
        2,
        "control: a span change re-placed them"
    );
}

/// A cell whose host is rebuilt — `td` to `th`, the same spans — gets its
/// placement written on the new host, though nothing about the table's
/// spans changed.
#[test]
fn a_rebuilt_cell_host_gets_its_span() {
    let r = rig();
    let s = Rc::new(Schema::starter_kit());
    let t = table(&s, &[vec![(2, 1)], vec![(1, 1), (1, 1)]]);
    let st = state_with(&s, t.clone());
    let mut view = RinchDomEditorView::new(r.container.clone(), Rc::downgrade(&r.doc), &st);
    let before = cells(&r)[0];
    assert_eq!(placement(&r, before), p("1 / 3", "auto"), "control");
    // The first cell spans positions 2 .. 2 + its size.
    let first = t.child(0).child(0).clone();
    let th = cell_of(&s, "table_header_cell", 2, 1, "c0");
    let mut tr = st.tr();
    tr.replace_with(2, 2 + first.node_size(), Fragment::from_node(th))
        .unwrap();
    let next = st.apply(tr);
    view.update_dom(&st, &next);
    let after = cells(&r)[0];
    assert_ne!(after, before, "control: the host was rebuilt");
    assert_eq!(placement(&r, after), p("1 / 3", "auto"));
}

/// #1209: a row a rowspan leaves short keeps its cells — `[[A rowspan=2],
/// [B]]` writes B at row line 2, where auto-placement packed it into row 0.
#[test]
fn a_cell_in_a_short_row_is_written_at_its_own_row() {
    let r = rig();
    let s = Rc::new(Schema::starter_kit());
    let st = state_with(&s, table(&s, &[vec![(1, 2)], vec![(1, 1)]]));
    let _view = RinchDomEditorView::new(r.container.clone(), Rc::downgrade(&r.doc), &st);
    let got: Vec<_> = cells(&r).into_iter().map(|c| placement(&r, c)).collect();
    assert_eq!(got, vec![p("1 / 2", "1 / 3"), p("2 / 3", "2 / 3")]);
}

/// #1226: which tables auto-placement lays out in their map rows, so that
/// their cells are written with row spans. Each `false` is a shape
/// auto-placement lifts a cell out of its row in.
#[test]
fn row_spans_are_used_exactly_where_auto_placement_keeps_the_rows() {
    let s = Rc::new(Schema::starter_kit());
    let matches = |rows: &[Vec<(i64, i64)>]| {
        auto_rows_match_map(&rinch_editor_core::tables::cell_rects(&table(&s, rows)))
    };
    // Plain, merged and rowspanned rectangular tables.
    assert!(matches(&[vec![(1, 1), (1, 1)], vec![(1, 1), (1, 1)]]));
    assert!(matches(&[vec![(2, 1), (1, 2)], vec![(1, 1), (1, 1)]]));
    assert!(matches(&[vec![(1, 2), (1, 1)], vec![(1, 1)]]));
    assert!(matches(&[vec![(1, 1), (1, 2)], vec![(1, 1)]]));
    assert!(matches(&[
        vec![(1, 3), (1, 3)],
        vec![],
        vec![],
        vec![(1, 1), (1, 1)]
    ]));
    // A ragged row only short at its end.
    assert!(matches(&[vec![(2, 1)], vec![(1, 1)]]));
    // #1209's shape: auto-placed in both axes, B rose into the slot beside
    // X; locked to its column (line 2), it can only go below X.
    assert!(matches(&[vec![(1, 2), (1, 1)], vec![(1, 1), (1, 1)]]));
    // A short row whose hole the next row's cell rises into.
    assert!(!matches(&[vec![(1, 2)], vec![(1, 1)]]));
    // A cell placed past a hole in the row above it.
    assert!(!matches(&[vec![(1, 2), (2, 2)], vec![(1, 1)]]));
    // A cell outside the grid.
    assert!(!matches(&[vec![(1, i64::MAX)], vec![(1, 1)]]));
}

/// Definite lines stop where Stylo's grid lines do: a grid of
/// [`MAX_DEFINITE_GRID_TRACKS`] columns ends on line 10000, Stylo's
/// `MAX_GRID_LINE`, and is placed by lines; one column more and its cells
/// are auto-placed by their spans in both axes, as before #1209, rather
/// than piled on line 10000 (rows too: see [`GridLines`]). One row more
/// than the cap loses only the row lines: the columns keep theirs.
#[test]
fn a_grid_past_the_line_cap_falls_back_to_spans() {
    let s = Rc::new(Schema::starter_kit());
    let placed = |rows: &[Vec<(i64, i64)>]| {
        let r = rig();
        let st = state_with(&s, table(&s, rows));
        let _view = RinchDomEditorView::new(r.container.clone(), Rc::downgrade(&r.doc), &st);
        cells(&r)
            .into_iter()
            .map(|c| placement(&r, c))
            .collect::<Vec<_>>()
    };
    let w = MAX_DEFINITE_GRID_TRACKS as i64;
    assert_eq!(
        placed(&[vec![(w, 1)], vec![(1, 1)]]),
        vec![p("1 / 10000", "auto"), p("1 / 2", "auto")]
    );
    assert_eq!(
        placed(&[vec![(w + 1, 1)], vec![(1, 1)]]),
        vec![p("span 10000", "auto"), p("auto", "auto")]
    );
    let tall = |n: usize| vec![vec![(1, 2)]; n];
    let at = placed(&tall(MAX_DEFINITE_GRID_TRACKS));
    assert_eq!(at[0], p("1 / 2", "1 / 3"));
    assert_eq!(at.last(), Some(&p("1 / 2", "9999 / 10000")));
    let past = placed(&tall(MAX_DEFINITE_GRID_TRACKS + 1));
    assert_eq!(past[0], p("1 / 2", "span 2"));
    assert_eq!(past[1], p("2 / 3", "span 2"));
    assert_eq!(past.last(), Some(&p("2 / 3", "auto")));
}
