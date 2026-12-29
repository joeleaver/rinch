//! Marks: each alone, with edge whitespace, nested and adjacent, and the inline HTML the reader takes.

use super::*;
use crate::serialize::markdown::write::inline::Ctx;
use crate::serialize::markdown::write::marks::{close_mark, is_delimiter, open_mark};

#[test]
fn every_mark_alone_round_trips() {
    let schema = s();
    for (m, open, close) in all_marks(&schema) {
        let d = doc(
            &schema,
            vec![para(
                &schema,
                vec![
                    t(&schema, "a ", &[]),
                    t(&schema, "word", &[&m]),
                    t(&schema, " b", &[]),
                ],
            )],
        );
        let md = rt(&schema, &d);
        assert_eq!(md, format!("a {open}word{close} b"));
    }
}

/// The text of each run with the names of its marks.
fn runs(d: &Node) -> Vec<(String, Vec<String>)> {
    let mut out = Vec::new();
    fn walk(n: &Node, out: &mut Vec<(String, Vec<String>)>) {
        if let Some(t) = n.text() {
            let names = n
                .marks()
                .iter()
                .map(|m| m.type_name().to_string())
                .collect();
            out.push((t.to_string(), names));
        } else {
            for c in n.content().children() {
                walk(c, out);
            }
        }
    }
    walk(d, &mut out);
    out
}

#[test]
fn every_mark_with_edge_whitespace_round_trips() {
    let schema = s();
    let code = mark(&schema, "code", &[]);
    let mut cases: Vec<Mark> = all_marks(&schema).into_iter().map(|(m, _, _)| m).collect();
    cases.push(code);
    for m in &cases {
        for (before, text, after) in [
            ("x", "bold words ", "y"),
            ("x", " bold words", "y"),
            ("x", " both ", "y"),
            ("", "edge ", "z"),
            ("z", " edge", ""),
        ] {
            let mut inline = Vec::new();
            if !before.is_empty() {
                inline.push(t(&schema, before, &[]));
            }
            inline.push(t(&schema, text, &[m]));
            if !after.is_empty() {
                inline.push(t(&schema, after, &[]));
            }
            let d = doc(&schema, vec![para(&schema, inline)]);
            let md = doc_to_markdown(&d);
            let back =
                doc_from_markdown_strict(&schema, &md).unwrap_or_else(|e| panic!("{md:?}: {e}"));
            // The same text, the word still marked, no stray delimiters.
            let want_text = format!("{before}{text}{after}");
            let got = runs(&back);
            let got_text: String = got.iter().map(|(t, _)| t.as_str()).collect();
            assert_eq!(got_text, want_text, "{md:?}");
            let word = got
                .iter()
                .find(|(t, _)| t.contains(text.trim()))
                .unwrap_or_else(|| panic!("{md:?}: {got:?}"));
            assert_eq!(word.0.trim(), text.trim(), "{md:?}: {got:?}");
            assert!(word.1.iter().any(|n| n == m.type_name()), "{md:?}: {got:?}");
            // Writing what was read changes nothing (a fixed point).
            rt(&schema, &back);
            if is_delimiter(m) {
                // Whitespace sits outside the delimiters, never inside.
                let (open, close) = (open_mark(m), close_mark(m, Ctx::Block));
                let tight = format!("{open}{}{close}", text.trim());
                assert!(md.contains(&tight), "{md:?} lacks {tight:?}");
            } else {
                // Everything else keeps its whitespace exactly.
                assert_eq!(back, d, "{md:?}");
            }
        }
    }
    // The case from the report.
    let bold = mark(&schema, "bold", &[]);
    let d = doc(
        &schema,
        vec![para(
            &schema,
            vec![
                t(&schema, "bold words ", &[&bold]),
                t(&schema, "after", &[]),
            ],
        )],
    );
    assert_eq!(doc_to_markdown(&d), "**bold words** after");
}

#[test]
fn nested_marks_round_trip() {
    let schema = s();
    let bold = mark(&schema, "bold", &[]);
    let italic = mark(&schema, "italic", &[]);
    let u = mark(&schema, "underline", &[]);
    let red = mark(&schema, "text_color", &[("color", "#ff0000")]);
    let hl = mark(&schema, "highlight", &[("color", "#00ff00")]);
    let sup = mark(&schema, "superscript", &[]);
    let link = mark(&schema, "link", &[("href", "https://x.org")]);
    let d = doc(
        &schema,
        vec![
            // bold around italic
            para(
                &schema,
                vec![
                    t(&schema, "a ", &[&bold]),
                    t(&schema, "b", &[&bold, &italic]),
                    t(&schema, " c", &[&bold]),
                ],
            ),
            // underline overlapping a bold boundary
            para(
                &schema,
                vec![
                    t(&schema, "one ", &[&u]),
                    t(&schema, "two", &[&u, &bold]),
                    t(&schema, " three", &[&bold]),
                ],
            ),
            // colour inside highlight inside a link, with a superscript
            para(
                &schema,
                vec![
                    t(&schema, "E=mc", &[&link, &hl]),
                    t(&schema, "2", &[&link, &hl, &red, &sup]),
                    t(&schema, " ok", &[&link]),
                ],
            ),
        ],
    );
    let md = rt(&schema, &d);
    assert!(md.contains("**a *b* c**"), "{md}");
}

#[test]
fn adjacent_marks_round_trip() {
    let schema = s();
    let all: Vec<Mark> = all_marks(&schema).into_iter().map(|(m, _, _)| m).collect();
    for a in &all {
        for b in &all {
            if a.same_type(b) {
                continue;
            }
            let d = doc(
                &schema,
                vec![para(
                    &schema,
                    vec![t(&schema, "left", &[a]), t(&schema, "right", &[b])],
                )],
            );
            rt(&schema, &d);
        }
    }
}

#[test]
fn subscript_inside_superscript_reads_back() {
    let schema = s();
    let doc = doc_from_markdown_strict(&schema, "<sup>a<sub>b</sub>c</sup>").unwrap();
    let p = doc.child(0);
    let names: Vec<Vec<&str>> = p
        .content()
        .children()
        .iter()
        .map(|n| n.marks().iter().map(|m| m.type_name()).collect())
        .collect();
    assert_eq!(
        names,
        vec![vec!["superscript"], vec!["subscript"], vec!["superscript"]]
    );
}

#[test]
fn mark_tags_parse_case_and_quotes() {
    let schema = s();
    let doc = doc_from_markdown_strict(
        &schema,
        "<U>u</U> <span style='color: #123456;'>c</span> <mark style=\"background-color:yellow\">h</mark>",
    )
    .unwrap();
    let p = doc.child(0);
    let c = p
        .content()
        .children()
        .iter()
        .find(|n| n.text() == Some("c"))
        .unwrap();
    assert_eq!(c.marks()[0].attrs.get_str("color"), Some("#123456"));
    let h = p
        .content()
        .children()
        .iter()
        .find(|n| n.text() == Some("h"))
        .unwrap();
    assert_eq!(h.marks()[0].attrs.get_str("color"), Some("yellow"));
    assert!(p.content().children()[0].marks()[0].type_name() == "underline");
}

#[test]
fn other_inline_html_is_dropped_leniently_and_refused_strictly() {
    let schema = s();
    for (md, construct) in [
        (
            "a <span style=\"color:expression(x)\">b</span>",
            Construct::InlineHtml,
        ),
        ("a <span>b</span>", Construct::InlineHtml),
        (
            "a <span style=\"color:red;font-size:9px\">b</span>",
            Construct::InlineHtml,
        ),
        ("a <u title=\"x\">b</u>", Construct::InlineHtml),
        ("a <br class=\"x\"> b", Construct::InlineHtml),
        ("a <kbd>b</kbd>", Construct::InlineHtml),
    ] {
        let doc = doc_from_markdown(&schema, md).unwrap();
        assert!(
            doc.child(0)
                .content()
                .children()
                .iter()
                .all(|n| n.marks().is_empty()),
            "{md}: {doc:?}"
        );
        match doc_from_markdown_strict(&schema, md) {
            Err(MarkdownError::Unsupported {
                construct: c, line, ..
            }) => {
                assert_eq!(c, construct, "{md}");
                assert_eq!(line, 1);
            }
            other => panic!("{md}: expected a refusal, got {other:?}"),
        }
    }
}

/// A mark of an app's own is written as the `<span>` it is shown as, and not at all where
/// it is not shown. Reading makes no mark of it, nor leaves a tag in the text.
#[test]
fn an_apps_own_mark_is_written_as_its_span() {
    use crate::schema::{AttrSpec, MarkSpan, MarkSpec};
    let spec = MarkSpec::builder("voice")
        .attr("name", AttrSpec::required())
        .span(MarkSpan {
            write: |attrs| {
                let name = attrs.get_str("name").filter(|n| *n != "unknown")?;
                Some(vec![("style", format!("voice:\"{name}\""))])
            },
            read: |_| None,
        })
        .build();
    let schema = Schema::starter_kit_builder().mark("voice", spec).build();
    let voice = |name: &str| {
        Mark::new(
            schema.mark_type("voice").unwrap().clone(),
            Attrs::from_iter([("name", AttrValue::from(name))]),
        )
    };
    let bold = Mark::new(schema.mark_type("bold").unwrap().clone(), Attrs::new());
    let d = doc(
        &schema,
        vec![para(
            &schema,
            vec![
                t(&schema, "a ", &[]),
                t(&schema, "low", &[&bold, &voice("ada")]),
                t(&schema, " b", &[&voice("unknown")]),
            ],
        )],
    );
    let md = doc_to_markdown(&d);
    assert_eq!(
        md,
        "a <span style=\"voice:&quot;ada&quot;\">**low**</span> b"
    );
    let back = doc_from_markdown(&schema, &md).unwrap();
    let text: String = runs(&back).into_iter().map(|(text, _)| text).collect();
    assert_eq!(text, "a low b");
    assert!(
        runs(&back)
            .iter()
            .all(|(_, marks)| marks.iter().all(|m| m == "bold"))
    );
}
