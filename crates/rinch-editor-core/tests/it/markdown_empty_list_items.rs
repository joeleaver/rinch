//! Empty list items and blank lines inside list items, in the Markdown writer.
//!
//! An item holding one empty paragraph (what Enter on an empty line of a list
//! leaves) wrote nothing at all, not even its marker: `- a`, an empty item,
//! `- b` came out as `- a\n- b`, and an ordered list that opened with an empty
//! item came out numbered from 2. And a blank line inside an item (between a
//! paragraph and a nested list) was written with the item's indent, leaving
//! trailing spaces on it.

use rinch_editor_core::serialize::{doc_from_markdown_strict, doc_to_markdown};
use rinch_editor_core::{AttrValue, Attrs, Fragment, Node, Schema};

fn n(s: &Schema, name: &str, kids: Vec<Node>) -> Node {
    // An ordered list's `start` as the reader sets it.
    let attrs = if name == "ordered_list" {
        Attrs::from_iter([("start", AttrValue::Int(1))])
    } else {
        Attrs::new()
    };
    s.create_node(name, attrs, Fragment::from_children(kids))
        .unwrap()
}

fn p(s: &Schema, text: &str) -> Node {
    if text.is_empty() {
        n(s, "paragraph", vec![])
    } else {
        n(s, "paragraph", vec![s.text(text).unwrap()])
    }
}

fn li(s: &Schema, kids: Vec<Node>) -> Node {
    n(s, "list_item", kids)
}

/// Write `d`, read it back strictly, require the same document and a second
/// write that changes nothing, and no line ending in a space. Returns the
/// Markdown.
fn rt(s: &Schema, d: &Node) -> String {
    let md = doc_to_markdown(d);
    let back = doc_from_markdown_strict(s, &md)
        .unwrap_or_else(|e| panic!("strict read of {md:?} failed: {e}"));
    assert_eq!(&back, d, "round trip through {md:?}");
    assert_eq!(doc_to_markdown(&back), md, "second write of {md:?}");
    assert!(
        md.lines().all(|l| !l.ends_with(' ')),
        "trailing space in {md:?}"
    );
    md
}

#[test]
fn an_empty_bullet_item_keeps_its_marker() {
    let s = Schema::starter_kit();
    let d = n(
        &s,
        "doc",
        vec![n(
            &s,
            "bullet_list",
            vec![
                li(&s, vec![p(&s, "a")]),
                li(&s, vec![p(&s, "")]),
                li(&s, vec![p(&s, "b")]),
            ],
        )],
    );
    assert_eq!(rt(&s, &d), "- a\n-\n- b");
}

#[test]
fn an_ordered_list_opening_with_an_empty_item_is_numbered_from_its_start() {
    let s = Schema::starter_kit();
    let nested = n(&s, "bullet_list", vec![li(&s, vec![p(&s, "x")])]);
    let d = n(
        &s,
        "doc",
        vec![n(
            &s,
            "ordered_list",
            vec![li(&s, vec![p(&s, "")]), li(&s, vec![nested])],
        )],
    );
    assert_eq!(rt(&s, &d), "1.\n2. - x");
}

#[test]
fn a_list_of_one_empty_item_is_kept() {
    let s = Schema::starter_kit();
    for list in ["bullet_list", "ordered_list"] {
        let d = n(&s, "doc", vec![n(&s, list, vec![li(&s, vec![p(&s, "")])])]);
        rt(&s, &d);
    }
}

#[test]
fn blank_lines_inside_an_item_carry_no_indent() {
    let s = Schema::starter_kit();
    let deep = n(&s, "bullet_list", vec![li(&s, vec![p(&s, "deep")])]);
    let inner = n(
        &s,
        "ordered_list",
        vec![li(&s, vec![p(&s, "one"), deep]), li(&s, vec![p(&s, "two")])],
    );
    let d = n(
        &s,
        "doc",
        vec![n(
            &s,
            "bullet_list",
            vec![li(&s, vec![p(&s, "a"), inner]), li(&s, vec![p(&s, "b")])],
        )],
    );
    assert_eq!(rt(&s, &d), "- a\n\n  1. one\n\n     - deep\n  2. two\n- b");
}
