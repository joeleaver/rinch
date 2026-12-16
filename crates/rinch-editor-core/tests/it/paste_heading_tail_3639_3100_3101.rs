//! A paste into a heading keeps the heading's text a heading: at its start
//! (#3639, after #3102), in its middle (#3100), and over all of it; and a
//! closed slice leaves no copy of the heading's attributes behind (#3101).
//!
//! Each `chrome` below is Chrome 159's `insertHTML` of the same markup with
//! the same selection in a `contenteditable` (measured through Playwright),
//! written as rinch writes it (`<li><p>X</p></li>` for Chrome's
//! `<li>X</li>`). Chrome's rule: the paste's blocks go where the caret is,
//! its last plain paragraph joins the text after the caret and takes the
//! block's type and attributes, out of a quote if it is in one (not out of
//! a list); any other block the paste ends in leaves that text a block of
//! its own type. ProseMirror (and rinch before) made the text after the caret
//! the pasted paragraph's.
use crate::support::data_attr_common::{html, paste, select, state, state_with};
use rinch_editor_core::{DataAttrSplit, DataAttrSplitPlugin, Fragment, Slice};

const START: &str = r#"<h2 data-id="k">ab</h2>"#;
const MIDDLE: &str = r#"<h2 data-id="k">abcd</h2>"#;

fn pasted(doc: &str, from: usize, to: usize, clip: &str) -> String {
    html(&paste(&select(state(doc, 1), from, to), clip))
}

/// #3639's table: each shape at the start of `<h2 data-id="k">ab</h2>`.
#[test]
fn at_a_headings_start_its_text_stays_a_heading() {
    for (clip, chrome) in [
        (
            "<ul><li>X</li></ul>",
            r#"<ul><li><p>X</p></li></ul><h2 data-id="k">ab</h2>"#,
        ),
        // rinch puts an image between blocks in a paragraph.
        (
            r#"<img src="x"><p>X</p>"#,
            r#"<p><img src="x"></p><h2 data-id="k">Xab</h2>"#,
        ),
        ("<p>X</p><p>Y</p>", r#"<p>X</p><h2 data-id="k">Yab</h2>"#),
        (
            "<p>X</p><p>Y</p><p>Z</p>",
            r#"<p>X</p><p>Y</p><h2 data-id="k">Zab</h2>"#,
        ),
        (
            "<blockquote><p>X</p><p>Y</p></blockquote>",
            r#"<blockquote><p>X</p></blockquote><h2 data-id="k">Yab</h2>"#,
        ),
        (
            "<blockquote><blockquote><p>X</p><p>Y</p></blockquote></blockquote>",
            r#"<blockquote><blockquote><p>X</p></blockquote></blockquote><h2 data-id="k">Yab</h2>"#,
        ),
        (
            "<p>X</p><blockquote><p>Y</p></blockquote>",
            r#"<p>X</p><h2 data-id="k">Yab</h2>"#,
        ),
        // The last paragraph stays in its list, inside a quote too.
        (
            "<p>X</p><ul><li>Y</li></ul>",
            r#"<p>X</p><ul><li><p>Y</p></li></ul><h2 data-id="k">ab</h2>"#,
        ),
        (
            "<blockquote><p>X</p><ul><li>Y</li></ul></blockquote>",
            r#"<blockquote><p>X</p><ul><li><p>Y</p></li></ul></blockquote><h2 data-id="k">ab</h2>"#,
        ),
        (
            "<h3>X</h3><p>Y</p>",
            r#"<h3>X</h3><h2 data-id="k">Yab</h2>"#,
        ),
    ] {
        assert_eq!(pasted(START, 1, 1, clip), chrome, "{clip}");
    }
    // A code block, defining too (Chrome: the same).
    assert_eq!(
        pasted("<pre>ab</pre>", 1, 1, "<p>X</p><p>Y</p>"),
        "<p>X</p><pre>Yab</pre>"
    );
}

/// #3100: in the middle of `<h2 data-id="k">abcd</h2>`. The heading's
/// attributes go to its tail by the split choice (here the default, `Copy`;
/// Chrome copies them).
#[test]
fn in_a_headings_middle_its_tail_stays_a_heading() {
    for (clip, chrome) in [
        (
            "<p>1</p><p>2</p>",
            r#"<h2 data-id="k">ab1</h2><h2 data-id="k">2cd</h2>"#,
        ),
        (
            "<p>1</p><p>2</p><p>3</p>",
            r#"<h2 data-id="k">ab1</h2><p>2</p><h2 data-id="k">3cd</h2>"#,
        ),
        (
            "<hr><p>X</p>",
            r#"<h2 data-id="k">ab</h2><hr><h2 data-id="k">Xcd</h2>"#,
        ),
        (
            "<p>1</p><hr>",
            r#"<h2 data-id="k">ab1</h2><hr><h2 data-id="k">cd</h2>"#,
        ),
        (
            "<p>1</p><h3>2</h3>",
            r#"<h2 data-id="k">ab1</h2><h3>2</h3><h2 data-id="k">cd</h2>"#,
        ),
        (
            "<blockquote><p>1</p><p>2</p></blockquote>",
            r#"<h2 data-id="k">ab1</h2><h2 data-id="k">2cd</h2>"#,
        ),
        (
            "<p>1</p><blockquote><p>2</p><p>3</p></blockquote>",
            r#"<h2 data-id="k">ab1</h2><blockquote><p>2</p></blockquote><h2 data-id="k">3cd</h2>"#,
        ),
        (
            "<p>1</p><ul><li>2</li></ul>",
            r#"<h2 data-id="k">ab1</h2><ul><li><p>2</p></li></ul><h2 data-id="k">cd</h2>"#,
        ),
        (
            "<p>1</p><ul><li>2</li></ul><p>3</p>",
            r#"<h2 data-id="k">ab1</h2><ul><li><p>2</p></li></ul><h2 data-id="k">3cd</h2>"#,
        ),
        ("<p>X</p>", r#"<h2 data-id="k">abXcd</h2>"#),
    ] {
        assert_eq!(pasted(MIDDLE, 3, 3, clip), chrome, "{clip}");
    }
    // At the heading's end nothing of it follows: the paste's paragraphs
    // stay paragraphs (Chrome: the same).
    assert_eq!(
        pasted(START, 3, 3, "<p>1</p><p>2</p>"),
        r#"<h2 data-id="k">ab1</h2><p>2</p>"#
    );
}

/// The tail's attributes follow the app's split choice.
#[test]
fn the_tails_attributes_follow_the_split_choice() {
    let keep = DataAttrSplitPlugin::new().with("data-id", DataAttrSplit::Keep);
    let s = state_with(MIDDLE, 3, keep);
    assert_eq!(
        html(&paste(&s, "<p>1</p><p>2</p>")),
        r#"<h2 data-id="k">ab1</h2><h2>2cd</h2>"#
    );
}

/// A range from one block into a defining one: the text after the range
/// keeps its block's type and attributes, as Chrome keeps them.
#[test]
fn a_range_ending_in_a_heading_keeps_its_tail_a_heading() {
    let p_then_h2 = format!(r#"<p data-id="p">xy</p>{MIDDLE}"#);
    let h2_then_h3 = format!(r#"{MIDDLE}<h3 data-id="t">xy</h3>"#);
    for (doc, from, to, clip, chrome) in [
        (
            &p_then_h2,
            2,
            7,
            "<p>1</p><p>2</p>",
            r#"<p data-id="p">x1</p><h2 data-id="k">2cd</h2>"#,
        ),
        (
            &p_then_h2,
            2,
            7,
            "<hr><p>X</p>",
            r#"<p data-id="p">x</p><hr><h2 data-id="k">Xcd</h2>"#,
        ),
        (
            &h2_then_h3,
            3,
            8,
            "<p>1</p><p>2</p>",
            r#"<h2 data-id="k">ab1</h2><h3 data-id="t">2y</h3>"#,
        ),
    ] {
        assert_eq!(pasted(doc, from, to, clip), chrome, "{doc} {clip}");
    }
}

/// Over all of a heading (an empty one, or its text selected), a paste
/// that ends in a plain paragraph keeps the heading's type in it, where the
/// heading was lost. Chrome nests the pasted blocks in the heading
/// (`<h2><hr><p>X</p></h2>`), which is not a document rinch's schema has:
/// the paragraph is drawn as heading text there, and rinch makes it the
/// heading. A paste whose first paragraph continues the heading keeps it
/// there, as before; one that ends in another block replaces the heading,
/// as before (Chrome: `<h3>X</h3>` on an empty heading is `<h3>X</h3>`).
#[test]
fn over_a_whole_heading_its_type_goes_to_the_last_paragraph() {
    let empty = r#"<h2 data-id="k"></h2>"#;
    for (doc, to) in [(empty, 1), (START, 3)] {
        assert_eq!(
            pasted(doc, 1, to, "<hr><p>X</p>"),
            r#"<hr><h2 data-id="k">X</h2>"#,
            "{doc}"
        );
        assert_eq!(
            pasted(doc, 1, to, "<ul><li>X</li></ul><p>Y</p>"),
            r#"<ul><li><p>X</p></li></ul><h2 data-id="k">Y</h2>"#,
            "{doc}"
        );
        assert_eq!(
            pasted(doc, 1, to, "<p>X</p><p>Y</p>"),
            r#"<h2 data-id="k">X</h2><p>Y</p>"#,
            "{doc}"
        );
        for clip in ["<hr>", "<h3>X</h3>", "<hr><h3>X</h3>"] {
            assert_eq!(pasted(doc, 1, to, clip), clip, "{doc} {clip}");
        }
    }
}

/// The items of a list (or the cells of a row), closed at both ends, as an
/// app may pass them to `replace_selection`.
fn closed_items(source: &str, open_end: usize) -> Slice {
    let outer = state(source, 1).doc.content().child(0).clone();
    let items = Fragment::from_children(outer.content().children().to_vec());
    Slice::new(items, 0, open_end)
}

fn paste_slice(doc: &str, at: usize, slice: Slice) -> String {
    let s = state(doc, at);
    let mut tr = s.tr();
    tr.replace_selection(slice).unwrap();
    html(&s.apply(tr))
}

/// #3101: a closed slice the fit cannot put at the caret as it is used to
/// leave an empty copy of the block at the paste point, holding the block's
/// attributes, so an id was on two blocks. At a heading's start the slice
/// now goes before the heading; at a paragraph's start before the
/// paragraph.
#[test]
fn a_closed_slice_leaves_no_empty_copy_at_a_blocks_start() {
    for (doc, at, want) in [
        (START, 1, r#"<p>X</p><h2 data-id="k">ab</h2>"#),
        (
            r#"<p data-id="k">ab</p>"#,
            1,
            r#"<p>X</p><p data-id="k">ab</p>"#,
        ),
        (
            r#"<table><tr><td><h2 data-id="k">ab</h2></td></tr></table>"#,
            4,
            r#"<table><tr><td><p>X</p><h2 data-id="k">ab</h2></td></tr></table>"#,
        ),
    ] {
        for source in ["<ul><li>X</li></ul>", "<table><tr><td>X</td></tr></table>"] {
            for open_end in [0, 1] {
                assert_eq!(
                    paste_slice(doc, at, closed_items(source, open_end)),
                    want,
                    "{doc} {source} {open_end}"
                );
            }
        }
    }
}

/// Where the empty block is still left (list items pasted at the start of an
/// item, as sibling items), it holds none of the block's attributes: those
/// went on with its text.
#[test]
fn an_empty_block_left_by_a_closed_slice_holds_no_attributes() {
    for (doc, want) in [
        (
            r#"<ul><li><h2 data-id="k">ab</h2></li></ul>"#,
            r#"<ul><li><h2></h2></li><li><p>X</p></li><li><h2 data-id="k">ab</h2></li></ul>"#,
        ),
        (
            r#"<ul><li><p data-id="k">ab</p></li></ul>"#,
            r#"<ul><li><p></p></li><li><p>X</p></li><li><p data-id="k">ab</p></li></ul>"#,
        ),
    ] {
        let s = closed_items("<ul><li>X</li></ul>", 0);
        assert_eq!(paste_slice(doc, 3, s), want, "{doc}");
    }
}

/// A quote pasted into a heading inside a quote: the quotes line up, so its
/// last paragraph is beside the heading already and joins its tail there;
/// it is not lifted out of the user's quote (review of #3100).
#[test]
fn a_quote_pasted_into_a_quoted_heading_stays_in_the_quote() {
    let one = "<blockquote><p>1</p><p>2</p></blockquote>";
    let two = "<blockquote><blockquote><p>1</p><p>2</p></blockquote></blockquote>";
    for (doc, at, clip, want) in [
        (
            "<blockquote><h2>abcd</h2></blockquote>",
            4,
            one,
            "<blockquote><h2>ab1</h2><h2>2cd</h2></blockquote>",
        ),
        (
            "<blockquote><h2>abcd</h2></blockquote>",
            4,
            two,
            "<blockquote><h2>ab1</h2><h2>2cd</h2></blockquote>",
        ),
        (
            "<blockquote><blockquote><h2>abcd</h2></blockquote></blockquote>",
            5,
            one,
            "<blockquote><blockquote><h2>ab1</h2><h2>2cd</h2></blockquote></blockquote>",
        ),
        // A quote that does not line up with the user's is nested in it,
        // and its last paragraph comes out to join the heading, as at the
        // top level (review of #3100).
        (
            r#"<blockquote><h2 data-id="k">abcd</h2></blockquote>"#,
            4,
            "<p>1</p><blockquote><p>2</p><p>3</p></blockquote>",
            r#"<blockquote><h2 data-id="k">ab1</h2><blockquote><p>2</p></blockquote><h2 data-id="k">3cd</h2></blockquote>"#,
        ),
        (
            "<blockquote><h2>abcd</h2></blockquote>",
            2,
            "<p>X</p><blockquote><p>Y</p></blockquote>",
            "<blockquote><p>X</p><h2>Yabcd</h2></blockquote>",
        ),
    ] {
        assert_eq!(pasted(doc, at, at, clip), want, "{doc} {clip}");
    }
}

/// Paragraphs pasted into a code block's middle are lines of its text
/// (#3651), and the marks a code block does not take are dropped. Chrome's
/// `insertHTML` keeps the bold and writes a `<br>`:
/// `<pre>ab1<br><strong>2</strong>cd</pre>` (Chrome 159); a code block here
/// holds plain text, its line ends `\n`.
#[test]
fn a_paragraph_a_code_block_cannot_take_leaves_its_tail_code() {
    assert_eq!(
        pasted("<pre>abcd</pre>", 3, 3, "<p>1</p><p><strong>2</strong></p>"),
        "<pre>ab1\n2cd</pre>"
    );
}

/// A closed slice whose first block is a whole textblock with attributes of
/// its own keeps them, though it is empty and the block it goes before has
/// its text (review of #3101: they were taken).
#[test]
fn a_pasted_empty_block_keeps_its_own_attributes() {
    for (source, doc) in [
        (r#"<p data-id="z"></p><p>X</p>"#, r#"<p data-id="k">ab</p>"#),
        (r#"<h2 data-id="z"></h2><p>X</p>"#, START),
    ] {
        let src = state(source, 1).doc;
        let slice = src.slice(0, src.content_size()).unwrap();
        let closed = Slice::new(slice.content.clone(), 0, 0);
        assert_eq!(
            paste_slice(doc, 1, closed),
            format!("{source}{doc}"),
            "{source}"
        );
    }
}

/// A slice built in code, open into a quote but not into its first
/// paragraph, lines up with the user's quote by type: its last paragraph is
/// not lifted out of the user's quote (review of #3100).
#[test]
fn a_slice_open_into_a_quote_stays_in_the_users_quote() {
    let src = state("<blockquote><p>1</p><p>2</p></blockquote>", 1).doc;
    let slice = Slice::new(src.content().clone(), 1, 2);
    let s = select(state("<blockquote><h2>abcd</h2></blockquote>", 4), 4, 4);
    let mut tr = s.tr();
    tr.replace_selection(slice).unwrap();
    assert_eq!(
        html(&s.apply(tr)),
        "<blockquote><h2>ab</h2><p>1</p><h2>2cd</h2></blockquote>"
    );
}

/// A closed slice ending in a quote is placed beside the heading, so its
/// last paragraph comes out of the quote to join the heading's tail.
#[test]
fn a_closed_slice_ending_in_a_quote_lifts_its_last_paragraph() {
    assert_eq!(
        pasted(
            MIDDLE,
            3,
            3,
            "<hr><blockquote><p>1</p><p>2</p></blockquote>"
        ),
        r#"<h2 data-id="k">ab</h2><hr><blockquote><p>1</p></blockquote><h2 data-id="k">2cd</h2>"#
    );
}
