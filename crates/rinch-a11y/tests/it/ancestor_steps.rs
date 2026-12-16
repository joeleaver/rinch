//! A turn reads each node's place and hidden ancestors from its parent's
//! answer, so its cost is linear in the nodes it reaches, not in those nodes
//! times their depth (#3693).

use rinch_dom::perf::Counter;

use crate::support::Harness;

const DEPTH: usize = 30;
const ROWS: usize = 20;

/// `ROWS` buttons in `#box`, under `DEPTH` nested divs.
fn deep_page() -> String {
    let mut html = "<div>".repeat(DEPTH);
    html.push_str(r#"<div id="box">"#);
    for i in 0..ROWS {
        html.push_str(&format!(r#"<button id="b{i}">go {i}</button>"#));
    }
    html.push_str("</div>");
    html.push_str(&"</div>".repeat(DEPTH));
    html
}

fn steps(h: &mut Harness) -> u64 {
    h.sync_counting(Some(Counter::A11yAncestorSteps)).1
}

#[test]
fn moving_deep_rows_costs_their_count_not_their_depth() {
    let mut h = Harness::new(&deep_page());
    let before = h.node("#b7").data().bounds().expect("bounds").y0;
    h.set_attr("#box", "style", "padding-top: 5px");
    let n = steps(&mut h);
    assert_eq!(
        h.node("#b7").data().bounds().expect("bounds").y0,
        before + 5.0
    );
    // The box and its 20 rows walked, and the rows re-derived with their new
    // bounds: 52 placed (the rows, the box, the 30 divs, the body, where a
    // chain stops) and 34 checked for a hidden ancestor (the box, the divs,
    // the body, `<html>`, the document). Before #3693 every walk visit and
    // every derivation walked to the root again, for its frame, its bounds
    // and its hidden ancestors: 5,456 steps.
    assert_eq!(n, 52 + 34);
}

#[test]
fn building_the_tree_costs_one_step_per_node() {
    let mut h = Harness::new(&deep_page());
    let mut fresh = rinch_a11y::A11yTree::new(&h.doc.tree);
    let before = h.doc.tree.perf.get(Counter::A11yAncestorSteps);
    fresh.full_update(&h.doc.tree, None);
    let n = h.doc.tree.perf.get(Counter::A11yAncestorSteps) - before;
    // 54 placed (the 52 above, `<html>` and the document it hangs from) and
    // the same 34 checked. Before #3693 each element walked to the root for
    // its frame, its bounds and its hidden ancestors: 3,621 steps.
    assert_eq!(n, 54 + 34);
    h.sync();
}

#[test]
fn a_turn_that_derives_nothing_takes_no_steps() {
    let mut h = Harness::new(&deep_page());
    assert_eq!(steps(&mut h), 0);
}
