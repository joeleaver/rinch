//! Tables written and read (M7a).

use super::*;

fn table_2x2(schema: &Schema) -> Node {
    let cell = |t: &str| {
        schema
            .branch(
                "table_cell",
                Fragment::from_node(
                    schema
                        .branch("paragraph", Fragment::from_node(schema.text(t).unwrap()))
                        .unwrap(),
                ),
            )
            .unwrap()
    };
    let row = |a: &str, b: &str| {
        schema
            .branch("table_row", Fragment::from_children(vec![cell(a), cell(b)]))
            .unwrap()
    };
    schema
        .branch(
            "table",
            Fragment::from_children(vec![row("a", "b"), row("c", "d")]),
        )
        .unwrap()
}

#[test]
fn table_serializes_to_html() {
    let schema = s();
    assert_eq!(
        node_to_html(&table_2x2(&schema)),
        "<table><tr><td><p>a</p></td><td><p>b</p></td></tr>\
         <tr><td><p>c</p></td><td><p>d</p></td></tr></table>"
    );
}

#[test]
fn schema_accepts_a_wellformed_table() {
    let schema = s();
    let table = schema.node_type("table").unwrap();
    assert!(table.content_match().matches(&["table_row", "table_row"]));
    assert!(
        !table.content_match().matches(&["table_cell"]),
        "a cell may not sit directly in a table"
    );
    let row = schema.node_type("table_row").unwrap();
    // The `cell` group accepts both cell kinds (and a mix) in one row.
    assert!(
        row.content_match()
            .matches(&["table_header_cell", "table_cell"])
    );
    // A row may be empty (`cell*`): every column can be covered by a `rowspan`
    // cell from a row above (e.g. after merging a full-width rectangle).
    assert!(row.content_match().matches(&[]), "an empty row is allowed");
    assert!(
        schema
            .node_type("table_cell")
            .unwrap()
            .content_match()
            .matches(&["paragraph"])
    );
    // A table is a block, so it can be inserted wherever block content goes.
    assert!(
        schema
            .node_type("doc")
            .unwrap()
            .content_match()
            .accepts("table")
    );
}

#[test]
fn table_round_trips_through_html() {
    let schema = s();
    let html = "<table><tr><td><p>a</p></td><td><p>b</p></td></tr></table>";
    assert_eq!(reserialize_via_slice(&schema, html), html);
}

#[test]
fn table_colspan_rowspan_round_trip() {
    // `colspan`/`rowspan` must survive both parse (the `filter_attributes`
    // whitelist) and serialize (`block_tags`) — without them a merged cell
    // silently un-merges, which the CSS-grid view then can't render.
    let schema = s();
    // (The rowspan needs a row to span into: one past the table's last
    // row is cut at import, as Chrome cuts it — #1176.)
    let html = "<table><tr><th colspan=\"2\"><p>h</p></th></tr>\
                <tr><td rowspan=\"2\"><p>a</p></td><td><p>b</p></td></tr>\
                <tr><td><p>c</p></td></tr></table>";
    assert_eq!(reserialize_via_slice(&schema, html), html);
    // And the parsed model actually carries the spans.
    let slice = slice_from_html(&schema, html).unwrap();
    let table = slice.content.child(0);
    let header_cell = table.content().child(0).content().child(0);
    assert_eq!(header_cell.attrs().get_int("colspan"), Some(2));
    let span_cell = table.content().child(1).content().child(0);
    assert_eq!(span_cell.attrs().get_int("rowspan"), Some(2));
}
