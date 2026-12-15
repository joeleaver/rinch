//! What a `<br>`-led or table HTML block reads as where the HTML reader's
//! reading differs from what a browser shows, and what strict refuses there
//! (#3507).
//!
//! - `<br>`s before a block element read as the textblock of breaks that
//!   `<br>` alone on a line reads as, the same as `<br>`s after one. They read
//!   as an empty paragraph, which the writer writes as nothing.
//! - Strict refuses table parts outside a `<table>`, which the reader makes a
//!   table and a browser shows as text, and a link that does not arrive
//!   whole (nothing in it, or text of it in code or a code block), in HTML
//!   and in Markdown (`[](url)`).

use rinch_editor_core::serialize::{
    Construct, MarkdownError, doc_from_markdown, doc_from_markdown_strict, doc_to_markdown,
};
use rinch_editor_core::{Attrs, Fragment, Node, Schema};

fn br(s: &Schema) -> Node {
    s.create_node("hard_break", Attrs::new(), Fragment::empty())
        .unwrap()
}

fn p(s: &Schema, inline: Vec<Node>) -> Node {
    s.create_node("paragraph", Attrs::new(), Fragment::from_children(inline))
        .unwrap()
}

fn x(s: &Schema) -> Node {
    p(s, vec![s.text("x").unwrap()])
}

fn doc(s: &Schema, blocks: Vec<Node>) -> Node {
    s.create_node("doc", Attrs::new(), Fragment::from_children(blocks))
        .unwrap()
}

/// Read `md` both ways, require `want` from each, and require that what the
/// writer writes for it reads back as it.
fn reads_as(s: &Schema, md: &str, want: &Node) {
    assert_eq!(&doc_from_markdown(s, md).unwrap(), want, "lenient {md:?}");
    let strict = doc_from_markdown_strict(s, md)
        .unwrap_or_else(|e| panic!("strict read of {md:?} failed: {e}"));
    assert_eq!(&strict, want, "strict {md:?}");
    let written = doc_to_markdown(want);
    assert_eq!(
        &doc_from_markdown(s, &written).unwrap(),
        want,
        "{written:?}"
    );
}

/// Whether a node in `node` carries a link mark.
fn has_link(node: &Node) -> bool {
    node.marks().iter().any(|m| m.type_name() == "link")
        || node.content().children().iter().any(has_link)
}

/// Strict refuses `md` as `construct`; lenient reads it.
fn strict_refuses(s: &Schema, md: &str, construct: Construct) {
    match doc_from_markdown_strict(s, md) {
        Err(MarkdownError::Unsupported { construct: c, .. }) => assert_eq!(c, construct, "{md:?}"),
        other => panic!("{md:?}: expected a refusal, got {other:?}"),
    }
    doc_from_markdown(s, md).unwrap_or_else(|e| panic!("lenient read of {md:?} failed: {e}"));
}

#[test]
fn breaks_before_a_block_read_as_breaks_after_one_do() {
    let s = Schema::starter_kit();
    reads_as(
        &s,
        "<br>\n<p>x</p>\n<br>\n",
        &doc(&s, vec![p(&s, vec![br(&s)]), x(&s), p(&s, vec![br(&s)])]),
    );
    reads_as(
        &s,
        "<br>\n<BR/>\n<p>x</p>\n",
        &doc(&s, vec![p(&s, vec![br(&s), br(&s)]), x(&s)]),
    );
    // Breaks in a wrapper count too: the reader ends the line at the last.
    for md in [
        "<br>\n<b><br><br></b>\n<p>x</p>\n",
        "<br>\n<br><b><br></b>\n<p>x</p>\n",
    ] {
        let read = doc_from_markdown_strict(&s, md).unwrap();
        let first = read.child(0);
        assert_eq!(first.child_count(), 3, "{md:?}: {read:?}");
        assert!(
            first
                .content()
                .children()
                .iter()
                .all(|n| n.type_name() == "hard_break")
        );
        assert_eq!(read.child(1), &x(&s), "{md:?}");
    }
    // The same as each `<br>` line standing alone.
    assert_eq!(
        doc_from_markdown(&s, "<br>\n<p>x</p>\n<br>\n").unwrap(),
        doc_from_markdown(&s, "<br>\n\nx\n\n<br>\n").unwrap()
    );
    // Text after the breaks is the paragraph they start, as before.
    reads_as(
        &s,
        "<br>\nt\n<p>x</p>\n",
        &doc(&s, vec![p(&s, vec![br(&s), s.text("t").unwrap()]), x(&s)]),
    );
}

#[test]
fn strict_refuses_table_parts_outside_a_table() {
    let s = Schema::starter_kit();
    strict_refuses(&s, "<br>\n<td>x</td>\n", Construct::HtmlBlock);
    strict_refuses(&s, "<br>\n<tr><td>x</td></tr>\n", Construct::HtmlBlock);
    strict_refuses(
        &s,
        "<table><tr><td>a</td></tr></table><td>x</td><table><tr><td>b</td></tr></table>\n",
        Construct::HtmlBlock,
    );
    // Inside a `<table>`, a cell needs no row written round it.
    let read = doc_from_markdown_strict(&s, "<table><td>x</td></table>\n").unwrap();
    assert_eq!(read.child(0).type_name(), "table", "{read:?}");
}

#[test]
fn strict_refuses_a_link_with_nothing_in_it() {
    let s = Schema::starter_kit();
    strict_refuses(
        &s,
        "<br>\n<a href=\"https://x\"></a>\n",
        Construct::HtmlBlock,
    );
    strict_refuses(
        &s,
        "<br>\nt<a href=\"https://x\"> </a>\n",
        Construct::HtmlBlock,
    );
    strict_refuses(
        &s,
        "<table><tr><td><a href=\"https://x\"></a>a</td></tr></table>\n",
        Construct::HtmlBlock,
    );
    strict_refuses(&s, "[](https://x)\n", Construct::Other);
    strict_refuses(&s, "a [<u></u>](https://x) b\n", Construct::Other);
    // Code excludes the link mark, and a code block takes no marks, so a
    // link's text inside either (whichever is nested in which) loses it.
    strict_refuses(&s, "[`c`](https://x)\n", Construct::Other);
    for md in [
        "<br>\n<a href=\"https://x\"><code>c</code></a>\n",
        "<table><tr><td><a href=\"https://x\"><code>c</code></a></td></tr></table>\n",
        // The other nesting: the link inside the code, or inside a code block.
        "<br>\n<code><a href=\"https://x\">c</a></code>\n",
        "<table><tr><td><code><a href=\"https://x\">c</a></code></td></tr></table>\n",
        "<br>\n<pre><a href=\"https://x\">c</a></pre>\n",
        "<table><tr><td><pre><a href=\"https://x\">c</a></pre></td></tr></table>\n",
        // Part of a link lost, or a second link with the same `href` lost
        // beside one that arrives.
        "<br>\n<a href=\"https://x\">a</a> <code><a href=\"https://x\">c</a></code>\n",
        "<br>\n<a href=\"https://x\">a<pre>c</pre></a>\n",
        "<br>\n<a href=\"https://x\">a<code>c</code></a>\n",
    ] {
        strict_refuses(&s, md, Construct::HtmlBlock);
    }
    // A link whose text and images all take the link mark arrives whole.
    for md in [
        "<br>\n<a href=\"https://x\">y</a>\n",
        "<br>\n<a href=\"https://x\">&nbsp;</a>\n",
        "<br>\n<a href=\"https://x\"><img src=\"https://y/i.png\"></a>\n",
        "<table><tr><td><a href=\"https://x\">a</a></td></tr></table>\n",
        "<br>\n<a href=\"https://x\">a</a> <a href=\"https://y\">b<b>c</b></a>\n",
        "<br>\n<a href=\"https://x\">a<br>b</a>\n",
        "[a](https://x)\n",
        "[![](https://y/i.png)](https://x)\n",
    ] {
        let read = doc_from_markdown_strict(&s, md)
            .unwrap_or_else(|e| panic!("strict read of {md:?} failed: {e}"));
        assert!(has_link(&read), "{md:?}: {read:?}");
    }
    // A link on the space between two words in a cell is kept, and what the
    // writer writes for it, `a<a href> </a>b`, strict reads back.
    let md = "<table><tr><td>a<a href=\"https://x\"> </a>b</td></tr></table>\n";
    let lenient = doc_from_markdown(&s, md).unwrap();
    assert!(has_link(&lenient), "{lenient:?}");
    assert_eq!(doc_from_markdown_strict(&s, md).unwrap(), lenient);
    let written = doc_to_markdown(&lenient);
    assert_eq!(
        doc_from_markdown_strict(&s, &written).unwrap(),
        lenient,
        "{written:?}"
    );
}
