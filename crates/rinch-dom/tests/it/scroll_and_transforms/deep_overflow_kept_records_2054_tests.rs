//! #2054: what a scroll container's kept descendant walk holds, and what it
//! costs, as boxes come and go: a record goes with its box (taken out,
//! moved or freed), a walk goes with its container, and a box resized among
//! many siblings is brought up to date without visiting them, and a removal
//! costs its own subtree, not the number of walks kept.
//! (`testing::deep_overflow_held`, `deep_overflow_walks`,
//! `deep_overflow_measured`, `deep_overflow_forget_steps`.)

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::testing::{
    child_removal_steps, deep_overflow_forget_steps, deep_overflow_held, deep_overflow_measured,
    deep_overflow_walks,
};

fn kept_doc(html: &str) -> RinchDocument {
    let mut d = RinchDocument::new();
    d.load_css("body { margin: 0 } div { margin: 0; padding: 0 }");
    let body = d.body();
    d.set_inner_html(body, html);
    d.resolve_layout(800.0, 600.0);
    d
}

fn by_id(d: &RinchDocument, id: &str) -> NodeId {
    d.query_selector(&format!("#{id}")).expect(id)
}

fn range_of(d: &RinchDocument, id: &str) -> (f64, f64) {
    let s = by_id(d, id);
    extent(d, s)
}

/// The box's scrollable overflow in its content-box frame
/// (`paint::scrollbar::scroll_extents`), the walk the kept records feed:
/// `scrollWidth` / `scrollHeight` less the padding, before they are raised
/// to the client size (#3212).
fn extent(d: &RinchDocument, n: rinch_core::dom::NodeId) -> (f64, f64) {
    rinch_dom::paint::scrollbar::scroll_extents(&d.tree, n.0)
}

/// A layout, a read of `#s`'s range and a paint consuming the tree: one
/// frame.
fn frame(d: &mut RinchDocument) -> (f64, f64) {
    d.resolve_layout(800.0, 600.0);
    let range = range_of(d, "s");
    d.tree.consume_paint_dirty();
    range
}

/// How the tests take a box out.
#[derive(Debug, Clone, Copy)]
enum Out {
    /// `remove_child`: detached, alive, may be put back.
    Remove,
    /// `discard_node`: detached and freed.
    Discard,
}

fn take_out(d: &mut RinchDocument, parent: NodeId, child: NodeId, how: Out) {
    match how {
        Out::Remove => d.remove_child(parent, child),
        Out::Discard => d.discard_node(child),
    }
}

/// A row of two boxes, the inner one past the row's width.
fn row(d: &mut RinchDocument, width: &str) -> NodeId {
    let row = d.create_element("div");
    d.set_attribute(row, "style", "height:20px");
    let inner = d.create_element("div");
    d.set_attribute(inner, "style", &format!("width:{width};height:10px"));
    d.append_child(row, inner);
    row
}

const LIST: &str = r#"<div id="s" style="width:200px;height:100px;overflow:auto"><div id="l" style="width:150px"><div style="height:20px"><div style="width:300px;height:10px"></div></div></div></div>"#;

/// A row appended, read and taken out, over and over: the memo holds what
/// it held before, not a record of every row it ever met (each stayed
/// until a whole-document restyle).
#[test]
fn rows_taken_out_leave_no_records() {
    for how in [Out::Remove, Out::Discard] {
        let mut d = kept_doc(LIST);
        assert_eq!(frame(&mut d), (300.0, 20.0), "control: the inner box");
        let held = deep_overflow_held(&d.tree);
        assert_eq!(
            held,
            (2, 4),
            "control: the root scroller's walk (#s's record) and #s's (#l, its row and the row's box)"
        );
        let l = by_id(&d, "l");
        for _ in 0..200 {
            let r = row(&mut d, "420px");
            d.append_child(l, r);
            assert_eq!(frame(&mut d), (420.0, 40.0), "{how:?}: the row read");
            take_out(&mut d, l, r, how);
            assert_eq!(frame(&mut d), (300.0, 20.0), "{how:?}: the row gone");
        }
        assert_eq!(deep_overflow_held(&d.tree), held, "{how:?}");
    }
}

/// A scroll container added beside `#s`, read, and taken out, over and
/// over: its walk and its records go with it.
#[test]
fn a_scroller_taken_out_leaves_no_walk() {
    for how in [Out::Remove, Out::Discard] {
        let mut d = kept_doc(&format!(r#"{LIST}<div id="b"></div>"#));
        frame(&mut d);
        let held = deep_overflow_held(&d.tree);
        let b = by_id(&d, "b");
        for _ in 0..50 {
            let x = d.create_element("div");
            d.set_attribute(x, "style", "width:100px;height:50px;overflow:auto");
            for _ in 0..10 {
                let r = row(&mut d, "230px");
                d.append_child(x, r);
            }
            d.append_child(b, x);
            frame(&mut d);
            assert_eq!(extent(&d, x).0, 230.0, "{how:?}: control, its range");
            assert!(
                deep_overflow_held(&d.tree).0 > held.0,
                "{how:?}: its walk kept"
            );
            take_out(&mut d, b, x, how);
            frame(&mut d);
        }
        assert_eq!(deep_overflow_held(&d.tree), held, "{how:?}");
    }
}

/// A row taken out and put back where it was is recorded again, and the
/// range follows each step.
#[test]
fn a_row_put_back_is_recorded_again() {
    let mut d = kept_doc(LIST);
    frame(&mut d);
    let held = deep_overflow_held(&d.tree);
    let l = by_id(&d, "l");
    let r = row(&mut d, "420px");
    d.append_child(l, r);
    assert_eq!(frame(&mut d), (420.0, 40.0));
    d.remove_child(l, r);
    assert_eq!(frame(&mut d), (300.0, 20.0));
    assert_eq!(deep_overflow_held(&d.tree), held, "the row's records went");
    d.append_child(l, r);
    assert_eq!(frame(&mut d), (420.0, 40.0), "put back, it counts again");
    assert_eq!(deep_overflow_held(&d.tree), (held.0, held.1 + 2));
}

const MOVE: &str = r#"<div id="s" style="width:200px;height:100px;overflow:auto"><div id="p" style="width:150px;height:40px"></div><div id="q" style="width:150px;height:40px"></div></div>"#;

/// A box moved to another parent under the scroller is brought up to date
/// where it is, not walked again: its records are dropped (it was met under
/// its old parent) and it is recorded under the new one. Measured: the two
/// parents and the moved box with its child. (Its records kept, it would be
/// met under another parent than recorded, and the whole scroller walked
/// again.)
///
/// The box is moved before any paint consumed it: a painted box's move
/// drops its records when it is made (`record_pixels_left_by_move`, through
/// `forget_detached`), so only an unpainted one reaches the check's own
/// "under another parent" branch (`Marker::note`), which this pins.
#[test]
fn a_box_moved_to_another_parent_is_recorded_where_it_is() {
    let mut d = kept_doc(MOVE);
    assert_eq!(frame(&mut d), (150.0, 80.0), "control: p and q");
    let (p, q) = (by_id(&d, "p"), by_id(&d, "q"));
    let x = row(&mut d, "330px");
    d.set_attribute(x, "style", "width:20px;height:10px");
    d.append_child(p, x);
    d.resolve_layout(800.0, 600.0);
    assert_eq!(range_of(&d, "s"), (330.0, 80.0), "control: x's child read");
    let held = deep_overflow_held(&d.tree);
    d.append_child(q, x);
    d.resolve_layout(800.0, 600.0);
    let (walks, measured) = (
        deep_overflow_walks(&d.tree),
        deep_overflow_measured(&d.tree),
    );
    assert_eq!(range_of(&d, "s"), (330.0, 80.0));
    assert_eq!(deep_overflow_walks(&d.tree), walks, "not walked again");
    assert_eq!(
        deep_overflow_measured(&d.tree) - measured,
        4,
        "p, q, and x with its child recorded under q"
    );
    assert_eq!(deep_overflow_held(&d.tree), held);
}

const NESTED: &str = r#"<div id="s" style="width:200px;height:100px;overflow:auto"><div id="p" style="width:150px;height:40px"></div><div id="q" style="width:150px;height:40px"></div></div>"#;

/// A box holding a scroll container, moved to another parent under the
/// outer scroller before any paint consumed it: the moved box's records go,
/// and with them those of the inner container's walk, which is kept — so the
/// inner container sums its children again, and a transformed box in it,
/// measured where it is drawn on each read, still counts. Each read against
/// a fresh document.
#[test]
fn a_scroller_moved_inside_a_box_keeps_its_transformed_boxes() {
    let fresh = |under: &str| {
        let mut d = kept_doc(NESTED);
        let parent = by_id(&d, under);
        let (x, i) = nested(&mut d);
        d.append_child(parent, x);
        d.resolve_layout(800.0, 600.0);
        (range_of(&d, "s"), extent(&d, i))
    };
    let mut d = kept_doc(NESTED);
    frame(&mut d);
    let (p, q) = (by_id(&d, "p"), by_id(&d, "q"));
    let (x, i) = nested(&mut d);
    d.append_child(p, x);
    d.resolve_layout(800.0, 600.0);
    let read = |d: &RinchDocument| (range_of(d, "s"), extent(d, i));
    assert_eq!(read(&d), fresh("p"), "control: under p");
    assert_eq!(read(&d).1, (260.0, 30.0), "control: the transformed box");
    d.append_child(q, x);
    d.resolve_layout(800.0, 600.0);
    assert_eq!(read(&d), fresh("q"), "moved under q");
}

/// A box holding a 100x40 scroll container (its id, `#i`, the second
/// answer) with a row and a box translated past its right edge.
fn nested(d: &mut RinchDocument) -> (NodeId, NodeId) {
    let x = d.create_element("div");
    d.set_attribute(x, "style", "width:120px;height:40px");
    let i = d.create_element("div");
    d.set_attribute(i, "id", "i");
    d.set_attribute(i, "style", "width:100px;height:40px;overflow:auto");
    let r = row(d, "50px");
    d.append_child(i, r);
    let t = d.create_element("div");
    d.set_attribute(
        t,
        "style",
        "width:60px;height:10px;transform:translateX(200px)",
    );
    d.append_child(i, t);
    d.append_child(x, i);
    (x, i)
}

/// Of a box's many children, one resized: the box's span is brought up to
/// date from that child alone — joined where it grows or shrinks inside the
/// span, summed from all of them where it held the span's edge and no
/// longer reaches it. Each step against a fresh document; measured: the
/// child and its parent.
#[test]
fn one_child_resized_among_many_is_brought_up_to_date_alone() {
    let rows: String = (0..50)
        .map(|i| {
            let w = if i == 7 { 400 } else { 100 + i };
            format!(r#"<div style="width:{w}px;height:10px"></div>"#)
        })
        .collect();
    let html = format!(
        r#"<div id="s" style="width:200px;height:100px;overflow:auto"><div id="l" style="position:relative;width:150px;height:60px">{rows}<div id="g" style="position:absolute;left:0;top:0;width:300px;height:10px"></div></div></div>"#
    );
    let fresh = |width: &str| {
        let mut d = kept_doc(&html);
        let g = by_id(&d, "g");
        d.set_style(g, "width", width);
        d.resolve_layout(800.0, 600.0);
        range_of(&d, "s")
    };
    let mut d = kept_doc(&html);
    assert_eq!(frame(&mut d), (400.0, 500.0), "control: the widest row");
    let g = by_id(&d, "g");
    // Inside the span, past it, and back from its edge.
    for width in ["280px", "450px", "120px"] {
        d.set_style(g, "width", width);
        d.resolve_layout(800.0, 600.0);
        let (walks, measured) = (
            deep_overflow_walks(&d.tree),
            deep_overflow_measured(&d.tree),
        );
        assert_eq!(range_of(&d, "s"), fresh(width), "the gauge at {width}");
        assert_eq!(deep_overflow_walks(&d.tree), walks, "{width}: not walked");
        assert_eq!(
            deep_overflow_measured(&d.tree) - measured,
            2,
            "{width}: the gauge and its parent"
        );
        d.tree.consume_paint_dirty();
    }
    assert_eq!(
        range_of(&d, "s"),
        (400.0, 500.0),
        "control: back to the row"
    );
}

/// A row that is itself a scroll container, holding two boxes past its
/// width.
fn scroller_row(d: &mut RinchDocument) -> NodeId {
    let row = d.create_element("div");
    d.set_attribute(row, "style", "width:100px;height:20px;overflow:auto");
    for _ in 0..2 {
        let inner = d.create_element("div");
        d.set_attribute(inner, "style", "width:230px;height:10px");
        d.append_child(row, inner);
    }
    row
}

/// `n` scroller rows in `#l`, each one's range read so its walk is kept,
/// then taken out one by one: what each removal looked at to drop walks and
/// records (`deep_overflow_forget_steps`).
fn forget_steps_per_removal(n: usize) -> Vec<u64> {
    let mut d = kept_doc(LIST);
    frame(&mut d);
    let base = deep_overflow_held(&d.tree);
    let l = by_id(&d, "l");
    let rows: Vec<NodeId> = (0..n)
        .map(|_| {
            let r = scroller_row(&mut d);
            d.append_child(l, r);
            r
        })
        .collect();
    frame(&mut d);
    for &r in &rows {
        assert_eq!(extent(&d, r).0, 230.0, "control: each row's range");
    }
    assert_eq!(
        deep_overflow_held(&d.tree).0,
        base.0 + n,
        "control: every row's walk is kept"
    );
    let mut steps = Vec::with_capacity(n);
    for &r in &rows {
        let before = deep_overflow_forget_steps(&d.tree);
        d.remove_child(l, r);
        steps.push(deep_overflow_forget_steps(&d.tree) - before);
    }
    assert_eq!(
        deep_overflow_held(&d.tree).0,
        base.0,
        "control: every row's walk went with it"
    );
    steps
}

/// Taking out N rows that each hold a kept walk costs each removal its own
/// subtree, whatever N is and however many walks are still kept. It used to
/// ask every kept walk whether its container was in the removed subtree,
/// climbing from each, so N removals cost O(N² · depth): 329 ms for 2000
/// rows, against 7.7 ms with no walks kept.
///
/// Each removal looks at 3: the row and its two boxes, once each.
#[test]
fn removing_rows_that_hold_walks_costs_each_its_own_subtree() {
    for n in [40, 80] {
        let steps = forget_steps_per_removal(n);
        assert_eq!(steps, vec![3; n], "n = {n}");
    }
}

/// `n` plain rows laid out in a list, those `order` picks taken out one by
/// one: what each removal compared and moved in the node's child list and in
/// its layout box's (`child_removal_steps`).
fn list_steps_per_removal(n: usize, order: impl Fn(&[NodeId]) -> Vec<NodeId>) -> Vec<u64> {
    let mut d = kept_doc(r#"<div id="l"></div>"#);
    let l = by_id(&d, "l");
    let rows: Vec<NodeId> = (0..n)
        .map(|_| {
            let r = d.create_element("div");
            d.append_child(l, r);
            r
        })
        .collect();
    d.resolve_layout(800.0, 600.0);
    let steps = order(&rows)
        .into_iter()
        .map(|r| {
            let before = child_removal_steps(&d.tree);
            d.discard_node(r);
            child_removal_steps(&d.tree) - before
        })
        .collect();
    d.resolve_layout(800.0, 600.0);
    steps
}

/// Taking out every row of a list costs each the same, in either order: one
/// comparison in each of the two lists, and no row moved. Each removal used
/// to search both from the front and copy the layout one, and to move every
/// later row (#3045). Only the first row out of the back is searched for.
///
/// Rows dropped all over the list (every second one, as a keyed list drops
/// them) are each found beside the last, in four comparisons; the rows kept
/// on the shorter side of each move up by one (`ChildList::remove`).
#[test]
fn removing_every_row_costs_each_the_same_in_either_order() {
    for n in [40, 80] {
        let front = list_steps_per_removal(n, |rows| rows.to_vec());
        assert_eq!(front, vec![2; n], "front to back, n = {n}");

        let back = list_steps_per_removal(n, |rows| rows.iter().rev().copied().collect());
        let mut expected = vec![2; n];
        expected[0] = 2 * n as u64;
        assert_eq!(back, expected, "back to front, n = {n}");

        let second = list_steps_per_removal(n, |rows| rows.iter().step_by(2).copied().collect());
        let expected: Vec<u64> = (0..n / 2)
            .map(|k| {
                let compared = if k == 0 { 1 } else { 4 };
                2 * (compared + k.min(n - k - 1 - k)) as u64
            })
            .collect();
        assert_eq!(second, expected, "every second row, n = {n}");
    }
}

/// The two other lists a removal takes a child out of cost each the same too
/// (#3995): a kept walk's transformed boxes, and the run of one anonymous
/// block box (inline children beside a block). Each was searched from end to
/// end for every child taken out.
#[test]
fn removing_transformed_rows_or_a_long_run_costs_each_the_same() {
    for (tag, style, lists) in [
        // The list, its layout box's, and the walk's.
        ("div", "height:4px;transform:translateX(1px)", 3),
        // The list and the run: an inline has no box in the layout list.
        ("span", "", 2),
    ] {
        for (n, back) in [(40, false), (80, false), (40, true), (80, true)] {
            let mut d = kept_doc(LIST);
            let l = by_id(&d, "l");
            let mut rows: Vec<NodeId> = (0..n)
                .map(|_| {
                    let r = d.create_element(tag);
                    d.set_attribute(r, "style", style);
                    let t = d.create_text("x ");
                    d.append_child(r, t);
                    d.append_child(l, r);
                    r
                })
                .collect();
            frame(&mut d);
            if back {
                rows.reverse();
            }
            let steps: Vec<u64> = rows
                .iter()
                .map(|&r| {
                    let before = child_removal_steps(&d.tree);
                    d.discard_node(r);
                    child_removal_steps(&d.tree) - before
                })
                .collect();
            // The first is searched for, and at most three places are
            // compared for each after it.
            let most = steps[1..].iter().max().unwrap();
            assert!(
                (lists..=3 * lists).contains(most),
                "<{tag}>, n = {n}, back = {back}: {steps:?}"
            );
            frame(&mut d);
        }
    }
}

/// A subtree whose root has no record of its own leaves none below it: a
/// block in a split inline, whose `<a>` is no box, and a scroller hoisted
/// out of a `display: contents` wrapper that also holds text. The records
/// stayed while the subtree was out (#3044).
#[test]
fn a_subtree_with_no_record_at_its_root_leaves_none_below_it() {
    for (root, inner) in [
        (
            ("a", ""),
            r#"<div style="width:300px;height:20px"><div></div><div></div></div>"#,
        ),
        (
            ("div", "display:contents"),
            r#"text<div style="position:absolute;width:100px;height:20px;overflow:auto"><div style="width:230px;height:10px"></div></div>"#,
        ),
    ] {
        let mut d = kept_doc(LIST);
        let range = frame(&mut d);
        let held = deep_overflow_held(&d.tree);
        let l = by_id(&d, "l");
        let x = d.create_element(root.0);
        d.set_attribute(x, "style", root.1);
        d.set_inner_html(x, inner);
        d.append_child(l, x);
        frame(&mut d);
        assert!(
            deep_overflow_held(&d.tree).1 > held.1,
            "control: {inner} is recorded"
        );
        d.remove_child(l, x);
        assert_eq!(deep_overflow_held(&d.tree), held, "{inner}");
        assert_eq!(frame(&mut d), range, "{inner}: the range without it");
    }
}

/// An out-of-flow scroll container inside an inline is hoisted to the block
/// above the inline (`Node::hoisted_out_of_flow_to`), so its box-tree
/// parent is outside the inline taken out: its walk and its record go with
/// the inline all the same. The search climbed the box tree from each kept
/// container and missed it, and its walk stayed while the inline was out.
#[test]
fn a_hoisted_scroller_taken_out_with_its_inline_leaves_no_walk() {
    let mut d = kept_doc(&format!(r#"{LIST}<div id="b"></div>"#));
    frame(&mut d);
    let held = deep_overflow_held(&d.tree);
    let b = by_id(&d, "b");
    for _ in 0..20 {
        let span = d.create_element("span");
        let text = d.create_text("text");
        d.append_child(span, text);
        let x = scroller_row(&mut d);
        d.set_attribute(
            x,
            "style",
            "position:absolute;width:100px;height:20px;overflow:auto",
        );
        d.append_child(span, x);
        d.append_child(b, span);
        frame(&mut d);
        assert_eq!(extent(&d, x).0, 230.0, "control: its range");
        assert!(
            deep_overflow_held(&d.tree).0 > held.0,
            "control: its walk kept"
        );
        d.remove_child(b, span);
        frame(&mut d);
    }
    assert_eq!(deep_overflow_held(&d.tree), held);
}
