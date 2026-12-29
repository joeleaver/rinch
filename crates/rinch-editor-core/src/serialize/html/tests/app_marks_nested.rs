//! Marks of an app's own that lie over one text: several of one type, and one whose own
//! look is a colour or a weight, beside a real one.

use super::*;
use crate::schema::{AttrSpec, MarkSpan, MarkSpec};

/// `comment` may be on a text several times, `reviewer` says it may not, and `tone` is
/// shown with the `style` its attribute holds.
fn schema() -> Schema {
    let by_id = MarkSpan {
        write: |attrs| Some(vec![("data-comment", attrs.get_str("id")?.to_string())]),
        read: |attributes| {
            let (_, id) = attributes.iter().find(|(n, _)| n == "data-comment")?;
            Some(Attrs::from_iter([("id", AttrValue::from(id.as_str()))]))
        },
    };
    let once = MarkSpan {
        write: |attrs| Some(vec![("data-reviewer", attrs.get_str("id")?.to_string())]),
        read: |attributes| {
            let (_, id) = attributes.iter().find(|(n, _)| n == "data-reviewer")?;
            Some(Attrs::from_iter([("id", AttrValue::from(id.as_str()))]))
        },
    };
    let tone = MarkSpan {
        write: |attrs| {
            let look = attrs.get_str("look")?.to_string();
            Some(vec![("data-tone", look.clone()), ("style", look)])
        },
        read: |attributes| {
            let (_, look) = attributes.iter().find(|(n, _)| n == "data-tone")?;
            Some(Attrs::from_iter([("look", AttrValue::from(look.as_str()))]))
        },
    };
    let spec = |name: &str, attr: &str| MarkSpec::builder(name).attr(attr, AttrSpec::required());
    Schema::starter_kit_builder()
        .mark("comment", spec("comment", "id").span(by_id).build())
        .mark(
            "reviewer",
            spec("reviewer", "id")
                .excludes("reviewer")
                .span(once)
                .build(),
        )
        .mark(
            "tone",
            spec("tone", "look").excludes("tone").span(tone).build(),
        )
        .build()
}

fn mark(s: &Schema, name: &str, attrs: &[(&str, &str)]) -> Mark {
    let attrs = attrs.iter().map(|(k, v)| (*k, AttrValue::from(*v)));
    let mt = s.mark_type(name).unwrap().clone();
    let attrs = mt.compute_attrs(&Attrs::from_iter(attrs)).unwrap();
    Mark::new(mt, attrs)
}

/// One paragraph of `runs`, its marks put on in the order given.
fn doc(s: &Schema, runs: &[(&str, Vec<Mark>)]) -> Node {
    let inline = runs.iter().map(|(text, marks)| {
        let set = marks.iter().fold(Vec::new(), |set, m| m.add_to_set(&set));
        s.text_with_marks(text, set).unwrap()
    });
    let para = s
        .branch("paragraph", Fragment::from_children(inline.collect()))
        .unwrap();
    s.branch("doc", Fragment::from_node(para)).unwrap()
}

fn read(s: &Schema, html: &str) -> Node {
    let slice = slice_from_html(s, html).unwrap();
    s.branch("doc", slice.content).unwrap()
}

/// The marks of the first run of `html`, each `name` or `name=value`.
fn marks(html: &str) -> Vec<String> {
    let doc = read(&schema(), html);
    let run = doc.child(0).child(0).clone();
    run.marks()
        .iter()
        .map(|m| match m.attrs.iter().next() {
            Some((_, AttrValue::Str(v))) => format!("{}={v}", m.type_name()),
            _ => m.type_name().to_string(),
        })
        .collect()
}

#[test]
fn comments_that_overlap_come_back_whole() {
    let s = std::rc::Rc::new(schema());
    let one = || mark(&s, "comment", &[("id", "1")]);
    let two = || mark(&s, "comment", &[("id", "2")]);
    let of = |both: Vec<Mark>| {
        doc(
            &s,
            &[
                ("hel", vec![one()]),
                ("lo", both),
                (" wo", vec![two()]),
                ("rld", vec![]),
            ],
        )
    };
    let d = of(vec![one(), two()]);
    assert_eq!(d, of(vec![two(), one()]), "the order they were made in");
    assert_eq!(d.child(0).child(1).marks().len(), 2);
    let html = node_to_html(&d);
    assert_eq!(read(&s, &html), d, "{html}");

    // Built in the editor's own way.
    let state =
        crate::EditorState::create(s.clone(), doc(&s, &[("hello world", vec![])]), Vec::new());
    let mut tr = state.tr();
    tr.add_mark(4, 9, two()).unwrap();
    tr.add_mark(1, 6, one()).unwrap();
    assert_eq!(node_to_html(tr.doc()), html);
}

#[test]
fn a_comment_around_blocks_joins_the_one_inside() {
    let html = r#"<div><span data-comment="1"><p><span data-comment="2">x</span></p></span></div>"#;
    assert_eq!(marks(html), ["comment=1", "comment=2"]);
    // The same comment twice is one.
    let html = r#"<p><span data-comment="1"><span data-comment="1">x</span></span></p>"#;
    assert_eq!(marks(html), ["comment=1"]);
}

#[test]
fn a_mark_that_excludes_itself_has_the_innermost() {
    let html = r#"<p><span data-reviewer="1"><span data-reviewer="2">x</span></span></p>"#;
    assert_eq!(marks(html), ["reviewer=2"]);
    // So has a colour, and a link, as before.
    let html = r#"<p><span style="color:red"><span style="color:blue">x</span></span></p>"#;
    assert_eq!(marks(html), ["text_color=blue"]);
}

const LOOKS: [&str; 8] = [
    "color: red",
    "color: #b00020; font-weight: 700",
    "color: hsl(120, 100%, 25%)",
    "background-color: #ff0",
    "font-weight: bold; font-style: italic",
    "text-decoration: underline line-through",
    "vertical-align: super",
    "font-weight: 400; font-style: normal",
];

/// What a mark is itself shown with is not formatting besides, and formatting that is
/// there besides stays, whichever is inside and even where both look the same.
#[test]
fn a_marks_own_look_is_not_read_as_formatting() {
    let s = schema();
    for look in LOOKS {
        let tone = mark(&s, "tone", &[("look", look)]);
        let others = [
            vec![],
            vec![mark(&s, "text_color", &[("color", "red")])],
            vec![mark(&s, "text_color", &[("color", "#00f")])],
            vec![mark(&s, "highlight", &[("color", "#ff0")])],
            vec![mark(&s, "bold", &[])],
            vec![mark(&s, "italic", &[]), mark(&s, "underline", &[])],
        ];
        for other in others {
            let all = [vec![tone.clone()], other].concat();
            let d = doc(&s, &[("a", vec![tone.clone()]), (" ", vec![]), ("b", all)]);
            let html = node_to_html(&d);
            assert_eq!(read(&s, &html), d, "{html}");
        }
    }
}

#[test]
fn a_real_colour_or_bold_survives_in_either_order() {
    let tone =
        r#"<span data-tone="color: red; font-weight: bold" style="color: red; font-weight: bold">"#;
    for (open, close, found) in [
        (r#"<span style="color:red">"#, "</span>", "text_color=red"),
        (r#"<span style="color:blue">"#, "</span>", "text_color=blue"),
        ("<strong>", "</strong>", "bold"),
        (r#"<span style="font-weight:700">"#, "</span>", "bold"),
    ] {
        let want = {
            let mut want = vec![
                found.to_string(),
                "tone=color: red; font-weight: bold".into(),
            ];
            want.sort();
            want
        };
        assert_eq!(marks(&format!("<p>{open}{tone}x</span>{close}</p>")), want);
        assert_eq!(marks(&format!("<p>{tone}{open}x{close}</span></p>")), want);
    }
}

/// As Chrome 143 copies a part of a page that holds such a mark: the element's own
/// style with its colours rewritten, and the computed one filled in around it.
#[test]
fn a_mark_copied_from_a_page_keeps_only_its_own_look() {
    let copied = |look: &str, style: &str| {
        marks(&format!(
            r#"<p><span data-tone="{look}" style="{style}">x</span></p>"#
        ))
    };
    assert_eq!(
        copied(
            "color: #b00020; font-weight: 700",
            "font-style: normal; letter-spacing: normal; color: rgb(176, 0, 32); font-weight: 700;"
        ),
        ["tone=color: #b00020; font-weight: 700"]
    );
    // What the page adds, and the mark is not shown with, is read as on any span.
    assert_eq!(
        copied("color: red", "color: green; font-weight: 700"),
        ["bold", "text_color=green", "tone=color: red"]
    );
}
