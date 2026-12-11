//! Integer attrs at the edge of `i64` (#3335).
//!
//! yrs 0.28 writes `i64::MAX` as the float 2^63, the same bytes as a foreign float
//! 2^63, a number one past every `i64`; reading those bytes used to give back
//! `i64::MAX` through `Number::as_i64`'s saturating cast. The projection now refuses
//! that number on both sides (`src/attr_value.rs`): a model holding an `i64::MAX` attr
//! is not written, whether the attr is a node's, a mark's or an inline atom's, and
//! nothing reaches the CRDT; every other integer, `i64::MAX - 1` and `i64::MIN`
//! included, goes through a snapshot unchanged.

use rinch_editor_collab::{CollabDoc, CollabError};
use rinch_editor_core::{AttrValue, Attrs, Fragment, Mark, Node, Schema};

fn doc_of(schema: &Schema, blocks: Vec<Node>) -> Node {
    schema
        .branch("doc", Fragment::from_children(blocks))
        .unwrap()
}

fn para_of(schema: &Schema, children: Vec<Node>) -> Node {
    schema
        .branch("paragraph", Fragment::from_children(children))
        .unwrap()
}

/// An ordered list starting at `start`, holding one item of `text`.
fn list_from(schema: &Schema, start: i64, text: &str) -> Node {
    let para = para_of(schema, vec![schema.text(text).unwrap()]);
    let item = schema
        .branch("list_item", Fragment::from_node(para))
        .unwrap();
    schema
        .create_node(
            "ordered_list",
            Attrs::new().with("start", start),
            Fragment::from_node(item),
        )
        .unwrap()
}

/// A paragraph whose text carries a link mark with an integer attr `n`.
fn linked(schema: &Schema, n: i64) -> Node {
    let link = Mark::new(
        schema.mark_type("link").unwrap().clone(),
        Attrs::new()
            .with("href", AttrValue::from("https://example.test/"))
            .with("n", n),
    );
    para_of(
        schema,
        vec![schema.text("see").unwrap().with_marks(vec![link])],
    )
}

/// A paragraph holding an image with an integer attr `n`.
fn image_with(schema: &Schema, n: i64) -> Node {
    let image = schema
        .create_node(
            "image",
            Attrs::new()
                .with("src", AttrValue::from("cat.png"))
                .with("n", n),
            Fragment::empty(),
        )
        .unwrap();
    para_of(schema, vec![schema.text("a").unwrap(), image])
}

/// A heading whose integer `level` is `n`. Out of the schema's range for the editor,
/// but a node attr all the same, which is what the projection is asked to carry.
fn heading(schema: &Schema, n: i64) -> Node {
    schema
        .create_node(
            "heading",
            Attrs::new().with("level", n),
            Fragment::from_node(schema.text("h").unwrap()),
        )
        .unwrap()
}

/// A one-cell table whose cell carries an integer attr `n`.
fn table_with(schema: &Schema, n: i64) -> Node {
    let para = para_of(schema, vec![schema.text("c").unwrap()]);
    let cell = schema
        .create_node(
            "table_cell",
            Attrs::new().with("n", n),
            Fragment::from_node(para),
        )
        .unwrap();
    let row = schema
        .branch("table_row", Fragment::from_node(cell))
        .unwrap();
    schema.branch("table", Fragment::from_node(row)).unwrap()
}

/// One block for each place an attr lives: a container, a textblock, a mark, an
/// inline atom and a table cell.
fn every_place(schema: &Schema, n: i64) -> [Node; 5] {
    [
        list_from(schema, n, "x"),
        heading(schema, n),
        linked(schema, n),
        image_with(schema, n),
        table_with(schema, n),
    ]
}

fn assert_refused(result: Result<impl std::fmt::Debug, CollabError>) {
    match result {
        Err(CollabError::Unsupported(msg)) => assert!(msg.contains("i64::MAX"), "{msg}"),
        other => panic!("expected the i64::MAX attr refused, got {other:?}"),
    }
}

#[test]
fn an_i64_max_attr_is_refused_before_it_is_written() {
    let s = Schema::starter_kit();
    for block in every_place(&s, i64::MAX) {
        assert_refused(CollabDoc::from_doc(&doc_of(&s, vec![block])));
    }
}

/// A local change that brings in an `i64::MAX` attr fails before its write
/// transaction opens: the CRDT is left as it was, its state vector included.
#[test]
fn a_change_to_i64_max_leaves_the_crdt_untouched() {
    let s = Schema::starter_kit();
    let before = doc_of(&s, vec![list_from(&s, 3, "x")]);
    let mut cdoc = CollabDoc::from_doc(&before).unwrap();
    let saved = cdoc.save();
    let state = cdoc.state_vector();
    for block in every_place(&s, i64::MAX) {
        assert_refused(cdoc.project_change(&before, &doc_of(&s, vec![block])));
        assert_eq!(cdoc.save(), saved);
        assert_eq!(cdoc.state_vector(), state);
    }
}

/// The integers either side of the refused one travel exactly, in every place but a
/// mark. (The starter kit's `link` keeps only the attrs it declares when the read-back
/// rebuilds it, and none is an integer; the mark value's integers are
/// `src/attr_value.rs`'s unit tests.)
#[test]
fn the_integers_beside_it_round_trip_through_a_snapshot() {
    let s = Schema::starter_kit();
    for n in [i64::MAX - 1, i64::MIN, i64::MIN + 1] {
        let [list, heading, _linked, image, table] = every_place(&s, n);
        let doc = doc_of(&s, vec![list, heading, image, table]);
        let cdoc = CollabDoc::from_doc(&doc).unwrap();
        let peer = CollabDoc::load(&cdoc.save()).unwrap();
        assert_eq!(peer.to_doc(&s).unwrap(), doc, "{n}");
    }
}
