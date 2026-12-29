//! Pastes over a range out of a table cell, after #3705: one that runs to
//! the end of a quote or list after the table (#3725), and the smaller
//! differences of #3726. `paste_far_start_cells_3705.rs` has the others.
use super::paste_far_start_3705_3707_3708::{caret, check, selected};
use crate::support::data_attr_common::{html, paste};
use rinch_editor_core::EditorState;

const CELL: &str = "<table><tr><td><p>a[b</p></td><td><p>x</p></td></tr></table>";

/// [`caret`], or the document as it is where nothing can be typed.
fn caret_if_any(s: &EditorState) -> String {
    let mut tr = s.tr();
    match tr.insert_text("^") {
        Ok(_) => html(&s.apply(tr)),
        Err(_) => html(s),
    }
}

/// #3725: the row keeps its cells, the quote or list goes, and the caret
/// stays in the first cell. The range was taken for select-all's, and the
/// fit took the later cells out of the row.
#[test]
fn a_paste_to_the_end_of_a_quote_after_the_table_keeps_the_row() {
    let cell = |inner: &str| format!("<table><tr><td>{inner}</td><td><p>x</p></td></tr></table>");
    let row = |inner: &str| format!("<table><tr><td>{inner}</td><td><p></p></td></tr></table>");
    for (inner, clip, want) in [
        ("<p>a[b</p>", "<p>1</p>", "<p>a1^</p>"),
        ("<p>a[b</p>", "<p>1</p><hr>", "<p>a1</p><hr><p>^</p>"),
        ("<p>ab[</p>", "<p>1</p><hr>", "<p>ab1</p><hr><p>^</p>"),
        ("<p>[ab</p>", "<p>1</p><hr>", "<p>1</p><hr><p>^</p>"),
        ("<p>a[b</p>", "<p>1</p><p>2</p>", "<p>a1</p><p>2^</p>"),
        ("<p>a[b</p>", "<p>1</p><h3>2</h3>", "<p>a1</p><h3>2^</h3>"),
        (
            "<p>a[b</p><p>e</p>",
            "<p>1</p><h3>2</h3>",
            "<p>a1</p><h3>2^</h3>",
        ),
        (
            "<blockquote><p>a[b</p></blockquote>",
            "<p>1</p><hr>",
            "<blockquote><p>a1</p><hr><p>^</p></blockquote>",
        ),
        (
            "<ul><li><p>a[b</p></li></ul>",
            "<ul><li>1</li><li>2</li></ul>",
            "<ul><li><p>a1</p></li><li><p>2^</p></li></ul>",
        ),
    ] {
        for after in [
            "<blockquote><p>c]</p></blockquote>",
            "<ul><li><p>c]</p></li></ul>",
            "<blockquote><p>e</p><ul><li><p>c]</p></li></ul></blockquote>",
        ] {
            let doc = format!("{}{after}", cell(inner));
            assert_eq!(
                caret(&paste(&selected(&doc), clip)),
                row(want),
                "{doc} + {clip}"
            );
        }
    }
    // What the range leaves of the quote stays.
    assert_eq!(
        html(&paste(
            &selected(&format!("{CELL}<blockquote><p>c]</p><p>e</p></blockquote>")),
            "<p>1</p><hr>"
        )),
        format!(
            "{}<blockquote><p></p><p>e</p></blockquote>",
            row("<p>a1</p><hr><p></p>")
        )
    );
}

/// #3726, 1: from the start of a heading in a cell to text after the table,
/// the heading is what it is outside a table (#3651): the block the text
/// after the range joins, after the paste's other blocks.
#[test]
fn a_paste_from_a_headings_start_in_a_cell_is_the_one_outside_a_table() {
    let mut wrong = Vec::new();
    for block in [
        "<h2>[ab</h2>",
        "<h2>[</h2>",
        "<p>[ab</p>",
        "<p>[</p>",
        "<pre>[ab</pre>",
        "<p>x</p><h2>[ab</h2>",
        "<ul><li><h2>[ab</h2></li></ul>",
    ] {
        for clip in [
            "<p>1</p>",
            "<p>1</p><p>2</p>",
            "<p>1</p><hr>",
            "<hr>",
            "<h3>1</h3>",
            "<h3>1</h3><h3>2</h3>",
            "<ul><li>1</li><li>2</li></ul>",
            "<pre>1</pre>",
            "<p><strong>1</strong></p><p>2</p>",
            "<table><tr><td><p>t</p></td></tr></table>",
        ] {
            for end in ["c]d", "c]", "c<strong>]d</strong>"] {
                // A paragraph with text after the range is continued by the
                // paste's first block in a cell (#3705).
                if block.starts_with("<p>[") && end != "c]" {
                    continue;
                }
                // Code takes no marked text, so the first block continues it
                // in a cell, whatever that block is; and items pasted from an
                // item's start are its siblings there.
                let not_text = ["<h3>", "<ul>", "<p><strong>"];
                if (block.starts_with("<pre>")
                    && end.contains("<strong>")
                    && not_text.iter().any(|t| clip.starts_with(t)))
                    || (block.starts_with("<ul>") && clip.starts_with("<ul>") && end == "c]")
                {
                    continue;
                }
                let outside =
                    caret_if_any(&paste(&selected(&format!("{block}<p>{end}</p>")), clip));
                // After a last rule the caret has its paragraph in the cell.
                let outside = match outside.rfind("<hr>") {
                    Some(at) if !outside.contains('^') => {
                        let (before, after) = outside.split_at(at + 4);
                        format!("{before}<p>^</p>{after}")
                    }
                    _ => outside,
                };
                let want = format!("<table><tr><td>{outside}</td><td><p></p></td></tr></table>");
                for after in [
                    format!("<p>{end}</p>"),
                    format!("<blockquote><p>{end}</p></blockquote>"),
                ] {
                    let doc =
                        format!("<table><tr><td>{block}</td><td><p>x</p></td></tr></table>{after}");
                    let got = caret_if_any(&paste(&selected(&doc), clip));
                    if got != want {
                        wrong.push(format!("{doc} + {clip}\n  got  {got}\n  want {want}"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}:\n{}", wrong.len(), wrong.join("\n"));
}

/// #3726, 2: the paste's first block drops the marks the code block it
/// continues cannot hold, and is fitted as it is without them.
#[test]
fn a_mark_does_not_change_the_fit_into_code() {
    let table = |pre: &str, x: &str, after: &str| {
        format!("<table><tr><td><pre>{pre}</pre></td><td><p>{x}</p></td></tr></table>{after}")
    };
    let quote = "<blockquote><pre>a[b</pre></blockquote><p>c]d</p>";
    check(&[
        (
            quote,
            "<p><strong>1</strong></p><p>3</p>",
            "<blockquote><pre>a1</pre></blockquote><p>3d</p>",
        ),
        (
            quote,
            "<p><strong>1</strong>2<br>4</p><p><em>3</em></p>",
            "<blockquote><pre>a12\n4</pre></blockquote><p><em>3</em>d</p>",
        ),
        (
            &table("a[b", "x", "<p>c]d</p>"),
            "<p><strong>1</strong></p>",
            &table("a1", "", "<p>d</p>"),
        ),
        (
            &table("a[b", "x", "<p>c]</p>"),
            "<p><strong>1</strong></p>",
            &table("a1", "", ""),
        ),
        (
            &table("a[b", "x", "<blockquote><p>c]</p></blockquote>"),
            "<p><strong>1</strong></p>",
            &table("a1", "", ""),
        ),
    ]);
}

/// #3726, 3: the empty paragraph that holds the caret after a last rule is
/// right after the rule, in the item or quote the rule is in.
#[test]
fn the_carets_paragraph_follows_the_rule_where_it_is() {
    for (cell, clip, want) in [
        (
            "<ul><li><p>a[b</p></li></ul>",
            "<ul><li><p>1</p><hr></li></ul>",
            "<ul><li><p>a1</p><hr><p>^</p></li></ul>",
        ),
        (
            "<p>a[b</p>",
            "<p>1</p><ul><li><p>2</p><hr></li></ul>",
            "<p>a1</p><ul><li><p>2</p><hr><p>^</p></li></ul>",
        ),
        (
            "<p>a[b</p>",
            "<p>1</p><blockquote><hr></blockquote>",
            "<p>a1</p><blockquote><hr><p>^</p></blockquote>",
        ),
    ] {
        for (after, left) in [
            ("<p>c]d</p>", "<p>d</p>"),
            ("<p>c]</p>", ""),
            ("<blockquote><p>c]</p></blockquote>", ""),
        ] {
            let doc = format!("<table><tr><td>{cell}</td><td><p>x</p></td></tr></table>{after}");
            assert_eq!(
                caret(&paste(&selected(&doc), clip)),
                format!("<table><tr><td>{want}</td><td><p></p></td></tr></table>{left}"),
                "{doc} + {clip}"
            );
        }
    }
}

/// Every kind of block in the cell, end after the table and paste: the
/// table keeps its first row's two cells and the row before it, the second
/// is emptied, the caret is in the first, and one undo gives the document
/// back.
#[test]
fn no_paste_out_of_a_cell_loses_a_cell() {
    let mut wrong = Vec::new();
    let mut count = 0;
    for cell in [
        "<p>a[b</p>",
        "<p>[ab</p>",
        "<p>ab[</p>",
        "<h2>[ab</h2>",
        "<pre>a[b</pre>",
        "<pre>[ab</pre>",
        "<blockquote><p>a[b</p></blockquote>",
        "<ul><li><p>a[b</p></li><li><p>z</p></li></ul>",
        "<p>y</p><ul><li><blockquote><h3>[ab</h3></blockquote></li></ul>",
    ] {
        for after in [
            "<p>c]d</p>",
            "<p>c]</p>",
            "<pre>c]d</pre>",
            "<blockquote><p>c]</p></blockquote>",
            "<blockquote><p>c]</p><p>e</p></blockquote>",
            "<ul><li><p>c]</p></li><li><p>e</p></li></ul>",
            "<p>m</p><blockquote><ul><li><p>c]</p></li></ul></blockquote><p>n</p>",
        ] {
            for clip in [
                "<p>1</p>",
                "<p><strong>1</strong></p>",
                "<h3>1</h3><p>2</p>",
                "<pre>1\n2</pre>",
                "<p>1</p><hr>",
                "<hr>",
                "<hr><p>1</p>",
                "<ul><li>1</li></ul>",
                "<ul><li>1</li><li>2</li></ul>",
                "<p>1</p><blockquote><p>2</p><hr></blockquote>",
                "<p><img src=\"https://e.x/i.png\"></p><p>1</p>",
                "<table><tr><td><p>t</p></td></tr></table>",
            ] {
                count += 1;
                let doc = format!(
                    "<table><tr><td><p>q</p></td><td><p>r</p></td></tr>\
                     <tr><td>{cell}</td><td><p>x</p></td></tr></table>{after}"
                );
                let s = selected(&doc);
                let done = paste(&s, clip);
                let typed = caret_if_any(&done);
                let kept = typed
                    .starts_with("<table><tr><td><p>q</p></td><td><p>r</p></td></tr><tr><td>")
                    && typed
                        .find("</td><td><p></p></td></tr></table>")
                        .is_some_and(|at| typed[..at].contains('^'));
                let undone = done.run("undo").map(|u| html(&u));
                if !kept || undone != Some(html(&s)) {
                    wrong.push(format!("{doc} + {clip}\n  {typed}"));
                }
            }
        }
    }
    let shown = wrong
        .iter()
        .take(20)
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    assert!(wrong.is_empty(), "{} of {count}:\n{shown}", wrong.len());
}

/// The paste that deletes first is one step, which leaves the positions of
/// the table before the cell where they are: a caret of a peer's there does
/// not move.
#[test]
fn the_rows_before_the_cell_keep_their_positions() {
    let s = selected(
        "<table><tr><td><p>qq</p></td><td><p>r</p></td></tr>\
         <tr><td><p>y</p><h2>[ab</h2></td><td><p>x</p></td></tr></table><p>c]d</p>",
    );
    let from = s.selection.from().0;
    let slice =
        rinch_editor_core::serialize::slice_from_pasted_html(s.schema(), "<p>1</p><p>2</p>")
            .unwrap();
    let mut tr = s.tr();
    tr.replace_selection(slice).unwrap();
    assert_eq!(tr.steps().len(), 1);
    for at in 0..from - 1 {
        assert_eq!(tr.mapping().map(at, 1), at);
    }
    assert_eq!(
        html(&s.apply(tr)),
        "<table><tr><td><p>qq</p></td><td><p>r</p></td></tr>\
         <tr><td><p>y</p><p>1</p><h2>2d</h2></td><td><p></p></td></tr></table>"
    );
}
