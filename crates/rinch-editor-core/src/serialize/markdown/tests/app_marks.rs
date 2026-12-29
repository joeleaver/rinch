//! A mark of an app's own ([`MarkSpan`]) whose values hold what Markdown would act on.

use super::tables::{cell, row, table, text_cell};
use super::*;
use crate::schema::{AttrSpec, MarkSpan, MarkSpec};

/// Values with a pipe, a line break and a blank line, in each line ending.
const VALUES: [&str; 7] = [
    "a|b",
    "a\\|b",
    "a\nb",
    "a\n\nb",
    "a\r\n\r\nb",
    "a\r\rb",
    "|\n\n# <b> \"&#124;\"",
];

fn schema() -> Schema {
    let spec = MarkSpec::builder("voice")
        .attr("name", AttrSpec::required())
        .span(MarkSpan {
            write: |attrs| Some(vec![("data-voice", attrs.get_str("name")?.to_string())]),
            read: |attributes| {
                let (_, name) = attributes.iter().find(|(n, _)| n == "data-voice")?;
                Some(Attrs::from_iter([("name", AttrValue::from(name.as_str()))]))
            },
        })
        .build();
    Schema::starter_kit_builder().mark("voice", spec).build()
}

/// The voice of the first run in `n` that has one.
fn voice_of(n: &Node) -> Option<String> {
    let own = n.marks().iter().find(|m| m.type_name() == "voice");
    own.and_then(|m| m.attrs.get_str("name").map(str::to_string))
        .or_else(|| n.content().children().iter().find_map(voice_of))
}

#[test]
fn any_value_leaves_a_paragraph_whole() {
    let s = schema();
    for value in VALUES {
        let of = |m: &[&Mark]| {
            let inline = vec![t(&s, "a ", &[]), t(&s, "low", m), t(&s, " b", &[])];
            doc(
                &s,
                vec![para(&s, inline), para(&s, vec![t(&s, "next", &[])])],
            )
        };
        let md = doc_to_markdown(&of(&[&mark(&s, "voice", &[("name", value)])]));
        let plain = doc(
            &s,
            vec![
                para(&s, vec![t(&s, "a low b", &[])]),
                para(&s, vec![t(&s, "next", &[])]),
            ],
        );
        assert_eq!(doc_from_markdown(&s, &md).unwrap(), plain, "{md:?}");
        // The value itself is whole: the line is HTML too.
        let line = md.lines().next().unwrap();
        let html = crate::serialize::slice_from_html(&s, line).unwrap();
        let read = html.content.children().iter().find_map(voice_of);
        assert_eq!(read.as_deref(), Some(value), "{md:?}");
    }
}

#[test]
fn any_value_leaves_a_pipe_table_whole() {
    let s = schema();
    for value in VALUES {
        let of = |m: &[&Mark]| {
            let marked = para(&s, vec![t(&s, "low", m)]);
            doc(
                &s,
                vec![table(
                    &s,
                    vec![
                        row(&s, vec![text_cell(&s, true, "h"), text_cell(&s, true, "i")]),
                        row(
                            &s,
                            vec![
                                cell(&s, false, vec![marked], None),
                                text_cell(&s, false, "x"),
                            ],
                        ),
                    ],
                )],
            )
        };
        let md = doc_to_markdown(&of(&[&mark(&s, "voice", &[("name", value)])]));
        assert!(md.starts_with("| h | i |\n"), "a pipe table: {md:?}");
        assert_eq!(doc_from_markdown(&s, &md).unwrap(), of(&[]), "{md:?}");
    }
}

/// A table Markdown holds as an HTML block is read by the HTML reader, the mark with it.
#[test]
fn any_value_leaves_an_html_table_whole() {
    let s = schema();
    for value in VALUES {
        let voice = mark(&s, "voice", &[("name", value)]);
        let marked = para(&s, vec![t(&s, "low", &[&voice])]);
        let two = vec![marked, para(&s, vec![t(&s, "second", &[])])];
        let d = doc(
            &s,
            vec![table(&s, vec![row(&s, vec![cell(&s, false, two, None)])])],
        );
        let md = doc_to_markdown(&d);
        assert!(md.starts_with("<table>"), "an HTML table: {md:?}");
        assert_eq!(doc_from_markdown(&s, &md).unwrap(), d, "{md:?}");
    }
}

/// Several marks of one type leave no tag and lose no text.
#[test]
fn two_marks_of_one_type_leave_the_text_whole() {
    let s = schema();
    let (one, two) = (
        mark(&s, "voice", &[("name", "1")]),
        mark(&s, "voice", &[("name", "2")]),
    );
    let of = |runs: [&[&Mark]; 3]| {
        let [a, b, c] = runs;
        let inline = vec![t(&s, "a", a), t(&s, "b", b), t(&s, "c", c)];
        doc(&s, vec![para(&s, inline)])
    };
    let md = doc_to_markdown(&of([&[&one], &[&one, &two], &[&two]]));
    for name in ["\"1\"", "\"2\""] {
        assert!(md.contains(name), "{md}");
    }
    let plain = doc(&s, vec![para(&s, vec![t(&s, "abc", &[])])]);
    assert_eq!(doc_from_markdown(&s, &md).unwrap(), plain, "{md}");
}

/// A self-closing tag has no end tag, so the next one closes the mark around it.
#[test]
fn a_self_closing_tag_waits_for_no_end_tag() {
    let s = schema();
    let u = mark(&s, "underline", &[]);
    for unread in ["<u class=\"q\"/>", "<u />"] {
        let inline = vec![t(&s, "a b", &[&u]), t(&s, " c", &[])];
        let read = doc_from_markdown(&s, &format!("<u>a {unread}b</u> c")).unwrap();
        assert_eq!(read, doc(&s, vec![para(&s, inline)]), "{unread}");
    }
}

/// The end tag of an app's `<span>` does not end the `<span>` of a colour around it.
#[test]
fn a_colour_around_an_apps_mark_is_read_whole() {
    let s = schema();
    let red = mark(&s, "text_color", &[("color", "#ff0000")]);
    let voice = mark(&s, "voice", &[("name", "ada")]);
    let of = |inner: &[&Mark]| {
        let inline = vec![t(&s, "a", &[&red]), t(&s, "b", inner), t(&s, "c", &[&red])];
        doc(&s, vec![para(&s, inline)])
    };
    let md = doc_to_markdown(&of(&[&red, &voice]));
    assert_eq!(
        md,
        "<span style=\"color:#ff0000\">a<span data-voice=\"ada\">b</span>c</span>"
    );
    let plain = doc(&s, vec![para(&s, vec![t(&s, "abc", &[&red])])]);
    assert_eq!(doc_from_markdown(&s, &md).unwrap(), plain);
}
