//! What the reader takes from pasted markup, and what it refuses.

use super::*;

#[test]
fn parse_drops_script_and_iframe() {
    let schema = s();
    let out = reserialize_via_slice(
        &schema,
        "<p>safe</p><script>alert(1)</script><iframe src=\"evil\"></iframe><p>after</p>",
    );
    assert!(!out.contains("alert"), "{out}");
    assert!(!out.contains("iframe"), "{out}");
    assert!(out.contains("safe"));
    assert!(out.contains("after"));
}

#[test]
fn parse_drops_event_handler_attrs() {
    let schema = s();
    let slice = slice_from_html(&schema, r#"<p onclick="steal()">hi</p>"#).unwrap();
    let html = node_to_html(&Node::new_branch(
        schema.node_type("doc").unwrap().clone(),
        Attrs::new(),
        slice.content,
    ));
    assert!(!html.contains("onclick"), "{html}");
    assert!(html.contains("hi"));
}

#[test]
fn parse_span_style_to_text_color() {
    let schema = s();
    let slice = slice_from_html(&schema, r#"<p><span style="color: red">x</span></p>"#).unwrap();
    // dig into doc > paragraph > text
    let para = slice.content.child(0);
    let text = para.child(0);
    assert_eq!(text.text(), Some("x"));
    assert!(
        text.marks()
            .iter()
            .any(|m| m.type_name() == "text_color" && m.attrs.get_str("color") == Some("red")),
        "marks: {:?}",
        text.marks()
    );
}

#[test]
fn parse_preserves_bold_link_marks() {
    let schema = s();
    let slice = slice_from_html(&schema, r#"<p><b><a href="https://x.io">hi</a></b></p>"#).unwrap();
    let text = slice.content.child(0).child(0);
    let names: Vec<&str> = text.marks().iter().map(|m| m.type_name()).collect();
    assert!(names.contains(&"bold"), "{names:?}");
    assert!(names.contains(&"link"), "{names:?}");
    assert_eq!(
        text.marks()
            .iter()
            .find(|m| m.type_name() == "link")
            .and_then(|m| m.attrs.get_str("href")),
        Some("https://x.io")
    );
}

#[test]
fn parse_strips_javascript_url_link() {
    let schema = s();
    let slice = slice_from_html(&schema, r#"<p><a href="javascript:alert(1)">x</a></p>"#).unwrap();
    let text = slice.content.child(0).child(0);
    assert_eq!(text.text(), Some("x"));
    assert!(
        text.marks().is_empty(),
        "javascript: link must be dropped, got {:?}",
        text.marks()
    );
}

#[test]
fn parse_nested_list() {
    let schema = s();
    let slice = slice_from_html(&schema, "<ul><li>one</li><li>two</li></ul>").unwrap();
    let list = slice.content.child(0);
    assert_eq!(list.type_name(), "bullet_list");
    assert_eq!(list.child_count(), 2);
    let item0 = list.child(0);
    assert_eq!(item0.type_name(), "list_item");
    assert_eq!(item0.child(0).type_name(), "paragraph");
    assert_eq!(item0.child(0).child(0).text(), Some("one"));
}

#[test]
fn parse_blockquote_wraps_inline() {
    let schema = s();
    let slice = slice_from_html(&schema, "<blockquote>quoted</blockquote>").unwrap();
    let bq = slice.content.child(0);
    assert_eq!(bq.type_name(), "blockquote");
    assert_eq!(bq.child(0).type_name(), "paragraph");
    assert_eq!(bq.child(0).child(0).text(), Some("quoted"));
}

#[test]
fn parse_bare_inline_is_open_slice() {
    let schema = s();
    let slice = slice_from_html(&schema, "<strong>hi</strong>").unwrap();
    assert_eq!(slice.content.child_count(), 1);
    assert_eq!(slice.content.child(0).type_name(), "paragraph");
    // textblock first & last → open 1/1 so it merges inline on paste.
    assert_eq!((slice.open_start, slice.open_end), (1, 1));
}

#[test]
fn parse_then_serialize_round_trips_common_html() {
    let schema = s();
    let html = "<h1>Title</h1><p>Some <strong>bold</strong> and <em>italic</em>.</p>";
    assert_eq!(reserialize_via_slice(&schema, html), html);
}

#[test]
fn parse_ordered_list_start() {
    let schema = s();
    let slice = slice_from_html(&schema, r#"<ol start="3"><li>x</li></ol>"#).unwrap();
    let list = slice.content.child(0);
    assert_eq!(list.type_name(), "ordered_list");
    assert_eq!(list.attrs().get_int("start"), Some(3));
}

#[test]
fn parse_code_block() {
    let schema = s();
    let slice = slice_from_html(&schema, "<pre>fn main() {}</pre>").unwrap();
    let code = slice.content.child(0);
    assert_eq!(code.type_name(), "code_block");
    assert_eq!(code.child(0).text(), Some("fn main() {}"));
}

#[test]
fn parse_multibyte_comment_does_not_panic() {
    // Regression: the tokenizer byte-advanced then str-sliced inside comments.
    let schema = s();
    let slice = slice_from_html(&schema, "<!--é comment 🎉--><p>after</p>").unwrap();
    assert_eq!(slice.content.child(0).child(0).text(), Some("after"));
    // unterminated comment with multibyte must also be safe
    assert!(slice_from_html(&schema, "<!--café no closer 🎉").is_ok());
}

#[test]
fn parse_multibyte_in_dropped_tag_does_not_panic() {
    // Regression: skip_until_close_tag byte-advanced then str-sliced (case-fold).
    let schema = s();
    let slice = slice_from_html(&schema, "<style>café {}</style><p>hi</p>").unwrap();
    assert_eq!(slice.content.child(0).child(0).text(), Some("hi"));
    assert!(slice_from_html(&schema, "<script>let x='ünïcödé';</script><p>y</p>").is_ok());
}

#[test]
fn parse_rejects_unsafe_css_color() {
    let schema = s();
    let slice = slice_from_html(
        &schema,
        r#"<p><span style="color: expression(alert(1))">x</span></p>"#,
    )
    .unwrap();
    let text = slice.content.child(0).child(0);
    assert_eq!(text.text(), Some("x"));
    assert!(
        text.marks().is_empty(),
        "expression() color must be rejected, got {:?}",
        text.marks()
    );
    // a legitimate color is still accepted
    let ok = slice_from_html(&schema, r#"<p><span style="color:#ff0000">y</span></p>"#).unwrap();
    assert!(
        ok.content
            .child(0)
            .child(0)
            .marks()
            .iter()
            .any(|m| m.type_name() == "text_color")
    );
}

#[test]
fn parse_image_data_uri_svg_rejected_raster_allowed() {
    let schema = s();
    // svg+xml can carry script → dropped
    let svg = slice_from_html(
        &schema,
        r#"<p><img src="data:image/svg+xml,<svg onload=alert(1)>"></p>"#,
    )
    .unwrap();
    assert!(
        !svg.content
            .child(0)
            .content()
            .children()
            .iter()
            .any(|n| n.type_name() == "image"),
        "data:image/svg+xml must be dropped"
    );
    // a raster data URI is allowed
    let png = slice_from_html(&schema, r#"<p><img src="data:image/png;base64,AAAA"></p>"#).unwrap();
    assert!(
        png.content
            .child(0)
            .content()
            .children()
            .iter()
            .any(|n| n.type_name() == "image")
    );
}

// #705: `parse_style` must not treat a `;` or `:` inside `url(...)` or a
// quoted string as a declaration boundary.

/// A `;` inside an unquoted `url(...)` is part of the value, not a
/// separator — a data URL is exactly where one turns up.
#[test]
fn parse_style_keeps_a_semicolon_inside_a_data_url_whole() {
    let style = "background-image: url(data:image/png;base64,QUJD); color: red";
    assert_eq!(
        parse_style(style, "background-image"),
        Some("url(data:image/png;base64,QUJD)".to_string())
    );
    assert_eq!(parse_style(style, "color"), Some("red".to_string()));
}

/// A `;` (and a `:`) inside a quoted `content` value must not fabricate a
/// declaration that hijacks a later real one of the same name.
#[test]
fn parse_style_does_not_let_a_quoted_value_hijack_a_later_declaration() {
    let style = r#"content: "a; color: blue"; color: red"#;
    assert_eq!(parse_style(style, "color"), Some("red".to_string()));
    assert_eq!(
        parse_style(style, "content"),
        Some(r#""a; color: blue""#.to_string())
    );
}
