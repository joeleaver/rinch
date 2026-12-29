//! Tables: GFM pipe tables, and the HTML tables everything else is written as.

use super::*;

pub(super) fn cell(
    schema: &Schema,
    header: bool,
    blocks: Vec<Node>,
    span: Option<(i64, i64)>,
) -> Node {
    let mut attrs = Attrs::new();
    if let Some((c, r)) = span {
        if c != 1 {
            attrs = attrs.with("colspan", AttrValue::Int(c));
        }
        if r != 1 {
            attrs = attrs.with("rowspan", AttrValue::Int(r));
        }
    }
    let name = if header {
        "table_header_cell"
    } else {
        "table_cell"
    };
    node(schema, name, attrs, blocks)
}

pub(super) fn text_cell(schema: &Schema, header: bool, text: &str) -> Node {
    let inline = if text.is_empty() {
        vec![]
    } else {
        vec![t(schema, text, &[])]
    };
    cell(schema, header, vec![para(schema, inline)], None)
}

pub(super) fn row(schema: &Schema, cells: Vec<Node>) -> Node {
    node(schema, "table_row", Attrs::new(), cells)
}

pub(super) fn table(schema: &Schema, rows: Vec<Node>) -> Node {
    node(schema, "table", Attrs::new(), rows)
}

#[test]
fn gfm_table_reads_into_table_nodes() {
    let schema = s();
    let md = "| Name | Qty |\n| :--- | ---: |\n| apple | 3 |\n| **pear** |  |";
    let d = doc_from_markdown_strict(&schema, md).unwrap();
    let tb = d.child(0);
    assert_eq!(tb.type_name(), "table");
    assert_eq!(tb.child_count(), 3);
    assert_eq!(tb.child(0).child(0).type_name(), "table_header_cell");
    assert_eq!(tb.child(1).child(0).type_name(), "table_cell");
    let qty = tb.child(1).child(1).child(0);
    assert_eq!(qty.type_name(), "paragraph");
    assert_eq!(qty.attrs().get_str("text_align"), Some("right"));
    assert_eq!(qty.child(0).text(), Some("3"));
    // `:---` is an explicit left (#2210).
    let apple = tb.child(1).child(0).child(0);
    assert_eq!(apple.attrs().get_str("text_align"), Some("left"));
    let pear = tb.child(2).child(0).child(0).child(0);
    assert_eq!(pear.marks()[0].type_name(), "bold");
    // An empty cell still holds a paragraph.
    assert_eq!(tb.child(2).child(1).child(0).child_count(), 0);
    let out = doc_to_markdown(&d);
    assert_eq!(
        out,
        "| Name | Qty |\n| :--- | ---: |\n| apple | 3 |\n| **pear** |  |"
    );
    rt(&schema, &d);
}

#[test]
fn plain_table_with_header_round_trips_as_pipes() {
    let schema = s();
    let d = doc(
        &schema,
        vec![table(
            &schema,
            vec![
                row(
                    &schema,
                    vec![text_cell(&schema, true, "a"), text_cell(&schema, true, "b")],
                ),
                row(
                    &schema,
                    vec![
                        text_cell(&schema, false, "1"),
                        text_cell(&schema, false, "2"),
                    ],
                ),
            ],
        )],
    );
    assert_eq!(rt(&schema, &d), "| a | b |\n| --- | --- |\n| 1 | 2 |");
}

/// A column whose header is an explicit left (`:---`) and whose body cell
/// is unset has no delimiter that says so: it falls back to HTML (#2210).
#[test]
fn a_column_mixing_left_and_unset_is_an_html_table() {
    let schema = s();
    let read = doc_from_markdown_strict(&schema, "| a |\n| :--- |\n| 1 |").unwrap();
    let header = read.child(0).child(0).clone();
    let d = doc(
        &schema,
        vec![table(
            &schema,
            vec![header, row(&schema, vec![text_cell(&schema, false, "1")])],
        )],
    );
    let md = doc_to_markdown(&d);
    assert!(md.contains("<table"), "{md:?}");
    assert!(md.contains(r#"style="text-align:left""#), "{md:?}");
}

#[test]
fn pipes_in_cells_are_escaped() {
    let schema = s();
    let code = mark(&schema, "code", &[]);
    let link = mark(&schema, "link", &[("href", "https://x.org/?a|b")]);
    let d = doc(
        &schema,
        vec![table(
            &schema,
            vec![
                row(
                    &schema,
                    vec![
                        text_cell(&schema, true, "a | b"),
                        text_cell(&schema, true, "c"),
                    ],
                ),
                row(
                    &schema,
                    vec![
                        cell(
                            &schema,
                            false,
                            vec![para(&schema, vec![t(&schema, "x|y", &[&code])])],
                            None,
                        ),
                        cell(
                            &schema,
                            false,
                            vec![para(&schema, vec![t(&schema, "l|k", &[&link])])],
                            None,
                        ),
                    ],
                ),
            ],
        )],
    );
    let md = rt(&schema, &d);
    assert!(md.starts_with("| a \\| b | c |"), "{md}");
}

#[test]
fn merged_cells_round_trip_as_html() {
    let schema = s();
    let d = doc(
        &schema,
        vec![
            para(&schema, vec![t(&schema, "before", &[])]),
            table(
                &schema,
                vec![
                    row(
                        &schema,
                        vec![cell(
                            &schema,
                            true,
                            vec![para(&schema, vec![t(&schema, "wide", &[])])],
                            Some((2, 1)),
                        )],
                    ),
                    row(
                        &schema,
                        vec![
                            cell(
                                &schema,
                                false,
                                vec![para(&schema, vec![t(&schema, "tall", &[])])],
                                Some((1, 2)),
                            ),
                            text_cell(&schema, false, "x"),
                        ],
                    ),
                    row(&schema, vec![text_cell(&schema, false, "y")]),
                ],
            ),
            para(&schema, vec![t(&schema, "after", &[])]),
        ],
    );
    let md = rt(&schema, &d);
    assert!(md.contains("<th colspan=\"2\">"), "{md}");
    assert!(md.contains("<td rowspan=\"2\">"), "{md}");
}

#[test]
fn tables_that_are_not_pipe_tables_round_trip_as_html() {
    let schema = s();
    let bold = mark(&schema, "bold", &[]);
    let u = mark(&schema, "underline", &[]);
    let code_block = node(
        &schema,
        "code_block",
        Attrs::new(),
        vec![t(&schema, "fn a() {}\n\nfn b() {}", &[])],
    );
    let list = node(
        &schema,
        "bullet_list",
        Attrs::new(),
        vec![node(
            &schema,
            "list_item",
            Attrs::new(),
            vec![para(&schema, vec![t(&schema, "item", &[])])],
        )],
    );
    let hard_break = node(&schema, "hard_break", Attrs::new(), vec![]);
    let d = doc(
        &schema,
        vec![
            // No header row.
            table(
                &schema,
                vec![row(
                    &schema,
                    vec![
                        text_cell(&schema, false, "a"),
                        text_cell(&schema, false, "b"),
                    ],
                )],
            ),
            // Several blocks in a cell, a code block with a blank line, marks.
            table(
                &schema,
                vec![
                    row(&schema, vec![text_cell(&schema, true, "h")]),
                    row(
                        &schema,
                        vec![cell(
                            &schema,
                            false,
                            vec![
                                para(
                                    &schema,
                                    vec![t(&schema, "x ", &[&bold]), t(&schema, "<y> & z", &[&u])],
                                ),
                                code_block,
                                list,
                            ],
                            None,
                        )],
                    ),
                ],
            ),
            // A hard break in a cell.
            table(
                &schema,
                vec![
                    row(&schema, vec![text_cell(&schema, true, "h")]),
                    row(
                        &schema,
                        vec![cell(
                            &schema,
                            false,
                            vec![para(
                                &schema,
                                vec![t(&schema, "a", &[]), hard_break, t(&schema, "b", &[])],
                            )],
                            None,
                        )],
                    ),
                ],
            ),
        ],
    );
    let md = rt(&schema, &d);
    assert_eq!(md.matches("<table>").count(), 3, "{md}");
    assert!(
        !md.contains("\n\n<tr>"),
        "no blank line inside an HTML block: {md}"
    );
}
