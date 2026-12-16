use super::*;
use rinch_editor_core::{Pos, Schema};
use std::rc::Rc;

fn doc(schema: &Rc<Schema>, paragraphs: &[&str]) -> Node {
    let blocks: Vec<Node> = paragraphs
        .iter()
        .map(|text| {
            let content = if text.is_empty() {
                Fragment::empty()
            } else {
                Fragment::from_node(schema.text(text).unwrap())
            };
            schema.branch("paragraph", content).unwrap()
        })
        .collect();
    schema
        .branch("doc", Fragment::from_children(blocks))
        .unwrap()
}

fn state_with_cursor(schema: &Rc<Schema>, paragraphs: &[&str], cursor: usize) -> EditorState {
    let state = EditorState::create(schema.clone(), doc(schema, paragraphs), vec![]);
    let mut tr = state.tr();
    tr.set_selection(Selection::cursor(Pos(cursor)));
    state.apply(tr)
}

fn head_after(state: &EditorState, target: &Node) -> usize {
    let tr = build_remote_transaction(state, target)
        .unwrap()
        .expect("the document changed");
    state.apply(tr).selection.head().0
}

/// A peer backspaces at the end of the line this caret is at the end of: the
/// caret stays at the end of that line. It used to be carried to the end of the
/// replaced range and re-anchored from there, which is the start of the *next*
/// paragraph whenever there is one.
#[test]
fn a_peer_deleting_before_the_caret_in_its_own_paragraph_keeps_it_there() {
    let schema = Rc::new(Schema::starter_kit());
    // "Once in a while" is 15 long: content 1..=16, the caret at its end.
    let state = state_with_cursor(&schema, &["Once in a while", "next"], 16);
    let target = doc(&schema, &["Once in a whil", "next"]);
    assert_eq!(head_after(&state, &target), 15);
}

/// A peer types earlier in the same paragraph: the caret keeps its place in the
/// text, which is one further along.
#[test]
fn a_peer_typing_before_the_caret_in_its_own_paragraph_shifts_it() {
    let schema = Rc::new(Schema::starter_kit());
    let state = state_with_cursor(&schema, &["hello world", "next"], 7); // before "world"
    let target = doc(&schema, &["oh hello world", "next"]);
    assert_eq!(head_after(&state, &target), 10);
}

/// A peer types after the caret in the same paragraph: the caret does not move.
#[test]
fn a_peer_typing_after_the_caret_in_its_own_paragraph_leaves_it() {
    let schema = Rc::new(Schema::starter_kit());
    let state = state_with_cursor(&schema, &["hello world", "next"], 3);
    let target = doc(&schema, &["hello world!", "next"]);
    assert_eq!(head_after(&state, &target), 3);
}

/// The peer rewrites the very text the caret is inside: it lands just after
/// what replaced that text.
#[test]
fn a_caret_inside_the_text_a_peer_replaced_lands_after_the_replacement() {
    let schema = Rc::new(Schema::starter_kit());
    let state = state_with_cursor(&schema, &["one two three", "next"], 7); // "one tw|o three"
    let target = doc(&schema, &["one 2 three", "next"]);
    assert_eq!(head_after(&state, &target), 6); // "one 2| three"
}

/// A range selection keeps both ends.
#[test]
fn a_selection_in_the_edited_paragraph_keeps_both_ends() {
    let schema = Rc::new(Schema::starter_kit());
    let state = EditorState::create(
        schema.clone(),
        doc(&schema, &["hello world", "next"]),
        vec![],
    );
    let mut tr = state.tr();
    tr.set_selection(Selection::text(Pos(7), Pos(12))); // "world"
    let state = state.apply(tr);
    let target = doc(&schema, &["oh hello world", "next"]);
    let tr = build_remote_transaction(&state, &target).unwrap().unwrap();
    let after = state.apply(tr);
    assert_eq!(
        (after.selection.anchor().0, after.selection.head().0),
        (10, 15)
    );
}

/// The peer splits the caret's paragraph: not a change this follows, and the
/// caret still ends up somewhere valid.
#[test]
fn a_split_paragraph_still_leaves_a_valid_caret() {
    let schema = Rc::new(Schema::starter_kit());
    let state = state_with_cursor(&schema, &["hello world"], 3);
    let target = doc(&schema, &["hello", " world"]);
    let head = head_after(&state, &target);
    assert!(head >= 1 && head <= target.content_size());
}

/// A caret in a paragraph the peer did not touch is carried by the mapping, as
/// before.
#[test]
fn a_caret_in_an_untouched_later_paragraph_shifts_with_the_document() {
    let schema = Rc::new(Schema::starter_kit());
    let state = state_with_cursor(&schema, &["hello", "next"], 9); // "n|ext"
    let target = doc(&schema, &["hello there", "next"]);
    assert_eq!(head_after(&state, &target), 15);
}

/// A peer removes a whole block. The old and new changed ranges then no longer
/// correspond index for index, so the walk that follows them in step must not
/// start: `Fragment::child` indexes a `Vec`, and reading past the end of the
/// shorter range is a panic — which on wasm takes the page down. The
/// block-count guard is the whole of what stands in front of that, and this is
/// its only pin; `a_split_paragraph_still_leaves_a_valid_caret` covers the
/// other direction, where there are *more* new blocks and no walk runs off
/// anything.
#[test]
fn a_peer_deleting_a_whole_paragraph_is_left_to_the_mapping() {
    let schema = Rc::new(Schema::starter_kit());
    let state = state_with_cursor(&schema, &["keep", "doomed"], 3); // "ke|ep"
    let target = doc(&schema, &["keep"]);
    assert_eq!(head_after(&state, &target), 3);
}

/// Two blocks change in one delta and the caret is in the **second** of them.
/// Its new home is measured against what the earlier changed blocks have
/// *become*, not against what they were — every other fixture puts the caret in
/// the first changed block, where the two are the same number and a walk that
/// accumulated the old sizes would still answer correctly.
#[test]
fn a_caret_in_a_later_changed_block_is_measured_against_the_new_earlier_block() {
    let schema = Rc::new(Schema::starter_kit());
    // "alpha" is 5 long, so its block is 7 wide and "beta" content is 8..=12;
    // the caret is at the end of "beta".
    let state = state_with_cursor(&schema, &["alpha", "beta", "tail"], 12);
    let target = doc(&schema, &["alpha rewritten", "beta!", "tail"]);
    // "alpha rewritten" is 15 long, so its block is 17 wide, and the caret keeps
    // its place at the end of "beta": 17 + 1 + 4.
    assert_eq!(head_after(&state, &target), 22);
}

/// A peer types before the caret in a line that holds an **inline atom**, which
/// the caret has to be measured *across*. `flat_units` gives the atom one unit —
/// the same single model position it occupies, and the same U+FFFC the collab
/// projection stands it up with — so the offsets on either side of it still line
/// up. Counting it as zero (or as its rendered width) would slide the caret by one
/// per picture on every keystroke a peer makes.
#[test]
fn a_caret_after_an_inline_atom_is_carried_across_it() {
    let schema = Rc::new(Schema::starter_kit());
    let line = |lead: &str| {
        let image = schema
            .create_node(
                "image",
                rinch_editor_core::Attrs::new()
                    .with("src", rinch_editor_core::AttrValue::from("cat.png")),
                Fragment::empty(),
            )
            .unwrap();
        let para = schema
            .branch(
                "paragraph",
                Fragment::from_children(vec![
                    schema.text(lead).unwrap(),
                    image,
                    schema.text("tail").unwrap(),
                ]),
            )
            .unwrap();
        schema.branch("doc", Fragment::from_node(para)).unwrap()
    };
    // doc(paragraph("ab", image, "tail")): content 1..=8, the caret after "ta".
    let state = EditorState::create(schema.clone(), line("ab"), vec![]);
    let mut tr = state.tr();
    tr.set_selection(Selection::cursor(Pos(6)));
    let state = state.apply(tr);
    // The peer types one char before the atom: everything after it shifts by one.
    assert_eq!(head_after(&state, &line("abX")), 7);
}

/// The caret sits exactly where the two versions stop agreeing. It belongs to
/// the text before it, which both versions share, so it does not move. Reading
/// that boundary as *inside* the change instead would carry it to the end of
/// whatever replaced the rest of the line — a caret in the middle of a line
/// jumping to its end on a peer's keystroke.
#[test]
fn a_caret_at_the_point_the_two_versions_diverge_stays_put() {
    let schema = Rc::new(Schema::starter_kit());
    let state = state_with_cursor(&schema, &["hello world"], 7); // "hello |world"
    let target = doc(&schema, &["hello there"]);
    assert_eq!(head_after(&state, &target), 7);
}
