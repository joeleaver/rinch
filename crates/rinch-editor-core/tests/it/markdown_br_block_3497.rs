//! An HTML block that a `<br>` starts keeps the lines under it (#3497).
//!
//! CommonMark's HTML block that `<br>` opens (type 7) runs to the next blank
//! line, so `<br>\ntext` is one block, which a browser shows as the break and
//! then `text`. The reader took only a block of nothing but `<br>`s and
//! refused any other, so the lenient read dropped it, text and all: `<br>\ntext`
//! read as one empty line.

use rinch_editor_core::serialize::{
    Construct, MarkdownError, doc_from_markdown, doc_from_markdown_strict, doc_to_markdown,
};
use rinch_editor_core::{AttrValue, Attrs, Fragment, Mark, Node, Schema};

fn t(s: &Schema, text: &str, marks: &[&Mark]) -> Node {
    let set: Vec<Mark> = marks.iter().map(|m| (*m).clone()).collect();
    s.text_with_marks(text, set).unwrap()
}

fn br(s: &Schema) -> Node {
    s.create_node("hard_break", Attrs::new(), Fragment::empty())
        .unwrap()
}

fn p(s: &Schema, inline: Vec<Node>) -> Node {
    s.create_node("paragraph", Attrs::new(), Fragment::from_children(inline))
        .unwrap()
}

fn doc(s: &Schema, blocks: Vec<Node>) -> Node {
    s.create_node("doc", Attrs::new(), Fragment::from_children(blocks))
        .unwrap()
}

/// Read `md` both ways and require `want` from each.
fn reads_as(s: &Schema, md: &str, want: &Node) {
    assert_eq!(&doc_from_markdown(s, md).unwrap(), want, "lenient {md:?}");
    let strict = doc_from_markdown_strict(s, md)
        .unwrap_or_else(|e| panic!("strict read of {md:?} failed: {e}"));
    assert_eq!(&strict, want, "strict {md:?}");
}

#[test]
fn text_under_a_br_line_is_kept() {
    let s = Schema::starter_kit();
    let want = doc(&s, vec![p(&s, vec![br(&s), t(&s, "text", &[])])]);
    reads_as(&s, "<br>\ntext\n", &want);
    // What the writer writes for that paragraph reads the same.
    assert_eq!(
        doc_from_markdown(&s, &doc_to_markdown(&want)).unwrap(),
        want
    );
    // Every break before the text is kept, in any spelling.
    reads_as(
        &s,
        "<br>\n<BR/>\ntext\n",
        &doc(&s, vec![p(&s, vec![br(&s), br(&s), t(&s, "text", &[])])]),
    );
    // A block that is only breaks still reads as it did.
    reads_as(&s, "<br>\n", &doc(&s, vec![p(&s, vec![br(&s)])]));
}

/// The lines are HTML, white space collapsed as a browser shows them:
/// Markdown is not read inside an HTML block, entities and mark tags are.
#[test]
fn the_lines_read_as_html() {
    let s = Schema::starter_kit();
    let u = Mark::new(s.mark_type("underline").unwrap().clone(), Attrs::new());
    reads_as(
        &s,
        "<br>\n   *a*  &amp;\n<u>b</u>  \nc\n",
        &doc(
            &s,
            vec![p(
                &s,
                vec![
                    br(&s),
                    t(&s, "*a* & ", &[]),
                    t(&s, "b", &[&u]),
                    t(&s, " c", &[]),
                ],
            )],
        ),
    );
    // A block element under the break: the break is a line of its own, as
    // `<br>` alone on a line is (#3507).
    reads_as(
        &s,
        "<br>\n<p>x</p>\n\nafter\n",
        &doc(
            &s,
            vec![
                p(&s, vec![br(&s)]),
                p(&s, vec![t(&s, "x", &[])]),
                p(&s, vec![t(&s, "after", &[])]),
            ],
        ),
    );
    // `<pre>` keeps its white space.
    let code = doc_from_markdown(&s, "<br>\n<pre>a\n  b</pre>\n").unwrap();
    let block = code.child(code.child_count() - 1);
    assert_eq!(block.type_name(), "code_block");
    assert_eq!(block.child(0).text(), Some("a\n  b"));
}

#[test]
fn a_task_item_keeps_the_text_under_its_br() {
    let s = Schema::starter_kit();
    let read = doc_from_markdown(&s, "- [x] <br>\n  text\n- [ ] plain\n").unwrap();
    // The same as the writer's spelling of that item: checked, a break, then
    // the text.
    let written = doc_from_markdown(&s, "- [x] \\\n  text\n- [ ] plain\n").unwrap();
    assert_eq!(read, written);
    let item = read.child(0).child(0);
    assert_eq!(item.attrs().get("checked"), Some(&AttrValue::Bool(true)));
    assert_eq!(
        item.child(0),
        &p(&s, vec![br(&s), t(&s, "text", &[])]),
        "{read:?}"
    );
    // In a list that is not a task list the marker is given back as text,
    // and the break and the text stay.
    let mixed = doc_from_markdown(&s, "- [x] <br>\n  text\n- plain\n").unwrap();
    assert_eq!(
        mixed.child(0).child(0).child(0),
        &p(&s, vec![t(&s, "[x] ", &[]), br(&s), t(&s, "text", &[])]),
        "{mixed:?}"
    );
}

/// Strict refuses what the HTML reader would drop, as for an HTML table.
#[test]
fn strict_refuses_what_the_lines_would_lose() {
    let s = Schema::starter_kit();
    for md in ["<br>\n<kbd>x</kbd>\n", "<br>\n<span title=\"t\">x</span>\n"] {
        match doc_from_markdown_strict(&s, md) {
            Err(MarkdownError::Unsupported { construct, .. }) => {
                assert_eq!(construct, Construct::HtmlBlock, "{md:?}")
            }
            other => panic!("{md:?}: expected a refusal, got {other:?}"),
        }
    }
    match doc_from_markdown_strict(&s, "<br>\n<a href=\"javascript:x\">y</a>\n") {
        Err(MarkdownError::Unsupported { construct, .. }) => {
            assert_eq!(construct, Construct::UnsafeLink)
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
    // Lenient keeps the text.
    let lenient = doc_from_markdown(&s, "<br>\n<kbd>x</kbd>\n").unwrap();
    assert_eq!(lenient, doc(&s, vec![p(&s, vec![br(&s), t(&s, "x", &[])])]));
}
