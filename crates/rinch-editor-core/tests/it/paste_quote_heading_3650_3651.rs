//! Pastes whose quotes do not line up with the document's (#3650), and the
//! shapes a paste into a heading or code block takes (#3651).
//!
//! Each case is written with its selection in the markup: `|` is the caret,
//! `[` and `]` the ends of a range. Each `chrome` is Chrome 159's
//! `insertHTML` of the same markup with the same selection in a
//! `contenteditable` (measured through Playwright), written as rinch writes
//! it (`<li><p>X</p></li>` for Chrome's `<li>X</li>`). Where rinch differs,
//! the case says so and why. Chrome never lines a pasted quote up with the
//! user's: the paste's first paragraph continues the text before the caret,
//! its last joins the text after it, and what is between keeps every wrapper
//! it was copied in. ProseMirror lines the slice's open levels up with the
//! document's by depth and pours the content of the levels that line up with
//! nothing into whatever takes it, closing the user's quote or losing the
//! pasted one.
use crate::support::data_attr_common::{html, paste, select, state};
use rinch_editor_core::Schema;
use rinch_editor_core::serialize::{node_to_html, slice_from_html};
use rinch_editor_core::transform::Transform;

/// The document `marked` describes, without its markers, and the selection
/// they mark.
fn marked(marked: &str) -> (String, usize, usize) {
    let doc = marked.replace(['|', '[', ']'], "");
    let s = state(marked, 1);
    let mut found = Vec::new();
    s.doc
        .nodes_between(0, s.doc.content_size(), &mut |n, pos, _| {
            if let Some(t) = n.text() {
                found.extend(
                    t.chars()
                        .enumerate()
                        .filter(|(_, c)| matches!(c, '|' | '[' | ']'))
                        .map(|(i, c)| (c, pos + i)),
                );
            }
            true
        });
    match found.as_slice() {
        [('|', p)] => (doc, *p, *p),
        // The `]` is one position on for the `[` before it.
        [('[', a), (']', b)] => (doc, *a, *b - 1),
        _ => panic!("one `|`, or a `[` then a `]`, in {marked}"),
    }
}

fn pasted(doc: &str, clip: &str) -> String {
    let (doc, from, to) = marked(doc);
    html(&paste(&select(state(&doc, 1), from, to), clip))
}

fn check(cases: &[(&str, &str, &str)]) {
    for (doc, clip, want) in cases {
        assert_eq!(pasted(doc, clip), *want, "{doc} + {clip}");
    }
}

/// #3650: a quote ending in a paragraph, after a nested quote, pasted into a
/// heading in a quote. It used to close the user's quote before `3`.
///
/// Chrome nests the pasted quote in the user's whole,
/// `<blockquote><h2>ab1</h2><blockquote><blockquote><p>2</p></blockquote>
/// </blockquote><h2>3cd</h2></blockquote>`. rinch lines the pasted outer
/// quote up with the user's, as ProseMirror does wherever it can, and keeps
/// the inner one: one quote level fewer around `2`, nothing outside the
/// user's quote.
#[test]
fn a_nested_quote_pasted_in_a_quote_stays_in_the_users_quote() {
    check(&[(
        "<blockquote><h2>ab|cd</h2></blockquote>",
        "<blockquote><blockquote><p>1</p><p>2</p></blockquote><p>3</p></blockquote>",
        "<blockquote><h2>ab1</h2><blockquote><p>2</p></blockquote><h2>3cd</h2></blockquote>",
    )]);
}

/// A quote the caret is not in keeps its place around what is between the
/// paste's first and last paragraphs; it used to be lost.
#[test]
fn a_quote_that_lines_up_with_nothing_keeps_its_middle() {
    check(&[
        // chrome: the same.
        (
            "<p>ab|cd</p>",
            "<blockquote><p>1</p><p>2</p><p>3</p></blockquote>",
            "<p>ab1</p><blockquote><p>2</p></blockquote><p>3cd</p>",
        ),
        // chrome: the same.
        (
            "<h2>ab|cd</h2>",
            "<blockquote><blockquote><p>1</p><p>2</p></blockquote><p>3</p></blockquote>",
            "<h2>ab1</h2><blockquote><blockquote><p>2</p></blockquote></blockquote><h2>3cd</h2>",
        ),
        // No text before the caret: the quote is whole. chrome: the same.
        (
            "<p>|abcd</p>",
            "<blockquote><p>1</p><p>2</p><p>3</p></blockquote>",
            "<blockquote><p>1</p><p>2</p></blockquote><p>3abcd</p>",
        ),
        // No text after it: the last paragraphs stay quoted. chrome: the same.
        (
            "<p>abcd|</p>",
            "<blockquote><p>1</p><p>2</p><p>3</p></blockquote>",
            "<p>abcd1</p><blockquote><p>2</p><p>3</p></blockquote>",
        ),
        // A table cell is as far as a paste goes. chrome: the same.
        (
            "<table><tr><td><p>ab|cd</p></td></tr></table>",
            "<blockquote><p>1</p><p>2</p><p>3</p></blockquote>",
            "<table><tr><td><p>ab1</p><blockquote><p>2</p></blockquote><p>3cd</p></td></tr></table>",
        ),
    ]);
}

/// A slice that starts in a quote and ends outside it, pasted in a quote:
/// its quote lines up with the user's, so its last paragraph used to land
/// outside the user's quote, splitting it. As in Chrome, it stays in it.
#[test]
fn a_paste_ending_outside_its_quote_stays_in_the_users_quote() {
    check(&[
        // chrome: the same.
        (
            "<blockquote><h2>ab|cd</h2></blockquote>",
            "<blockquote><p>1</p></blockquote><p>3</p>",
            "<blockquote><h2>ab1</h2><h2>3cd</h2></blockquote>",
        ),
        // chrome: the same.
        (
            "<blockquote><p>ab|cd</p></blockquote>",
            "<blockquote><p>1</p></blockquote><p>3</p>",
            "<blockquote><p>ab1</p><p>3cd</p></blockquote>",
        ),
        // chrome: the same.
        (
            "<blockquote><p>ab|cd</p></blockquote>",
            "<blockquote><p>1</p><p>2</p></blockquote><p>3</p>",
            "<blockquote><p>ab1</p><blockquote><p>2</p></blockquote><p>3cd</p></blockquote>",
        ),
        // chrome: the same.
        (
            "<blockquote><h2>ab|cd</h2></blockquote>",
            "<blockquote><p>1</p><p>2</p></blockquote><p>3</p>",
            "<blockquote><h2>ab1</h2><blockquote><p>2</p></blockquote><h2>3cd</h2></blockquote>",
        ),
        // chrome: the same.
        (
            "<blockquote><p>abcd|</p></blockquote>",
            "<blockquote><p>1</p></blockquote><p>3</p>",
            "<blockquote><p>abcd1</p><p>3</p></blockquote>",
        ),
        // No text before the caret: the pasted quote is whole, in the
        // user's. chrome: the same.
        (
            "<blockquote><p>|abcd</p></blockquote>",
            "<blockquote><p>1</p></blockquote><p>3</p>",
            "<blockquote><blockquote><p>1</p></blockquote><p>3abcd</p></blockquote>",
        ),
    ]);
}

/// A list, or a heading of another level, pasted into a heading's middle
/// splits the heading: it continued the heading's text before (`<h2>ab</h2>`
/// took the list item's paragraph, or became an `<h3>`).
#[test]
fn a_list_or_another_heading_splits_the_heading() {
    check(&[
        // chrome: the same.
        (
            "<h2>ab|cd</h2>",
            "<ul><li>1</li><li>2</li></ul>",
            "<h2>ab</h2><ul><li><p>1</p></li><li><p>2</p></li></ul><h2>cd</h2>",
        ),
        // chrome: the same.
        (
            "<h2>ab|cd</h2>",
            "<h3>1</h3><p>2</p>",
            "<h2>ab</h2><h3>1</h3><h2>2cd</h2>",
        ),
        // chrome: the same.
        (
            "<h2>ab|cd</h2>",
            "<ul><li>1</li></ul><p>2</p>",
            "<h2>ab</h2><ul><li><p>1</p></li></ul><h2>2cd</h2>",
        ),
        // chrome: the same.
        (
            "<h2>ab|cd</h2>",
            "<blockquote><h3>1</h3><p>2</p></blockquote>",
            "<h2>ab</h2><blockquote><h3>1</h3></blockquote><h2>2cd</h2>",
        ),
        // A heading of its own level continues it. chrome: the same.
        (
            "<h2>ab|cd</h2>",
            "<h2>1</h2><p>2</p>",
            "<h2>ab1</h2><h2>2cd</h2>",
        ),
    ]);
}

/// Paragraphs pasted into a code block's middle are lines of its text;
/// they split the code block. Chrome writes `<br>` line ends and keeps
/// marks; a code block here holds plain text, so they are `\n` and the
/// marks it does not take are dropped (`<strong>` in Chrome's
/// `<pre>ab1<br><strong>2</strong>cd</pre>`). At the code block's start or
/// end the paragraphs are blocks beside it, and a list or a heading, which
/// Chrome nests in the `<pre>`, splits it or becomes a line.
#[test]
fn paragraphs_in_a_code_blocks_middle_are_lines() {
    check(&[
        // chrome: <pre>ab1<br>2cd</pre>.
        (
            "<pre>ab|cd</pre>",
            "<p>1</p><p>2</p>",
            "<pre>ab1\n2cd</pre>",
        ),
        // chrome: <pre>ab1<br>2<br>3cd</pre>.
        (
            "<pre>ab|cd</pre>",
            "<p>1</p><p>2</p><p>3</p>",
            "<pre>ab1\n2\n3cd</pre>",
        ),
        // chrome: <pre>ab1<br>2cd</pre>.
        (
            "<pre>ab|cd</pre>",
            "<blockquote><p>1</p><p>2</p></blockquote>",
            "<pre>ab1\n2cd</pre>",
        ),
        // chrome: <pre>ab<h1>h</h1>acd</pre>, a heading in a code block.
        (
            "<pre>ab|cd</pre>",
            "<h1>h</h1><p>a</p>",
            "<pre>abh\nacd</pre>",
        ),
    ]);
}

/// A range from a heading's start into a later block, with text after it:
/// Chrome deletes the range first, which leaves the text after it in the
/// heading, and pastes at the heading's start, so the paste's last
/// paragraph joins the heading. The heading used to take the first pasted
/// paragraph, and the text kept stayed a paragraph.
#[test]
fn a_range_from_a_headings_start_keeps_the_text_after_it_a_heading() {
    check(&[
        // chrome: the same.
        (
            "<h2>[abc</h2><p>c]d</p>",
            "<p>l1</p><p>l2</p><p>l3</p>",
            "<p>l1</p><p>l2</p><h2>l3d</h2>",
        ),
        // chrome: the same.
        ("<h2>[abc</h2><p>c]d</p>", "<p>l1</p>", "<h2>l1d</h2>"),
        // chrome: the same.
        (
            "<h2>[abc</h2><p>c]d</p>",
            "<hr><p>l1</p>",
            "<hr><h2>l1d</h2>",
        ),
        // chrome: the same.
        (
            "<h2>[abc</h2><p>c]d</p>",
            "<ul><li>l1</li></ul>",
            "<ul><li><p>l1</p></li></ul><h2>d</h2>",
        ),
        // chrome: the same.
        (
            "<h2>[ab</h2><p>]cd</p>",
            "<p>l1</p><p>l2</p><p>l3</p>",
            "<p>l1</p><p>l2</p><h2>l3cd</h2>",
        ),
        // chrome: the same.
        (
            "<h2>[abc</h2><h3>c]d</h3>",
            "<p>l1</p><p>l2</p>",
            "<p>l1</p><h2>l2d</h2>",
        ),
        // chrome: the same.
        (
            "<blockquote><h2>[abc</h2></blockquote><p>c]d</p>",
            "<p>l1</p><p>l2</p>",
            "<blockquote><p>l1</p><h2>l2d</h2></blockquote>",
        ),
        // A range from inside the heading is pasted as before. chrome: the
        // same.
        (
            "<h2>a[bc</h2><p>c]d</p>",
            "<p>l1</p><p>l2</p>",
            "<h2>al1</h2><p>l2d</p>",
        ),
    ]);
}

/// The deletion and the paste are one step, as every fit is, so one undo
/// restores the document.
#[test]
fn a_range_deleted_first_is_one_step() {
    let schema = Schema::starter_kit();
    let (doc, from, to) = marked("<h2>[abc</h2><p>c]d</p>");
    let doc = schema
        .branch("doc", slice_from_html(&schema, &doc).unwrap().content)
        .unwrap();
    let mut tf = Transform::new(&schema, doc);
    let slice = slice_from_html(&schema, "<p>l1</p><p>l2</p>").unwrap();
    tf.replace_range(from, to, slice).unwrap();
    assert_eq!(tf.steps().len(), 1, "one step");
    assert_eq!(node_to_html(&tf.doc), "<p>l1</p><h2>l2d</h2>");
}
