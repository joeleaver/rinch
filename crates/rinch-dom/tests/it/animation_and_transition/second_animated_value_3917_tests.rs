//! An element that already hands one animated value to its children takes,
//! drops or replaces another, and the children follow (#3917).
//!
//! The cascade that started or ended a sample was asked only whether the
//! element has *any* sample and was cascaded with *any*, so with a colour
//! animation in both, a `font-size` transition that came or went beside it
//! was missed: the children kept the size of the cascade before, and a
//! cancelled transition left the element itself at its last sample.
//!
//! Every expected value is the declared one, or a transition's or keyframes'
//! own arithmetic. Each test says at which time, on a pinned clock.

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;

const T0: f64 = 1_000_000.0;

type Rgb = (u8, u8, u8);

/// What `glow` starts from, and ends at.
const FROM: Rgb = (250, 0, 0);
const TO: Rgb = (0, 100, 200);

/// `glow` drives `color` alone, `dim` too; `grow` and `shrink` `font-size`.
const CSS: &str = "
    html, body { margin: 0; }
    @keyframes glow { from { color: rgb(250, 0, 0); } to { color: rgb(0, 100, 200); } }
    @keyframes dim { from { color: rgb(10, 20, 30); } to { color: rgb(40, 50, 60); } }
    @keyframes grow { from { font-size: 20px; } to { font-size: 40px; } }
    @keyframes shrink { from { font-size: 12px; } to { font-size: 8px; } }
    .p { color: rgb(1, 2, 3); font-size: 15px; }
";

/// A first animation that hands `color` down, by what it is doing at 300 ms,
/// and the colour it holds from then on (`None`: it moves).
const FIRST: [(&str, &str, Option<Rgb>); 4] = [
    ("filled", "glow 100ms linear both", Some(TO)),
    ("running", "glow 9000ms linear", None),
    ("paused", "glow 100ms linear paused", Some(FROM)),
    (
        "filling backwards in its delay",
        "glow 100ms linear 9000ms both",
        Some(FROM),
    ),
];

/// `div.p > div > span`: the animated node, a child and a grandchild.
struct Tree {
    doc: RinchDocument,
    p: NodeId,
    child: NodeId,
    grandchild: NodeId,
}

impl Tree {
    /// Laid out once at `T0`, which starts what `rule` declares on `.p`.
    fn new(rule: &str) -> Self {
        let mut doc = RinchDocument::new();
        doc.set_animation_clock_ms(Some(T0));
        doc.load_css(&format!("{CSS} .p {{ {rule} }}"));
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
        Self {
            doc,
            p,
            child,
            grandchild,
        }
    }

    /// One frame as the shell runs it: the ticks, then the layout.
    fn frame(&mut self, at_ms: f64) {
        self.doc.set_animation_clock_ms(Some(T0 + at_ms));
        self.doc.tick_transitions();
        self.doc.tick_animations();
        self.doc.resolve_layout(800.0, 600.0);
    }

    /// `style` as the element's `style` attribute, in a frame at `at_ms`.
    fn restyle(&mut self, at_ms: f64, style: &str) {
        self.frame(at_ms);
        self.doc.set_attribute(self.p, "style", style);
        self.doc.resolve_layout(800.0, 600.0);
    }

    fn family(&self) -> [NodeId; 3] {
        [self.p, self.child, self.grandchild]
    }

    /// The animated node, its child and its grandchild are all `want` px.
    #[track_caller]
    fn sizes(&self, want: f32, what: &str) {
        let got = self
            .family()
            .map(|id| self.doc.tree.get(id.0).unwrap().computed_style.font_size);
        assert!(
            // The cascade holds a size to 1/64 px.
            got.iter().all(|px| (px - want).abs() < 0.02),
            "{what}: [node, child, grandchild] are {got:?}, not {want}"
        );
    }

    /// The same for the colour.
    #[track_caller]
    fn colours(&self, want: Rgb, what: &str) {
        let got = self.family().map(|id| {
            let style = &self.doc.tree.get(id.0).unwrap().computed_style;
            let c = style.color.expect("a cascaded colour").to_rgba8();
            (c.r, c.g, c.b)
        });
        assert_eq!(got, [want; 3], "{what}: [node, child, grandchild]");
    }

    /// The first animation still hands its colour down.
    #[track_caller]
    fn first_holds(&self, colour: Option<Rgb>, what: &str) {
        if let Some(colour) = colour {
            self.colours(colour, what);
        }
    }
}

/// Elements cascaded so far.
fn cascades(t: &Tree) -> u64 {
    let perf = &t.doc.tree.perf;
    perf.get(rinch_dom::perf::Counter::ElementsCascaded)
        + perf.get(rinch_dom::perf::Counter::ElementsRecascaded)
}

/// A `font-size` transition arrives beside the colour, waits out its delay,
/// runs and ends. The frame that starts it already holds the start size.
#[test]
fn a_delayed_transition_arrives_beside_an_animated_colour() {
    for (what, animation, colour) in FIRST {
        let mut t = Tree::new(&format!(
            "animation: {animation}; transition: font-size 300ms linear 100ms;"
        ));
        t.frame(200.0);
        t.sizes(15.0, what);
        t.restyle(300.0, "font-size: 30px");
        t.sizes(15.0, &format!("{what}: the frame that starts it"));
        t.frame(390.0);
        t.sizes(15.0, &format!("{what}: in its delay"));
        t.first_holds(colour, what);
        t.frame(550.0);
        t.sizes(22.5, &format!("{what}: halfway"));
        t.frame(800.0);
        t.sizes(30.0, &format!("{what}: ended"));
        t.frame(900.0);
        t.sizes(30.0, &format!("{what}: after the end"));
        t.first_holds(colour, what);
    }
}

/// Without a delay the frame that starts it is the one that was wrong.
#[test]
fn a_transition_arrives_beside_an_animated_colour() {
    for (what, animation, _) in FIRST {
        let mut t = Tree::new(&format!(
            "animation: {animation}; transition: font-size 300ms linear;"
        ));
        t.restyle(300.0, "font-size: 30px");
        t.sizes(15.0, &format!("{what}: the frame that starts it"));
        t.frame(450.0);
        t.sizes(22.5, &format!("{what}: halfway"));
    }
}

/// `transition: none` halfway: the declared size stands at once, on the
/// element itself too, and stays when nothing runs.
#[test]
fn a_cancelled_transition_leaves_the_declared_size() {
    for (what, animation, colour) in FIRST {
        let mut t = Tree::new(&format!(
            "animation: {animation}; transition: font-size 300ms linear;"
        ));
        t.restyle(300.0, "font-size: 30px");
        t.frame(450.0);
        t.sizes(22.5, &format!("positive control: {what}: halfway"));
        t.restyle(460.0, "font-size: 30px; transition: none");
        t.sizes(30.0, &format!("{what}: the frame that cancels it"));
        t.frame(900.0);
        t.sizes(30.0, &format!("{what}: long after"));
        t.first_holds(colour, what);
    }
}

/// A running transition whose target is taken back in its delay: what it
/// still holds is the value it goes back to.
#[test]
fn a_transition_cancelled_in_its_delay_leaves_the_declared_size() {
    let mut t =
        Tree::new("animation: glow 100ms linear both; transition: font-size 300ms linear 200ms;");
    t.restyle(300.0, "font-size: 30px");
    t.frame(400.0);
    t.restyle(410.0, "font-size: 30px; transition: none");
    t.sizes(30.0, "cancelled in its delay");
}

/// A second *animation* arrives and leaves: paused, so that no tick moves it
/// and the cascade that starts or drops it is all there is.
#[test]
fn a_second_animation_arrives_and_leaves() {
    for (what, animation, colour) in FIRST {
        let mut t = Tree::new(&format!("animation: {animation};"));
        t.restyle(
            300.0,
            &format!("animation: {animation}, grow 100ms linear -50ms paused"),
        );
        t.sizes(30.0, &format!("{what}: the frame that starts it"));
        t.first_holds(colour, what);
        t.frame(400.0);
        t.sizes(30.0, &format!("{what}: a later tick"));
        t.restyle(500.0, &format!("animation: {animation}"));
        t.sizes(15.0, &format!("{what}: the frame that drops it"));
        t.frame(600.0);
        t.sizes(15.0, &format!("{what}: after it"));
        t.first_holds(colour, what);
    }
}

/// The colour is the second value, beside a held size.
#[test]
fn a_colour_arrives_and_leaves_beside_an_animated_size() {
    let mut t = Tree::new("animation: grow 100ms linear both;");
    t.frame(200.0);
    t.colours((1, 2, 3), "positive control: no colour runs");
    t.restyle(
        300.0,
        "animation: grow 100ms linear both, glow 100ms linear paused",
    );
    t.colours(FROM, "the frame that starts it");
    t.sizes(40.0, "the held size");
    t.restyle(400.0, "animation: grow 100ms linear both");
    t.colours((1, 2, 3), "the frame that drops it");
    t.sizes(40.0, "the held size");
}

/// The number of samples is the same before and after: only the value tells.
#[test]
fn a_value_replaced_by_another_of_the_same_property_is_handed_down() {
    // Alone, and beside a colour that stays.
    for beside in ["", "glow 100ms linear both, "] {
        let mut t = Tree::new(&format!("animation: {beside}grow 100ms linear paused;"));
        t.sizes(20.0, "positive control: `grow` holds its start");
        t.restyle(
            300.0,
            &format!("animation: {beside}shrink 100ms linear paused"),
        );
        t.sizes(12.0, "`shrink` in its place");
        t.frame(400.0);
        t.sizes(12.0, "a later tick");
        // Two entries of one property: the later one wins, still one sample.
        t.restyle(
            500.0,
            &format!("animation: {beside}shrink 100ms linear paused, grow 100ms linear paused"),
        );
        t.sizes(20.0, "`grow` over `shrink`");
    }

    let mut t = Tree::new("animation: glow 100ms linear paused;");
    t.restyle(300.0, "animation: dim 100ms linear paused");
    t.colours((10, 20, 30), "one colour for another");
}

/// One property's sample goes in the cascade that brings another's: one
/// sample before, one after.
#[test]
fn a_sample_swapped_for_another_property_is_handed_down() {
    let mut t = Tree::new("animation: glow 100ms linear both;");
    t.frame(200.0);
    t.restyle(300.0, "animation: grow 100ms linear paused");
    t.sizes(20.0, "the size that came");
    t.colours((1, 2, 3), "the colour that went");
}

/// A held animation re-timed by a restyle samples elsewhere.
#[test]
fn a_held_value_a_restyle_moves_is_handed_down() {
    let mut t = Tree::new("animation: grow 100ms linear paused;");
    t.restyle(300.0, "animation: grow 100ms linear -50ms paused");
    t.sizes(30.0, "the delay moved a paused sample");

    let mut t = Tree::new("animation: grow 100ms linear both;");
    t.frame(200.0);
    t.restyle(300.0, "animation: grow 100ms linear both reverse");
    t.sizes(20.0, "the direction moved a fill");
}

/// A transition retargeted in its delay to go the other way, beside a colour:
/// one `font-size` sample throughout, the value it had.
#[test]
fn a_retargeted_transition_keeps_its_value() {
    let mut t = Tree::new("animation: glow 100ms linear both; transition: font-size 300ms linear;");
    t.restyle(300.0, "font-size: 30px");
    t.frame(450.0);
    t.restyle(450.0, "font-size: 50px");
    t.sizes(22.5, "the frame that retargets it");
    t.frame(600.0);
    t.sizes(36.25, "halfway to the new target");
    t.frame(800.0);
    t.sizes(50.0, "ended");
}

/// What #3318 and #3344 save stays saved: with two values held, a restyle
/// that moves neither cascades the node once, and a tick nothing.
#[test]
fn held_values_cost_no_second_cascade() {
    let mut t = Tree::new("animation: glow 100ms linear both, grow 100ms linear both;");
    t.frame(200.0);
    t.sizes(40.0, "positive control: both filled");

    let before = cascades(&t);
    t.frame(300.0);
    assert_eq!(cascades(&t) - before, 0, "a tick of two fills");

    // A restyle with nothing in it for the children.
    t.doc.set_attribute(t.p, "style", "outline-width: 1px");
    t.doc.resolve_layout(800.0, 600.0);
    assert_eq!(
        cascades(&t) - before,
        1,
        "a restyle that moves neither value"
    );
}

/// The same on a clock that runs: the time between the cascade and the sync
/// after it moves a sample, and is not a change to cascade again for.
#[test]
fn a_running_value_is_cascaded_once_a_frame_on_a_running_clock() {
    let mut t = Tree::new("");
    t.doc.set_animation_clock_ms(None);
    // Many px and colour steps a microsecond, so any two readings differ.
    t.doc.load_css(
        "@keyframes race { from { font-size: 10px; } to { font-size: 1000px; } }
         .p { animation: race 1ms linear infinite alternate; }",
    );
    t.doc.resolve_layout(800.0, 600.0);
    let mut twice = 0;
    for i in 0..20 {
        t.doc
            .set_attribute(t.p, "style", &format!("outline-width: {i}px"));
        t.doc.resolve_styles();
        t.doc.apply_stylo_styles_to_taffy();
        twice += t.doc.tree.animations.animated_recascade.len();
        t.doc.tree.animations.animated_recascade.clear();
    }
    assert_eq!(twice, 0, "restyles that owed their node a second cascade");
}

/// A child with a transition of its own under a parent whose value jumps: the
/// cascade that hands the parent's value down is the one that starts the
/// child's, so the grandchild needs a third. Every element of the chain shows
/// what the one above it does, in the same frame.
///
/// The parent jumps by a transition, half way at once. An animation's sample
/// starts none in the child (#3971, Chrome 159), which shows it at once.
#[test]
fn a_transition_the_second_cascade_starts_is_handed_down_too() {
    for (style, want) in [
        (
            "font-size: 45px; transition: font-size 100ms linear -50ms",
            [30.0, 15.0, 15.0],
        ),
        ("animation: grow 100ms linear -50ms paused", [30.0; 3]),
    ] {
        let mut t = Tree::new("");
        t.doc
            .set_attribute(t.child, "style", "transition: font-size 200ms linear");
        t.frame(100.0);
        t.sizes(15.0, "positive control: nothing runs");
        // Only the parent's second cascade knows its 30px.
        t.restyle(300.0, style);
        let shown = t
            .family()
            .map(|id| t.doc.tree.get(id.0).unwrap().computed_style.font_size);
        assert_eq!(shown, want, "[node, child, grandchild]: {style}");
    }
}

/// An animation started on a property already in transition wins over it, for
/// the children as for the element, and the transition shows again once the
/// animation goes (Chrome 159).
#[test]
fn an_animation_over_a_running_transition_is_what_the_children_get() {
    let mut t = Tree::new("transition: font-size 1000ms linear;");
    t.restyle(100.0, "font-size: 65px");
    t.frame(200.0);
    t.sizes(20.0, "positive control: a tenth of the way");
    t.restyle(
        300.0,
        "font-size: 65px; animation: shrink 100ms linear paused",
    );
    t.sizes(12.0, "the animation starts");
    t.frame(400.0);
    t.sizes(12.0, "a tick of the transition under it");
    t.restyle(600.0, "font-size: 65px");
    t.sizes(40.0, "the animation goes, halfway through the transition");
}

/// A change taken back while its transition waits out its delay: the element
/// shows the value it goes back to already, so nothing about it differs, and
/// the transition must still go (css-transitions-1 §3, item 4.1). With or
/// without an animated colour beside it, and for a property that is not
/// inherited.
#[test]
fn a_change_taken_back_in_the_delay_cancels_its_transition() {
    for animation in ["none", "glow 100ms linear both"] {
        let mut t = Tree::new(&format!(
            "animation: {animation}; width: 100px;
             transition: font-size 300ms linear 200ms, width 300ms linear 200ms;"
        ));
        t.restyle(300.0, "font-size: 30px; width: 200px");
        t.frame(400.0);
        t.sizes(15.0, "positive control: in the delay");
        t.restyle(410.0, "");
        let running = &t.doc.tree.animations.active_transitions;
        assert!(!running.contains_key(&t.p.0), "{animation}: cancelled");
        for at in [600.0, 900.0, 1500.0] {
            t.frame(at);
            t.sizes(15.0, &format!("{animation}: {at} ms"));
            assert_eq!(t.doc.tree.get(t.p.0).unwrap().layout.width, 100.0);
        }
    }
}

/// The same, taken back to a third value: a transition towards it.
#[test]
fn a_change_moved_on_in_the_delay_goes_to_the_new_value() {
    let mut t = Tree::new("transition: font-size 300ms linear 200ms;");
    t.restyle(300.0, "font-size: 30px");
    t.restyle(400.0, "font-size: 45px");
    t.frame(750.0);
    t.sizes(
        30.0,
        "halfway from 15px to 45px, 200 ms after the second change",
    );
    t.frame(1000.0);
    t.sizes(45.0, "ended");
}

/// An animation without a fill ends over a transition of the same property:
/// the frame that ends it shows the transition, not where it is going.
#[test]
fn a_transition_under_an_animation_shows_again_the_frame_that_ends_it() {
    let mut t = Tree::new("width: 100px; transition: font-size 1s linear, width 1s linear;");
    t.restyle(100.0, "font-size: 65px; width: 200px");
    t.doc
        .load_css("@keyframes slim { from { width: 10px; } to { width: 20px; } }");
    t.restyle(
        200.0,
        "font-size: 65px; width: 200px; animation: shrink 300ms linear, slim 300ms linear",
    );
    t.frame(350.0);
    t.sizes(10.0, "positive control: the animation, halfway");
    let width = |t: &Tree| t.doc.tree.get(t.p.0).unwrap().layout.width;
    assert_eq!(width(&t), 15.0, "positive control: the animation, halfway");
    t.frame(600.0);
    t.sizes(
        40.0,
        "the frame that ends it, halfway through the transition",
    );
    assert_eq!(width(&t), 150.0, "the same for the width");
}

/// Stops in `em` beside an animated `font-size` follow the clock, so each
/// sync resolves them again. On a clock that runs that is no reason to cascade
/// a frame's styles twice, let alone until the limit.
#[test]
fn an_em_stop_on_a_running_clock_is_cascaded_once_a_frame() {
    let mut t = Tree::new("");
    t.doc.set_animation_clock_ms(None);
    t.doc.load_css(
        "@keyframes em {
             from { font-size: 16px; stroke-width: 1em; }
             to { font-size: 6400px; stroke-width: 2em; }
         }
         .p { animation: em 20ms linear infinite alternate; }",
    );
    t.doc.resolve_layout(800.0, 600.0);
    for frame in 0..20 {
        t.doc.tick_animations();
        let before = cascades(&t);
        t.doc.resolve_layout(800.0, 600.0);
        assert_eq!(cascades(&t) - before, 3, "frame {frame}: the family, once");
    }
}

/// A held colour on an element with only text is not in its cascade: the text
/// takes it at paint. The first element child inserted later inherits it.
#[test]
fn a_first_element_child_inherits_a_held_colour() {
    for (animation, held) in [
        ("glow 100ms linear both", (0, 100, 200)),
        ("dim 100ms linear -50ms paused", (25, 35, 45)),
    ] {
        let mut t = Tree::new(&format!("animation: {animation};"));
        t.doc.remove_node(t.child);
        let text = t.doc.create_text("only text");
        t.doc.append_child(t.p, text);
        t.frame(300.0);
        t.frame(400.0);
        let late = t.doc.create_element("span");
        t.doc.append_child(t.p, late);
        t.frame(500.0);
        let shown = t
            .doc
            .tree
            .get(late.0)
            .unwrap()
            .computed_style
            .color
            .unwrap();
        let c = shown.to_rgba8();
        assert_eq!((c.r, c.g, c.b), held, "{animation}");
    }
}
