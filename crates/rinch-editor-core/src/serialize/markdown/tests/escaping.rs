//! Escaping, code spans, hard breaks, and documents that read back unchanged.

use super::*;

#[test]
fn literal_syntax_in_text_round_trips() {
    let schema = s();
    for text in [
        "*not italic* and **not bold**",
        "snake_case and _under_",
        "# not a heading",
        "1. not a list",
        "- not a list",
        "+ not a list",
        "> not a quote",
        "---",
        "===",
        "<u>not underlined</u>",
        "a &amp; b & c",
        "[not](a link) ![nor](an image)",
        "`not code` ~~nor strike~~",
        "back\\slash",
        "pipes | stay",
        "x < y > z",
    ] {
        let d = doc(&schema, vec![para(&schema, vec![t(&schema, text, &[])])]);
        rt(&schema, &d);
    }
    // A trailing `#` run in a heading is kept.
    let h = node(
        &schema,
        "heading",
        Attrs::from_iter([("level", AttrValue::Int(2))]),
        vec![t(&schema, "C #", &[])],
    );
    rt(&schema, &doc(&schema, vec![h]));
}

#[test]
fn code_with_backticks_round_trips() {
    let schema = s();
    let code = mark(&schema, "code", &[]);
    for text in ["a`b", "`edge", "``", " padded ", "x"] {
        let d = doc(
            &schema,
            vec![para(&schema, vec![t(&schema, text, &[&code])])],
        );
        rt(&schema, &d);
    }
    let cb = node(
        &schema,
        "code_block",
        Attrs::from_iter([("language", AttrValue::from("md".to_string()))]),
        vec![t(&schema, "```\nfenced\n```", &[])],
    );
    rt(&schema, &doc(&schema, vec![cb]));
}

#[test]
fn hard_break_round_trips() {
    let schema = s();
    let br = node(&schema, "hard_break", Attrs::new(), vec![]);
    let d = doc(
        &schema,
        vec![para(
            &schema,
            vec![t(&schema, "line one", &[]), br, t(&schema, "- two", &[])],
        )],
    );
    assert_eq!(rt(&schema, &d), "line one\\\n\\- two");
}

#[test]
fn representative_documents_are_stable() {
    let schema = s();
    for md in [
        "# Trip notes\n\nWe left at **6am** and *finally* reached <u>the ridge</u> by noon.\n\n## Packing\n\n- boots\n- water, <mark>3 litres</mark>\n  - one in the pack\n  - two in the car\n- map\n\n1. drive\n2. hike\n\n```bash\necho done\n```\n\n> It was <span style=\"color:#2e86c1\">cold</span>.\n\n---\n\nH<sub>2</sub>O and x<sup>2</sup>, see [the guide](https://example.com/guide \"Guide\").",
        "| Day | Miles |\n| --- | ---: |\n| Mon | 12 |\n| Tue | 8 \\| 9 |\n\nTotal: ~~20~~ 21.",
        "Plain paragraph.\\\nWith a break.\n\n<table>\n<tr><td colspan=\"2\"><p>merged</p></td></tr>\n<tr><td><p>a</p></td><td><p>b</p></td></tr>\n</table>",
    ] {
        let d = doc_from_markdown_strict(&schema, md).unwrap();
        let out = doc_to_markdown(&d);
        let d2 = doc_from_markdown_strict(&schema, &out).unwrap();
        assert_eq!(d2, d, "{out}");
        assert_eq!(doc_to_markdown(&d2), out);
    }
    // The first one is already in the writer's own form.
    let md = "# Trip notes\n\nWe left at **6am** and *finally* reached <u>the ridge</u> by noon.";
    assert_eq!(
        doc_to_markdown(&doc_from_markdown(&schema, md).unwrap()),
        md
    );
}

#[test]
fn email_autolink_gets_mailto() {
    let schema = s();
    let d = doc_from_markdown_strict(&schema, "<joe@example.com>").unwrap();
    let text = d.child(0).child(0);
    assert_eq!(
        text.marks()[0].attrs.get_str("href"),
        Some("mailto:joe@example.com")
    );
    rt(&schema, &d);
}
