//! HTML mark tags nest with a link's brackets in written Markdown (#3534).
//!
//! The writer opened and closed the HTML marks (`<u>`, `<mark>`, …) where they
//! start and end, so a mark starting inside a link and running on after it was
//! written `[a <u>b](url)</u>`. pulldown-cmark reads that back as written, but
//! the HTML it stands for is mis-nested, as an `<a>` cannot be, and other
//! renderers may show it otherwise. A tag that does not run over the whole
//! link is now closed at its brackets and reopened on the other side.

use rinch_editor_core::serialize::{doc_from_markdown, doc_from_markdown_strict, doc_to_markdown};
use rinch_editor_core::{AttrValue, Attrs, Fragment, Mark, Node, Schema};

fn schema() -> Schema {
    Schema::starter_kit()
}

fn mark(s: &Schema, name: &str, attrs: &[(&str, &str)]) -> Mark {
    let mt = s.mark_type(name).unwrap();
    let a = Attrs::from_iter(
        attrs
            .iter()
            .map(|(k, v)| (*k, AttrValue::from(v.to_string()))),
    );
    Mark::new(mt.clone(), mt.compute_attrs(&a).unwrap())
}

struct Marks {
    link: Mark,
    u: Mark,
    hl: Mark,
    bold: Mark,
}

fn marks(s: &Schema) -> Marks {
    Marks {
        link: mark(s, "link", &[("href", "https://x")]),
        u: mark(s, "underline", &[]),
        hl: mark(s, "highlight", &[]),
        bold: mark(s, "bold", &[]),
    }
}

fn t(s: &Schema, text: &str, marks: &[&Mark]) -> Node {
    let mut set: Vec<Mark> = Vec::new();
    for m in marks {
        set = m.add_to_set(&set);
    }
    s.text_with_marks(text, set).unwrap()
}

/// A one-paragraph document; adjacent text runs with the same marks are
/// joined, as the reader joins them.
fn doc(s: &Schema, inline: Vec<Node>) -> Node {
    let mut joined: Vec<Node> = Vec::new();
    for n in inline {
        match joined.last() {
            Some(prev) if prev.marks() == n.marks() => {
                let text = format!("{}{}", prev.text().unwrap(), n.text().unwrap());
                let merged = s.text_with_marks(&text, n.marks().to_vec()).unwrap();
                *joined.last_mut().unwrap() = merged;
            }
            _ => joined.push(n),
        }
    }
    let inline = joined;
    let p = s
        .create_node("paragraph", Attrs::new(), Fragment::from_children(inline))
        .unwrap();
    s.create_node("doc", Attrs::new(), Fragment::from_children(vec![p]))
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

/// Where an HTML tag in `md` crosses a link's bracket: a tag opened inside a
/// link and still open at its `](`, or one closed inside a link that was
/// opened outside it. The text holds no brackets or `<` of its own.
fn crossing(md: &str) -> Option<String> {
    let mut inside: Option<Vec<String>> = None;
    let mut rest = md;
    while let Some(c) = rest.chars().next() {
        if rest.starts_with("](") {
            let open = inside.take().expect("a `](` closes an open link");
            if !open.is_empty() {
                return Some(format!("{open:?} still open at the link's end"));
            }
            rest = &rest[rest.find(')').expect("a link's destination ends") + 1..];
        } else if c == '[' {
            inside = Some(Vec::new());
            rest = &rest[1..];
        } else if c == '<' {
            let end = rest.find('>').expect("a tag ends");
            let tag = &rest[1..end];
            if let Some(open) = inside.as_mut() {
                match tag.strip_prefix('/') {
                    Some(name) => match open.iter().rposition(|o| o == name) {
                        Some(k) => {
                            open.remove(k);
                        }
                        None => return Some(format!("</{name}> closes inside a link")),
                    },
                    None => open.push(tag.split(' ').next().unwrap_or(tag).to_string()),
                }
            }
            rest = &rest[end + 1..];
        } else {
            rest = &rest[c.len_utf8()..];
        }
    }
    None
}

#[test]
fn a_mark_from_inside_a_link_to_after_it_is_closed_and_reopened_at_the_bracket() {
    let s = schema();
    let m = marks(&s);
    let d = doc(
        &s,
        vec![
            t(&s, "a ", &[&m.link]),
            t(&s, "b", &[&m.link, &m.u]),
            t(&s, "c", &[&m.u]),
        ],
    );
    assert_eq!(rt(&s, &d), "[a <u>b</u>](https://x)<u>c</u>");
}

#[test]
fn a_mark_from_before_a_link_to_inside_it_is_closed_and_reopened_at_the_bracket() {
    let s = schema();
    let m = marks(&s);
    let d = doc(
        &s,
        vec![
            t(&s, "x", &[&m.hl]),
            t(&s, "a", &[&m.hl, &m.link]),
            t(&s, " b", &[&m.link]),
        ],
    );
    assert_eq!(rt(&s, &d), "<mark>x</mark>[<mark>a</mark> b](https://x)");
}

#[test]
fn a_mark_over_the_whole_link_stays_outside_it_and_one_inside_stays_inside() {
    let s = schema();
    let m = marks(&s);
    let d = doc(
        &s,
        vec![
            t(&s, "x", &[&m.u]),
            t(&s, "a", &[&m.u, &m.link]),
            t(&s, "b", &[&m.u, &m.link, &m.hl]),
            t(&s, "c", &[&m.u, &m.link]),
            t(&s, "y", &[&m.u]),
        ],
    );
    assert_eq!(rt(&s, &d), "<u>x[a<mark>b</mark>c](https://x)y</u>");
}

#[test]
fn white_space_at_the_links_edge_stays_in_its_run_and_tags_still_nest() {
    let s = schema();
    let m = marks(&s);
    // The trailing space of the link's last run is written inside the link and
    // inside that run's tag; the space-only run after the link keeps its tag.
    let d = doc(
        &s,
        vec![
            t(&s, "a", &[&m.link]),
            t(&s, "b ", &[&m.link, &m.u]),
            t(&s, " ", &[&m.u]),
            t(&s, "c", &[&m.u, &m.bold]),
        ],
    );
    let md = rt(&s, &d);
    assert_eq!(crossing(&md), None, "{md:?}");
    assert_eq!(md, "[a<u>b </u>](https://x)<u> **c**</u>");
}

/// Every way `all` can lie over runs of `texts` writes tags that nest with
/// the link and reads back to the same document. Returns how many it checked.
fn every_arrangement(s: &Schema, all: &[&Mark], texts: &[&str]) -> usize {
    let n = all.len();
    let subset = |bits: usize| -> Vec<&Mark> {
        all.iter()
            .enumerate()
            .filter(|(k, _)| bits & (1 << k) != 0)
            .map(|(_, m)| *m)
            .collect()
    };
    let mut checked = 0;
    for code in 0..(1usize << (n * texts.len())) {
        let inline: Vec<Node> = texts
            .iter()
            .enumerate()
            .map(|(k, text)| t(s, text, &subset((code >> (n * k)) & ((1 << n) - 1))))
            .collect();
        let md = rt(s, &doc(s, inline));
        if let Some(why) = crossing(&md) {
            panic!("{md:?}: {why}");
        }
        checked += 1;
    }
    checked
}

/// The link, two HTML marks and bold over four runs.
#[test]
fn every_arrangement_with_bold_nests_and_round_trips() {
    let s = schema();
    let m = marks(&s);
    let all = [&m.link, &m.u, &m.hl, &m.bold];
    assert_eq!(every_arrangement(&s, &all, &["a", "b", "c", "d"]), 65536);
}

/// The link and two HTML marks over runs with white space at their edges and
/// a run of white space alone, the last run ending the block in text (a
/// block's end trims white space). (Bold is left out: the writer moves white
/// space at a delimiter's edge outside it, which is not lossless by design.)
#[test]
fn every_arrangement_with_edge_white_space_nests_and_round_trips() {
    let s = schema();
    let m = marks(&s);
    let all = [&m.link, &m.u, &m.hl];
    assert_eq!(every_arrangement(&s, &all, &["a", " b ", " ", "c"]), 4096);
}
