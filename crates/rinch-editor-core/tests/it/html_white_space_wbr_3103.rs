//! What follows a block's last `<br>`, read as Chrome draws it (#3103):
//! `white-space` with `!important`, the `white-space-collapse` longhand, the
//! rest of the inline style's cascade, and a `<wbr>`.
//!
//! Chrome 158's line counts, measured by rendering each shape with no margins
//! (Firefox agrees on every one but those marked): a `<p>` whose style keeps
//! the space after `a<br>` is 2 lines, one that collapses it 1 line.
//! `<p>a<br><wbr></p>`, `<p>a<br><wbr> </p>`, `<p>a<br> <wbr></p>` and
//! `<p>a<br><span><wbr></span></p>` are 2 lines (Firefox: 1), and
//! `<p>a<wbr><br></p>` 1.
use rinch_editor_core::serialize::{
    PasteEnd, node_to_html, slice_from_html, slice_from_pasted_html_ending,
};
use rinch_editor_core::{Node, Schema, Slice};

fn doc_of(slice: Slice) -> Node {
    Schema::starter_kit()
        .branch("doc", slice.content.clone())
        .unwrap()
}

/// The lines the editor draws: one per textblock and one per hard break (a
/// break at the end of a block too: the view's trailing-break placeholder).
fn lines(node: &Node) -> usize {
    let own = usize::from(node.is_textblock() || node.type_name() == "hard_break");
    own + node.content().children().iter().map(lines).sum::<usize>()
}

/// Read `html` every way the reader is entered and check it gives
/// `expected` and Chrome's `n` lines each time.
fn check(html: &str, expected: &str, n: usize) {
    let schema = Schema::starter_kit();
    for (how, doc) in [
        ("loaded", doc_of(slice_from_html(&schema, html).unwrap())),
        (
            "pasted, nothing after",
            doc_of(slice_from_pasted_html_ending(&schema, html, PasteEnd::Ended).unwrap()),
        ),
        (
            "pasted, text after",
            doc_of(slice_from_pasted_html_ending(&schema, html, PasteEnd::Continued).unwrap()),
        ),
    ] {
        assert_eq!(node_to_html(&doc), expected, "{html:?} {how}");
        assert_eq!(lines(&doc), n, "{html:?} {how}: Chrome's lines");
    }
}

/// `<p style="{style}">a<br> </p>`, which is 2 lines when the space is kept.
fn styled(style: &str) -> String {
    format!("<p style=\"{style}\">a<br> </p>")
}

const KEPT: &str = "<p>a<br> <br></p>";
const COLLAPSED: &str = "<p>a</p>";

#[test]
fn important_white_space_is_read() {
    for style in [
        "white-space:pre-wrap !important",
        "white-space:pre-wrap!important",
        "white-space: PRE-WRAP ! important",
        "white-space:preserve !IMPORTANT",
        // An important declaration wins over a later one that is not.
        "white-space:pre-wrap !important;white-space:normal",
    ] {
        check(&styled(style), KEPT, 2);
    }
    check(
        &styled("white-space:pre-wrap;white-space:normal !important"),
        COLLAPSED,
        1,
    );
}

#[test]
fn the_white_space_collapse_longhand_is_read() {
    for style in [
        "white-space-collapse:preserve",
        "white-space-collapse:PRESERVE",
        "white-space-collapse:break-spaces",
        "white-space-collapse:preserve !important",
        // The later declaration wins, shorthand or longhand.
        "white-space-collapse:collapse;white-space:pre-wrap",
        // Not supported by Chrome, which drops it and draws 1 line; Firefox
        // and the specification keep the spaces.
        "white-space-collapse:preserve-spaces",
    ] {
        check(&styled(style), KEPT, 2);
    }
    for style in [
        "white-space:pre-wrap;white-space-collapse:collapse",
        "white-space:pre-wrap;white-space-collapse:initial",
        "white-space:pre-wrap;white-space-collapse:unset",
        "white-space:pre-wrap;white-space-collapse:preserve-breaks",
        "white-space:pre-wrap;white-space-collapse:collapse !important;white-space:pre",
    ] {
        check(&styled(style), COLLAPSED, 1);
    }
    check(
        "<p style=\"white-space-collapse:preserve-breaks\">a<br>\n</p>",
        "<p>a<br>\n<br></p>",
        2,
    );
}

/// CSS Text 4's `white-space` shorthand, and values CSS drops.
#[test]
fn the_shorthand_and_invalid_values_cascade_as_in_css() {
    for style in [
        "white-space:preserve",
        "white-space:preserve nowrap",
        "white-space:nowrap preserve",
        "white-space:break-spaces nowrap",
        "white-space:pre-wrap /* c */",
        "white-space:/* c */pre-wrap",
        // Invalid, so the declaration before it stands.
        "white-space:pre-wrap;white-space:bogus",
        "white-space:pre-wrap;white-space:pre nowrap",
        "white-space:pre-wrap;white-space:preserve preserve",
        "white-space:pre-wrap;white-space:preserve important",
        "white-space:pre-wrap;white-space:preserve !importantx",
        "white-space:pre-wrap;white-space:preserve discard-before",
        "white-space:pre-wrap;white-space-collapse:discard",
    ] {
        check(&styled(style), KEPT, 2);
    }
    for style in [
        "white-space:collapse",
        "white-space:preserve-breaks",
        "white-space:pre-wrap;white-space:wrap",
        "white-space:pre-wrap;white-space:collapse nowrap",
        "white-space:pre-wrap;white-space:initial",
        "white-space:pre-wrap;white-space:inherit",
        "white-space:pre-wrap;white-space:unset",
        "white-space:pre-wrap;white-space:revert",
        "white-space:pre-wrap;white-space:revert-layer",
    ] {
        check(&styled(style), COLLAPSED, 1);
    }
}

#[test]
fn global_keywords_resolve_against_the_parent() {
    let nested = |style: &str| {
        format!("<div style=\"white-space:pre-wrap\"><p style=\"{style}\">a<br> </p></div>")
    };
    for style in [
        "white-space:inherit",
        "white-space:unset",
        "white-space:revert",
        "white-space-collapse:inherit",
    ] {
        check(&nested(style), KEPT, 2);
    }
    check(&nested("white-space:initial"), COLLAPSED, 1);
}

/// `<pre>`'s own `white-space` is its default, which a style overrides.
#[test]
fn a_style_overrides_the_tags_default() {
    check(
        "<pre style=\"white-space:normal\">a<br> </pre>",
        "<pre>a\n</pre>",
        1,
    );
}

#[test]
fn a_wbr_after_the_last_br_keeps_its_line() {
    for html in [
        "<p>a<br><wbr></p>",
        "<p>a<br><wbr> </p>",
        "<p>a<br> <wbr></p>",
        "<p>a<br><wbr>\n</p>",
        "<p>a<br><span><wbr></span></p>",
    ] {
        check(html, "<p>a<br><br></p>", 2);
    }
    // Loose content, ended by its container.
    check("<div>a<br><wbr></div>", "<p>a<br><br></p>", 2);
    // A `<wbr>` before the `<br>` is on the line the `<br>` ends.
    check("<p>a<wbr><br></p>", COLLAPSED, 1);
    // A `<br>` after it ends its line and is the block's last: no line.
    check("<p>a<br><wbr><br></p>", "<p>a<br><br></p>", 2);
    check("<p>a<br><wbr>b</p>", "<p>a<br>b</p>", 2);
}
