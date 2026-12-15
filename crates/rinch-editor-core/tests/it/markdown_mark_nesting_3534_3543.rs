//! HTML mark tags nest with a link's brackets (#3534), with each other and
//! with the bold, italic and strike runs (#3543) in written Markdown.
//!
//! The writer opened and closed the HTML marks (`<u>`, `<mark>`, …) where they
//! start and end, so a mark starting inside a link and running on after it was
//! written `[a <u>b](url)</u>`. pulldown-cmark reads that back as written, but
//! the HTML it stands for is mis-nested, as an `<a>` cannot be, and other
//! renderers may show it otherwise. A tag that does not run over the whole
//! link is now closed at its brackets and reopened on the other side.
//!
//! The same held between two HTML marks (`<u>a<mark>b</u>c</mark>`) and
//! between an HTML mark and a delimiter run (`**a<u>b**c</u>`, which stands
//! for `<strong>a<u>b</strong>c</u>`). Every mark is now one element of a
//! single stack: where one ends, the ones opened inside it close first and
//! reopen after it.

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
    italic: Mark,
    strike: Mark,
}

fn marks(s: &Schema) -> Marks {
    Marks {
        link: mark(s, "link", &[("href", "https://x")]),
        u: mark(s, "underline", &[]),
        hl: mark(s, "highlight", &[]),
        bold: mark(s, "bold", &[]),
        italic: mark(s, "italic", &[]),
        strike: mark(s, "strike", &[]),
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

/// Where the elements `md` stands for do not nest, as pulldown-cmark reads
/// it: emphasis, strong, strikethrough, a link and each inline HTML tag
/// (`<u>`, `<mark>`, and the `<strong>` the writer falls back to) must close
/// innermost first. So `[a <u>b](url)</u>` (#3534), `<u>a<mark>b</u>c</mark>`
/// and `**a<u>b**c</u>` (#3543) are each reported.
fn misnesting(md: &str) -> Option<String> {
    use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
    let mut open: Vec<String> = Vec::new();
    fn close(name: String, open: &mut Vec<String>) -> Option<String> {
        match open.pop() {
            Some(top) if top == name => None,
            top => Some(format!("{name} closes with {top:?} open inside it")),
        }
    }
    let options = Options::ENABLE_STRIKETHROUGH;
    for event in Parser::new_ext(md, options) {
        let why = match event {
            Event::Start(Tag::Emphasis) => {
                open.push("em".into());
                None
            }
            Event::Start(Tag::Strong) => {
                open.push("strong".into());
                None
            }
            Event::Start(Tag::Strikethrough) => {
                open.push("s".into());
                None
            }
            Event::Start(Tag::Link { .. }) => {
                open.push("a".into());
                None
            }
            Event::End(TagEnd::Emphasis) => close("em".into(), &mut open),
            Event::End(TagEnd::Strong) => close("strong".into(), &mut open),
            Event::End(TagEnd::Strikethrough) => close("s".into(), &mut open),
            Event::End(TagEnd::Link) => close("a".into(), &mut open),
            Event::InlineHtml(tag) | Event::Html(tag) => {
                let body = tag.trim_start_matches('<').trim_end_matches('>');
                match body.strip_prefix('/') {
                    Some(name) => close(format!("<{name}>"), &mut open),
                    None => {
                        let name = body.split(' ').next().unwrap_or(body);
                        if name != "br" {
                            open.push(format!("<{name}>"));
                        }
                        None
                    }
                }
            }
            _ => None,
        };
        if why.is_some() {
            return why;
        }
    }
    (!open.is_empty()).then(|| format!("{open:?} never close"))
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
    assert_eq!(misnesting(&md), None, "{md:?}");
    assert_eq!(md, "[a<u>b </u>](https://x)<u> **c**</u>");
}

/// Each character of `d`'s paragraph with its marks.
fn chars(d: &Node) -> Vec<(char, Vec<Mark>)> {
    let Some(p) = d.content().children().first() else {
        return Vec::new();
    };
    p.content()
        .children()
        .iter()
        .flat_map(|n| {
            let marks = n.marks().to_vec();
            n.text()
                .unwrap_or("")
                .chars()
                .map(move |c| (c, marks.clone()))
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Whether the white space at `k` lies at the edge of its run of `m`: only
/// white space between it and the run's start, or its end.
fn at_run_edge(cs: &[(char, Vec<Mark>)], k: usize, m: &Mark) -> bool {
    let in_run = |j: usize| cs[j].1.contains(m);
    let ws = |j: usize| cs[j].0.is_whitespace();
    let left = (0..k).rev().take_while(|&j| in_run(j)).all(ws);
    let right = (k + 1..cs.len()).take_while(|&j| in_run(j)).all(ws);
    left || right
}

/// Write `d`, read it back both ways, and require the same document, except
/// that a bold, italic or strike mark may be gone from white space at the
/// edge of its run (the writer moves that white space outside the
/// delimiters: CommonMark does not read `**a **` as bold). A second write
/// must change nothing, and where a mark was lost, the document read back
/// is held to the same. Returns the Markdown.
fn rt_but_edge_white_space(s: &Schema, d: &Node) -> String {
    let md = doc_to_markdown(d);
    let back = doc_from_markdown_strict(s, &md)
        .unwrap_or_else(|e| panic!("strict read of {md:?} failed: {e}"));
    assert_eq!(doc_from_markdown(s, &md).unwrap(), back, "lenient {md:?}");
    let (want, got) = (chars(d), chars(&back));
    let text = |cs: &[(char, Vec<Mark>)]| cs.iter().map(|c| c.0).collect::<String>();
    assert_eq!(text(&got), text(&want), "text through {md:?}");
    for (k, ((c, w), (_, g))) in want.iter().zip(&got).enumerate() {
        let lost: Vec<&Mark> = w.iter().filter(|m| !g.contains(m)).collect();
        let excused = |m: &&Mark| {
            matches!(m.type_name(), "bold" | "italic" | "strike")
                && c.is_whitespace()
                && at_run_edge(&want, k, m)
        };
        assert!(
            g.iter().all(|m| w.contains(m)) && lost.iter().all(excused),
            "{md:?}: character {k} {c:?} had {w:?}, reads back with {g:?}"
        );
    }
    if &back == d {
        assert_eq!(doc_to_markdown(&back), md, "second write of {md:?}");
    } else {
        // The document read back has fewer marks and is held to the same:
        // the writing settles, losing no more than edge white space's marks.
        rt_but_edge_white_space(s, &back);
    }
    md
}

/// Every way `all` can lie over runs of `texts` writes elements that nest
/// (tags, delimiter runs and link brackets) and reads back to the same
/// document, but for white space at a delimiter run's edge. Returns how many
/// it checked.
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
        let md = rt_but_edge_white_space(s, &doc(s, inline));
        if let Some(why) = misnesting(&md) {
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
/// block's end trims white space).
#[test]
fn every_arrangement_with_edge_white_space_nests_and_round_trips() {
    let s = schema();
    let m = marks(&s);
    let all = [&m.link, &m.u, &m.hl];
    assert_eq!(every_arrangement(&s, &all, &["a", " b ", " ", "c"]), 4096);
}

#[test]
fn two_overlapping_html_marks_nest() {
    let s = schema();
    let m = marks(&s);
    // `u` on "ab", `highlight` on "bc": was `<u>a<mark>b</u>c</mark>`.
    let d = doc(
        &s,
        vec![
            t(&s, "a", &[&m.u]),
            t(&s, "b", &[&m.u, &m.hl]),
            t(&s, "c", &[&m.hl]),
        ],
    );
    let md = rt(&s, &d);
    assert_eq!(misnesting(&md), None, "{md:?}");
    assert_eq!(md, "<u>a</u><mark><u>b</u>c</mark>");
}

#[test]
fn an_html_mark_overlapping_a_delimiter_run_nests() {
    let s = schema();
    let m = marks(&s);
    // `bold` on "ab", `underline` on "bc": was `**a<u>b**c</u>`.
    let d = doc(
        &s,
        vec![
            t(&s, "a", &[&m.bold]),
            t(&s, "b", &[&m.bold, &m.u]),
            t(&s, "c", &[&m.u]),
        ],
    );
    let md = rt(&s, &d);
    assert_eq!(misnesting(&md), None, "{md:?}");
    assert_eq!(md, "**a**<u>**b**c</u>");
    // And the other way round: `underline` on "ab", `italic` on "bc".
    let d = doc(
        &s,
        vec![
            t(&s, "a", &[&m.u]),
            t(&s, "b", &[&m.u, &m.italic]),
            t(&s, "c", &[&m.italic]),
        ],
    );
    let md = rt(&s, &d);
    assert_eq!(misnesting(&md), None, "{md:?}");
    assert_eq!(md, "<u>a</u>*<u>b</u>c*");
}

#[test]
fn a_delimiter_run_ending_inside_a_link_is_split_at_its_bracket_not_the_link() {
    let s = schema();
    let m = marks(&s);
    // `bold` on "ab", the link on "bc": the link was split in two,
    // `**a[b](https://x)**[c](https://x)`.
    let d = doc(
        &s,
        vec![
            t(&s, "a", &[&m.bold]),
            t(&s, "b", &[&m.bold, &m.link]),
            t(&s, "c", &[&m.link]),
        ],
    );
    let md = rt(&s, &d);
    assert_eq!(misnesting(&md), None, "{md:?}");
    assert_eq!(md, "**a**[**b**c](https://x)");
}

#[test]
fn white_space_at_an_html_marks_end_inside_a_delimiter_run_keeps_both() {
    let s = schema();
    let m = marks(&s);
    // `u` on "ab " and `bold` on "b c": the space has both. Written where its
    // marks end, it closed `</u>` inside the bold run: `<u>a**b </u>c**`. The
    // tag that ends first is closed before the run opens and reopened inside
    // it, so the space stays in both.
    let d = doc(
        &s,
        vec![
            t(&s, "a", &[&m.u]),
            t(&s, "b ", &[&m.u, &m.bold]),
            t(&s, "c", &[&m.bold]),
        ],
    );
    let md = rt(&s, &d);
    assert_eq!(misnesting(&md), None, "{md:?}");
    assert_eq!(md, "<u>a</u>**<u>b </u>c**");
}

/// Two HTML marks, bold and italic over four runs.
#[test]
fn every_arrangement_of_html_marks_with_bold_and_italic_nests_and_round_trips() {
    let s = schema();
    let m = marks(&s);
    let all = [&m.u, &m.hl, &m.bold, &m.italic];
    assert_eq!(every_arrangement(&s, &all, &["a", "b", "c", "d"]), 65536);
}

/// The link, an HTML mark, italic and strike over four runs.
#[test]
fn every_arrangement_with_a_link_italic_and_strike_nests_and_round_trips() {
    let s = schema();
    let m = marks(&s);
    let all = [&m.link, &m.u, &m.italic, &m.strike];
    assert_eq!(every_arrangement(&s, &all, &["a", "b", "c", "d"]), 65536);
}

/// A tag, bold and italic over runs with white space at their edges and a run
/// of white space alone: white space in the middle of a delimiter run keeps
/// it, also where the run is closed and reopened around a tag.
#[test]
fn every_arrangement_with_delimiters_and_edge_white_space_nests_and_round_trips() {
    let s = schema();
    let m = marks(&s);
    let all = [&m.u, &m.hl, &m.bold, &m.italic];
    assert_eq!(every_arrangement(&s, &all, &["a", " b ", " ", "c"]), 65536);
    let all = [&m.link, &m.u, &m.bold, &m.strike];
    assert_eq!(every_arrangement(&s, &all, &["a", " b ", " ", "c"]), 65536);
}

#[test]
fn white_space_inside_a_delimiter_run_reopened_inside_a_tag_or_link_keeps_it() {
    let s = schema();
    let m = marks(&s);
    // `bold` on "a c", which a longer `highlight` (or link) from " c" splits:
    // the space is in the middle of the bold run, and was written outside
    // its reopened `**`, losing bold. `** c` would not open: tags.
    let d = doc(
        &s,
        vec![
            t(&s, "a", &[&m.bold]),
            t(&s, " c", &[&m.bold, &m.hl]),
            t(&s, "d", &[&m.hl]),
        ],
    );
    let md = rt(&s, &d);
    assert_eq!(misnesting(&md), None, "{md:?}");
    assert_eq!(md, "**a**<mark><strong> c</strong>d</mark>");
    let d = doc(
        &s,
        vec![
            t(&s, "a", &[&m.bold]),
            t(&s, " c", &[&m.bold, &m.link]),
            t(&s, "d", &[&m.link]),
        ],
    );
    let md = rt(&s, &d);
    assert_eq!(misnesting(&md), None, "{md:?}");
    assert_eq!(md, "**a**[<strong> c</strong>d](https://x)");
}
