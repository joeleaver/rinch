//! A finished `forwards` / `both` animation hands its final `color` and
//! `font-size` to what inherits them (#3912).
//!
//! The tick that finishes a filling animation settles it, and the list of
//! nodes to cascade again was read after the tick, from the animations not
//! settled. So the finishing node was never on it, and its descendants kept
//! the last sample before the end until something else restyled them.
//!
//! Every expected value is the keyframes' own arithmetic: the filled stop, or
//! the cascaded value where nothing fills.

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;

const T0: f64 = 1_000_000.0;

/// `rgb(r, g, b)` and a font size in px.
type Look = ((u8, u8, u8), f32);

const FROM: Look = ((250, 0, 0), 10.0);
const MID: Look = ((125, 50, 100), 20.0);
const TO: Look = ((0, 100, 200), 30.0);
/// What `.p` is without its animation.
const BASE: Look = ((1, 2, 3), 16.0);

const CSS: &str = "
    html, body { margin: 0; }
    @keyframes k {
        from { color: rgb(250, 0, 0); font-size: 10px; }
        to { color: rgb(0, 100, 200); font-size: 30px; }
    }
    @keyframes colour { from { color: rgb(250, 0, 0); } to { color: rgb(0, 100, 200); } }
    @keyframes size { from { font-size: 10px; } to { font-size: 30px; } }
    @keyframes wide { from { width: 100px; } to { width: 300px; } }
    .p { color: rgb(1, 2, 3); font-size: 16px; }
";

/// `div.p > div > span`: the animated node, a child and a grandchild.
struct Tree {
    doc: RinchDocument,
    p: NodeId,
    child: NodeId,
    grandchild: NodeId,
}

impl Tree {
    /// Laid out once at `T0`, which starts `animation`.
    fn new(animation: &str) -> Self {
        let mut doc = RinchDocument::new();
        doc.set_animation_clock_ms(Some(T0));
        doc.load_css(&format!("{CSS} .p {{ animation: {animation}; }}"));
        let body = doc.body();
        let p = doc.create_element("div");
        doc.set_attribute(p, "class", "p");
        let child = doc.create_element("div");
        let grandchild = doc.create_element("span");
        let text = doc.create_text("label");
        doc.append_child(grandchild, text);
        doc.append_child(child, grandchild);
        doc.append_child(p, child);
        doc.append_child(body, p);
        doc.resolve_layout(800.0, 600.0);
        assert!(
            doc.tree.animations.active_animations.contains_key(&p.0),
            "positive control: `{animation}` starts"
        );
        Self {
            doc,
            p,
            child,
            grandchild,
        }
    }

    fn tick(&mut self, at_ms: f64) {
        self.doc.set_animation_clock_ms(Some(T0 + at_ms));
        self.doc.tick_transitions();
        self.doc.tick_animations();
    }

    /// One frame as the shell runs it: the ticks, then the layout.
    fn frame(&mut self, at_ms: f64) {
        self.tick(at_ms);
        self.doc.resolve_layout(800.0, 600.0);
    }

    fn look(&self, id: NodeId) -> Look {
        let style = &self.doc.tree.get(id.0).unwrap().computed_style;
        let c = style.color.expect("a cascaded colour").to_rgba8();
        ((c.r, c.g, c.b), style.font_size)
    }

    /// The animated node, its child and its grandchild all show `want`.
    #[track_caller]
    fn all_show(&self, want: Look, what: &str) {
        let got = [self.p, self.child, self.grandchild].map(|id| self.look(id));
        assert_eq!(got, [want; 3], "{what}: [node, child, grandchild]");
    }

    /// The animated node is owed no cascade, now that a tick has run.
    #[track_caller]
    fn owes_no_cascade(&self, what: &str) {
        let tree = &self.doc.tree;
        assert!(tree.animations.animated_recascade.is_empty(), "{what}");
        assert!(!tree.invalidation.styles_dirty, "{what}");
    }
}

#[test]
fn a_forwards_fill_reaches_what_inherits_it() {
    let mut t = Tree::new("k 1000ms linear forwards");
    t.frame(500.0);
    t.all_show(MID, "positive control: a running sample is inherited");
    t.frame(900.0);
    t.frame(1100.0);
    t.all_show(TO, "the frame that finishes it");
    t.frame(5000.0);
    t.all_show(TO, "long after");
}

#[test]
fn a_both_fill_reaches_what_inherits_it() {
    let mut t = Tree::new("k 1000ms linear both");
    t.frame(900.0);
    t.frame(1100.0);
    t.all_show(TO, "the frame that finishes it");
}

/// Each property alone: `color` is cascaded only for a node with an element
/// child, `font-size` always, so neither may stand in for the other.
#[test]
fn a_filled_colour_and_a_filled_font_size_each_reach_it_alone() {
    let mut t = Tree::new("colour 1000ms linear forwards");
    t.frame(900.0);
    t.frame(1100.0);
    t.all_show((TO.0, BASE.1), "color");

    let mut t = Tree::new("size 1000ms linear forwards");
    t.frame(900.0);
    t.frame(1100.0);
    t.all_show((BASE.0, TO.1), "font-size");
}

/// A tick can miss the whole run (a stalled or hidden window), the delay
/// phase included.
#[test]
fn a_tick_that_jumps_past_the_end_hands_the_fill_down() {
    let mut t = Tree::new("k 1000ms linear forwards");
    t.frame(5000.0);
    t.all_show(TO, "from the first frame");

    let mut t = Tree::new("k 1000ms linear 500ms forwards");
    t.frame(200.0);
    t.all_show(BASE, "positive control: still in its delay");
    t.frame(5000.0);
    t.all_show(TO, "from the delay phase");

    let mut t = Tree::new("k 1000ms linear 500ms both");
    t.frame(200.0);
    t.all_show(FROM, "positive control: filling backwards in its delay");
    t.frame(5000.0);
    t.all_show(TO, "from the delay phase, filling backwards");
}

#[test]
fn the_fill_of_an_iteration_count_or_a_direction_is_handed_down() {
    for (timing, end_ms, want) in [
        ("2", 2000.0, TO),
        ("1.5", 1500.0, MID),
        ("2 alternate", 2000.0, FROM),
        ("3 alternate", 3000.0, TO),
        ("reverse", 1000.0, FROM),
        ("2 alternate-reverse", 2000.0, TO),
    ] {
        let mut t = Tree::new(&format!("k 1000ms linear forwards {timing}"));
        t.frame(end_ms - 200.0);
        t.frame(end_ms + 100.0);
        t.all_show(want, timing);
    }
}

/// One of a node's two animations finishes while the other runs on: its fill
/// is handed down by the tick that finishes it, and by no later one. The
/// other's ticks move nothing a child inherits.
#[test]
fn a_fill_beside_a_running_animation_is_handed_down_once() {
    let mut t = Tree::new("k 1000ms linear forwards, wide 9000ms linear");
    t.frame(900.0);
    t.frame(1100.0);
    t.all_show(TO, "`k` finished, `wide` running");

    t.tick(3000.0);
    assert!(
        t.doc.tree.animations.ticked.contains(&t.p.0),
        "positive control: `wide` moved the node"
    );
    t.owes_no_cascade("a tick of `wide` alone");
    t.doc.resolve_layout(800.0, 600.0);
    t.all_show(TO, "`wide` still running");
}

/// Two animations of inherited properties, ending apart: each end arrives.
#[test]
fn two_fills_that_end_apart_are_both_handed_down() {
    let mut t = Tree::new("colour 1000ms linear forwards, size 2000ms linear forwards");
    t.frame(900.0);
    t.frame(1000.0);
    t.all_show((TO.0, MID.1), "`colour` finished, `size` halfway");
    t.frame(1900.0);
    t.frame(2100.0);
    t.all_show(TO, "both finished");
}

/// Without a forwards fill the end is the cascaded value again, for the node
/// and for what inherits from it.
#[test]
fn an_animation_that_does_not_fill_forwards_leaves_the_cascaded_values() {
    for fill in ["none", "backwards"] {
        let mut t = Tree::new(&format!("k 1000ms linear {fill}"));
        t.frame(900.0);
        t.frame(1100.0);
        t.all_show(BASE, fill);
        t.tick(1200.0);
        t.owes_no_cascade(fill);
    }
}

/// The fill is constant: the ticks after the one that wrote it cascade
/// nothing.
#[test]
fn a_finished_fill_owes_no_cascade_on_later_ticks() {
    let mut t = Tree::new("k 1000ms linear forwards");
    t.frame(900.0);
    t.tick(1100.0);
    assert_eq!(
        t.doc.tree.animations.animated_recascade,
        [t.p.0],
        "positive control: the finishing tick owes one"
    );
    t.doc.resolve_layout(800.0, 600.0);
    for at in [1200.0, 1300.0, 5000.0] {
        t.tick(at);
        t.owes_no_cascade("a tick after the end");
        t.doc.resolve_layout(800.0, 600.0);
    }
}

/// A running animation whose sample would be drawn as the frame on screen is
/// not written (#3318), so its node is owed no cascade either.
#[test]
fn a_tick_that_draws_nothing_owes_no_cascade() {
    let mut t = Tree::new("colour 1000000ms linear forwards");
    t.tick(1.0);
    assert!(
        t.doc.tree.animations.ticked.is_empty(),
        "positive control: a thousandth of a colour step is not drawn"
    );
    t.owes_no_cascade("nothing was written");
    t.tick(500_000.0);
    assert_eq!(
        t.doc.tree.animations.animated_recascade,
        [t.p.0],
        "positive control: a visible step owes one"
    );
}
