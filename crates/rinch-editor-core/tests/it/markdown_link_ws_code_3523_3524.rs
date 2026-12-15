//! A link on white space, and a link over code, through Markdown.
//!
//! - #3523: the writer opened no link on a run of only white space (it opens
//!   no delimiters there, rightly: `** **` is not bold), so the `href` was
//!   lost; it writes `[ ](url)` now. White space at a link's edge stays inside
//!   it, also where a delimiter closes or opens outside the link. And a block's
//!   end trimmed a no-break space, which CommonMark keeps as text.
//! - #3524: code excludes the link mark, so the code of `[a `c`](url)` loses
//!   its link. Strict refuses it, as it does `[`c`](url)` and a link's
//!   `<code>` in HTML (#3507).

use rinch_editor_core::serialize::{
    Construct, MarkdownError, doc_from_markdown, doc_from_markdown_strict, doc_to_markdown,
};
use rinch_editor_core::{AttrValue, Attrs, Fragment, Mark, Node, Schema};

fn mark(s: &Schema, name: &str, attrs: &[(&str, &str)]) -> Mark {
    let mt = s.mark_type(name).unwrap();
    let a = Attrs::from_iter(
        attrs
            .iter()
            .map(|(k, v)| (*k, AttrValue::from(v.to_string()))),
    );
    Mark::new(mt.clone(), mt.compute_attrs(&a).unwrap())
}

fn link(s: &Schema) -> Mark {
    mark(s, "link", &[("href", "https://x")])
}

fn t(s: &Schema, text: &str, marks: &[&Mark]) -> Node {
    let mut set: Vec<Mark> = Vec::new();
    for m in marks {
        set = m.add_to_set(&set);
    }
    s.text_with_marks(text, set).unwrap()
}

fn br(s: &Schema) -> Node {
    s.create_node("hard_break", Attrs::new(), Fragment::empty())
        .unwrap()
}

fn img(s: &Schema, marks: &[&Mark]) -> Node {
    let attrs = Attrs::from_iter([("src", AttrValue::from("https://y/i.png".to_string()))]);
    let node = s.create_node("image", attrs, Fragment::empty()).unwrap();
    node.with_marks(marks.iter().map(|m| (*m).clone()).collect())
}

fn p(s: &Schema, inline: Vec<Node>) -> Node {
    s.create_node("paragraph", Attrs::new(), Fragment::from_children(inline))
        .unwrap()
}

fn doc(s: &Schema, blocks: Vec<Node>) -> Node {
    s.create_node("doc", Attrs::new(), Fragment::from_children(blocks))
        .unwrap()
}

/// Write `d`, read it back both ways, require the same document, and require
/// a second write to change nothing. Returns the Markdown.
fn rt(s: &Schema, d: &Node) -> String {
    let md = doc_to_markdown(d);
    let back = doc_from_markdown_strict(s, &md)
        .unwrap_or_else(|e| panic!("strict read of {md:?} failed: {e}"));
    assert_eq!(&back, d, "round trip through {md:?}");
    assert_eq!(&doc_from_markdown(s, &md).unwrap(), d, "lenient {md:?}");
    assert_eq!(doc_to_markdown(&back), md, "second write of {md:?}");
    md
}

/// Read `md` strictly, then require that what it reads round-trips.
fn read_rt(s: &Schema, md: &str) -> Node {
    let d = doc_from_markdown_strict(s, md)
        .unwrap_or_else(|e| panic!("strict read of {md:?} failed: {e}"));
    rt(s, &d);
    d
}

/// Whether a node in `node` carries a link mark.
fn has_link(node: &Node) -> bool {
    node.marks().iter().any(|m| m.type_name() == "link")
        || node.content().children().iter().any(has_link)
}

#[test]
fn a_link_on_white_space_alone_is_written() {
    let s = Schema::starter_kit();
    let l = link(&s);
    // The issue's cases: what `<br>\nt<a href> </a>u`, `t<a href>&nbsp;</a>u`
    // and `<br>\n<a href>&nbsp;</a>` read as.
    let md = rt(
        &s,
        &doc(
            &s,
            vec![p(
                &s,
                vec![br(&s), t(&s, "t", &[]), t(&s, " ", &[&l]), t(&s, "u", &[])],
            )],
        ),
    );
    assert_eq!(md, "\\\nt[ ](https://x)u");
    rt(
        &s,
        &doc(
            &s,
            vec![p(
                &s,
                vec![t(&s, "t", &[]), t(&s, "\u{a0}", &[&l]), t(&s, "u", &[])],
            )],
        ),
    );
    rt(
        &s,
        &doc(&s, vec![p(&s, vec![br(&s), t(&s, "\u{a0}", &[&l])])]),
    );
    // White space and an image in one link.
    let md = rt(
        &s,
        &doc(
            &s,
            vec![p(
                &s,
                vec![
                    t(&s, "a", &[]),
                    t(&s, " ", &[&l]),
                    img(&s, &[&l]),
                    t(&s, "b", &[]),
                ],
            )],
        ),
    );
    assert_eq!(md, "a[ ![](https://y/i.png)](https://x)b");
    // A paragraph of only the link, a tab, and a `!` before it (not an image).
    rt(&s, &doc(&s, vec![p(&s, vec![t(&s, " ", &[&l])])]));
    rt(&s, &doc(&s, vec![p(&s, vec![t(&s, "\t", &[&l])])]));
    rt(
        &s,
        &doc(&s, vec![p(&s, vec![t(&s, "t!", &[]), t(&s, " ", &[&l])])]),
    );
    // Bold around it opens no delimiter on the space alone, and the link
    // still arrives.
    let b = mark(&s, "bold", &[]);
    rt(
        &s,
        &doc(
            &s,
            vec![p(
                &s,
                vec![t(&s, "a", &[&b]), t(&s, " ", &[&b, &l]), t(&s, "c", &[&b])],
            )],
        ),
    );
}

#[test]
fn a_link_on_white_space_in_every_block_round_trips() {
    let s = Schema::starter_kit();
    for md in [
        "# [ ](https://x)\n",
        "- [ ](https://x)\n",
        "- [ ] [ ](https://x)\n",
        "> [ ](https://x)\n",
        "| [ ](https://x) |\n| --- |\n| [\u{a0}](https://x) |\n",
        "t\\\n[ ](https://x)\n",
    ] {
        let d = read_rt(&s, md);
        assert!(has_link(&d), "{md:?}: {d:?}");
    }
}

#[test]
fn white_space_at_a_links_edge_stays_in_it_beside_a_delimiter() {
    let s = Schema::starter_kit();
    let l = link(&s);
    let b = mark(&s, "bold", &[]);
    // Bold runs longer than the link, so it is opened outside it: the space
    // at the link's end used to be written after the `**`, outside both.
    let md = rt(
        &s,
        &doc(
            &s,
            vec![p(
                &s,
                vec![t(&s, "x", &[&b]), t(&s, "a ", &[&b, &l]), t(&s, "b", &[])],
            )],
        ),
    );
    // `)**b` would not flank, so the bold is written as tags.
    assert_eq!(md, "<strong>x[a ](https://x)</strong>b");
    // And at its start, before the `**`.
    rt(
        &s,
        &doc(
            &s,
            vec![p(
                &s,
                vec![t(&s, "b", &[]), t(&s, " a", &[&b, &l]), t(&s, "x", &[&b])],
            )],
        ),
    );
}

#[test]
fn a_no_break_space_at_a_blocks_end_is_kept() {
    let s = Schema::starter_kit();
    let md = rt(
        &s,
        &doc(
            &s,
            vec![p(&s, vec![t(&s, "t", &[]), br(&s), t(&s, "\u{a0}", &[])])],
        ),
    );
    assert_eq!(md, "t\\\n\u{a0}");
    rt(&s, &doc(&s, vec![p(&s, vec![t(&s, "t\u{a0}", &[])])]));
    rt(&s, &doc(&s, vec![p(&s, vec![t(&s, "\u{a0}", &[])])]));
    read_rt(&s, "- t\u{a0}\n- u\n");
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
fn strict_refuses_a_link_partly_over_code() {
    let s = Schema::starter_kit();
    for md in [
        "[a `c`](https://x)\n",
        "[`c` b](https://x)\n",
        "[a `c` b](https://x)\n",
        "*[a `c`](https://x)*\n",
        "[**a `c`**](https://x)\n",
        "| [a `c`](https://x) |\n| --- |\n",
    ] {
        strict_refuses(&s, md, Construct::Other);
    }
    // Lenient keeps the link on the text that can carry it.
    let read = doc_from_markdown(&s, "[a `c`](https://x)\n").unwrap();
    assert!(has_link(&read), "{read:?}");
    // Code beside a link, and formatting over code (code text is plain in
    // the document, as in the HTML path; no `href` is lost), are accepted.
    for md in [
        "[a](https://x) `c`\n",
        "`c`[a](https://x)\n",
        "**a `c`**\n",
        "~~`c`~~\n",
        "`[a](https://x)`\n",
    ] {
        doc_from_markdown_strict(&s, md)
            .unwrap_or_else(|e| panic!("strict read of {md:?} failed: {e}"));
    }
}
