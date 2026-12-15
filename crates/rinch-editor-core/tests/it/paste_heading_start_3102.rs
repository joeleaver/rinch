//! A paste at the start of a heading (or a code block) keeps the heading's
//! text in the heading (#3102).
//!
//! Chrome 158 (`insertHTML` with the caret at the start of
//! `<h2 data-id="k">ab</h2>`) gives each `expected` below: the pasted blocks go
//! before the heading, which keeps its text and attributes; a plain paragraph
//! the paste ends in joins it and takes its type, and a heading does not join
//! it. ProseMirror (`replaceSelection` of the clipboard slice) gave
//! `<h2></h2><hr><p>Xab</p>`: an empty heading, its text in the paragraph.
//! Firefox puts the pasted paragraph before the heading, unjoined.
use crate::support::data_attr_common::{html, paste, state};

const HEADING: &str = r#"<h2 data-id="k">ab</h2>"#;

fn at_start(doc: &str, clip: &str) -> String {
    html(&paste(&state(doc, 1), clip))
}

#[test]
fn a_rule_and_a_paragraph_go_before_the_heading_which_keeps_its_text() {
    for (clip, expected) in [
        (
            r#"<hr><p data-role="x">X</p>"#,
            r#"<hr><h2 data-id="k">Xab</h2>"#,
        ),
        (
            "<hr><p>X</p><p>Y</p>",
            r#"<hr><p>X</p><h2 data-id="k">Yab</h2>"#,
        ),
        ("<hr>", r#"<hr><h2 data-id="k">ab</h2>"#),
        (
            "<ul><li>X</li></ul><p>Y</p>",
            r#"<ul><li><p>X</p></li></ul><h2 data-id="k">Yab</h2>"#,
        ),
        (
            "<ul><li>X</li><li>Y</li></ul>",
            r#"<ul><li><p>X</p></li><li><p>Y</p></li></ul><h2 data-id="k">ab</h2>"#,
        ),
        (
            "<table><tr><td>X</td></tr></table>",
            r#"<table><tr><td><p>X</p></td></tr></table><h2 data-id="k">ab</h2>"#,
        ),
    ] {
        assert_eq!(at_start(HEADING, clip), expected, "{clip}");
    }
}

/// Another heading the paste ends in stays a block of its own.
#[test]
fn a_pasted_heading_does_not_take_the_headings_text() {
    for (clip, expected) in [
        ("<hr><h3>X</h3>", r#"<hr><h3>X</h3><h2 data-id="k">ab</h2>"#),
        ("<h3>X</h3>", r#"<h3>X</h3><h2 data-id="k">ab</h2>"#),
        (
            "<h3>X</h3><p>Y</p>",
            r#"<h3>X</h3><h2 data-id="k">Yab</h2>"#,
        ),
    ] {
        assert_eq!(at_start(HEADING, clip), expected, "{clip}");
    }
}

/// Inside a quote, and in a code block (also defining): the same.
#[test]
fn the_rule_holds_for_any_defining_textblock() {
    assert_eq!(
        html(&paste(
            &state(r#"<blockquote><h2 data-id="k">ab</h2></blockquote>"#, 2),
            "<hr><p>X</p>"
        )),
        r#"<blockquote><hr><h2 data-id="k">Xab</h2></blockquote>"#
    );
    assert_eq!(
        at_start("<pre>ab</pre>", "<hr><p>X</p>"),
        "<hr><pre>Xab</pre>"
    );
    // A paragraph the code block's text could not join (a code block takes no
    // marks) stays apart from it.
    assert_eq!(
        at_start("<pre>ab</pre>", "<hr><p><strong>X</strong></p>"),
        "<hr><p><strong>X</strong></p><pre>ab</pre>"
    );
}

/// A slice that starts and ends in one plain textblock continues the heading,
/// as it did: nothing of the heading's moves. Chrome joins both too (a
/// one-item list it keeps a list, as rinch now does: #3639's tests).
#[test]
fn a_slice_of_one_paragraph_continues_the_heading() {
    for clip in ["<p>X</p>", "<blockquote><p>X</p></blockquote>"] {
        assert_eq!(
            at_start(HEADING, clip),
            r#"<h2 data-id="k">Xab</h2>"#,
            "{clip}"
        );
    }
}

/// What a paste did before, and what Chrome does, where it is not at a
/// heading's start or not in a heading.
#[test]
fn elsewhere_the_fit_is_unchanged() {
    // A paragraph: the pasted paragraph joins it (Chrome: the same).
    assert_eq!(
        at_start(r#"<p data-id="k">ab</p>"#, "<hr><p>X</p>"),
        r#"<hr><p data-id="k">Xab</p>"#
    );
    // At a heading's end, nothing of it follows: the paragraph stays one.
    let end = paste(&state(HEADING, 3), "<hr><p>X</p>");
    assert_eq!(html(&end), r#"<h2 data-id="k">ab</h2><hr><p>X</p>"#);
    // Inside a heading, its first part keeps it, and since #3100 so does the
    // rest, which the pasted paragraph joins (Chrome: the same; ProseMirror
    // made it a paragraph).
    let inside = paste(&state(HEADING, 2), "<hr><p>X</p>");
    assert_eq!(
        html(&inside),
        r#"<h2 data-id="k">a</h2><hr><h2 data-id="k">Xb</h2>"#
    );
}
