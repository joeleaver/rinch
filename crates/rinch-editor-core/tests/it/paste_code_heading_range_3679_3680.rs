//! A heading pasted in a code block's middle (#3679), and pastes over a
//! range that ends in a block of another container than the one it starts
//! in, or in a heading's first block (#3680).
//!
//! Each case is written with its selection in the markup: `|` is the caret,
//! `[` and `]` the ends of a range. Each `chrome` is Chrome 159's
//! `insertHTML` of the same markup with the same selection in a
//! `contenteditable` (measured through Playwright), written as rinch writes
//! it (`<li><p>X</p></li>` for Chrome's `<li>X</li>`, an empty cell's
//! `<td><p></p></td>` for Chrome's `<td></td>`). Where rinch differs, the
//! case says so and why.
use crate::support::data_attr_common::{html, marked, paste, select, state};
use rinch_editor_core::{Pos, Selection};

fn selected(doc: &str) -> rinch_editor_core::EditorState {
    let (doc, from, to) = marked(doc);
    select(state(&doc, 1), from, to)
}

fn check(cases: &[(&str, &str, &str)]) {
    for (doc, clip, want) in cases {
        assert_eq!(html(&paste(&selected(doc), clip)), *want, "{doc} + {clip}");
    }
}

/// #3679: a heading pasted in a code block's middle is a line of its own.
/// Chrome nests it in the `<pre>`, which reads as the lines before, in and
/// after it; a code block holds text, so here those are its lines. A lone
/// heading used to split the code block, and one before a paragraph ran
/// into the text before the caret (`ab1\n2cd`).
#[test]
fn a_heading_in_a_code_blocks_middle_is_a_line_of_its_own() {
    check(&[
        // chrome: <pre>ab<h3>1</h3>cd</pre>.
        ("<pre>ab|cd</pre>", "<h3>1</h3>", "<pre>ab\n1\ncd</pre>"),
        // chrome: <pre>ab<h3>1</h3>2cd</pre>.
        (
            "<pre>ab|cd</pre>",
            "<h3>1</h3><p>2</p>",
            "<pre>ab\n1\n2cd</pre>",
        ),
        // chrome: <pre>ab1<h3>2</h3>cd</pre>.
        (
            "<pre>ab|cd</pre>",
            "<p>1</p><h3>2</h3>",
            "<pre>ab1\n2\ncd</pre>",
        ),
        // chrome: <pre>ab1<h3>2</h3>3cd</pre>.
        (
            "<pre>ab|cd</pre>",
            "<p>1</p><h3>2</h3><p>3</p>",
            "<pre>ab1\n2\n3cd</pre>",
        ),
        // chrome: <pre>ab<h3>1</h3><h3>2</h3>cd</pre>.
        (
            "<pre>ab|cd</pre>",
            "<h3>1</h3><h3>2</h3>",
            "<pre>ab\n1\n2\ncd</pre>",
        ),
        // chrome: <pre>ab<blockquote><h3>1</h3></blockquote>cd</pre>.
        (
            "<pre>ab|cd</pre>",
            "<blockquote><h3>1</h3></blockquote>",
            "<pre>ab\n1\ncd</pre>",
        ),
        // chrome: <pre>ab<h3>1<br>2</h3>cd</pre>.
        (
            "<pre>ab|cd</pre>",
            "<h3>1<br>2</h3>",
            "<pre>ab\n1\n2\ncd</pre>",
        ),
        // A paragraph continues the line. chrome: the same.
        ("<pre>ab|cd</pre>", "<p>1</p>", "<pre>ab1cd</pre>"),
        // At the code block's edges the heading goes beside it. chrome: the
        // same.
        (
            "<pre>|abcd</pre>",
            "<h3>1</h3>",
            "<h3>1</h3><pre>abcd</pre>",
        ),
        (
            "<pre>abcd|</pre>",
            "<h3>1</h3>",
            "<pre>abcd</pre><h3>1</h3>",
        ),
    ]);
}

/// The caret after a heading pasted in code is at the start of the line
/// after it, where a paste of the lines' text puts it. Chrome's is after
/// the heading's text, inside the `<h3>`, which has no counterpart here.
#[test]
fn the_caret_after_a_heading_in_code_starts_the_next_line() {
    let s = paste(&selected("<pre>ab|cd</pre>"), "<h3>1</h3>");
    // `ab\n1\n` is positions 1..6.
    assert_eq!(s.selection, Selection::cursor(Pos(6)));
}

/// #3680: a range from a heading's start into a paragraph, with one pasted
/// paragraph: the heading keeps its data attributes, as it does with two
/// pasted paragraphs, and as Chrome keeps them.
#[test]
fn a_heading_pasted_into_from_its_start_keeps_its_data_attributes() {
    const DOC: &str = "<h2 data-id=\"k\">[abc</h2><p data-id=\"m\">c]d</p>";
    check(&[
        // chrome: the same.
        (DOC, "<p>1</p>", "<h2 data-id=\"k\">1d</h2>"),
        // chrome: the same.
        (DOC, "<p data-id=\"z\">1</p>", "<h2 data-id=\"k\">1d</h2>"),
        // chrome: the same.
        (DOC, "<h2 data-id=\"z\">1</h2>", "<h2 data-id=\"k\">1d</h2>"),
        // chrome: the same.
        (DOC, "<p>1</p><p>2</p>", "<p>1</p><h2 data-id=\"k\">2d</h2>"),
    ]);
}

/// A block the paste continues over a range into a container the text
/// after the range stays in keeps its own data attributes, and that text
/// keeps its block's. Chrome keeps the first block's on it, emptied or
/// holding the text before the range.
#[test]
fn the_first_block_keeps_its_data_attributes_when_the_end_stays_apart() {
    const CELL: &str = "<table><tr><td><p data-id=\"m\">d</p></td></tr></table>";
    const T: &str =
        "<p data-id=\"k\">[ab</p><table><tr><td><p data-id=\"m\">c]d</p></td></tr></table>";
    let k1 = format!("<p data-id=\"k\">1</p>{CELL}");
    let k13 = format!("<p data-id=\"k\">1</p><p>3</p>{CELL}");
    let x1 = format!("<p data-id=\"k\">x1</p>{CELL}");
    check(&[
        // chrome: <p data-id="k"></p><p>1</p>, the table.
        (T, "<p>1</p>", &k1),
        // chrome: <p data-id="k"></p><p>1</p><p>3</p>, the table.
        (T, "<p>1</p><p>3</p>", &k13),
        // chrome: the same.
        (
            "<p data-id=\"k\">x[ab</p><table><tr><td><p data-id=\"m\">c]d</p></td></tr></table>",
            "<p>1</p>",
            &x1,
        ),
        // chrome: <blockquote><p>1</p><p data-id="m">3d</p></blockquote>.
        // From a paragraph's start Chrome deletes first, which moves `1`
        // into the quote and drops `k`; here the paste goes before the
        // quote, and its first block is still the user's.
        (
            "<p data-id=\"k\">[ab</p><blockquote><p data-id=\"m\">c]d</p></blockquote>",
            "<p>1</p><p>3</p>",
            "<p data-id=\"k\">1</p><blockquote><p data-id=\"m\">3d</p></blockquote>",
        ),
    ]);
    // Typing, as the handle types over a range: chrome (insertText):
    // <p data-id="k"></p>1, the table (the `1` outside any paragraph).
    let s = selected(T);
    let mut tr = s.tr();
    tr.delete_selection().unwrap();
    tr.insert_text("1").unwrap();
    assert_eq!(html(&s.apply(tr)), k1);
}

/// #3680: a range that ends in a table cell keeps the cell, and the text
/// after the range in it. Rows before the cell's go, and the cells before
/// it in its row are emptied, as in Chrome. The fit moved the text into
/// the paste and took the cell out of its row, losing a one-cell table.
#[test]
fn a_range_into_a_table_cell_keeps_the_cell() {
    check(&[
        // chrome: <h2></h2><p>1</p>, the table. Here the pasted paragraph
        // continues the emptied heading, as a paste on an empty heading
        // does, so no empty heading is left.
        (
            "<h2>[ab</h2><table><tr><td><p>c]d</p></td></tr></table>",
            "<p>1</p>",
            "<h2>1</h2><table><tr><td><p>d</p></td></tr></table>",
        ),
        // chrome: the same.
        (
            "<p>x[ab</p><table><tr><td><p>c]d</p></td></tr></table>",
            "<p>1</p>",
            "<p>x1</p><table><tr><td><p>d</p></td></tr></table>",
        ),
        // chrome: the same.
        (
            "<p>x[ab</p><table><tr><td><p>e</p></td><td><p>c]d</p></td></tr></table>",
            "<p>1</p>",
            "<p>x1</p><table><tr><td><p></p></td><td><p>d</p></td></tr></table>",
        ),
        // chrome: the same.
        (
            "<p>x[ab</p><table><tr><td><p>e</p></td><td><p>f</p></td></tr>\
             <tr><td><p>g</p></td><td><p>c]d</p></td></tr></table>",
            "<p>1</p>",
            "<p>x1</p><table><tr><td><p></p></td><td><p>d</p></td></tr></table>",
        ),
        // chrome: the same.
        (
            "<p>x[ab</p><table><tr><td><p>e</p><p>c]d</p></td></tr></table>",
            "<p>1</p><p>2</p>",
            "<p>x1</p><p>2</p><table><tr><td><p>d</p></td></tr></table>",
        ),
        // A cell spanning both rows goes with the first row. chrome: the
        // same.
        (
            "<p>x[ab</p><table><tr><td rowspan=\"2\"><p>e</p></td><td><p>f</p></td></tr>\
             <tr><td><p>c]d</p></td></tr></table>",
            "<p>1</p>",
            "<p>x1</p><table><tr><td><p>d</p></td></tr></table>",
        ),
        // A range over all of the table takes it. chrome: the same.
        (
            "<p>x[ab</p><table><tr><td><p>e</p></td><td><p>cd]</p></td></tr></table><p>z</p>",
            "<p>1</p>",
            "<p>x1</p><p>z</p>",
        ),
    ]);
}

/// A deletion over a range into a table cell keeps the cell as a paste
/// does, as Chrome's delete keeps it.
#[test]
fn a_deletion_into_a_table_cell_keeps_the_cell() {
    for (doc, want) in [
        // chrome: <h2></h2>, the table.
        (
            "<h2>[ab</h2><table><tr><td><p>c]d</p></td></tr></table>",
            "<h2></h2><table><tr><td><p>d</p></td></tr></table>",
        ),
        // chrome: the same.
        (
            "<p>x[ab</p><table><tr><td><p>e</p></td><td><p>f</p></td></tr>\
             <tr><td><p>g</p></td><td><p>c]d</p></td></tr></table>",
            "<p>x</p><table><tr><td><p></p></td><td><p>d</p></td></tr></table>",
        ),
        // A quote or a list item is joined. chrome: the same.
        ("<p>a[b</p><blockquote><p>c]d</p></blockquote>", "<p>ad</p>"),
        ("<p>a[b</p><ul><li><p>c]d</p></li></ul>", "<p>ad</p>"),
    ] {
        let s = selected(doc);
        let mut tr = s.tr();
        tr.delete_selection().unwrap();
        assert_eq!(html(&s.apply(tr)), want, "{doc}");
    }
}

/// #3680: a range that ends in a quote the range does not start in keeps
/// the quote around the text after the range, and the paste's last
/// paragraph joins that text there, as in Chrome. The quote used to be
/// lost, its text joined to the paste outside it.
#[test]
fn a_range_into_a_quote_keeps_the_quote() {
    const QQ: &str = "<blockquote><p>a[b</p></blockquote><blockquote><p>c]d</p></blockquote>";
    const A1_3D: &str = "<blockquote><p>a1</p></blockquote><blockquote><p>3d</p></blockquote>";
    check(&[
        // chrome: the same.
        (QQ, "<blockquote><p>1</p></blockquote><p>3</p>", A1_3D),
        // chrome: the same.
        (QQ, "<p>1</p><p>3</p>", A1_3D),
        // chrome: the same.
        (
            QQ,
            "<blockquote><p>1</p></blockquote><blockquote><p>3</p></blockquote>",
            A1_3D,
        ),
        // chrome: the same.
        (QQ, "<p>1</p><blockquote><p>3</p></blockquote>", A1_3D),
        // chrome: the same.
        (
            QQ,
            "<p>1</p><p>2</p><p>3</p>",
            "<blockquote><p>a1</p><p>2</p></blockquote><blockquote><p>3d</p></blockquote>",
        ),
        // A last heading stays with the paste. chrome: the same.
        (
            QQ,
            "<p>1</p><h2>3</h2>",
            "<blockquote><p>a1</p><h2>3</h2></blockquote><blockquote><p>d</p></blockquote>",
        ),
        // One paragraph joins the text on both sides. chrome: the same.
        (QQ, "<p>1</p>", "<blockquote><p>a1d</p></blockquote>"),
        // chrome: the same.
        (
            "<p>a[b</p><blockquote><blockquote><p>c]d</p></blockquote></blockquote>",
            "<p>1</p><p>3</p>",
            "<p>a1</p><blockquote><blockquote><p>3d</p></blockquote></blockquote>",
        ),
        // chrome: the same.
        (
            "<p>a[b</p><blockquote><p>x</p><p>c]d</p><p>y</p></blockquote>",
            "<p>1</p><p>3</p>",
            "<p>a1</p><blockquote><p>3d</p><p>y</p></blockquote>",
        ),
        // The text after the range keeps its block's attributes. chrome: the
        // same.
        (
            "<p>a[b</p><blockquote><p data-id=\"m\">c]d</p></blockquote>",
            "<p>1</p><p>3</p>",
            "<p>a1</p><blockquote><p data-id=\"m\">3d</p></blockquote>",
        ),
    ]);
}

/// The caret after a paste whose last paragraph joins the text in the
/// quote is after the pasted text, as in Chrome.
#[test]
fn the_caret_after_a_paste_into_a_quote_follows_the_pasted_text() {
    let s = paste(
        &selected("<blockquote><p>a[b</p></blockquote><blockquote><p>c]d</p></blockquote>"),
        "<p>1</p><p>3</p>",
    );
    // `<blockquote><p>a1</p></blockquote><blockquote><p>3` ends at 9.
    assert_eq!(s.selection, Selection::cursor(Pos(9)));
}

/// #3680: a list item a range ends in keeps its place, and nothing pasted
/// joins it, as in Chrome; it used to be joined to the paste's last
/// paragraph and the list lost.
#[test]
fn a_range_into_a_list_item_keeps_the_item() {
    check(&[
        // chrome: the same.
        (
            "<p>a[b</p><ul><li>c]d</li></ul>",
            "<p>1</p><p>3</p>",
            "<p>a1</p><p>3</p><ul><li><p>d</p></li></ul>",
        ),
        // chrome: the same.
        (
            "<p>a[b</p><ul><li>c]d</li></ul>",
            "<p>1</p>",
            "<p>a1</p><ul><li><p>d</p></li></ul>",
        ),
        // chrome: the same.
        (
            "<p>a[b</p><ul><li>x</li><li>c]d</li></ul>",
            "<p>1</p>",
            "<p>a1</p><ul><li><p>d</p></li></ul>",
        ),
        // chrome: the same.
        (
            "<ul><li>a[b</li><li>c]d</li></ul>",
            "<p>1</p><p>2</p>",
            "<ul><li><p>a1</p><p>2</p></li><li><p>d</p></li></ul>",
        ),
        // chrome: the same.
        (
            "<p>a[b</p><blockquote><p>c]d</p></blockquote>",
            "<p>1</p><ul><li>3</li></ul>",
            "<p>a1</p><ul><li><p>3</p></li></ul><blockquote><p>d</p></blockquote>",
        ),
        // From the start of an item, the range is deleted first, which
        // joins the items. chrome: <ul><li><p>1</p>2d</li></ul>.
        (
            "<ul><li>[ab</li><li>c]d</li></ul>",
            "<p>1</p><p>2</p>",
            "<ul><li><p>1</p><p>2d</p></li></ul>",
        ),
    ]);
}
