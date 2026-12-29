//! The Markdown reader and writer, tested through the public functions: most
//! tests read, write and read again.

mod app_marks;
mod escaping;
mod lists;
mod marks;
mod strict;
mod tables;

use super::*;
use crate::model::{AttrValue, Attrs, Fragment, Mark, Node};
use crate::schema::Schema;

fn s() -> Schema {
    Schema::starter_kit()
}

#[test]
fn heading_round_trips() {
    let schema = s();
    let doc = doc_from_markdown(&schema, "## Title").unwrap();
    let h = doc.child(0);
    assert_eq!(h.type_name(), "heading");
    assert_eq!(h.attrs().get_int("level"), Some(2));
    assert_eq!(h.child(0).text(), Some("Title"));
    assert_eq!(doc_to_markdown(&doc), "## Title");
}

#[test]
fn bold_and_italic() {
    let schema = s();
    let doc = doc_from_markdown(&schema, "This is **bold** and *italic*.").unwrap();
    let md = doc_to_markdown(&doc);
    assert!(md.contains("**bold**"), "{md}");
    assert!(md.contains("*italic*"), "{md}");
}

#[test]
fn nested_bullet_list_structure() {
    let schema = s();
    let doc = doc_from_markdown(&schema, "- one\n- two").unwrap();
    // doc > bullet_list > [list_item > paragraph > text] x2
    let list = doc.child(0);
    assert_eq!(list.type_name(), "bullet_list");
    assert_eq!(list.child_count(), 2);
    let item0 = list.child(0);
    assert_eq!(item0.type_name(), "list_item");
    assert_eq!(item0.child(0).type_name(), "paragraph");
    assert_eq!(item0.child(0).child(0).text(), Some("one"));
    // round-trips to bullets
    let md = doc_to_markdown(&doc);
    assert!(md.contains("- one"), "{md}");
    assert!(md.contains("- two"), "{md}");
}

#[test]
fn ordered_list_start_and_numbering() {
    let schema = s();
    let doc = doc_from_markdown(&schema, "3. a\n4. b").unwrap();
    let list = doc.child(0);
    assert_eq!(list.type_name(), "ordered_list");
    assert_eq!(list.attrs().get_int("start"), Some(3));
    let md = doc_to_markdown(&doc);
    assert!(md.contains("3. a"), "{md}");
    assert!(md.contains("4. b"), "{md}");
}

#[test]
fn code_block_with_language() {
    let schema = s();
    let doc = doc_from_markdown(&schema, "```rust\nfn main() {}\n```").unwrap();
    let cb = doc.child(0);
    assert_eq!(cb.type_name(), "code_block");
    assert_eq!(cb.attrs().get_str("language"), Some("rust"));
    assert_eq!(cb.child(0).text(), Some("fn main() {}"));
    let md = doc_to_markdown(&doc);
    assert!(md.contains("```rust"), "{md}");
    assert!(md.contains("fn main() {}"), "{md}");
}

#[test]
fn blockquote_structure_and_prefix() {
    let schema = s();
    let doc = doc_from_markdown(&schema, "> quoted text").unwrap();
    let bq = doc.child(0);
    assert_eq!(bq.type_name(), "blockquote");
    assert_eq!(bq.child(0).type_name(), "paragraph");
    assert_eq!(bq.child(0).child(0).text(), Some("quoted text"));
    let md = doc_to_markdown(&doc);
    assert!(md.contains("> quoted text"), "{md}");
}

#[test]
fn link_round_trips() {
    let schema = s();
    let doc = doc_from_markdown(&schema, "[click](https://example.com)").unwrap();
    let text = doc.child(0).child(0);
    assert_eq!(text.text(), Some("click"));
    assert!(
        text.marks()
            .iter()
            .any(|m| m.type_name() == "link"
                && m.attrs.get_str("href") == Some("https://example.com")),
        "marks: {:?}",
        text.marks()
    );
    let md = doc_to_markdown(&doc);
    assert!(md.contains("[click](https://example.com)"), "{md}");
}

#[test]
fn horizontal_rule() {
    let schema = s();
    let doc = doc_from_markdown(&schema, "---").unwrap();
    assert_eq!(doc.child(0).type_name(), "horizontal_rule");
    assert_eq!(doc_to_markdown(&doc), "---");
}

#[test]
fn image_round_trips() {
    let schema = s();
    let doc = doc_from_markdown(&schema, "![logo](a.png)").unwrap();
    let img = doc.child(0).child(0);
    assert_eq!(img.type_name(), "image");
    assert_eq!(img.attrs().get_str("src"), Some("a.png"));
    assert_eq!(img.attrs().get_str("alt"), Some("logo"));
    let md = doc_to_markdown(&doc);
    assert!(md.contains("![logo](a.png)"), "{md}");
}

/// A GFM image `![alt](src)` has nowhere to put an image's data
/// attributes or `width`: it is written without them (in a table written
/// as HTML they are kept — `an_image_in_an_html_table_keeps_data_attrs_and_width`).
#[test]
fn an_images_data_attrs_and_width_are_not_written() {
    let schema = s();
    let img = schema
        .create_node(
            "image",
            Attrs::from_iter([
                ("src", AttrValue::from("a.png")),
                ("alt", AttrValue::from("logo")),
                ("data-ref", AttrValue::from("r1")),
                ("width", AttrValue::Int(320)),
            ]),
            Fragment::empty(),
        )
        .unwrap();
    let para = schema
        .branch("paragraph", Fragment::from_node(img))
        .unwrap();
    let doc = schema.branch("doc", Fragment::from_node(para)).unwrap();
    assert_eq!(doc_to_markdown(&doc), "![logo](a.png)");
}

#[test]
fn empty_input_is_one_empty_paragraph() {
    let schema = s();
    let doc = doc_from_markdown(&schema, "").unwrap();
    assert_eq!(doc.child_count(), 1);
    assert_eq!(doc.child(0).type_name(), "paragraph");
}

#[test]
fn inline_code() {
    let schema = s();
    let doc = doc_from_markdown(&schema, "use `Vec` here").unwrap();
    let para = doc.child(0);
    let has_code = para
        .content()
        .children()
        .iter()
        .any(|n| n.marks().iter().any(|m| m.type_name() == "code"));
    assert!(has_code, "expected a code-marked run");
    assert!(doc_to_markdown(&doc).contains("`Vec`"));
}

#[test]
fn javascript_link_is_dropped() {
    let schema = s();
    let doc = doc_from_markdown(&schema, "[click](javascript:alert(1))").unwrap();
    let text = doc.child(0).child(0);
    assert_eq!(text.text(), Some("click"));
    assert!(
        text.marks().is_empty(),
        "javascript: link must not enter the model, got {:?}",
        text.marks()
    );
}

#[test]
fn javascript_image_is_dropped() {
    let schema = s();
    let doc = doc_from_markdown(&schema, "![x](javascript:alert(1))").unwrap();
    // No image node should exist; the alt text must not leak as a stray run.
    let has_image = doc
        .child(0)
        .content()
        .children()
        .iter()
        .any(|n| n.type_name() == "image");
    assert!(!has_image, "javascript: image must be dropped");
}

// ── helpers for the round-trip tests ──

fn mark(schema: &Schema, name: &str, attrs: &[(&str, &str)]) -> Mark {
    let mt = schema.mark_type(name).unwrap();
    let attrs = Attrs::from_iter(
        attrs
            .iter()
            .map(|(k, v)| (*k, AttrValue::from(v.to_string()))),
    );
    Mark::new(mt.clone(), mt.compute_attrs(&attrs).unwrap())
}

fn marks(list: &[&Mark]) -> Vec<Mark> {
    let mut set: Vec<Mark> = Vec::new();
    for m in list {
        set = m.add_to_set(&set);
    }
    set
}

fn t(schema: &Schema, text: &str, m: &[&Mark]) -> Node {
    schema.text_with_marks(text, marks(m)).unwrap()
}

fn node(schema: &Schema, name: &str, attrs: Attrs, children: Vec<Node>) -> Node {
    schema
        .create_node(name, attrs, Fragment::from_children(children))
        .unwrap()
}

fn para(schema: &Schema, inline: Vec<Node>) -> Node {
    node(schema, "paragraph", Attrs::new(), inline)
}

fn doc(schema: &Schema, blocks: Vec<Node>) -> Node {
    node(schema, "doc", Attrs::new(), blocks)
}

/// Write `d`, read it back strictly, and require the same document.
fn rt(schema: &Schema, d: &Node) -> String {
    let md = doc_to_markdown(d);
    let back = doc_from_markdown_strict(schema, &md)
        .unwrap_or_else(|e| panic!("strict read of {md:?} failed: {e}"));
    assert_eq!(&back, d, "round trip through {md:?}");
    // And writing again changes nothing.
    assert_eq!(doc_to_markdown(&back), md);
    md
}

fn all_marks(schema: &Schema) -> Vec<(Mark, &'static str, &'static str)> {
    vec![
        (mark(schema, "bold", &[]), "**", "**"),
        (mark(schema, "italic", &[]), "*", "*"),
        (mark(schema, "strike", &[]), "~~", "~~"),
        (mark(schema, "underline", &[]), "<u>", "</u>"),
        (mark(schema, "highlight", &[]), "<mark>", "</mark>"),
        (
            mark(schema, "highlight", &[("color", "#ffee00")]),
            "<mark style=\"background-color:#ffee00\">",
            "</mark>",
        ),
        (
            mark(schema, "text_color", &[("color", "#c0392b")]),
            "<span style=\"color:#c0392b\">",
            "</span>",
        ),
        (mark(schema, "subscript", &[]), "<sub>", "</sub>"),
        (mark(schema, "superscript", &[]), "<sup>", "</sup>"),
        (
            mark(schema, "link", &[("href", "https://example.com/a")]),
            "[",
            "](https://example.com/a)",
        ),
    ]
}
