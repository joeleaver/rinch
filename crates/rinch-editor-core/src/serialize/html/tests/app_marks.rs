//! A mark type of an app's own ([`MarkSpan`]): written as the `<span>` it says, read back
//! from it, and dropped from the HTML (never from the document) when it is not shown.

use super::*;
use crate::schema::{AttrSpec, MarkSpan, MarkSpec};

fn voice() -> MarkSpan {
    MarkSpan {
        write: |attrs| {
            let name = attrs.get_str("name").filter(|n| *n != "unknown")?;
            Some(vec![
                ("data-voice", name.to_string()),
                ("style", "font-size: 2em".to_string()),
            ])
        },
        read: |attributes| {
            let (_, name) = attributes.iter().find(|(n, _)| n == "data-voice")?;
            Some(Attrs::from_iter([("name", AttrValue::from(name.as_str()))]))
        },
    }
}

fn schema() -> Schema {
    let spec = |name: &str| {
        MarkSpec::builder(name)
            .attr("name", AttrSpec::required())
            .excludes(name)
            .span(voice())
            .build()
    };
    Schema::starter_kit_builder()
        .mark("voice", spec("voice"))
        .build()
}

fn doc(schema: &Schema, name: &str) -> Node {
    let mark = Mark::new(
        schema.mark_type("voice").unwrap().clone(),
        Attrs::from_iter([("name", AttrValue::from(name))]),
    );
    let text = schema.text_with_marks("aloud", vec![mark]).unwrap();
    let para = schema
        .branch("paragraph", Fragment::from_node(text))
        .unwrap();
    schema.branch("doc", Fragment::from_node(para)).unwrap()
}

#[test]
fn an_apps_mark_is_written_as_its_span_and_read_back() {
    let s = schema();
    let doc = doc(&s, "a\"b<");
    let html = node_to_html(&doc);
    assert_eq!(
        html,
        "<p><span data-voice=\"a&quot;b&lt;\" style=\"font-size: 2em\">aloud</span></p>"
    );
    let back = slice_from_html(&s, &html).unwrap();
    assert_eq!(s.branch("doc", back.content).unwrap(), doc);
    // It is one of the span's marks, beside those the reader knows.
    let both = slice_from_html(
        &s,
        r#"<p><span data-voice="x" style="color:red">a</span></p>"#,
    )
    .unwrap();
    let marks: Vec<String> = both
        .content
        .child(0)
        .content()
        .child(0)
        .marks()
        .iter()
        .map(|m| m.type_name().to_string())
        .collect();
    assert_eq!(marks, ["text_color", "voice"]);
    // A schema without it drops it, as any other span.
    let plain = slice_from_html(&super::s(), &html).unwrap();
    assert!(plain.content.child(0).content().child(0).marks().is_empty());
}

#[test]
fn a_value_the_app_does_not_show_leaves_the_text_plain_and_the_mark_in_the_document() {
    let s = schema();
    let doc = doc(&s, "unknown");
    assert_eq!(node_to_html(&doc), "<p>aloud</p>");
    assert_eq!(mark_dom_tag(&doc.child(0).child(0).marks()[0]), None);
    assert_eq!(doc.child(0).child(0).marks().len(), 1);
}

/// A `read` that leaves out an attribute the type requires makes no mark; everything else
/// the span and the page say is read, around text and around blocks.
#[test]
fn a_read_without_a_required_attribute_drops_that_mark_only() {
    let span = MarkSpan {
        write: |_| None,
        read: |attributes| {
            attributes
                .iter()
                .any(|(n, _)| n == "data-voice")
                .then(Attrs::new)
        },
    };
    let spec = MarkSpec::builder("voice")
        .attr("name", AttrSpec::required())
        .span(span)
        .build();
    let s = Schema::starter_kit_builder().mark("voice", spec).build();
    for html in [
        r#"<p><b>x</b></p><p><span data-voice="a" style="color:red">y</span></p>"#,
        r#"<p><b>x</b></p><span data-voice="a" style="color:red"><p>y</p></span>"#,
    ] {
        let blocks = slice_from_html(&s, html).unwrap().content;
        let run = |i: usize| {
            let run = blocks.child(i).content().child(0).clone();
            let names: Vec<String> = run
                .marks()
                .iter()
                .map(|m| m.type_name().to_string())
                .collect();
            (run.text().unwrap().to_string(), names)
        };
        assert_eq!(run(0), ("x".into(), vec!["bold".to_string()]), "{html}");
        assert_eq!(
            run(1),
            ("y".into(), vec!["text_color".to_string()]),
            "{html}"
        );
    }
}
