//! Round-2 review of PR #1409 (#386): staleness probes for the redesigned
//! bookkeeping. RED at fad0fc09: `p1_…` (finding 1), `c1_…` and `c3_…`
//! (finding 2); green with reports/review2-1409-1005-experimental-fix.patch.
//! `q1_…` prints the cost in finding 3 (run with --nocapture). Each scenario mutates a laid-out document, resolves at the
//! SAME viewport (what a frame does), and compares every `[data-m]` box with
//! a fresh document built from the final markup (twin oracle).

mod chain_flag;
mod cost;
mod flips;
mod late_writers;
mod membership;

use rinch_core::dom::{DomContent, DomScroll, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::testing::query_selector;
use std::collections::BTreeMap;

const VP: (f32, f32) = (800.0, 600.0);

fn build(html: &str) -> RinchDocument {
    let mut doc = RinchDocument::new();
    doc.set_animation_clock_ms(Some(1_000_000.0)); // pinned: exact samples (#2267)
    let body = doc.body();
    let wrap = doc.create_element("div");
    doc.set_inner_html(wrap, html);
    doc.append_child(body, wrap);
    doc.resolve_layout(VP.0, VP.1);
    doc
}

fn one(doc: &RinchDocument, selector: &str) -> u64 {
    let found = query_selector(&doc.tree, selector);
    assert_eq!(found.len(), 1, "{selector} names exactly one node");
    found[0]
}
fn m(doc: &RinchDocument, name: &str) -> NodeId {
    NodeId(one(doc, &format!("[data-m={name}]")))
}

fn rects(doc: &RinchDocument) -> BTreeMap<String, [f32; 4]> {
    let mut out = BTreeMap::new();
    for id in query_selector(&doc.tree, "[data-m]") {
        let n = doc.tree.get(id).unwrap();
        let name = n.attributes().get("data-m").unwrap().to_string();
        let (x, y) = rinch_dom::paint::compute_absolute_position(&doc.tree, id, 1.0);
        out.insert(name, [x as f32, y as f32, n.layout.width, n.layout.height]);
    }
    out
}

/// Compare with a fresh layout of `final_html`. Returns the list of diffs.
fn diff(doc: &RinchDocument, final_html: &str) -> Vec<String> {
    let fresh = build(final_html);
    let (got, want) = (rects(doc), rects(&fresh));
    let mut out = Vec::new();
    for (k, w) in &want {
        match got.get(k) {
            Some(g) if g.iter().zip(w).all(|(a, b)| (a - b).abs() < 0.01) => {}
            Some(g) => out.push(format!("{k}: got {g:?}, fresh {w:?}")),
            None => out.push(format!("{k}: missing")),
        }
    }
    out
}

#[track_caller]
fn twin(doc: &RinchDocument, final_html: &str, what: &str) {
    let d = diff(doc, final_html);
    assert!(
        d.is_empty(),
        "{what}: stale against a fresh layout:\n  {}",
        d.join("\n  ")
    );
}

const CBS: &str = "width: 400px; height: 300px; margin: 13px 0 0 17px;";
const MID: &str = "width: 300px; height: 200px; margin: 0 0 0 30px;";
const BOXES: &str = r#"<div data-m="a" style="position: absolute; right: 5px; bottom: 7px; width: 40px; height: 20px"></div><div data-m="b" style="position: absolute; inset: 3px"><div data-m="bc" style="width: 50%; height: 50%"></div></div><div data-m="s" style="position: absolute; width: 10px; height: 10px"></div>"#;

fn page(cb_style: &str, mid_style: &str, inner: &str) -> String {
    format!(
        r#"<div data-m="cb" style="{CBS}{cb_style}"><div style="height: 20px"></div><div data-m="mid" style="{MID}{mid_style}">{inner}</div></div><div data-m="cb2" style="{CBS}position: relative"><div data-m="mid2" style="{MID}"></div></div>"#
    )
}

fn frame(doc: &mut RinchDocument) {
    doc.resolve_layout(VP.0, VP.1);
}

fn finish_transitions(doc: &mut RinchDocument, id: NodeId) {
    for t in doc
        .tree
        .animations
        .active_transitions
        .get_mut(&id.0)
        .unwrap()
        .values_mut()
    {
        t.start_time_ms -= 100_000.0;
    }
}
