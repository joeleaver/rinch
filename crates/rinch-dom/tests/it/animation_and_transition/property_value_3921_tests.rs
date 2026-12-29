//! `RinchDocument::property_value` (#3921): a property's own value, the one
//! it has with its animations, and whether the animation deciding it is over.

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::PropertyValueSource::{self, Animation, EndedAnimation, Own, Transition};
use rinch_dom::RinchDocument;
use rinch_dom::computed_style::{
    DimensionValue, LengthPercentageAutoValue as Lpa,
    VisibilityValue::{Hidden, Visible},
};
use rinch_dom::transition::{AnimatableValue, TransitionProperty as P};

const T0: f64 = 1_000_000.0;

const CSS: &str = "
    html, body { margin: 0; }
    @keyframes out { from { opacity: 1; } to { opacity: 0; } }
    @keyframes in { from { opacity: 0; } to { opacity: 1; } }
    @keyframes only-from { from { opacity: 0; } }
    @keyframes only-to { to { opacity: 0; } }
    @keyframes size { from { font-size: 20px; } to { font-size: 40px; } }
    .own { opacity: 0.5; }
";

fn page(style: &str) -> (RinchDocument, NodeId) {
    let mut doc = RinchDocument::new();
    doc.set_animation_clock_ms(Some(T0));
    doc.load_css(CSS);
    let id = doc.create_element("div");
    doc.set_attribute(id, "class", "own");
    doc.set_attribute(id, "style", style);
    let body = doc.body();
    doc.append_child(body, id);
    doc.resolve_layout(800.0, 600.0);
    (doc, id)
}

fn frame(doc: &mut RinchDocument, at_ms: f64) {
    doc.set_animation_clock_ms(Some(T0 + at_ms));
    doc.tick_transitions();
    doc.tick_animations();
    doc.resolve_layout(800.0, 600.0);
}

/// The opacity's own value, its value now, and what decides it.
fn opacity(doc: &RinchDocument, id: NodeId) -> (f32, f32, PropertyValueSource) {
    let v = doc.property_value(id.0, P::Opacity).unwrap();
    let f = |v: &AnimatableValue| match v {
        AnimatableValue::Float(f) => (f * 1000.0).round() / 1000.0,
        _ => panic!("not a number"),
    };
    // The answer is about what is drawn.
    let drawn = doc.tree.get(id.0).unwrap().computed_style.opacity;
    assert!((drawn - f(&v.current)).abs() < 0.01, "drawn at {drawn}");
    (f(&v.own), f(&v.current), v.source)
}

/// `animation`, 100 ms long: half way, and after its end.
#[track_caller]
fn check(
    animation: &str,
    half: (f32, f32, PropertyValueSource),
    end: (f32, f32, PropertyValueSource),
) {
    let (mut doc, id) = page(&format!("animation: {animation}"));
    frame(&mut doc, 50.0);
    assert_eq!(opacity(&doc, id), half, "{animation}: half way");
    for at in [1000.0, 1010.0] {
        frame(&mut doc, at);
        assert_eq!(opacity(&doc, id), end, "{animation}: after the end");
    }
}

#[test]
fn fills_directions_iterations_and_missing_keyframes() {
    let own = (0.5, 0.5, Own);
    let half = (0.5, 0.5, Animation);
    let gone = (0.5, 0.0, EndedAnimation);
    let there = (0.5, 1.0, EndedAnimation);
    check("out 100ms linear forwards", half, gone);
    check("out 100ms linear both", half, gone);
    check("out 100ms linear", half, own);
    check("out 100ms linear backwards", half, own);
    check("out 100ms linear reverse forwards", half, there);
    check("in 100ms linear reverse forwards", half, gone);
    check("out 100ms linear 2 alternate forwards", half, there);
    check("in 100ms linear 3 alternate-reverse forwards", half, gone);
    check(
        "out 100ms linear 2.25 forwards",
        half,
        (0.5, 0.75, EndedAnimation),
    );
    // The missing keyframe is the own value.
    check(
        "only-from 100ms linear forwards",
        (0.5, 0.25, Animation),
        (0.5, 0.5, EndedAnimation),
    );
    check(
        "only-to 100ms linear forwards",
        (0.5, 0.25, Animation),
        gone,
    );
    // Never over: in its delay, paused, endless.
    check(
        "in 100ms linear 5s both",
        (0.5, 0.0, Animation),
        (0.5, 0.0, Animation),
    );
    check("in 100ms linear 5s forwards", own, own);
    check("out 100ms linear -50ms paused both", half, half);
}

#[test]
fn the_last_animation_that_has_a_value_decides() {
    let half = (0.5, 0.5, Animation);
    let gone = (0.5, 0.0, EndedAnimation);
    // The later one is over without a fill, so the first shows again.
    check("out 100ms linear forwards, in 100ms linear", half, gone);
    check(
        "in 100ms linear forwards, out 100ms linear forwards",
        half,
        gone,
    );
    // The later one still runs over the first one's fill, and the reverse.
    check(
        "out 100ms linear forwards, in 100ms linear -50ms paused",
        half,
        half,
    );
    check(
        "in 100ms linear -50ms paused, out 100ms linear forwards",
        half,
        gone,
    );
    // One that does not animate the property decides nothing of it.
    check("out 100ms linear forwards, size 5s linear", half, gone);
}

#[test]
fn the_own_value_follows_the_style_after_the_end() {
    let animation = "animation: out 100ms linear forwards;";
    let (mut doc, id) = page(animation);
    frame(&mut doc, 200.0);
    for own in [0.25, 0.0, 1.0] {
        doc.set_attribute(id, "style", &format!("{animation} opacity: {own}"));
        doc.resolve_layout(800.0, 600.0);
        assert_eq!(opacity(&doc, id), (own, 0.0, EndedAnimation));
    }
    doc.set_attribute(id, "style", "opacity: 0");
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(opacity(&doc, id), (0.0, 0.0, Own), "taken away");
}

/// rinch draws an animation's value over an `!important` declaration, and
/// the answer is what it draws; the own value is the `!important` one.
#[test]
fn an_important_declaration_is_the_own_value() {
    let (mut doc, id) = page("animation: out 100ms linear forwards; opacity: 0.75 !important");
    frame(&mut doc, 200.0);
    assert_eq!(opacity(&doc, id), (0.75, 0.0, EndedAnimation));
}

#[test]
fn a_transition_decides_until_its_end_and_never_over_an_animation() {
    let (mut doc, id) = page("transition: opacity 100ms linear");
    let set = |doc: &mut RinchDocument, style: &str| {
        doc.set_attribute(
            id,
            "style",
            &format!("transition: opacity 100ms linear; {style}"),
        );
        doc.resolve_layout(800.0, 600.0);
    };
    set(&mut doc, "opacity: 0");
    frame(&mut doc, 50.0);
    assert_eq!(opacity(&doc, id), (0.0, 0.25, Transition));
    set(
        &mut doc,
        "opacity: 0; animation: in 100ms -50ms linear paused",
    );
    assert_eq!(opacity(&doc, id), (0.0, 0.5, Animation));
    set(&mut doc, "opacity: 0");
    frame(&mut doc, 200.0);
    assert_eq!(opacity(&doc, id), (0.0, 0.0, Own));
}

/// The own value beside an animated `font-size` is the one the rules give,
/// though the node's style is cascaded with the sample.
#[test]
fn the_own_font_size_and_em_length_are_without_the_animation() {
    let (mut doc, id) = page("font-size: 16px; width: 6em; animation: size 100ms linear both");
    frame(&mut doc, 200.0);
    let v = doc.property_value(id.0, P::FontSize).unwrap();
    assert!(matches!(v.own, AnimatableValue::Float(16.0)), "{v:?}");
    assert!(matches!(v.current, AnimatableValue::Float(40.0)), "{v:?}");
    assert_eq!(v.source, EndedAnimation);
    let v = doc.property_value(id.0, P::Width).unwrap();
    let width = |v: &AnimatableValue| match v {
        AnimatableValue::Dimension(DimensionValue::Length(px)) => *px,
        _ => panic!("not a length"),
    };
    assert_eq!((width(&v.own), width(&v.current)), (96.0, 240.0));
    assert_eq!(v.source, Own);
}

#[test]
fn a_node_without_a_style_and_all_have_no_answer() {
    let (mut doc, id) = page("");
    assert!(doc.property_value(id.0, P::All).is_none());
    let text = doc.create_text("label");
    let new = doc.create_element("div");
    doc.append_child(id, text);
    assert!(doc.property_value(text.0, P::Opacity).is_none());
    assert!(doc.property_value(new.0, P::Opacity).is_none());
}

#[test]
fn a_removed_node_has_no_answer_and_its_slot_is_not_the_next_node_s() {
    let (mut doc, kept) = page("");
    doc.remove_node(kept);
    assert!(doc.property_value(kept.0, P::Opacity).is_none());
    let (mut doc, id) = page("");
    doc.discard_node(id);
    assert!(doc.property_value(id.0, P::Opacity).is_none());
    let body = doc.body();
    for _ in 0..4 {
        let next = doc.create_element("div");
        doc.append_child(body, next);
        doc.resolve_layout(800.0, 600.0);
        assert!(doc.property_value(next.0, P::Opacity).is_some());
        assert!(doc.property_value(id.0, P::Opacity).is_none());
    }
}

/// A `left` written by `set_style`, which skips the cascade where nothing asks
/// it again (in a positioned parent: the fast path needs one).
#[test]
fn an_inset_written_by_set_style_is_the_own_value() {
    let left = |doc: &RinchDocument, id: NodeId| {
        let v = doc.property_value(id.0, P::Left).unwrap();
        let f = |v: &AnimatableValue| match v {
            AnimatableValue::LengthPercentageAuto(Lpa::Length(px)) => *px,
            _ => panic!("not a length: {v:?}"),
        };
        (f(&v.own), f(&v.current), v.source)
    };
    let css = "body { position: relative; }
               @keyframes go { from { left: 0px } to { left: 100px } }
               @keyframes back { from { left: 100px } }";
    for (animation, at_once, half) in [
        ("none", (300.0, 300.0, Own), (300.0, 300.0, Own)),
        ("out 100ms linear", (300.0, 300.0, Own), (300.0, 300.0, Own)),
        (
            "size 100ms linear",
            (300.0, 300.0, Own),
            (300.0, 300.0, Own),
        ),
        (
            "go 100ms linear",
            (300.0, 10.0, Animation),
            (300.0, 50.0, Animation),
        ),
        // To the own value, the one just written.
        (
            "back 100ms linear",
            (300.0, 120.0, Animation),
            (300.0, 200.0, Animation),
        ),
    ] {
        let (mut doc, id) = page(&format!(
            "position: absolute; left: 10px; animation: {animation}"
        ));
        doc.load_css(css);
        doc.resolve_layout(800.0, 600.0);
        frame(&mut doc, 10.0);
        doc.set_style(id, "left", "300px");
        doc.resolve_layout(800.0, 600.0);
        assert_eq!(left(&doc, id), at_once, "{animation}: at once");
        frame(&mut doc, 50.0);
        assert_eq!(left(&doc, id), half, "{animation}");
        doc.set_style(id, "display", "none");
        doc.resolve_layout(800.0, 600.0);
        assert_eq!(left(&doc, id), (300.0, 300.0, Own), "{animation}: hidden");
        frame(&mut doc, 60.0);
        doc.set_style(id, "display", "block");
        doc.resolve_layout(800.0, 600.0);
        frame(&mut doc, 500.0);
        assert_eq!(left(&doc, id), (300.0, 300.0, Own), "{animation}: over");
    }
}

/// A child inherits the `visibility` its parent shows, not the one its parent
/// is on its way to.
#[test]
fn an_inherited_visibility_is_the_parent_s_at_this_moment() {
    let (mut doc, parent) = page("transition: visibility 100ms linear");
    let child = doc.create_element("div");
    doc.append_child(parent, child);
    doc.resolve_layout(800.0, 600.0);
    let shown = |doc: &RinchDocument, id: NodeId| {
        let v = doc.property_value(id.0, P::Visibility).unwrap();
        match (v.own, v.current) {
            (AnimatableValue::Visibility(own), AnimatableValue::Visibility(now)) => {
                (own, now, v.source)
            }
            other => panic!("{other:?}"),
        }
    };
    doc.set_style(parent, "visibility", "hidden");
    doc.resolve_layout(800.0, 600.0);
    frame(&mut doc, 50.0);
    assert_eq!(shown(&doc, parent), (Hidden, Visible, Transition));
    assert_eq!(shown(&doc, child), (Visible, Visible, Own));
    frame(&mut doc, 200.0);
    assert_eq!(shown(&doc, parent), (Hidden, Hidden, Own));
    assert_eq!(shown(&doc, child), (Hidden, Hidden, Own));
}

/// What rinch adds to the style of a `<textarea>` (its rows) is in both.
#[test]
fn a_textarea_s_own_size_has_its_rows() {
    let mut doc = RinchDocument::new();
    let id = doc.create_element("textarea");
    doc.set_attribute(id, "data-rinch-min-lines", "3");
    doc.set_attribute(id, "data-rinch-max-lines", "5");
    let body = doc.body();
    doc.append_child(body, id);
    doc.resolve_layout(800.0, 600.0);
    for p in [P::MinHeight, P::MaxHeight, P::Height] {
        let v = doc.property_value(id.0, p).unwrap();
        assert!(v.own.same_computed_value(&v.current), "{p:?}: {v:?}");
        if p != P::Height {
            let bound = AnimatableValue::Dimension(DimensionValue::Auto);
            assert!(!v.own.same_computed_value(&bound), "{p:?}: no bound");
        }
    }
}
