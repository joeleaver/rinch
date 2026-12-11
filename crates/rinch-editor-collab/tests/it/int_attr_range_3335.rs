//! Integer attrs at the edge of `i64` (#3335).
//!
//! yrs 0.28 writes `i64::MAX` as the float 2^63, the same bytes a foreign writer
//! produces for the float 2^63; the projection reads that float as `i64::MAX`
//! (`src/attr_value.rs`), so an `i64::MAX` attr travels like every other integer,
//! whether it is a node's, a mark's or an inline atom's, and a document saved with one
//! loads.

use rinch_editor_collab::CollabDoc;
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

/// Every integer at the edge of `i64`, `i64::MAX` among them, goes through a snapshot
/// and back unchanged, in every place but a mark. (The starter kit's `link` keeps only
/// the attrs it declares when the read-back rebuilds it, and none is an integer; the
/// mark value's integers are `src/attr_value.rs`'s unit tests, and an inline atom's,
/// which rides a mark, is the image here.)
#[test]
fn edge_integers_round_trip_through_a_snapshot() {
    let s = Schema::starter_kit();
    for n in [i64::MAX, i64::MAX - 1, i64::MIN, i64::MIN + 1] {
        let [list, heading, _linked, image, table] = every_place(&s, n);
        let doc = doc_of(&s, vec![list, heading, image, table]);
        let cdoc = CollabDoc::from_doc(&doc).unwrap();
        assert_eq!(cdoc.to_doc(&s).unwrap(), doc, "{n}, before the bytes");
        let peer = CollabDoc::load(&cdoc.save()).unwrap();
        assert_eq!(peer.to_doc(&s).unwrap(), doc, "{n}, through the bytes");
    }
}

/// A local change to an `i64::MAX` attr is written, in every place, and a peer that
/// applies the update reads the same document.
#[test]
fn a_change_to_i64_max_reaches_a_peer() {
    let s = Schema::starter_kit();
    let before = doc_of(&s, vec![list_from(&s, 3, "x")]);
    for (i, block) in every_place(&s, i64::MAX).into_iter().enumerate() {
        let mut cdoc = CollabDoc::from_doc(&before).unwrap();
        let mut peer = CollabDoc::load(&cdoc.save()).unwrap();
        let sv = peer.state_vector();
        let after = doc_of(&s, vec![block]);
        cdoc.project_change(&before, &after).unwrap();
        peer.apply_update(&cdoc.diff_since(&sv)).unwrap();
        let got = peer.to_doc(&s).unwrap();
        assert_eq!(got, cdoc.to_doc(&s).unwrap(), "place {i}");
        if i != 2 {
            // Not the link mark, whose undeclared `n` the read-back drops.
            assert_eq!(got, after, "place {i}");
        }
    }
}

/// A document saved with an `i64::MAX` attr in every place: an ordered list's `start`,
/// a heading's `level`, a link mark's `n`, an image's `n` and a table cell's `n`
/// (`every_place(&s, i64::MAX)`). The three node attrs (list, heading, cell) are stored
/// as the float32 2^63 (`7c 5f 00 00 00`); the mark's and the image's `@atom` value are
/// formatting values, which yrs 0.28 writes as JSON text (`9223372036854775807`), and
/// read back as `Number::Int(i64::MAX)`. So the float path is pinned here for node
/// attrs; for a mark's value it is `src/attr_value.rs`'s unit tests. The write path is the one every build since the move to yrs 0.28 has used, before
/// #3357 refused the value and after this undid that, so these are the bytes such
/// documents hold.
const SAVED: &[u8] = include_bytes!("../fixtures/i64_max_attrs_3335.ydoc");

/// A saved document holding `i64::MAX` attrs loads, and reads them back as `i64::MAX`:
/// none fails the load (the mark and the inline atom refused it) or is dropped (the node
/// attrs skipped it).
#[test]
fn a_saved_document_with_i64_max_attrs_loads() {
    let s = Schema::starter_kit();
    let got = CollabDoc::load(SAVED).unwrap().to_doc(&s).unwrap();
    let [list, heading, linked, image, table] = every_place(&s, i64::MAX);
    // The link mark's undeclared `n` is dropped by the starter kit's rebuild of the
    // mark, after the read: compare it with this build's own read-back of it.
    let linked = CollabDoc::from_doc(&doc_of(&s, vec![linked]))
        .unwrap()
        .to_doc(&s)
        .unwrap()
        .child(0)
        .clone();
    assert_eq!(got, doc_of(&s, vec![list, heading, linked, image, table]));
}
