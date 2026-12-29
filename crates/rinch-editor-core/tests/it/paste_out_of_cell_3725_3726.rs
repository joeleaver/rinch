//! Pastes over a range out of a table cell, after #3705: one that runs to
//! the end of a quote or list after the table (#3725), and the smaller
//! differences of #3726 and #3957. `paste_far_start_cells_3705.rs` has the others.
use super::paste_far_start_3705_3707_3708::{caret, check, selected};
use crate::support::data_attr_common::{html, paste};
use rinch_editor_core::serialize::slice_from_pasted_html;
use rinch_editor_core::{EditorState, Slice};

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
/// after the range joins, after the paste's other blocks. The caret is after
/// the paste's last text: outside a table, where that text and the text
/// after the range are in different blocks, it is before the second (as
/// before #3726), and in a cell where Chrome puts it.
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
                // Items pasted from an item's start are its siblings there.
                if block.starts_with("<ul>") && clip.starts_with("<ul>") && end == "c]" {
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
                let text_last = !clip.ends_with("<hr>") && !clip.ends_with("</table>");
                let outside = match outside.split_once('^') {
                    Some((before, after)) if text_last => {
                        let text = ["1</", "2</"].iter().filter_map(|t| before.rfind(t)).max();
                        // Joined, the paste's last text is just before it.
                        match text {
                            Some(at) if before.ends_with('>') => {
                                format!("{}^{}{after}", &before[..=at], &before[at + 1..])
                            }
                            _ => outside,
                        }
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

/// From a code block's start into marked text, which code cannot take: the
/// caret is after the paste, and what follows keeps its block, in the cell
/// or outside a table. Outside, the paste is what it was before #3726.
#[test]
fn a_paste_from_codes_start_into_marked_text_keeps_the_caret() {
    let quote =
        "<blockquote><pre>[ab</pre></blockquote><ul><li><p>c<strong>]d</strong></p></li></ul>";
    let plain = "<pre>[ab</pre><p>c<strong>]d</strong></p>";
    let cell = "<table><tr><td><pre>[ab</pre></td><td><p>x</p></td></tr></table>\
                <p>c<strong>]d</strong></p>";
    for (doc, clip, want) in [
        (plain, "<p>1</p>", "<pre>1^</pre><p><strong>d</strong></p>"),
        (
            quote,
            "<h3>1</h3>",
            "<blockquote><h3>1^</h3></blockquote><ul><li><p><strong>d</strong></p></li></ul>",
        ),
        (
            cell,
            "<p>1</p>",
            "<table><tr><td><pre>1^</pre><p><strong>d</strong></p></td><td><p></p></td></tr></table>",
        ),
        // chrome: the same, but for `d`, which it keeps in a code block.
        (
            cell,
            "<h3>1</h3>",
            "<table><tr><td><h3>1^</h3><p><strong>d</strong></p></td><td><p></p></td></tr></table>",
        ),
    ] {
        assert_eq!(caret(&paste(&selected(doc), clip)), want, "{doc} + {clip}");
    }
}

/// #3726, 2: the paste's first block drops the marks the code block it
/// continues cannot hold, and is fitted as it is without them. Out of a
/// cell only: elsewhere the paste is the one it was before.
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
            "<blockquote><pre>a1</pre><p>3d</p></blockquote>",
        ),
        (
            &table("a[b", "x", "<p>c]d</p>"),
            "<p><strong>1</strong>2<br>4</p><p><em>3</em></p>",
            "<table><tr><td><pre>a12\n4</pre><p><em>3</em></p></td><td><p></p></td></tr></table><p>d</p>",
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

/// `clip` pasted as a copy with a trailing newline is: closed at its end.
fn paste_closed(s: &EditorState, clip: &str) -> EditorState {
    let open = slice_from_pasted_html(s.schema(), clip).unwrap();
    let mut tr = s.tr();
    tr.replace_selection(Slice::new(open.content, open.open_start, 0))
        .unwrap();
    s.apply(tr)
}

/// #3957, 1: a pasted quote lines up with the cell, or the list item, the
/// range starts in. What comes after the quote, the text after the range
/// included, goes in the same cell and item: it got one of its own, or the
/// row lost its later cells.
#[test]
fn what_follows_a_pasted_quote_stays_in_its_cell_and_item() {
    const T: &str = "<table><tr><td><p>2</p></td></tr></table>";
    let quote = |inner: &str| format!("<blockquote>{inner}</blockquote>");
    let two = quote("<p>1</p><p>2</p>");
    let nested = quote(&format!("<p>1</p>{T}"));
    let after_quote = format!("{}<p>2</p>", quote("<h3>1</h3>"));
    for (cell, end, clip, closed, want, left) in [
        // Outside a table the quote goes in whole too, as in ProseMirror.
        (
            "<p>[ab</p>",
            "<p>c]d</p>",
            &nested,
            false,
            format!("{nested}<p>^d</p>"),
            "",
        ),
        (
            "<p>[ab</p>",
            "<p>c]d</p>",
            &two,
            true,
            format!("{two}<p>^d</p>"),
            "",
        ),
        (
            "<p>[ab</p>",
            "<h2>c]d</h2>",
            &two,
            true,
            format!("{two}<h2>^d</h2>"),
            "",
        ),
        (
            "<p>[ab</p>",
            "<pre>c]d</pre>",
            &two,
            true,
            format!("{two}<pre>^d</pre>"),
            "",
        ),
        (
            "<ul><li><p>[ab</p></li></ul>",
            "<p>c]d</p>",
            &two,
            true,
            format!("<ul><li>{two}<p>^d</p></li></ul>"),
            "",
        ),
        (
            "<table><tr><td><p>[ab</p></td><td><p></p></td></tr></table>",
            "<p>c]d</p>",
            &two,
            true,
            format!("<table><tr><td>{two}<p>^d</p></td><td><p></p></td></tr></table>"),
            "",
        ),
        // Open at its end, the quote takes the text after the range.
        (
            "<p>[ab</p>",
            "<p>c]d</p>",
            &two,
            false,
            "<p>1</p><p>2^d</p>".into(),
            "",
        ),
        // From the middle of the text, a block after the quote.
        (
            "<p>a[b</p>",
            "<p>c]d</p>",
            &after_quote,
            false,
            "<p>a1</p><p>2^</p>".into(),
            "<p>d</p>",
        ),
        (
            "<ul><li><p>a[b</p></li></ul>",
            "<p>c]d</p>",
            &after_quote,
            true,
            "<ul><li><p>a1</p><p>2^</p></li></ul>".into(),
            "<p>d</p>",
        ),
    ] {
        let doc = format!("<table><tr><td>{cell}</td><td><p>x</p></td></tr></table>{end}");
        let s = selected(&doc);
        let done = if closed {
            paste_closed(&s, clip)
        } else {
            paste(&s, clip)
        };
        assert_eq!(
            caret(&done),
            format!("<table><tr><td>{want}</td><td><p></p></td></tr></table>{left}"),
            "{doc} + {clip}, closed: {closed}"
        );
        assert_eq!(html(&done.run("undo").unwrap()), html(&s), "{doc} + {clip}");
    }
}

/// #3957, 2: a paste that ends in an empty block has the caret in it, from
/// a heading's or code block's start as from a paragraph's, unless the text
/// after the range joined that block. Closed there, the caret is before what
/// follows.
#[test]
fn the_caret_is_in_the_empty_block_a_paste_ends_in() {
    for (block, clip, closed, want) in [
        (
            "<h2>[ab</h2>",
            "<h3>1</h3><h3></h3>",
            false,
            "<h3>1</h3><h3>^</h3><h2>d</h2>",
        ),
        (
            "<p>[ab</p>",
            "<h3>1</h3><h3></h3>",
            false,
            "<p>1</p><h3>^</h3><p>d</p>",
        ),
        (
            "<pre>[ab</pre>",
            "<h3>1</h3><h3></h3>",
            false,
            "<h3>1</h3><h3>^</h3><pre>d</pre>",
        ),
        (
            "<h2>[ab</h2>",
            "<h3>1</h3><pre></pre>",
            false,
            "<h3>1</h3><pre>^</pre><h2>d</h2>",
        ),
        (
            "<h2>[ab</h2>",
            "<ul><li><p>1</p></li><li><p></p></li></ul>",
            false,
            "<ul><li><p>1</p></li><li><p>^</p></li></ul><h2>d</h2>",
        ),
        // Joined: an empty last paragraph is the start of the heading.
        (
            "<h2>[ab</h2>",
            "<h3>1</h3><p></p>",
            false,
            "<h3>1</h3><h2>^d</h2>",
        ),
        // Nothing of the paste is left to hold the caret.
        (
            "<p>q</p><h2>[ab</h2>",
            "<h3></h3>",
            false,
            "<p>q</p><h2>^d</h2>",
        ),
        (
            "<h2>[ab</h2>",
            "<h3>1</h3><h3></h3>",
            true,
            "<h3>1</h3><h3></h3><h2>^d</h2>",
        ),
    ] {
        let doc = format!("<table><tr><td>{block}</td><td><p>x</p></td></tr></table><p>c]d</p>");
        let s = selected(&doc);
        let done = if closed {
            paste_closed(&s, clip)
        } else {
            paste(&s, clip)
        };
        assert_eq!(
            caret(&done),
            format!("<table><tr><td>{want}</td><td><p></p></td></tr></table>"),
            "{doc} + {clip}, closed: {closed}"
        );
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
