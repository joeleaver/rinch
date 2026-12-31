//! #4007: undoing my insert of several blocks that a peer has typed into takes back what is
//! mine and leaves the peer's words, each in a cell or paragraph of its own.

use std::rc::Rc;

use rinch_editor_core::serialize::{node_to_html, slice_from_html};
use rinch_editor_core::{EditorState, Node, Pos, Schema, Selection, Slice, default_plugins};

/// In which textblock a peer types, how far into it, and what.
type Typed = (usize, usize, &'static str);

/// Where the `n`th textblock's text starts.
fn block(doc: &Node, n: usize) -> usize {
    let mut starts = Vec::new();
    doc.nodes_between(0, doc.content_size(), &mut |node: &Node, at, _| {
        if node.is_textblock() {
            starts.push(at + 1);
        }
        true
    });
    starts[n]
}

/// All the text of `node`.
fn words(node: &Node) -> String {
    let inside = node.content().children().iter().map(words);
    node.text().map_or_else(|| inside.collect(), str::to_string)
}

/// I put `mine` between the paragraphs `x` and `y`, which stand in `around`; a peer types each of
/// `theirs`; I undo, redo, and undo again. The document after the first undo.
fn undone(around: (&str, &str), mine: &str, theirs: &[Typed]) -> String {
    let schema = Rc::new(Schema::starter_kit());
    let slice = |html: &str| slice_from_html(&schema, html).unwrap().content.clone();
    let start = format!("{}<p>x</p><p>y</p>{}", around.0, around.1);
    let doc = schema.branch("doc", slice(&start)).unwrap();
    let mut state = EditorState::create(schema.clone(), doc, default_plugins());
    let after_x = block(&state.doc, 0) + 2;
    let mut tr = state.tr();
    tr.replace(after_x, after_x, Slice::new(slice(mine), 0, 0))
        .unwrap();
    state = state.apply(tr);
    for &(n, offset, text) in theirs {
        let mut tr = state.tr();
        let at = block(&state.doc, n) + offset;
        tr.set_selection(Selection::cursor(Pos(at)));
        tr.insert_text(text).unwrap();
        tr.set_add_to_history(false);
        state = state.apply(tr);
    }
    let before = state.doc.clone();
    state = state.run("undo").expect("undoes");
    let undone = node_to_html(&state.doc);
    state = state.run("redo").expect("redoes");
    assert_eq!(words(&state.doc), words(&before), "redone");
    state = state.run("undo").expect("undoes again");
    assert_eq!(node_to_html(&state.doc), undone, "undone again");
    undone
}

#[test]
fn a_peers_words_in_two_blocks_of_mine_stay_apart() {
    let table = "<table><tr><td><p>a</p></td><td><p>b</p></td></tr>\
                 <tr><td><p>c</p></td><td><p>d</p></td></tr></table>";
    let cases: [(&str, &[Typed], &str); 5] = [
        (
            "<p>one</p><p>two</p>",
            &[(1, 1, "P"), (2, 1, "Q")],
            "<p>P</p><p>Q</p>",
        ),
        // A paragraph no peer typed into goes whole.
        (
            "<p>one</p><p>two</p><p>three</p>",
            &[(1, 1, "P"), (3, 1, "Q")],
            "<p>P</p><p>Q</p>",
        ),
        (
            "<ul><li><p>one</p></li><li><p>two</p></li></ul>",
            &[(1, 1, "P"), (2, 1, "Q")],
            "<ul><li><p>P</p></li><li><p>Q</p></li></ul>",
        ),
        (
            table,
            &[(1, 0, "P"), (2, 0, "Q"), (3, 0, "R"), (4, 0, "S")],
            "<table><tr><td><p>P</p></td><td><p>Q</p></td></tr>\
             <tr><td><p>R</p></td><td><p>S</p></td></tr></table>",
        ),
        // The grid is made whole again round the cells that are left.
        (
            table,
            &[(1, 0, "P"), (2, 0, "Q"), (3, 0, "R")],
            "<table><tr><td><p>P</p></td><td><p>Q</p></td></tr>\
             <tr><td><p>R</p></td><td><p></p></td></tr></table>",
        ),
    ];
    // At the top level, and in a table's cell: my own table is then a nested one, and its grid is
    // made whole all the same (it was left ragged there, which sharing refuses).
    let in_a_cell = ("<table><tr><td>", "</td><td><p>z</p></td></tr></table>");
    for around in [("", ""), in_a_cell] {
        for (mine, theirs, left) in cases {
            let (before, after) = around;
            assert_eq!(
                undone(around, mine, theirs),
                format!("{before}<p>x</p>{left}<p>y</p>{after}")
            );
        }
    }
}
