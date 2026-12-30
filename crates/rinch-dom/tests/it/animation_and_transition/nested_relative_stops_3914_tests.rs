//! An animation whose stops are relative to the parent (`font-size: 2em`,
//! `color: currentcolor`), under a parent that animates the same property
//! (#3914): the child and what inherits from it are at the parent's value of
//! the same frame, and stay right after either animation ends.
//!
//! The animations of a document are kept in a hash map, whose order differs
//! from one map to the next, so each case runs on [`DOCUMENTS`] documents.
//!
//! Every expected value is the keyframes' own arithmetic, and is what Chrome
//! 159 answers for the same tree with the parent's `currentTime` set.

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;

const T0: f64 = 1_000_000.0;

/// Enough that a child is ticked before its parent in some of them.
const DOCUMENTS: usize = 24;

const CSS: &str = "
    html, body { margin: 0; }
    @keyframes k {
        from { font-size: 10px; color: rgb(250, 0, 0); }
        to { font-size: 30px; color: rgb(0, 100, 200); }
    }
    @keyframes rel {
        from { font-size: 2em; color: currentcolor; }
        to { font-size: 2em; color: currentcolor; }
    }
    .p { font-size: 16px; color: rgb(1, 2, 3); }
    .tail { font-size: 1em; }
";

/// `rgb(r, g, b)` and a font size in px.
type Look = ((u8, u8, u8), f32);

/// `div.p > div… > div.tail > text`: the parent, `children` nested elements
/// that each run `child`, and one that only inherits.
struct Tree {
    doc: RinchDocument,
    nodes: Vec<NodeId>,
}

impl Tree {
    fn new(parent: &str, child: &str, children: usize) -> Self {
        let mut doc = RinchDocument::new();
        doc.set_animation_clock_ms(Some(T0));
        doc.load_css(CSS);
        let nodes: Vec<NodeId> = (0..children + 2)
            .map(|_| doc.create_element("div"))
            .collect();
        doc.set_attribute(nodes[0], "class", "p");
        doc.set_attribute(nodes[0], "style", &format!("animation: {parent}"));
        for &c in &nodes[1..=children] {
            doc.set_attribute(c, "style", &format!("animation: {child}"));
        }
        doc.set_attribute(nodes[children + 1], "class", "tail");
        let text = doc.create_text("label");
        doc.append_child(nodes[children + 1], text);
        for pair in nodes.windows(2).rev() {
            doc.append_child(pair[0], pair[1]);
        }
        let body = doc.body();
        doc.append_child(body, nodes[0]);
        doc.resolve_layout(800.0, 600.0);
        Self { doc, nodes }
    }

    fn frame(&mut self, at_ms: f64) {
        self.doc.set_animation_clock_ms(Some(T0 + at_ms));
        self.doc.tick_transitions();
        self.doc.tick_animations();
        self.doc.resolve_layout(800.0, 600.0);
    }

    fn looks(&self) -> Vec<Look> {
        let look = |id: &NodeId| {
            let style = &self.doc.tree.get(id.0).unwrap().computed_style;
            let c = style.color.expect("a cascaded colour").to_rgba8();
            ((c.r, c.g, c.b), style.font_size)
        };
        self.nodes.iter().map(look).collect()
    }
}

/// The parent's look `at_ms` into `k 1000ms linear`, which fills or not.
fn parent_at(at_ms: f64, fills: bool) -> Look {
    if at_ms >= 1000.0 && !fills {
        return ((1, 2, 3), 16.0);
    }
    let p = (at_ms / 1000.0).min(1.0) as f32;
    let mix = |a: f32, b: f32| (a + (b - a) * p).round() as u8;
    (
        (mix(250.0, 0.0), mix(0.0, 100.0), mix(0.0, 200.0)),
        10.0 + 20.0 * p,
    )
}

/// Runs `child` under `k 1000ms linear <fill>` and checks every frame. The
/// children double the size while `doubles(ms)`.
#[track_caller]
fn check(fill: &str, child: &str, children: usize, doubles: impl Fn(f64) -> bool) {
    let mut wrong = Vec::new();
    for n in 0..DOCUMENTS {
        let mut t = Tree::new(&format!("k 1000ms linear {fill}"), child, children);
        // 1100 finishes the parent; the last two owe nothing any more.
        for at in [100.0, 400.0, 900.0, 1100.0, 1200.0, 5000.0] {
            t.frame(at);
            let (colour, size) = parent_at(at, fill == "forwards");
            let by = if doubles(at) { 2.0f32 } else { 1.0 };
            let mut want: Vec<Look> = (0..=children as i32)
                .map(|i| (colour, size * by.powi(i)))
                .collect();
            want.push(*want.last().unwrap());
            let got = t.looks();
            let off = got.iter().zip(&want).any(|(g, w)| {
                let channels = [(g.0.0, w.0.0), (g.0.1, w.0.1), (g.0.2, w.0.2)];
                (g.1 - w.1).abs() > 0.05 || channels.iter().any(|(a, b)| a.abs_diff(*b) > 1)
            });
            if off {
                wrong.push(format!("document {n}, {at} ms: {got:?}, not {want:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong[0]);
}

#[test]
fn a_running_child_is_at_its_parents_value_of_the_frame() {
    check("forwards", "rel 100s linear infinite", 1, |_| true);
    check("none", "rel 100s linear infinite", 1, |_| true);
}

#[test]
fn a_paused_child_is_at_its_parents_value_of_the_frame() {
    check("forwards", "rel 100s linear paused", 1, |_| true);
    check("none", "rel 100s linear paused", 1, |_| true);
}

#[test]
fn a_finished_child_is_at_its_parents_value_of_the_frame() {
    check("forwards", "rel 50ms linear forwards", 1, |_| true);
    check("none", "rel 50ms linear forwards", 1, |_| true);
}

/// Both end on one tick: the child's end is computed from the parent's.
#[test]
fn a_child_that_ends_with_its_parent_ends_at_the_parents_end() {
    check("forwards", "rel 1000ms linear forwards", 1, |_| true);
    check("none", "rel 1000ms linear forwards", 1, |_| true);
    check("forwards", "rel 1000ms linear", 1, |at| at < 1000.0);
}

#[test]
fn a_chain_of_relative_animations_is_right_in_one_frame() {
    check("forwards", "rel 100s linear infinite", 4, |_| true);
    check("forwards", "rel 1000ms linear forwards", 4, |_| true);
}

/// Before the cascade too: what a tick alone writes is not a frame old.
#[test]
fn a_tick_writes_the_child_from_its_parents_new_value() {
    for n in 0..DOCUMENTS {
        let mut t = Tree::new("k 1000ms linear forwards", "rel 100s linear infinite", 3);
        t.doc.set_animation_clock_ms(Some(T0 + 400.0));
        t.doc.tick_animations();
        let sizes: Vec<f32> = t.looks()[..4].iter().map(|l| l.1).collect();
        assert_eq!(sizes, [18.0, 36.0, 72.0, 144.0], "document {n}");
    }
}

/// A tick writes the parent's transition before the animation that covers it.
/// A child ticked in between took the transition's value, and as the parent
/// then showed what it had shown before, no cascade put the child right.
#[test]
fn a_transition_under_the_parents_animation_does_not_reach_the_child() {
    for n in 0..DOCUMENTS {
        let mut t = Tree::new("none", "rel 100s linear paused", 1);
        let style = "transition: font-size 1000ms linear; font-size: ";
        for own in [
            "16px",
            "26px",
            "26px; animation: k 1000ms linear -500ms paused",
        ] {
            t.doc
                .set_attribute(t.nodes[0], "style", &format!("{style}{own}"));
            t.doc.resolve_layout(800.0, 600.0);
        }
        for at in [200.0, 600.0, 5000.0] {
            t.frame(at);
            let sizes: Vec<f32> = t.looks().iter().map(|l| l.1).collect();
            assert_eq!(sizes, [20.0, 40.0, 40.0], "document {n}, {at} ms");
        }
    }
}
