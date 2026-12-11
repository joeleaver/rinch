//! A text write that leaves its box's size alone lays out nothing above the
//! box (#3313, `layout_engine/text_cutoff.rs`), and a write that changes it
//! still reaches every box it moves.
//!
//! The differential test is the oracle: documents of flex rows, grids,
//! fixed-width and shrink-to-fit boxes, wrapping and `nowrap` text, inline
//! spans, floats and inline-blocks (the last two never cut off, and are
//! there so the other kinds sit beside them), rewritten frame after frame,
//! must lay out exactly as a fresh document built with the same texts —
//! every box, and every IFC root's painted lines.

use crate::perf_regression_scenarios::doc_with;
use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::perf::Counter;

const VP: (f32, f32) = (520.0, 900.0);

fn el(doc: &mut RinchDocument, parent: NodeId, tag: &str, attrs: &[(&str, &str)]) -> NodeId {
    let e = doc.create_element(tag);
    for (k, v) in attrs {
        doc.set_attribute(e, k, v);
    }
    doc.append_child(parent, e);
    e
}

fn text(doc: &mut RinchDocument, parent: NodeId, s: &str) -> NodeId {
    let t = doc.create_text(s);
    doc.append_child(parent, t);
    t
}

/// A small deterministic generator (no dependency, same sequence everywhere).
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
    fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }
}

const WORDS: &[&str] = &[
    "1",
    "42",
    "7.5%",
    "100%",
    "CPU",
    "load",
    "a",
    "temperature",
    "memory used",
    "the quick brown fox jumps over the lazy dog",
    "x",
    "12:04:59",
    "WWWWWW",
    "iii",
    "supercalifragilistic",
    "two words",
    "0",
    "999999",
];

fn random_text(rng: &mut Lcg) -> String {
    let n = 1 + rng.below(3);
    (0..n)
        .map(|_| WORDS[rng.below(WORDS.len() as u32) as usize])
        .collect::<Vec<_>>()
        .join(" ")
}

const CSS: &str = "
    body { margin: 0; font-size: 14px; line-height: 18px; }
    .row { display: flex; gap: 4px; }
    .col { display: flex; flex-direction: column; }
    .grid { display: grid; grid-template-columns: auto 1fr; }
    .grid2 { display: grid; grid-template-columns: 1fr 1fr 1fr; gap: 3px; }
    .fixed { width: 60px; }
    .fixedh { width: 80px; height: 18px; overflow: hidden; }
    .nowrap { white-space: nowrap; }
    .right { text-align: right; }
    .fit { width: fit-content; }
    .ib { display: inline-block; }
    .fl { float: left; width: 50px; }
    .bfc { display: flow-root; }
    .big { font-size: 20px; line-height: normal; }
    [data-tint] { color: #c00; }
";

/// One document: `texts` are its writable text nodes' contents, in order,
/// or `None` to draw them from `rng` (the first build).
fn build(seed: u64, texts: Option<&[String]>) -> (RinchDocument, Vec<NodeId>) {
    let mut rng = Lcg(seed);
    let mut doc = doc_with(CSS);
    let body = doc.body();
    let mut out = Vec::new();
    let take = |rng: &mut Lcg, out: &mut Vec<NodeId>| -> String {
        let s = match texts {
            Some(t) => t[out.len()].clone(),
            None => random_text(rng),
        };
        // Keep the stream the same either way.
        if texts.is_some() {
            let _ = random_text(rng);
        }
        s
    };
    for _ in 0..14 {
        let kind = rng.below(9);
        match kind {
            0 => {
                let row = el(&mut doc, body, "div", &[("class", "row")]);
                for _ in 0..3 {
                    let cls = ["", "fixed", "right fixed", "nowrap", "fit"][rng.below(5) as usize];
                    let s = el(&mut doc, row, "span", &[("class", cls)]);
                    let v = take(&mut rng, &mut out);
                    out.push(text(&mut doc, s, &v));
                }
            }
            1 => {
                let col = el(&mut doc, body, "div", &[("class", "col")]);
                let v = take(&mut rng, &mut out);
                // A flex container's own text: a text leaf.
                out.push(text(&mut doc, col, &v));
            }
            2 => {
                let grid = el(&mut doc, body, "div", &[("class", "grid")]);
                for _ in 0..2 {
                    let d = el(&mut doc, grid, "div", &[]);
                    let v = take(&mut rng, &mut out);
                    out.push(text(&mut doc, d, &v));
                }
            }
            3 => {
                let p = el(&mut doc, body, "p", &[]);
                let v = take(&mut rng, &mut out);
                out.push(text(&mut doc, p, &v));
                let b = el(&mut doc, p, "b", &[]);
                let v = take(&mut rng, &mut out);
                out.push(text(&mut doc, b, &v));
            }
            4 => {
                let d = el(&mut doc, body, "div", &[("class", "fixedh")]);
                let v = take(&mut rng, &mut out);
                out.push(text(&mut doc, d, &v));
            }
            5 => {
                let p = el(&mut doc, body, "div", &[]);
                let s = el(&mut doc, p, "span", &[("class", "ib")]);
                let v = take(&mut rng, &mut out);
                out.push(text(&mut doc, s, &v));
                let v = take(&mut rng, &mut out);
                out.push(text(&mut doc, p, &v));
            }
            6 => {
                // In its own block formatting context: a float that leaves
                // its parent is not re-placed against later blocks when its
                // text changes its height, with or without the cut-off
                // (#3339), which this oracle would report on every seed.
                let p = el(&mut doc, body, "div", &[("class", "bfc")]);
                let f = el(&mut doc, p, "div", &[("class", "fl")]);
                let v = take(&mut rng, &mut out);
                out.push(text(&mut doc, f, &v));
                let v = take(&mut rng, &mut out);
                out.push(text(&mut doc, p, &v));
            }
            7 => {
                let g = el(&mut doc, body, "div", &[("class", "grid2")]);
                for _ in 0..3 {
                    let c = el(&mut doc, g, "div", &[("class", "col")]);
                    let s = el(&mut doc, c, "span", &[("class", "big")]);
                    let v = take(&mut rng, &mut out);
                    out.push(text(&mut doc, s, &v));
                }
            }
            _ => {
                let d = el(&mut doc, body, "div", &[("class", "row")]);
                let a = el(&mut doc, d, "div", &[("class", "col")]);
                let s = el(&mut doc, a, "span", &[("class", "nowrap right")]);
                let v = take(&mut rng, &mut out);
                out.push(text(&mut doc, s, &v));
            }
        }
    }
    (doc, out)
}

fn settle(doc: &mut RinchDocument) {
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
}

/// Every box's rect and every IFC root's painted lines, in node order.
fn snapshot(doc: &RinchDocument) -> Vec<String> {
    let mut out = Vec::new();
    for (id, n) in doc.tree.nodes.iter() {
        let l = &n.layout;
        out.push(format!(
            "{id:?} {:?} rect=({}, {}, {}, {})",
            n.tag(),
            l.x,
            l.y,
            l.width,
            l.height
        ));
        if let Some(t) = &n.text_layout {
            out.push(format!(
                "{id:?} lines={} {}x{} placed={:?} glyphs={:?} cls={:?} text={:?}",
                t.layout.len(),
                t.layout.width(),
                t.layout.height(),
                // Where each line's content sits, not its line box: lines
                // kept across a width change that moves none of them keep
                // the line box they were built with (`WidthKeep`, #3243).
                t.layout
                    .lines()
                    .map(|l| {
                        let m = l.metrics();
                        (m.offset, m.advance, m.baseline)
                    })
                    .collect::<Vec<_>>(),
                glyphs(&t.layout),
                doc.get_attribute(NodeId(id), "class"),
                doc.text_content(NodeId(id)),
            ));
        }
        if let Some(p) = &n.cached_text_parley {
            out.push(format!(
                "{id:?} leaf={}x{} glyphs={:?}",
                p.width(),
                p.height(),
                glyphs(p)
            ));
        }
    }
    out
}

/// The glyphs a layout draws, line by line: what paint shows, so a layout
/// left holding the old text differs even where the old and new text
/// measure the same.
fn glyphs<B: parley::Brush>(layout: &parley::Layout<B>) -> Vec<Vec<u32>> {
    layout
        .lines()
        .map(|line| {
            line.items()
                .filter_map(|item| match item {
                    parley::PositionedLayoutItem::GlyphRun(run) => Some(run),
                    _ => None,
                })
                .flat_map(|run| run.glyphs().map(|g| g.id).collect::<Vec<_>>())
                .collect()
        })
        .collect()
}

fn texts_of(doc: &RinchDocument, ids: &[NodeId]) -> Vec<String> {
    ids.iter()
        .map(|&id| match &doc.tree.nodes[id.0].kind {
            rinch_dom::node::NodeKind::Text(t) => t.content.clone(),
            _ => unreachable!(),
        })
        .collect()
}

#[test]
fn rewritten_text_lays_out_as_a_fresh_document() {
    let mut cut = 0;
    let mut relaid = 0;
    let mut writes = 0;
    for seed in 1..=24u64 {
        let (mut doc, ids) = build(seed, None);
        settle(&mut doc);
        let mut rng = Lcg(seed * 7919);
        for frame in 0..10 {
            doc.tree.perf.reset();
            for &id in &ids {
                // Sometimes a colour-only restyle first, in the same frame or
                // the frame before a write: it re-shapes the text and empties
                // its box's cache without laying out.
                if rng.below(5) == 0 {
                    let parent = doc.tree.nodes[id.0].parent.unwrap();
                    let tinted = doc.get_attribute(NodeId(parent), "data-tint").is_some();
                    if tinted {
                        doc.remove_attribute(NodeId(parent), "data-tint");
                    } else {
                        doc.set_attribute(NodeId(parent), "data-tint", "");
                    }
                }
                if rng.below(3) == 0 {
                    // Two times in three a figure from pairs that measure the
                    // same in Inter: the case the cut-off exists for.
                    let s = if rng.below(3) != 0 {
                        ["08:45", "08:54", "4,096", "6,094"][rng.below(4) as usize].to_string()
                    } else {
                        random_text(&mut rng)
                    };
                    doc.set_text_content(id, &s);
                    writes += 1;
                }
            }
            doc.resolve_layout(VP.0, VP.1);
            let stats = doc.tree.perf.end_frame();
            cut += stats.get(Counter::TextWritesCutOff);
            relaid += stats.get(Counter::TextWritesRelaidOut);
            let (mut fresh, _) = build(seed, Some(&texts_of(&doc, &ids)));
            settle(&mut fresh);
            let (a, b) = (snapshot(&doc), snapshot(&fresh));
            let diff: Vec<_> = a.iter().zip(&b).filter(|(x, y)| x != y).take(8).collect();
            assert!(
                diff.is_empty() && a.len() == b.len(),
                "seed {seed} frame {frame}: rewritten text laid out unlike a fresh document:\n{diff:#?}"
            );
        }
    }
    // Positive controls: both outcomes were reached.
    eprintln!("{writes} writes: {cut} cut off, {relaid} laid out again");
    assert!(cut > 100, "only {cut} writes were cut off");
    assert!(relaid > 100, "only {relaid} writes were laid out again");
}

/// A figure whose new text measures the same costs no compute, and one
/// whose new text is wider makes its row lay out again (the size reaches
/// its neighbour).
#[test]
fn a_same_size_write_runs_no_compute_and_a_wider_one_moves_its_neighbour() {
    let mut doc = doc_with(CSS);
    let body = doc.body();
    let row = el(&mut doc, body, "div", &[("class", "row")]);
    let a = el(&mut doc, row, "span", &[]);
    let t = text(&mut doc, a, "56");
    let b = el(&mut doc, row, "span", &[]);
    text(&mut doc, b, "next");
    settle(&mut doc);
    assert_eq!(doc.tree.taffy.measure_log_count(), 0, "a log nobody armed");
    // The first write arms the box and lays out as it always did. ("56" and
    // "65" measure the same in the bundled Inter, `doc_with`.)
    doc.set_text_content(t, "65");
    settle(&mut doc);
    assert_eq!(doc.tree.taffy.measure_log_count(), 1);
    let x0 = doc.tree.nodes[b.0].layout.x;

    let computes = doc.tree.taffy_computes;
    doc.set_text_content(t, "56");
    doc.resolve_layout(VP.0, VP.1);
    assert_eq!(
        doc.tree.taffy_computes, computes,
        "a same-width write ran a compute"
    );
    assert_eq!(doc.tree.nodes[b.0].layout.x, x0);
    assert!(
        doc.tree.nodes[a.0].text_layout.is_some(),
        "the new text was not laid out for paint"
    );

    doc.set_text_content(t, "56000000");
    doc.resolve_layout(VP.0, VP.1);
    assert_eq!(doc.tree.taffy_computes, computes + 1);
    assert!(
        doc.tree.nodes[b.0].layout.x > x0,
        "the wider text did not push its neighbour"
    );
}

/// A colour-only restyle empties the box's cache, and its log, without
/// laying out; a write after it has nothing to be compared with and must lay
/// out (review of #3345: it was cut off, and the box kept its old height).
#[test]
fn a_write_after_a_colour_restyle_lays_out() {
    let mut doc = doc_with(&format!("{CSS} .red {{ color: red; }}"));
    let body = doc.body();
    let wrap = el(&mut doc, body, "div", &[("style", "width: 100px")]);
    let p = el(&mut doc, wrap, "p", &[]);
    let t = text(&mut doc, p, "56");
    let next = el(&mut doc, wrap, "div", &[]);
    text(&mut doc, next, "x");
    settle(&mut doc);
    doc.set_text_content(t, "65");
    settle(&mut doc);
    let (h0, y0) = (
        doc.tree.nodes[p.0].layout.height,
        doc.tree.nodes[next.0].layout.y,
    );

    doc.set_attribute(p, "class", "red");
    settle(&mut doc);
    doc.set_text_content(t, "a much longer text that wraps onto several lines");
    doc.resolve_layout(VP.0, VP.1);
    assert!(
        doc.tree.nodes[p.0].layout.height > h0,
        "the paragraph kept its height"
    );
    assert!(
        doc.tree.nodes[next.0].layout.y > y0,
        "its neighbour did not move"
    );
}
