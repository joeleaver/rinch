//! A transition of an `em` length on an element whose `font-size` is animated
//! (#3919). Every expected value is what Chrome 159 answers for the same
//! steps, with the animation's `currentTime` set and the transitions listed:
//!
//! - a restyle starts a transition only when the length the **rules** give
//!   moved. The animated size moving it is no change: the length follows the
//!   animation, whatever restyles the element;
//! - one that does start runs between the lengths at the size without the
//!   animation (`6em` → `8em` at 16px is 96px → 128px beside an animated
//!   30px), and keeps going there as the animation moves on;
//! - once it is over the length is at the animated size again;
//! - an animation taken away starts none.

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::computed_style::{DimensionValue, LengthPercentageAutoValue};
use rinch_dom::transition::{AnimatableValue, TransitionProperty};

const T0: f64 = 1_000_000.0;

const CSS: &str = "
    html, body { margin: 0; }
    @keyframes size { from { font-size: 20px; } to { font-size: 40px; } }
    .e { font-size: 16px; width: 6em; }
    .w8 { width: 8em; }
    .px { width: 200px; }
    .o { outline: 1px solid red; }
    .fs { font-size: 24px; }
    .t { transition: width 1000ms linear; }
    .all { transition: all 1000ms linear; }
    .late { transition: all 0s linear 80ms; }
    .a { animation: size 1000ms linear both; }
    .none { animation: size 1000ms linear; }
";

struct Box1 {
    doc: RinchDocument,
    id: NodeId,
}

impl Box1 {
    fn new(class: &str) -> Self {
        let mut doc = RinchDocument::new();
        doc.set_animation_clock_ms(Some(T0));
        doc.load_css(CSS);
        let id = doc.create_element("div");
        doc.set_attribute(id, "class", class);
        let body = doc.body();
        doc.append_child(body, id);
        doc.resolve_layout(800.0, 600.0);
        Self { doc, id }
    }

    fn frame(&mut self, at_ms: f64) {
        self.doc.set_animation_clock_ms(Some(T0 + at_ms));
        self.doc.tick_transitions();
        self.doc.tick_animations();
        self.doc.resolve_layout(800.0, 600.0);
    }

    fn class(&mut self, class: &str) {
        self.doc.set_attribute(self.id, "class", class);
        self.doc.resolve_layout(800.0, 600.0);
    }

    /// The width laid out, and the running `width` transition's ends.
    #[track_caller]
    fn is(&self, width: f32, transition: Option<(f32, f32)>, what: &str) {
        let running = self
            .doc
            .tree
            .animations
            .active_transitions
            .get(&self.id.0)
            .and_then(|m| m.get(&TransitionProperty::Width));
        let px = |v: &AnimatableValue| match v {
            AnimatableValue::Dimension(DimensionValue::Length(px)) => *px,
            _ => panic!("{what}: not a length"),
        };
        assert_eq!(
            running.map(|t| (px(&t.from), px(&t.to))),
            transition,
            "{what}: the width transition"
        );
        let got = self.doc.tree.get(self.id.0).unwrap().layout.width;
        assert!((got - width).abs() < 0.1, "{what}: {got}px, not {width}px");
    }
}

#[test]
fn a_restyle_that_changes_no_length_starts_nothing() {
    for transition in ["t", "all", "late"] {
        let mut b = Box1::new(&format!("e a {transition}"));
        b.is(120.0, None, "6em of 20px");
        b.frame(250.0);
        b.class(&format!("e a {transition} o"));
        b.is(150.0, None, "an outline, at 25px");
        b.frame(500.0);
        b.is(180.0, None, "the next frame");
        b.frame(1100.0);
        b.is(240.0, None, "the end, filled");
        b.class(&format!("e a {transition}"));
        b.is(240.0, None, "a restyle after the end");
        b.frame(5000.0);
        b.is(240.0, None, "long after");
    }
}

#[test]
fn a_transition_that_a_restyle_adds_starts_nothing() {
    let mut b = Box1::new("e a");
    b.frame(500.0);
    b.class("e a all");
    b.is(180.0, None, "6em of 30px");
}

#[test]
fn a_changed_length_runs_between_the_lengths_the_rules_give() {
    let mut b = Box1::new("e a t");
    b.frame(500.0);
    b.class("e a t w8");
    b.is(96.0, Some((96.0, 128.0)), "it starts");
    b.frame(750.0);
    b.is(104.0, Some((96.0, 128.0)), "a quarter in");
    b.class("e a t w8 o");
    b.is(104.0, Some((96.0, 128.0)), "a restyle keeps it");
    b.frame(1250.0);
    b.is(120.0, Some((96.0, 128.0)), "the animation over, and filled");
    b.frame(1500.0);
    b.is(320.0, None, "the frame that ends it: 8em of 40px");
    b.class("e a t w8");
    b.is(320.0, None, "a restyle after it");
}

#[test]
fn a_transition_that_outlives_an_animation_without_a_fill_ends_at_its_target() {
    let mut b = Box1::new("e none t");
    b.frame(500.0);
    b.class("e none t w8");
    b.frame(1250.0);
    b.is(120.0, Some((96.0, 128.0)), "the animation over");
    b.frame(1500.0);
    b.is(128.0, None, "its end");
}

#[test]
fn a_change_of_the_size_under_the_animation_moves_the_length() {
    let mut b = Box1::new("e a all");
    b.frame(500.0);
    b.class("e a all fs");
    b.is(96.0, Some((96.0, 144.0)), "6em of 24px");
}

#[test]
fn an_animation_that_comes_or_goes_starts_nothing() {
    let mut b = Box1::new("e all");
    b.class("e all a");
    b.is(120.0, None, "it starts");
    b.frame(500.0);
    b.class("e all a px");
    b.is(96.0, Some((96.0, 200.0)), "a change to px");
    b.class("e all a");
    b.is(180.0, None, "taken back at once");
    b.class("e all");
    b.is(96.0, None, "the animation taken away");
}

/// A `left` written by `set_style` while an animation is in the cascade is
/// the value a `transition: left` added next starts from: it starts none.
#[test]
fn a_box_moved_by_set_style_stays_where_it_was_put() {
    for animation in ["size", "tint"] {
        let mut doc = RinchDocument::new();
        doc.set_animation_clock_ms(Some(T0));
        doc.load_css(CSS);
        doc.load_css(
            "@keyframes tint { from { color: red; } to { color: blue; } }
             body { position: relative; }
             .slide { transition: left 100ms linear; }",
        );
        let id = doc.create_element("div");
        let child = doc.create_element("div");
        doc.append_child(id, child);
        let style = format!("position: absolute; left: 0px; animation: {animation} 1s linear both");
        doc.set_attribute(id, "style", &style);
        let body = doc.body();
        doc.append_child(body, id);
        let mut b = Box1 { doc, id };
        b.doc.resolve_layout(800.0, 600.0);
        b.frame(100.0);
        b.doc.set_style(id, "left", "300px");
        // No tick between: one would cascade the node with its new `left`.
        b.doc.resolve_layout(800.0, 600.0);
        b.class("slide");
        for at in [100.0, 150.0, 200.0, 400.0] {
            b.frame(at);
            let left = b.doc.tree.get(id.0).unwrap().computed_style.left;
            assert_eq!(
                left,
                LengthPercentageAutoValue::Length(300.0),
                "{animation}"
            );
        }
    }
}
