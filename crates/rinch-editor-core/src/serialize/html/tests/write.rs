//! What the writer writes, and what reads back the same.

use super::*;

#[test]
fn serialize_heading_and_paragraph() {
    let schema = s();
    let heading = Node::new_branch(
        schema.node_type("heading").unwrap().clone(),
        Attrs::from_iter([("level", AttrValue::Int(2))]),
        Fragment::from_node(schema.text("Title").unwrap()),
    );
    let para = Node::new_branch(
        schema.node_type("paragraph").unwrap().clone(),
        Attrs::new(),
        Fragment::from_node(schema.text("Body").unwrap()),
    );
    let doc = Node::new_branch(
        schema.node_type("doc").unwrap().clone(),
        Attrs::new(),
        Fragment::from_children(vec![heading, para]),
    );
    assert_eq!(node_to_html(&doc), "<h2>Title</h2><p>Body</p>");
}

#[test]
fn serialize_text_align_as_inline_style() {
    let schema = s();
    let block = |ty: &str, align: &str, text: &str| {
        Node::new_branch(
            schema.node_type(ty).unwrap().clone(),
            Attrs::from_iter([("text_align", AttrValue::from(align))]),
            Fragment::from_node(schema.text(text).unwrap()),
        )
    };
    // Every stored alignment projects to a `text-align` inline style, an explicit
    // `left` included (#2210); an unrecognized value is omitted.
    assert_eq!(
        node_to_html(&block("paragraph", "center", "c")),
        r#"<p style="text-align:center">c</p>"#
    );
    assert_eq!(
        node_to_html(&block("paragraph", "right", "r")),
        r#"<p style="text-align:right">r</p>"#
    );
    assert_eq!(
        node_to_html(&block("heading", "justify", "j")),
        r#"<h1 style="text-align:justify">j</h1>"#
    );
    assert_eq!(
        node_to_html(&block("paragraph", "left", "l")),
        r#"<p style="text-align:left">l</p>"#
    );
    assert_eq!(
        node_to_html(&block("paragraph", "bogus; color:red", "x")),
        "<p>x</p>",
        "an unrecognized alignment must never leak into the style attribute"
    );
}

#[test]
fn text_align_round_trips_through_html() {
    let schema = s();
    // The alignment the serializer emits must survive being parsed back — this
    // is the copy/paste path (`selection_clipboard` -> `replace_selection_with_html`)
    // and `load_html` of previously exported markup.
    for (html, want) in [
        (r#"<p style="text-align:center">hi</p>"#, Some("center")),
        (r#"<p style="text-align:right">hi</p>"#, Some("right")),
        (r#"<h2 style="text-align:justify">hi</h2>"#, Some("justify")),
        // An explicit left survives, distinct from unset (#2210).
        (r#"<p style="text-align:left">hi</p>"#, Some("left")),
        (r#"<p>hi</p>"#, None),
    ] {
        let slice = slice_from_html(&schema, html).unwrap();
        let block = slice.content.child(0);
        assert_eq!(block.attrs().get_str("text_align"), want, "parsing {html}");
        // Full round-trip: the re-serialized markup matches the input.
        assert_eq!(node_to_html(block), html, "re-serializing {html}");
    }
}

#[test]
fn text_align_parse_is_whitelisted_and_tolerant() {
    let schema = s();
    let align_of = |html: &str| {
        slice_from_html(&schema, html)
            .unwrap()
            .content
            .child(0)
            .attrs()
            .get_str("text_align")
            .map(str::to_string)
    };
    // Tolerant of real-world CSS shapes the serializer itself never emits.
    assert_eq!(
        align_of(r#"<p style="text-align: CENTER;">x</p>"#).as_deref(),
        Some("center")
    );
    assert_eq!(
        align_of(r#"<p style="color:red; text-align:right">x</p>"#).as_deref(),
        Some("right")
    );
    // Everything else leaves `text_align` **absent**. A value outside the
    // whitelist is dropped rather than trusted, and an unset optional attribute
    // is not materialized to its default — the view and the serializer resolve a
    // missing alignment to left-aligned at the point of use.
    for html in [
        r#"<p style="text-align:end">x</p>"#, // valid CSS, outside the whitelist
        r#"<p style="text-align:inherit">x</p>"#,
        r#"<p>x</p>"#, // no style at all
    ] {
        assert_eq!(
            align_of(html),
            None,
            "an unrecognized alignment must be dropped, not stored: {html}"
        );
    }
    // A rejected alignment must also not leak into the re-serialized markup.
    let slice = slice_from_html(&schema, r#"<p style="text-align:end">x</p>"#).unwrap();
    assert_eq!(node_to_html(slice.content.child(0)), "<p>x</p>");
}

#[test]
#[cfg(feature = "serde")]
fn text_align_round_trips_through_doc_json() {
    use crate::serialize::doc_json::DocNode;
    let schema = s();
    let para = Node::new_branch(
        schema.node_type("paragraph").unwrap().clone(),
        Attrs::from_iter([("text_align", AttrValue::from("center"))]),
        Fragment::from_node(schema.text("hi").unwrap()),
    );
    let doc = Node::new_branch(
        schema.node_type("doc").unwrap().clone(),
        Attrs::new(),
        Fragment::from_node(para),
    );
    // Node -> DocNode -> JSON string -> DocNode -> Node preserves the alignment.
    let wire = doc.to_doc().unwrap();
    let json = serde_json::to_string(&wire).unwrap();
    assert!(
        json.contains(r#""text_align":"center""#),
        "alignment must appear on the wire: {json}"
    );
    let parsed: DocNode = serde_json::from_str(&json).unwrap();
    let back = schema.node_from_doc(&parsed).unwrap();
    assert_eq!(
        back.content().child(0).attrs().get_str("text_align"),
        Some("center")
    );
    // And it still projects to the inline style after the round-trip.
    assert_eq!(
        node_to_html(&back),
        r#"<p style="text-align:center">hi</p>"#
    );
}

#[test]
fn serialize_marks_nested_per_run() {
    let schema = s();
    let bold = Mark::new(schema.mark_type("bold").unwrap().clone(), Attrs::new());
    let link = Mark::new(
        schema.mark_type("link").unwrap().clone(),
        schema
            .mark_type("link")
            .unwrap()
            .compute_attrs(&Attrs::from_iter([(
                "href",
                AttrValue::from("https://x.io"),
            )]))
            .unwrap(),
    );
    let para = Node::new_branch(
        schema.node_type("paragraph").unwrap().clone(),
        Attrs::new(),
        Fragment::from_children(vec![
            schema.text_with_marks("a", vec![bold]).unwrap(),
            schema.text_with_marks("b", vec![link]).unwrap(),
        ]),
    );
    assert_eq!(
        node_to_html(&para),
        r#"<p><strong>a</strong><a href="https://x.io">b</a></p>"#
    );
}

#[test]
fn serialize_list_items_with_combined_marks() {
    // A bullet list whose items carry bold, italic, and bold+italic runs —
    // each run wraps innermost-first (marks[0] innermost), matching copy-out
    // HTML. Combined marks nest: [bold, italic] → <em><strong>…</strong></em>.
    let schema = s();
    let bold = || Mark::new(schema.mark_type("bold").unwrap().clone(), Attrs::new());
    let italic = || Mark::new(schema.mark_type("italic").unwrap().clone(), Attrs::new());
    let item = |run: Node| {
        let p = Node::new_branch(
            schema.node_type("paragraph").unwrap().clone(),
            Attrs::new(),
            Fragment::from_node(run),
        );
        Node::new_branch(
            schema.node_type("list_item").unwrap().clone(),
            Attrs::new(),
            Fragment::from_node(p),
        )
    };
    let list = Node::new_branch(
        schema.node_type("bullet_list").unwrap().clone(),
        Attrs::new(),
        Fragment::from_children(vec![
            item(schema.text_with_marks("a", vec![bold()]).unwrap()),
            item(schema.text_with_marks("b", vec![italic()]).unwrap()),
            item(schema.text_with_marks("c", vec![bold(), italic()]).unwrap()),
        ]),
    );
    assert_eq!(
        node_to_html(&list),
        "<ul><li><p><strong>a</strong></p></li>\
         <li><p><em>b</em></p></li>\
         <li><p><em><strong>c</strong></em></p></li></ul>"
    );
}

#[test]
fn serialize_escapes_text_and_attrs() {
    let schema = s();
    let link = Mark::new(
        schema.mark_type("link").unwrap().clone(),
        schema
            .mark_type("link")
            .unwrap()
            .compute_attrs(&Attrs::from_iter([(
                "href",
                AttrValue::from("https://x.io/?a=1&b=2"),
            )]))
            .unwrap(),
    );
    let para = Node::new_branch(
        schema.node_type("paragraph").unwrap().clone(),
        Attrs::new(),
        Fragment::from_children(vec![
            schema.text("a < b & c > d").unwrap(),
            schema.text_with_marks("link", vec![link]).unwrap(),
        ]),
    );
    let html = node_to_html(&para);
    assert!(html.contains("a &lt; b &amp; c &gt; d"), "{html}");
    assert!(
        html.contains(r#"href="https://x.io/?a=1&amp;b=2""#),
        "{html}"
    );
}

#[test]
fn serialize_void_elements() {
    let schema = s();
    let img = Node::new_branch(
        schema.node_type("image").unwrap().clone(),
        schema
            .node_type("image")
            .unwrap()
            .compute_attrs(&Attrs::from_iter([("src", AttrValue::from("a.png"))]))
            .unwrap(),
        Fragment::empty(),
    );
    let para = Node::new_branch(
        schema.node_type("paragraph").unwrap().clone(),
        Attrs::new(),
        Fragment::from_children(vec![
            img,
            Node::new_branch(
                schema.node_type("hard_break").unwrap().clone(),
                Attrs::new(),
                Fragment::empty(),
            ),
        ]),
    );
    assert_eq!(node_to_html(&para), r#"<p><img src="a.png"><br><br></p>"#);
}

/// An image's app data attributes and `width` survive copy and paste,
/// which is HTML: each `data-*` as itself, `width` as HTML's own
/// whole-pixel `width`.
#[test]
fn an_images_data_attrs_and_width_round_trip_through_html() {
    let schema = s();
    let img = schema
        .create_node(
            "image",
            Attrs::from_iter([
                ("src", AttrValue::from("a.png")),
                ("alt", AttrValue::from("a cat")),
                ("data-ref", AttrValue::from("3f9c\"<b>")),
                ("width", AttrValue::Int(320)),
            ]),
            Fragment::empty(),
        )
        .unwrap();
    let para = schema
        .branch("paragraph", Fragment::from_node(img.clone()))
        .unwrap();
    let html = node_to_html(&para);
    assert!(html.contains(r#"data-ref="3f9c&quot;&lt;b&gt;""#), "{html}");
    assert!(html.contains(r#"width="320""#), "{html}");
    let slice = slice_from_html(&schema, &html).unwrap();
    let back = slice.content.child(0).child(0);
    assert_eq!(back.attrs(), img.attrs(), "{html}");

    // Without them the markup is what it always was.
    let plain = schema
        .create_node(
            "image",
            Attrs::from_iter([("src", AttrValue::from("a.png"))]),
            Fragment::empty(),
        )
        .unwrap();
    let para = schema
        .branch("paragraph", Fragment::from_node(plain))
        .unwrap();
    assert_eq!(node_to_html(&para), r#"<p><img src="a.png"></p>"#);
}

/// The writer writes a positive `width` (clamped to the bound) and no
/// `width` at all for zero or a negative one.
#[test]
fn an_image_width_is_written_only_when_positive() {
    let schema = s();
    let html = |w: i64| {
        let img = schema
            .create_node(
                "image",
                Attrs::from_iter([
                    ("src", AttrValue::from("a.png")),
                    ("width", AttrValue::Int(w)),
                ]),
                Fragment::empty(),
            )
            .unwrap();
        let para = schema
            .branch("paragraph", Fragment::from_node(img))
            .unwrap();
        node_to_html(&para)
    };
    assert_eq!(html(0), r#"<p><img src="a.png"></p>"#);
    assert_eq!(html(-3), r#"<p><img src="a.png"></p>"#);
    assert_eq!(html(1), r#"<p><img src="a.png" width="1"></p>"#);
    assert_eq!(
        html(99_999_999_999_999),
        r#"<p><img src="a.png" width="65535"></p>"#
    );
}

#[test]
fn an_img_width_is_kept_only_as_whole_pixels() {
    let schema = s();
    let width = |w: &str| {
        let html = format!(r#"<p><img src="a.png" width="{w}"></p>"#);
        let slice = slice_from_html(&schema, &html).unwrap();
        slice.content.child(0).child(0).attrs().get_int("width")
    };
    // HTML's dimension rules (Chrome 153), rounded to whole pixels.
    for (value, want) in [
        ("320", 320),
        (" 64 ", 64),
        ("320px", 320),
        ("320abc", 320),
        ("1.5", 2),
        ("320.4", 320),
        ("0.5", 1),
        ("1e3", 1),
        ("\t\n 7", 7),
        // Clamped to the bound, not dropped.
        ("65535", 65535),
        ("65536", 65535),
        ("99999999999999", 65535),
    ] {
        assert_eq!(width(value), Some(want), "{value:?}");
    }
    for dropped in [
        "0", "0.4", "-5", "+5", "\u{a0}64", ".5", "50%", "50*", "abc", "", "  ",
    ] {
        assert_eq!(width(dropped), None, "{dropped:?}");
    }
}

#[test]
fn serialize_target_blank_link_adds_rel_noopener() {
    let schema = s();
    let mt = schema.mark_type("link").unwrap();
    let attrs = mt
        .compute_attrs(&Attrs::from_iter([
            ("href", AttrValue::from("https://x.io")),
            ("target", AttrValue::from("_blank")),
        ]))
        .unwrap();
    let para = Node::new_branch(
        schema.node_type("paragraph").unwrap().clone(),
        Attrs::new(),
        Fragment::from_node(
            schema
                .text_with_marks("x", vec![Mark::new(mt.clone(), attrs)])
                .unwrap(),
        ),
    );
    let html = node_to_html(&para);
    assert!(html.contains(r#"target="_blank""#), "{html}");
    assert!(html.contains(r#"rel="noopener noreferrer""#), "{html}");
}
