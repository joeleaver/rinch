//! [`PositionCache`] answers what the walking functions answer, for every
//! node of a document with each kind of chain step in it, and places each
//! node once.

use super::PositionCache;
use crate::RinchDocument;
use crate::node::RawNodeId;
use rinch_core::dom::{DomContent, DomScroll, DomTree};

/// Transforms (a scale and a rotation), a scroller scrolled, a fixed box
/// under a transformed ancestor, an absolute box hoisted to its containing
/// block, an inline-block and spans in lines, text beside a block (an
/// anonymous block box), and a `display: contents` wrapper.
const PAGE: &str = r#"
<div style="margin: 7.25px; padding: 3px">
  <div id="t" style="transform: scale(1.5) rotate(10deg); transform-origin: 3px 5px; width: 300px">
    lead text <span id="s">a <b>bold</b> span</span>
    <div style="height: 10px"></div>
    trailing <i>run</i> <span style="display:inline-block; width:40px; height:9px; padding: 2px"></span>
  </div>
  <div id="sc" style="overflow: auto; height: 50px; position: relative">
    <div style="height: 30px">row</div>
    <div style="height: 30px; transform: translateX(4.5px)">row <span>in</span></div>
    <div style="position: absolute; left: 11px; top: 70px; width: 5px; height: 5px"></div>
    <div style="height: 30px">row</div>
  </div>
  <div style="transform: translate(13px, 2px)">
    <div style="position: fixed; left: 21px; top: 4px; width: 8px; height: 8px">
      <p>fixed child</p>
    </div>
  </div>
  <div style="display: contents; transform: translateX(9px)"><p style="margin-left: 0.3px">through contents</p></div>
</div>"#;

fn page() -> RinchDocument {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    doc.set_inner_html(body, PAGE);
    doc.resolve_layout(800.0, 600.0);
    let sc = doc.query_selector("#sc").expect("#sc");
    doc.set_scroll_top(sc, 17.5);
    doc.resolve_layout(800.0, 600.0);
    doc
}

fn ids(doc: &RinchDocument) -> Vec<RawNodeId> {
    doc.tree.nodes.iter().map(|(id, _)| id).collect()
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn every_node_gets_the_walking_answer_in_any_order() {
    let doc = page();
    let mut all = ids(&doc);
    assert!(all.len() > 40, "the page has its nodes ({})", all.len());
    // Leaves first and roots first, from one cache and from a fresh one:
    // the answer is the same however much of the chain is placed already.
    for order in [false, true] {
        if order {
            all.reverse();
        }
        let mut cache = PositionCache::new(1.25);
        for &id in &all {
            let (x, y, t) = super::compute_absolute_position_and_transform(&doc.tree, id, 1.25);
            let (cx, cy, ct) = cache.position_and_transform(&doc.tree, id);
            assert!(
                close(x, cx) && close(y, cy),
                "{id:?}: ({x}, {y}) vs ({cx}, {cy})"
            );
            for (a, b) in t.as_coeffs().into_iter().zip(ct.as_coeffs()) {
                assert!(close(a, b), "{id:?}: {t:?} vs {ct:?}");
            }
            let r = super::painted_border_box(&doc.tree, id, 1.25);
            let c = cache.painted_border_box(&doc.tree, id);
            assert!(
                close(r.x0, c.x0) && close(r.y0, c.y0) && close(r.x1, c.x1) && close(r.y1, c.y1),
                "{id:?}: {r:?} vs {c:?}"
            );
        }
    }
}

#[test]
fn each_node_is_placed_once() {
    let doc = page();
    let all = ids(&doc);
    let mut cache = PositionCache::new(1.0);
    for &id in &all {
        cache.position_and_transform(&doc.tree, id);
    }
    // Every node of the slab, each one step (the walking functions take
    // one step per ancestor, for every node).
    assert_eq!(cache.take_steps(), all.len() as u64);
    for &id in &all {
        cache.painted_border_box(&doc.tree, id);
    }
    assert_eq!(cache.take_steps(), 0, "all placed already");
    cache.clear();
    let deepest = *all
        .iter()
        .max_by_key(|&&id| {
            std::iter::successors(Some(id), |&n| {
                doc.tree.get(n).and_then(|n| n.box_tree_parent())
            })
            .count()
        })
        .expect("nodes");
    cache.position_and_transform(&doc.tree, deepest);
    assert!(
        cache.take_steps() > 3,
        "a cleared cache places the chain again"
    );
}

/// A fixed box's own chain stops at it, and it paints under the body's
/// transform: placing it first, before the body, still seeds it right.
#[test]
fn a_fixed_box_under_a_transformed_body_placed_first() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    doc.set_inner_html(
        body,
        r#"<div id="f" style="position: fixed; left: 10px; top: 20px; width: 5px; height: 5px"></div>"#,
    );
    doc.set_attribute(body, "style", "transform: translate(3px, 4px); margin: 0");
    doc.resolve_layout(800.0, 600.0);
    let f = doc.query_selector("#f").expect("#f").0;
    let mut cache = PositionCache::new(1.0);
    let c = cache.painted_border_box(&doc.tree, f);
    let r = super::painted_border_box(&doc.tree, f, 1.0);
    assert_eq!((c.x0, c.y0), (r.x0, r.y0));
    assert_eq!((c.x0, c.y0), (13.0, 24.0), "under the body's translate");
}
