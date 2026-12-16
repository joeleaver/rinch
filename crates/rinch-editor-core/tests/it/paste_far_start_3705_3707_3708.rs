//! Pastes and deletions over a range that starts in a container its end is
//! not in (#3705), a deletion into a cell after cells that hold only a rule
//! (#3707), and a list pasted over a range into a list item (#3708).
//!
//! Each case is written with its selection in the markup: `[` and `]` are
//! the ends of a range. Each `chrome` is Chrome 159's `insertHTML` (or
//! `delete`, or `insertText`) of the same markup with the same selection in a
//! `contenteditable` (measured through Playwright), written as rinch writes
//! it (`<li><p>X</p></li>` for Chrome's `<li>X</li>`, an emptied cell's
//! `<td><p></p></td>` for Chrome's `<td></td>`). Where rinch differs, the
//! case says so and why.
use crate::support::data_attr_common::{html, marked, paste, select, state};

pub(crate) fn selected(doc: &str) -> rinch_editor_core::EditorState {
    let (doc, from, to) = marked(doc);
    select(state(&doc, 1), from, to)
}

pub(crate) fn check(cases: &[(&str, &str, &str)]) {
    for (doc, clip, want) in cases {
        assert_eq!(html(&paste(&selected(doc), clip)), *want, "{doc} + {clip}");
    }
}

pub(crate) fn deleted(doc: &str) -> String {
    let s = selected(doc);
    let mut tr = s.tr();
    tr.delete_selection().unwrap();
    html(&s.apply(tr))
}

/// The document after `s` with `^` typed at its caret: where the caret is.
pub(crate) fn caret(s: &rinch_editor_core::EditorState) -> String {
    let mut tr = s.tr();
    tr.insert_text("^").unwrap();
    html(&s.apply(tr))
}

const QP: &str = "<blockquote><p>a[b</p></blockquote><p>c]d</p>";

/// #3705: out of a quote, the paste's last paragraph leaves the quote to
/// join the text after the range, which stays outside it, as in Chrome.
/// The fit's frontier was still in the quote, so the text after the range
/// moved into it.
#[test]
fn a_range_out_of_a_quote_keeps_the_text_after_it_outside() {
    const A1_3D: &str = "<blockquote><p>a1</p></blockquote><p>3d</p>";
    check(&[
        // chrome: the same.
        (QP, "<p>1</p><p>3</p>", A1_3D),
        // chrome: the same.
        (QP, "<p>1</p><blockquote><p>3</p></blockquote>", A1_3D),
        // chrome: the same.
        (QP, "<blockquote><p>1</p><p>3</p></blockquote>", A1_3D),
        // chrome: the same.
        (
            QP,
            "<p>1</p><p>3</p><p>4</p>",
            "<blockquote><p>a1</p><p>3</p></blockquote><p>4d</p>",
        ),
        // chrome: the same.
        (
            "<blockquote><blockquote><p>a[b</p></blockquote></blockquote><p>c]d</p>",
            "<p>1</p><p>3</p>",
            "<blockquote><blockquote><p>a1</p></blockquote></blockquote><p>3d</p>",
        ),
        // The blocks the range covers go. chrome: the same.
        (
            "<blockquote><p>a[b</p><p>xy</p></blockquote><blockquote><p>q</p></blockquote>\
             <p>c]d</p><p>e</p>",
            "<p>1</p><p>3</p>",
            "<blockquote><p>a1</p></blockquote><p>3d</p><p>e</p>",
        ),
        // A heading's text joins the paragraph's. chrome: the same.
        (
            "<blockquote><h2>a[b</h2></blockquote><p>c]d</p>",
            "<p>1</p><p>3</p>",
            "<blockquote><h2>a1</h2></blockquote><p>3d</p>",
        ),
        // Into a heading or code block, the paragraph takes its type.
        // chrome: the same.
        (
            "<blockquote><p>a[b</p></blockquote><h2>c]d</h2>",
            "<p>1</p><p>3</p>",
            "<blockquote><p>a1</p></blockquote><h2>3d</h2>",
        ),
        (
            "<blockquote><p>a[b</p></blockquote><pre>c]d</pre>",
            "<p>1</p><p>3</p>",
            "<blockquote><p>a1</p></blockquote><pre>3d</pre>",
        ),
        // The slice's first heading continues the text before the range, as
        // a heading pasted in a paragraph's middle does here. chrome:
        // <blockquote><p>a</p><h3>1</h3></blockquote><p>3d</p>.
        (QP, "<h3>1</h3><p>3</p>", A1_3D),
    ]);
}

/// #3705: a last heading, rule or list stays in the quote, and the text
/// after the range keeps its own block outside it, as in Chrome.
#[test]
fn a_last_block_that_cannot_join_stays_in_the_quote() {
    check(&[
        // chrome: the same.
        (
            QP,
            "<p>1</p><h3>3</h3>",
            "<blockquote><p>a1</p><h3>3</h3></blockquote><p>d</p>",
        ),
        // chrome: the same.
        (
            QP,
            "<p>1</p><hr>",
            "<blockquote><p>a1</p><hr></blockquote><p>d</p>",
        ),
        // chrome: the same.
        (
            QP,
            "<p>1</p><ul><li>2</li></ul>",
            "<blockquote><p>a1</p><ul><li><p>2</p></li></ul></blockquote><p>d</p>",
        ),
        // chrome: <blockquote><p>a</p><ul><li>1</li><li>2</li></ul></blockquote>
        // <p>d</p>: here the first item's text continues `a` (the next
        // test).
        (
            QP,
            "<ul><li>1</li><li>2</li></ul>",
            "<blockquote><p>a1</p><ul><li><p>2</p></li></ul></blockquote><p>d</p>",
        ),
        // chrome: <h2>3d</h2>, the paragraph joined to the heading (a
        // last heading of the paste stays apart from it here).
        (
            "<blockquote><p>a[b</p></blockquote><h2>c]d</h2>",
            "<p>1</p><h3>3</h3>",
            "<blockquote><p>a1</p><h3>3</h3></blockquote><h2>d</h2>",
        ),
    ]);
}

/// #3705: one paragraph joins the text on both sides in the quote, and
/// from the quote's text's start, or to the end of the block after it,
/// the fit's join is Chrome's.
#[test]
fn one_paragraph_or_a_range_from_the_start_joins_in_the_quote() {
    check(&[
        // chrome: the same.
        (QP, "<p>1</p>", "<blockquote><p>a1d</p></blockquote>"),
        // Chrome deletes the range first, which joins `d` to the quote.
        // chrome: the same.
        (
            "<blockquote><p>[ab</p></blockquote><p>c]d</p>",
            "<p>1</p><p>3</p>",
            "<blockquote><p>1</p><p>3d</p></blockquote>",
        ),
        // Nothing is left of the paragraph. chrome: the same.
        (
            "<blockquote><p>a[b</p></blockquote><p>cd]</p>",
            "<p>1</p><p>3</p>",
            "<blockquote><p>a1</p><p>3</p></blockquote>",
        ),
    ]);
    // A deletion joins too. chrome: the same.
    assert_eq!(deleted(QP), "<blockquote><p>ad</p></blockquote>");
    assert_eq!(
        deleted("<ul><li><p>a[b</p></li></ul><p>c]d</p>"),
        "<ul><li><p>ad</p></li></ul>"
    );
}

/// #3705: out of a list item nothing pasted leaves it, and the text after
/// the range stays where it is, as in Chrome.
#[test]
fn a_range_out_of_a_list_item_keeps_the_paste_in_it() {
    const LP: &str = "<ul><li><p>a[b</p></li></ul><p>c]d</p>";
    check(&[
        // chrome: the same.
        (
            LP,
            "<p>1</p><p>3</p>",
            "<ul><li><p>a1</p><p>3</p></li></ul><p>d</p>",
        ),
        // chrome: the same.
        (LP, "<p>1</p>", "<ul><li><p>a1</p></li></ul><p>d</p>"),
        // chrome: the same.
        (
            LP,
            "<p>1</p><h3>3</h3>",
            "<ul><li><p>a1</p><h3>3</h3></li></ul><p>d</p>",
        ),
        // chrome: <ul><li><p>a</p></li><li>1</li><li>2</li></ul><p>d</p>.
        (
            LP,
            "<ul><li>1</li><li>2</li></ul>",
            "<ul><li><p>a1</p></li><li><p>2</p></li></ul><p>d</p>",
        ),
        // Later items go. chrome: the same.
        (
            "<ul><li><p>a[b</p></li><li><p>x</p></li></ul><p>c]d</p>",
            "<p>1</p>",
            "<ul><li><p>a1</p></li></ul><p>d</p>",
        ),
        // chrome: the same.
        (
            "<blockquote><ul><li><p>a[b</p></li></ul></blockquote><p>c]d</p>",
            "<p>1</p><p>3</p>",
            "<blockquote><ul><li><p>a1</p><p>3</p></li></ul></blockquote><p>d</p>",
        ),
        // chrome: the same.
        (
            "<ul><li><blockquote><p>a[b</p></blockquote></li></ul><p>c]d</p>",
            "<p>1</p><p>3</p>",
            "<ul><li><blockquote><p>a1</p><p>3</p></blockquote></li></ul><p>d</p>",
        ),
        // Into a quote after the list. chrome: the same.
        (
            "<ul><li><p>a[b</p></li></ul><blockquote><p>c]d</p></blockquote>",
            "<p>1</p><p>3</p>",
            "<ul><li><p>a1</p><p>3</p></li></ul><blockquote><p>d</p></blockquote>",
        ),
        // From the item's text's start, Chrome deletes first, which joins
        // `d` to the item. chrome: the same.
        (
            "<ul><li><p>[ab</p></li></ul><p>c]d</p>",
            "<p>1</p><p>3</p>",
            "<ul><li><p>1</p><p>3d</p></li></ul>",
        ),
    ]);
}

const TP: &str = "<table><tr><td><p>a[b</p></td><td><p>x</p></td></tr>\
                  <tr><td><p>y</p></td><td><p>z</p></td></tr></table><p>c]d</p>";

/// #3705: out of a table cell, the cells after the range's start in its
/// row are emptied (so the row keeps its columns), the rows after it go,
/// and nothing pasted leaves the cell, as in Chrome. The fit took the
/// cells out of the row, and moved the text after the range into the cell.
#[test]
fn a_range_out_of_a_cell_keeps_the_row() {
    check(&[
        // chrome: the same.
        (
            TP,
            "<p>1</p><p>3</p>",
            "<table><tr><td><p>a1</p><p>3</p></td><td><p></p></td></tr></table><p>d</p>",
        ),
        // chrome: the same.
        (
            TP,
            "<p>1</p>",
            "<table><tr><td><p>a1</p></td><td><p></p></td></tr></table><p>d</p>",
        ),
        // chrome: the same.
        (
            "<blockquote><table><tr><td><p>a[b</p></td><td><p>x</p></td></tr></table>\
             </blockquote><p>c]d</p>",
            "<p>1</p><p>3</p>",
            "<blockquote><table><tr><td><p>a1</p><p>3</p></td><td><p></p></td></tr></table>\
             </blockquote><p>d</p>",
        ),
        // Into a quote or list after the table. chrome: the same.
        (
            "<table><tr><td><p>a[b</p></td><td><p>x</p></td></tr></table>\
             <blockquote><p>c]d</p></blockquote>",
            "<p>1</p><p>3</p>",
            "<table><tr><td><p>a1</p><p>3</p></td><td><p></p></td></tr></table>\
             <blockquote><p>d</p></blockquote>",
        ),
        (
            "<table><tr><td><p>a[b</p></td><td><p>x</p></td></tr></table>\
             <ul><li><p>c]d</p></li></ul>",
            "<p>1</p><p>3</p>",
            "<table><tr><td><p>a1</p><p>3</p></td><td><p></p></td></tr></table>\
             <ul><li><p>d</p></li></ul>",
        ),
        // From the cell's text's start, Chrome deletes first: the text after
        // the range joins the paste's last paragraph in the cell. chrome:
        // the same.
        (
            "<table><tr><td><p>[ab</p></td><td><p>x</p></td></tr></table><p>c]d</p>",
            "<p>1</p><p>3</p>",
            "<table><tr><td><p>1</p><p>3d</p></td><td><p></p></td></tr></table>",
        ),
        // Nothing is left of the paragraph. chrome: the same.
        (
            "<table><tr><td><p>[ab</p></td><td><p>x</p></td></tr></table><p>cd]</p>",
            "<p>1</p><p>2</p>",
            "<table><tr><td><p>1</p><p>2</p></td><td><p></p></td></tr></table>",
        ),
    ]);
}

/// #3705: a deletion out of a cell joins the text after the range to the
/// cell's and empties the cells after it, as Chrome's delete does; typing
/// over the range is that deletion, then the text.
#[test]
fn a_deletion_out_of_a_cell_keeps_the_row() {
    // chrome: the same.
    assert_eq!(
        deleted(TP),
        "<table><tr><td><p>ad</p></td><td><p></p></td></tr></table>"
    );
    // chrome (insertText): the same.
    let s = selected(TP);
    let mut tr = s.tr();
    tr.delete_selection().unwrap();
    tr.insert_text("Q").unwrap();
    assert_eq!(
        html(&s.apply(tr)),
        "<table><tr><td><p>aQd</p></td><td><p></p></td></tr></table>"
    );
    // One cell: the fit's join, which this is too. chrome: the same.
    assert_eq!(
        deleted("<table><tr><td><p>a[b</p></td></tr></table><p>c]d</p>"),
        "<table><tr><td><p>ad</p></td></tr></table>"
    );
}

/// #3705: where the caret goes, after the paste's text.
#[test]
fn the_caret_follows_the_pasted_text() {
    for (doc, clip, want) in [
        (
            QP,
            "<p>1</p><p>3</p>",
            "<blockquote><p>a1</p></blockquote><p>3^d</p>",
        ),
        (
            QP,
            "<p>1</p><h3>3</h3>",
            "<blockquote><p>a1</p><h3>3^</h3></blockquote><p>d</p>",
        ),
        (
            TP,
            "<p>1</p><p>3</p>",
            "<table><tr><td><p>a1</p><p>3^</p></td><td><p></p></td></tr></table><p>d</p>",
        ),
        (
            "<table><tr><td><p>[ab</p></td><td><p>x</p></td></tr></table><p>c]d</p>",
            "<p>1</p><p>3</p>",
            "<table><tr><td><p>1</p><p>3^d</p></td><td><p></p></td></tr></table>",
        ),
    ] {
        assert_eq!(caret(&paste(&selected(doc), clip)), want, "{doc} + {clip}");
    }
}

/// #3707: a deletion into a cell after cells that hold only a rule empties
/// them and keeps the table, as Chrome's delete does. The emptied cells
/// hold a paragraph, one token more than the rule, and a check that a
/// deletion never grows the document refused the fit, so the table was
/// lost (`<p>xd</p>`).
#[test]
fn a_deletion_into_a_cell_after_rule_cells_keeps_the_table() {
    for (doc, want) in [
        // chrome: the same.
        (
            "<p>x[</p><table><tr><td><hr></td><td><hr></td><td><p>]d</p></td></tr></table>",
            "<p>x</p><table><tr><td><p></p></td><td><p></p></td><td><p>d</p></td></tr></table>",
        ),
        // chrome: the same (it was a one-column table of `e`).
        (
            "<p>x[</p><table><tr><td><hr></td><td><hr></td><td><p>]d</p></td>\
             <td><p>e</p></td></tr></table>",
            "<p>x</p><table><tr><td><p></p></td><td><p></p></td><td><p>d</p></td>\
             <td><p>e</p></td></tr></table>",
        ),
        // chrome: the same.
        (
            "<p>x[y</p><table><tr><td><hr></td><td><p>]d</p></td></tr></table>",
            "<p>x</p><table><tr><td><p></p></td><td><p>d</p></td></tr></table>",
        ),
    ] {
        assert_eq!(deleted(doc), want, "{doc}");
    }
    // A paste was already kept. chrome: the same.
    check(&[(
        "<p>x[y</p><table><tr><td><hr></td><td><p>]d</p></td></tr></table>",
        "<p>1</p>",
        "<p>x1</p><table><tr><td><p></p></td><td><p>d</p></td></tr></table>",
    )]);
}

/// #3708: a pasted list over a range into a list item leaves the item apart,
/// as Chrome does: the fit gave up on a slice open deeper than the range's
/// start, and the plain fit joined the last pasted item to it.
#[test]
fn a_pasted_list_over_a_range_into_an_item_keeps_the_item() {
    check(&[
        // chrome: <p>a</p><ul><li>1</li><li>2</li></ul><ul><li>d</li></ul>.
        // Here `1` continues `a`, as a list pasted in a paragraph's middle
        // does.
        (
            "<p>a[b</p><ul><li>c]d</li></ul>",
            "<ul><li>1</li><li>2</li></ul>",
            "<p>a1</p><ul><li><p>2</p></li></ul><ul><li><p>d</p></li></ul>",
        ),
        // chrome: <p>a</p><ul><li>1</li><li>2</li><li>3</li></ul>
        // <ul><li>d</li></ul>.
        (
            "<p>a[b</p><ul><li>x</li><li>c]d</li></ul>",
            "<ul><li>1</li><li>2</li><li>3</li></ul>",
            "<p>a1</p><ul><li><p>2</p></li><li><p>3</p></li></ul><ul><li><p>d</p></li></ul>",
        ),
        // Into a quote: the last item stays in its list. chrome: <p>a</p>,
        // the list, then <blockquote><p>d</p></blockquote>.
        (
            "<p>a[b</p><blockquote><p>c]d</p></blockquote>",
            "<ul><li>1</li><li>2</li></ul>",
            "<p>a1</p><ul><li><p>2</p></li></ul><blockquote><p>d</p></blockquote>",
        ),
    ]);
}

/// #3680's quote at the range's end: a paragraph that joins a heading or
/// code block there takes its type, as in Chrome (it stayed a paragraph
/// before a `<h2>d</h2>` of its own).
#[test]
fn into_a_heading_in_a_quote_the_last_paragraph_takes_its_type() {
    check(&[
        // chrome: the same.
        (
            "<blockquote><p>a[b</p></blockquote><blockquote><h2>c]d</h2></blockquote>",
            "<p>1</p><p>3</p>",
            "<blockquote><p>a1</p></blockquote><blockquote><h2>3d</h2></blockquote>",
        ),
        // chrome: the same.
        (
            "<p>a[b</p><blockquote><h2>c]d</h2></blockquote>",
            "<p>1</p><p>3</p>",
            "<p>a1</p><blockquote><h2>3d</h2></blockquote>",
        ),
    ]);
}

/// #3705: each block keeps its app data attributes: the first block its
/// own, and the block the paste's last paragraph joins its own (the pasted
/// paragraph's go), as in Chrome.
#[test]
fn the_blocks_keep_their_data_attributes() {
    const K_M: &str = "<blockquote><p data-id=\"k\">a[b</p></blockquote><p data-id=\"m\">c]d</p>";
    const A1_3D: &str = "<blockquote><p data-id=\"k\">a1</p></blockquote><p data-id=\"m\">3d</p>";
    check(&[
        // chrome: the same.
        (K_M, "<p>1</p><p>3</p>", A1_3D),
        // chrome: the same.
        (K_M, "<p data-id=\"z\">1</p><p data-id=\"y\">3</p>", A1_3D),
        // chrome: the same.
        (
            "<ul><li><p data-id=\"k\">a[b</p></li></ul><p data-id=\"m\">c]d</p>",
            "<p>1</p><p>3</p>",
            "<ul><li><p data-id=\"k\">a1</p><p>3</p></li></ul><p data-id=\"m\">d</p>",
        ),
        // chrome: the same.
        (
            "<blockquote><p>a[b</p></blockquote><h2 data-id=\"m\">c]d</h2>",
            "<p>1</p><p>3</p>",
            "<blockquote><p>a1</p></blockquote><h2 data-id=\"m\">3d</h2>",
        ),
    ]);
    // chrome: the same.
    assert_eq!(
        deleted(
            "<table><tr><td><p data-id=\"k\">a[b</p></td><td><p data-id=\"n\">x</p></td></tr>\
             </table><p data-id=\"m\">c]d</p>"
        ),
        "<table><tr><td><p data-id=\"k\">ad</p></td><td><p></p></td></tr></table>"
    );
}
