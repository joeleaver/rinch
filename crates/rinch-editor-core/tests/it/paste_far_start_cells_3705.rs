//! #3705's cases out of a table cell whose paste does not end in a plain
//! paragraph, and the text after the range in the containers the paste's
//! ends share: the part of `paste_far_start_3705_3707_3708.rs` on where
//! that text goes. Each `chrome` is Chrome 159's answer, written as rinch
//! writes it (that file's module doc).
use super::paste_far_start_3705_3707_3708::{caret, check, deleted, selected};
use crate::support::data_attr_common::{html, paste};

const CELL: &str = "<table><tr><td><p>a[b</p></td><td><p>x</p></td></tr></table>";
const CELL_START: &str = "<table><tr><td><p>[ab</p></td><td><p>x</p></td></tr></table>";

/// #3705: a paste out of a cell whose open nodes do not line up with the
/// cell's (a list), or that ends closed (a table, a rule), keeps the row's
/// cells too. The fit lined a pasted list up with the table, and took the
/// slice's end for the paragraph's.
#[test]
fn a_list_or_closed_block_pasted_out_of_a_cell_keeps_the_row() {
    let cell = |after: &str| format!("{CELL}{after}");
    let start = |after: &str| format!("{CELL_START}{after}");
    let cases = [
        // chrome: <td><p>a</p><ul><li>1</li><li>2</li></ul></td><td></td>
        // <p>d</p>; here `1` continues `a` (the pasted list's first item, as
        // in a paragraph's middle).
        (
            cell("<p>c]d</p>"),
            "<ul><li>1</li><li>2</li></ul>",
            "<table><tr><td><p>a1</p><ul><li><p>2</p></li></ul></td><td><p></p></td></tr></table>\
             <p>d</p>",
        ),
        // chrome: <td><ul><li>1</li><li>2</li></ul><p>d</p></td><td></td>;
        // here `1` continues the emptied paragraph.
        (
            start("<p>c]d</p>"),
            "<ul><li>1</li><li>2</li></ul>",
            "<table><tr><td><p>1</p><ul><li><p>2</p></li></ul><p>d</p></td><td><p></p></td>\
             </tr></table>",
        ),
        // chrome: the same.
        (
            cell("<p>c]d</p>"),
            "<p>1</p><table><tr><td><p>t</p></td></tr></table>",
            "<table><tr><td><p>a1</p><table><tr><td><p>t</p></td></tr></table></td>\
             <td><p></p></td></tr></table><p>d</p>",
        ),
        // chrome: <td><p>a1</p><hr></td>, its caret after the rule. A
        // caret has no place there here, and the next text is another
        // cell's: an empty paragraph after the rule holds it.
        (
            cell("<p>c]d</p>"),
            "<p>1</p><hr>",
            "<table><tr><td><p>a1</p><hr><p></p></td><td><p></p></td></tr></table><p>d</p>",
        ),
        // chrome: the same.
        (
            start("<p>c]d</p>"),
            "<p>1</p><hr>",
            "<table><tr><td><p>1</p><hr><p>d</p></td><td><p></p></td></tr></table>",
        ),
        // chrome: the same.
        (
            start("<p>c]d</p>"),
            "<p>1</p><h3>3</h3>",
            "<table><tr><td><p>1</p><h3>3</h3><p>d</p></td><td><p></p></td></tr></table>",
        ),
        // A quote's last paragraph takes the text. chrome: <p>1</p><p>3d</p>
        // (the quote goes).
        (
            start("<p>c]d</p>"),
            "<p>1</p><blockquote><p>3</p></blockquote>",
            "<table><tr><td><p>1</p><blockquote><p>3d</p></blockquote></td><td><p></p></td>\
             </tr></table>",
        ),
        // A pasted code block stays one, and the text after it keeps its
        // mark in its own paragraph. chrome: <p>1</p><p>3<strong>d</strong>
        // </p> (the code block made a paragraph).
        (
            start("<p>c<strong>]d</strong></p>"),
            "<p>1</p><pre>3</pre>",
            "<table><tr><td><p>1</p><pre>3</pre><p><strong>d</strong></p></td>\
             <td><p></p></td></tr></table>",
        ),
        // Into a quote three deep the list lines up with none of them.
        // chrome: <p>a</p><ul>…</ul> in the quotes, <p>d</p> after.
        (
            "<blockquote><blockquote><blockquote><p>a[b</p></blockquote></blockquote>\
             </blockquote><p>c]d</p>"
                .to_string(),
            "<ul><li>1</li><li>2</li></ul>",
            "<blockquote><blockquote><blockquote><p>a1</p><ul><li><p>2</p></li></ul>\
             </blockquote></blockquote></blockquote><p>d</p>",
        ),
    ];
    for (doc, clip, want) in &cases {
        assert_eq!(html(&paste(&selected(doc), clip)), *want, "{doc} + {clip}");
    }
    // The caret is before the text after the range.
    assert_eq!(
        caret(&paste(&selected(&start("<p>c]d</p>")), "<p>1</p><hr>")),
        "<table><tr><td><p>1</p><hr><p>^d</p></td><td><p></p></td></tr></table>"
    );
}

/// #3705: a deletion out of a cell into a quote or list after the table
/// carries the text after the range into the cell, and takes out the
/// containers it leaves empty, as Chrome's delete does. The fit took the
/// cell out of its row.
#[test]
fn a_deletion_out_of_a_cell_into_a_quote_keeps_the_row() {
    const AD: &str = "<table><tr><td><p>ad</p></td><td><p></p></td></tr></table>";
    for (after, want) in [
        // chrome: the same.
        ("<blockquote><p>c]d</p></blockquote>", AD.to_string()),
        ("<ul><li><p>c]d</p></li></ul>", AD.to_string()),
        (
            "<blockquote><p>c]d</p><p>e</p></blockquote>",
            format!("{AD}<blockquote><p>e</p></blockquote>"),
        ),
        (
            "<ul><li><p>c]d</p></li><li><p>e</p></li></ul>",
            format!("{AD}<ul><li><p>e</p></li></ul>"),
        ),
        (
            "<blockquote><blockquote><p>c]d</p></blockquote><p>e</p></blockquote>",
            format!("{AD}<blockquote><p>e</p></blockquote>"),
        ),
    ] {
        assert_eq!(deleted(&format!("{CELL}{after}")), want, "{after}");
    }
    // Typing over it. chrome (insertText): <td><p>aQd</p></td><td></td>.
    let s = selected(&format!("{CELL}<blockquote><p>c]d</p></blockquote>"));
    let mut tr = s.tr();
    tr.delete_selection().unwrap();
    tr.insert_text("Q").unwrap();
    assert_eq!(
        html(&s.apply(tr)),
        "<table><tr><td><p>aQd</p></td><td><p></p></td></tr></table>"
    );
}

/// #3705: the text after the range keeps a block of its own in the
/// deepest container the paste's start and end are both in, `from`'s own:
/// in a list, an item of its own, as in Chrome. A slice closed at its end
/// ends before the containers around the text after the range, and
/// those keep it.
#[test]
fn the_text_after_the_range_stays_in_the_containers_it_shares() {
    check(&[
        // chrome: <td><ul><li>1</li><li>2</li><li><p>d</p></li></ul></td>
        // <td></td>.
        (
            "<table><tr><td><ul><li><p>[ab</p></li></ul></td><td><p>x</p></td></tr></table>\
             <p>c]d</p>",
            "<ul><li>1</li><li>2</li></ul>",
            "<table><tr><td><ul><li><p>1</p></li><li><p>2</p></li><li><p>d</p></li></ul></td>\
             <td><p></p></td></tr></table>",
        ),
        (
            "<table><tr><td><blockquote><p>[ab</p></blockquote></td><td><p>x</p></td></tr>\
             </table><p>c]d</p>",
            "<blockquote><p>1</p><h3>3</h3></blockquote>",
            "<table><tr><td><blockquote><p>1</p><h3>3</h3><p>d</p></blockquote></td>\
             <td><p></p></td></tr></table>",
        ),
        // chrome: <td><p>a1</p><hr></td>; the empty paragraph holds the
        // caret (as above).
        (
            "<table><tr><td><p>a[b</p></td><td><p>x</p></td></tr></table>\
             <blockquote><p>c]d</p></blockquote>",
            "<p>1</p><hr>",
            "<table><tr><td><p>a1</p><hr><p></p></td><td><p></p></td></tr></table>\
             <blockquote><p>d</p></blockquote>",
        ),
        // chrome: the same.
        (
            "<blockquote><p>a[b</p></blockquote><blockquote><p>c]d</p></blockquote>",
            "<p>1</p><hr>",
            "<blockquote><p>a1</p><hr></blockquote><blockquote><p>d</p></blockquote>",
        ),
        // chrome: the same.
        (
            "<p>a[b</p><blockquote><p>c]d</p></blockquote>",
            "<p>1</p><hr>",
            "<p>a1</p><hr><blockquote><p>d</p></blockquote>",
        ),
        // chrome: the same.
        (
            "<p>a[b</p><ul><li><p>c]d</p></li></ul>",
            "<p>1</p><hr>",
            "<p>a1</p><hr><ul><li><p>d</p></li></ul>",
        ),
        // From the cell's text's start into a quote, the paste stays in the
        // cell, and the text after the range joins it there, as a deletion
        // does. chrome: <td><br></td><td></td> and the paste in the quote,
        // <blockquote><p>1</p><p>3d</p></blockquote>.
        (
            "<table><tr><td><p>[ab</p></td><td><p>x</p></td></tr></table>\
             <blockquote><p>c]d</p></blockquote>",
            "<p>1</p><p>3</p>",
            "<table><tr><td><p>1</p><p>3d</p></td><td><p></p></td></tr></table>",
        ),
        (
            "<table><tr><td><p>[ab</p></td><td><p>x</p></td></tr></table>\
             <blockquote><p>c]d</p><p>e</p></blockquote>",
            "<p>1</p><p>3</p>",
            "<table><tr><td><p>1</p><p>3d</p></td><td><p></p></td></tr></table>\
             <blockquote><p>e</p></blockquote>",
        ),
    ]);
    // chrome: the same.
    assert_eq!(
        deleted(
            "<table><tr><td><ul><li><p>a[b</p></li></ul></td><td><p>x</p></td></tr></table>\
             <p>c]d</p>"
        ),
        "<table><tr><td><ul><li><p>ad</p></li></ul></td><td><p></p></td></tr></table>"
    );
    // chrome: the same.
    assert_eq!(
        deleted(
            "<table><tr><td><p>a[b</p></td><td><p>x</p></td></tr></table>\
             <ul><li><p>c]d</p><ul><li><p>e</p></li></ul></li></ul>"
        ),
        "<table><tr><td><p>ad</p></td><td><p></p></td></tr></table>\
         <ul><li><ul><li><p>e</p></li></ul></li></ul>"
    );
    // The caret is after the paste's last text. chrome: the same.
    assert_eq!(
        caret(&paste(
            &selected(
                "<table><tr><td><ul><li><p>[ab</p></li></ul></td><td><p>x</p></td></tr>\
                 </table><p>c]d</p>"
            ),
            "<ul><li>1</li><li>2</li></ul>"
        )),
        "<table><tr><td><ul><li><p>1</p></li><li><p>2^</p></li><li><p>d</p></li></ul></td>\
         <td><p></p></td></tr></table>"
    );
}

/// #3705: after a paste out of a cell the caret stays in the cell, at the
/// end of the paste's last text, or after a last rule in the empty
/// paragraph there. It went forward to the next text, the emptied cell's.
#[test]
fn the_caret_stays_in_the_cell() {
    for (doc, clip, want) in [
        (
            format!("{CELL_START}<p>c]</p>"),
            "<p>1</p><hr>",
            "<table><tr><td><p>1</p><hr><p>^</p></td><td><p></p></td></tr></table>",
        ),
        (
            format!("{CELL}<p>c]</p>"),
            "<p>1</p><hr>",
            "<table><tr><td><p>a1</p><hr><p>^</p></td><td><p></p></td></tr></table>",
        ),
        (
            format!("{CELL}<p>c]d</p>"),
            "<p>1</p><hr>",
            "<table><tr><td><p>a1</p><hr><p>^</p></td><td><p></p></td></tr></table><p>d</p>",
        ),
        (
            format!("{CELL}<p>c]</p>"),
            "<p>1</p><table><tr><td><p>t</p></td></tr></table>",
            "<table><tr><td><p>a1</p><table><tr><td><p>t^</p></td></tr></table></td>\
             <td><p></p></td></tr></table>",
        ),
        (
            format!("{CELL}<blockquote><p>c]d</p></blockquote>"),
            "<p>1</p><p>3</p>",
            "<table><tr><td><p>a1</p><p>3^</p></td><td><p></p></td></tr></table>\
             <blockquote><p>d</p></blockquote>",
        ),
    ] {
        assert_eq!(caret(&paste(&selected(&doc), clip)), want, "{doc} + {clip}");
    }
}

/// The item the text after the range takes in `from`'s task list is a new
/// one: not checked as `from`'s is.
#[test]
fn a_new_task_item_is_not_checked() {
    let doc = "<table><tr><td><ul data-type=\"taskList\"><li data-type=\"taskItem\" \
               data-checked=\"true\"><p>[ab</p></li></ul></td><td><p>x</p></td></tr></table>\
               <p>c]d</p>";
    let clip = "<ul data-type=\"taskList\"><li data-type=\"taskItem\" data-checked=\"false\">\
                <p>1</p></li><li data-type=\"taskItem\" data-checked=\"false\"><p>2</p></li></ul>";
    let out = html(&paste(&selected(doc), clip));
    // `from`'s item holds `1`, and is the only one checked.
    assert_eq!(out.matches("data-checked=\"true\"").count(), 1, "{out}");
    assert!(
        out.contains("<p>d</p></li></ul></td><td><p></p></td>"),
        "{out}"
    );
}
