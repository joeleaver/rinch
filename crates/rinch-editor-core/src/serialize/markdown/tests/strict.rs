//! The strict reader: what it refuses, and the line it names.

use super::*;

fn refusal(md: &str) -> (Construct, usize) {
    match doc_from_markdown_strict(&s(), md) {
        Err(MarkdownError::Unsupported {
            construct, line, ..
        }) => (construct, line),
        other => panic!("{md:?}: expected a refusal, got {other:?}"),
    }
}

#[test]
fn strict_names_the_construct_and_its_line() {
    assert_eq!(
        refusal("# T\n\ntext[^1]\n\n[^1]: note"),
        (Construct::Footnote, 3)
    );
    assert_eq!(
        refusal("intro\n\n- [ ] todo\n- done"),
        (Construct::TaskList, 3)
    );
    assert_eq!(
        refusal("a\n\nb\n\n<div>\nraw\n</div>"),
        (Construct::HtmlBlock, 5)
    );
    assert_eq!(refusal("<!-- note -->"), (Construct::HtmlBlock, 1));
    assert_eq!(refusal("one\ntwo <kbd> three"), (Construct::InlineHtml, 2));
    assert_eq!(
        refusal("a\n\nsome <u>underlined"),
        (Construct::UnmatchedTag, 3)
    );
    assert_eq!(refusal("stray</sup>"), (Construct::UnmatchedTag, 1));
    assert_eq!(
        refusal("x\n\n[c](javascript:alert(1))"),
        (Construct::UnsafeLink, 3)
    );
    assert_eq!(
        refusal("x\ny\n![c](javascript:alert(1))"),
        (Construct::UnsafeImage, 3)
    );
    assert_eq!(
        refusal(
            "<table><tr><td>a</td></tr></table>\n\n<table><caption>c</caption><tr><td>a</td></tr></table>"
        ),
        (Construct::HtmlBlock, 3)
    );
    let e = doc_from_markdown_strict(&s(), "\n\n- [ ] todo\n- not").unwrap_err();
    assert_eq!(e.to_string(), "line 3: task list is not supported: [ ]");
}

#[test]
fn lenient_keeps_what_strict_refuses_as_before() {
    let schema = s();
    // Footnotes, and a task marker in a list some of whose items have
    // none, are text to the lenient parse.
    let d = doc_from_markdown(&schema, "- [ ] todo\n- not").unwrap();
    assert_eq!(
        d.child(0).child(0).child(0).child(0).text(),
        Some("[ ] todo")
    );
    // Raw HTML blocks are dropped.
    let d = doc_from_markdown(&schema, "<div>x</div>\n\nafter").unwrap();
    assert_eq!(d.child_count(), 1);
    // An unclosed tag marks the rest of its block only.
    let d = doc_from_markdown(&schema, "a <u>b\n\nc").unwrap();
    assert_eq!(d.child(0).child(1).marks()[0].type_name(), "underline");
    assert!(d.child(1).child(0).marks().is_empty());
}

/// An image in a table written as HTML keeps its data attributes and `width`, and the
/// strict reader takes that markup back; a `width` the import would not
/// keep (a percentage, an error) is a refusal, not a silent drop.
#[test]
fn an_image_in_an_html_table_keeps_data_attrs_and_width() {
    let schema = s();
    let table = |img: &str| {
        format!(
            "<table>\n<tbody><tr><td colspan=\"2\">{img}</td></tr><tr><td>a</td><td>b</td></tr></tbody>\n</table>"
        )
    };
    let md = table(r#"<img src="a.png" data-ref="r1" width="320px">"#);
    let d = doc_from_markdown_strict(&schema, &md).unwrap();
    let img = d.child(0).child(0).child(0).child(0).child(0);
    assert_eq!(img.type_name(), "image");
    assert_eq!(img.attrs().get_str("data-ref"), Some("r1"));
    assert_eq!(img.attrs().get_int("width"), Some(320));
    let out = doc_to_markdown(&d);
    assert!(out.contains(r#"data-ref="r1""#), "{out}");
    assert!(out.contains(r#"width="320""#), "{out}");
    for width in ["50%", "+5", "0", "abc"] {
        let md = table(&format!(r#"<img src="a.png" width="{width}">"#));
        match doc_from_markdown_strict(&schema, &md) {
            Err(MarkdownError::Unsupported { .. }) => {}
            other => panic!("{width}: expected a refusal, got {other:?}"),
        }
    }
}

#[test]
fn strict_accepts_html_tables_without_paragraphs() {
    let schema = s();
    let d = doc_from_markdown_strict(
        &schema,
        "<table>\n<thead><tr><th>h</th></tr></thead>\n<tbody><tr><td><b>x</b></td></tr></tbody>\n</table>",
    )
    .unwrap();
    let tb = d.child(0);
    assert_eq!(tb.type_name(), "table");
    assert_eq!(tb.child(0).child(0).type_name(), "table_header_cell");
}
