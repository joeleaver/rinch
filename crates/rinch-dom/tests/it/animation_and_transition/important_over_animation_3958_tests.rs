//! An element's own `!important` declaration wins over an animation of the
//! property, and the animation runs on (#3958).
//!
//! Every value is Chrome 159's: `getComputedStyle` of the same style, with
//! each animation at half way (`100s linear -50s`) and each transition too.
//! `dom_impl/property_value_tests.rs` has a row for every property.

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::PropertyValueSource::{self, Animation, EndedAnimation, Own, Transition};
use rinch_dom::RinchDocument;
use rinch_dom::computed_style::{DimensionValue, LengthPercentageAutoValue, LengthPercentageValue};
use rinch_dom::transition::{AnimatableValue as V, TransitionProperty as P};

const T0: f64 = 1_000_000.0;

const CSS: &str = "
    html, body { margin: 0; }
    @keyframes o { from { opacity: 0 } to { opacity: 1 } }
    @keyframes c { from { color: rgb(0,0,0) } to { color: rgb(200,200,200) } }
    @keyframes f { from { font-size: 20px } to { font-size: 40px } }
    @keyframes f-em { from { font-size: 20px; width: 1em } to { font-size: 40px; width: 1em } }
    @keyframes f-w { from { font-size: 20px; width: 0 } to { font-size: 40px; width: 100px } }
    @keyframes m { from { margin-left: 0 } to { margin-left: 100px } }
    @keyframes b { from { border: 0px solid rgb(0,0,0) } to { border: 100px solid rgb(200,200,200) } }
    @keyframes cur {
        from { color: rgb(0,0,0); background-color: currentcolor }
        to { color: rgb(200,200,200); background-color: currentcolor }
    }
    @layer low, high;
    @layer low { .layers { opacity: 0.3 !important } }
    @layer high { .layers { opacity: 0.7 !important } }
    @media (max-width: 500px) { .narrow { opacity: 0.7 !important } }
    .i7 { opacity: 0.7 !important }
    .i9 { opacity: 0.9 !important }
    .t { transition: color 100s linear -50s, opacity 100s linear -50s }
";

fn frame(doc: &mut RinchDocument, at_ms: f64) {
    doc.set_animation_clock_ms(Some(T0 + at_ms));
    doc.tick_transitions();
    doc.tick_animations();
    doc.resolve_layout(800.0, 600.0);
}

/// A `<div>` with an `<i>` in it, laid out and ticked once.
fn page(class: &str, style: &str) -> (RinchDocument, NodeId, NodeId) {
    let mut doc = RinchDocument::new();
    doc.set_animation_clock_ms(Some(T0));
    doc.load_css(CSS);
    let id = doc.create_element("div");
    doc.set_attribute(id, "class", class);
    doc.set_attribute(id, "style", style);
    let child = doc.create_element("i");
    doc.append_child(id, child);
    let body = doc.body();
    doc.append_child(body, id);
    doc.resolve_layout(800.0, 600.0);
    frame(&mut doc, 0.0);
    (doc, id, child)
}

/// `property` as one number (a grey as its red), and what decides it.
fn shown(doc: &RinchDocument, id: NodeId, property: P) -> (f32, PropertyValueSource) {
    let v = doc.property_value(id.0, property).unwrap();
    let n = match &v.current {
        V::Float(n)
        | V::Dimension(DimensionValue::Length(n))
        | V::LengthPercentage(LengthPercentageValue::Length(n))
        | V::LengthPercentageAuto(LengthPercentageAutoValue::Length(n)) => *n,
        V::Color(c) => f32::from(c.to_rgba8().r),
        other => panic!("{property:?}: {other:?}"),
    };
    ((n * 100.0).round() / 100.0, v.source)
}

#[test]
fn an_important_declaration_wins_over_the_animation() {
    type Row = (&'static str, &'static str, &'static [(P, f32)]);
    type Mixed = (
        &'static str,
        &'static str,
        &'static [(P, f32, PropertyValueSource)],
    );
    const HALF: &str = "100s linear -50s both";
    #[rustfmt::skip]
    let important: &[Row] = &[
        // Where the declaration is.
        ("", "animation: o HALF; opacity: 0.7 !important", &[(P::Opacity, 0.7)]),
        ("i7", "animation: o HALF", &[(P::Opacity, 0.7)]),
        ("i7", "animation: o HALF; opacity: 0.2", &[(P::Opacity, 0.7)]),
        ("layers", "animation: o HALF", &[(P::Opacity, 0.3)]),
        // What it says.
        ("", "animation: o HALF; opacity: unset !important", &[(P::Opacity, 1.0)]),
        ("", "animation: o HALF; opacity: revert !important", &[(P::Opacity, 1.0)]),
        ("", "animation: o HALF; opacity: var(--none) !important", &[(P::Opacity, 1.0)]),
        ("", "animation: c HALF; color: inherit !important", &[(P::Color, 0.0)]),
        // Shorthands and logical properties.
        ("", "animation: f HALF; font: 10px serif !important", &[(P::FontSize, 10.0)]),
        ("", "animation: m HALF; margin: 7px !important", &[(P::MarginLeft, 7.0)]),
        ("", "animation: m HALF; margin-inline-start: 7px !important", &[(P::MarginLeft, 7.0)]),
        // What is computed from the property.
        ("", "animation: f HALF; font-size: 10px !important; width: 2em", &[(P::FontSize, 10.0), (P::Width, 20.0)]),
    ];
    for (class, style, expected) in important {
        // Paused, and running for a second.
        for (state, at) in [("paused", 0.0), ("", 0.0), ("", 1000.0)] {
            let style = style.replace("HALF", &format!("{HALF} {state}"));
            let (mut doc, id, _) = page(class, &style);
            frame(&mut doc, at);
            for &(p, value) in *expected {
                assert_eq!(shown(&doc, id, p), (value, Own), "{class} {style}: {p:?}");
            }
        }
    }
    // Rows where the animation still decides something.
    #[rustfmt::skip]
    let mixed: &[Mixed] = &[
        ("", "animation: o HALF; opacity: 0.2", &[(P::Opacity, 0.5, Animation)]),
        ("narrow", "animation: o HALF", &[(P::Opacity, 0.5, Animation)]),
        ("", "direction: rtl; animation: m HALF; margin-inline-start: 7px !important",
            &[(P::MarginLeft, 50.0, Animation), (P::MarginRight, 7.0, Own)]),
        ("", "animation: b HALF; border: 0 solid; border-left-width: 7px !important",
            &[(P::BorderLeftWidth, 7.0, Own), (P::BorderTopWidth, 50.0, Animation), (P::BorderLeftColor, 100.0, Animation)]),
        ("", "animation: f-em HALF; font-size: 10px !important",
            &[(P::FontSize, 10.0, Own), (P::Width, 10.0, Animation)]),
        // An `em` follows the animated `font-size`.
        ("", "animation: f-w HALF; width: 2em !important",
            &[(P::FontSize, 30.0, Animation), (P::Width, 60.0, Own)]),
        ("", "animation: cur HALF; color: rgb(9,9,9) !important",
            &[(P::Color, 9.0, Own), (P::BackgroundColor, 9.0, Animation)]),
        ("i7", "animation: o HALF, m HALF", &[(P::Opacity, 0.7, Own), (P::MarginLeft, 50.0, Animation)]),
    ];
    for (class, style, expected) in mixed {
        let (doc, id, _) = page(class, &style.replace("HALF", HALF));
        for &(p, value, source) in *expected {
            assert_eq!(
                shown(&doc, id, p),
                (value, source),
                "{class} {style}: {p:?}"
            );
        }
    }
}

#[test]
fn a_ua_important_declaration_wins_too() {
    let (mut doc, id, _) = page("", "animation: o 100s linear -50s both");
    // The UA sheet's list marker rule: `opacity: 1 !important`.
    doc.set_attribute(id, "rinch-list-marker", "");
    frame(&mut doc, 0.0);
    assert_eq!(shown(&doc, id, P::Opacity), (1.0, Own));
}

/// The animation keeps its clock while its value is not shown, and a filled
/// one its end, so each change shows at once, on the element and its child.
#[test]
fn a_declaration_changes_its_importance_mid_animation() {
    let (mut doc, id, _) = page("", "animation: o 100s linear -50s both");
    let clock = |doc: &RinchDocument| {
        let a = &doc.tree.animations.active_animations[&id.0][0];
        (a.start_time_ms, a.settled)
    };
    let started = clock(&doc);
    for (class, value) in [
        ("i7", (0.7, Own)),
        ("i9", (0.9, Own)),
        ("", (0.5, Animation)),
        ("narrow", (0.5, Animation)),
    ] {
        doc.set_attribute(id, "class", class);
        doc.resolve_layout(800.0, 600.0);
        assert_eq!(shown(&doc, id, P::Opacity), value, "{class}");
    }
    for (width, value) in [(400.0, (0.7, Own)), (800.0, (0.5, Animation))] {
        doc.resolve_layout(width, 600.0);
        assert_eq!(shown(&doc, id, P::Opacity), value, "{width} wide");
    }
    assert_eq!(clock(&doc), started);

    // `color` goes through the cascade, which its child inherits from.
    for (animation, half, source) in [
        ("c 100s linear -50s both", 100.0, Animation),
        ("c 1s linear -50s both", 200.0, EndedAnimation),
    ] {
        let style = format!("animation: {animation}; color: rgb(9,9,9)");
        let (mut doc, id, child) = page("", &style);
        for (suffix, value, source) in [
            (" !important", 9.0, Own),
            ("", half, source),
            (" !important", 9.0, Own),
        ] {
            doc.set_attribute(id, "style", &format!("{style}{suffix}"));
            doc.resolve_layout(800.0, 600.0);
            assert_eq!(shown(&doc, id, P::Color), (value, source), "{animation}");
            assert_eq!(shown(&doc, child, P::Color).0, value, "{animation}: child");
            frame(&mut doc, 0.0);
            assert_eq!(shown(&doc, id, P::Color), (value, source), "{animation}");
        }
    }
}

/// A transition wins over `!important`, but not where an animation has a
/// value: that hides the transition, and `!important` then hides the
/// animation.
#[test]
fn a_transition_wins_over_important_unless_an_animation_hides_it() {
    for (animation, over) in [
        ("c 100s linear -50s both", true),
        ("c 100s linear -50s paused both", true),
        ("c 1s linear -5s forwards", true),
        ("c 100s linear 5s both", true),
        // These have no value now.
        ("c 100s linear 5s", false),
        ("c 1s linear -5s", false),
    ] {
        let own = "color: rgb(109,109,109) !important";
        let (mut doc, id, child) = page("t", "color: rgb(9,9,9) !important");
        doc.set_attribute(id, "style", own);
        doc.resolve_layout(800.0, 600.0);
        let both = |doc: &RinchDocument, expected: (f32, PropertyValueSource), when: &str| {
            assert_eq!(shown(doc, id, P::Color), expected, "{animation}: {when}");
            let of_child = shown(doc, child, P::Color).0;
            assert_eq!(of_child, expected.0, "{animation}: child, {when}");
        };
        both(&doc, (59.0, Transition), "no animation");
        doc.set_attribute(id, "style", &format!("{own}; animation: {animation}"));
        doc.resolve_layout(800.0, 600.0);
        let expected = if over {
            (109.0, Own)
        } else {
            (59.0, Transition)
        };
        both(&doc, expected, "animated");
        frame(&mut doc, 0.0);
        both(&doc, expected, "after a tick");
        doc.set_attribute(id, "style", own);
        doc.resolve_layout(800.0, 600.0);
        both(&doc, (59.0, Transition), "animation gone");
    }
}

/// The same for a property that does not go through the cascade, over an
/// animation that ends; and none starts while the animation has a value.
#[test]
fn a_hidden_transition_shows_again_when_the_animation_ends() {
    let (mut doc, id, _) = page("t i9", "");
    doc.set_attribute(id, "class", "t i7");
    doc.set_attribute(id, "style", "animation: o 1s linear");
    doc.resolve_layout(800.0, 600.0);
    for (at, value) in [
        (0.0, (0.7, Own)),
        (500.0, (0.7, Own)),
        (1000.0, (0.8, Transition)),
        (1016.0, (0.8, Transition)),
        (60_000.0, (0.7, Own)),
    ] {
        frame(&mut doc, at);
        assert_eq!(shown(&doc, id, P::Opacity), value, "at {at}");
    }

    let (mut doc, id, _) = page("t", "opacity: 0.1; animation: o 100s linear -50s both");
    for (class, value) in [
        ("t i7", (0.7, Own)),
        ("t i9", (0.9, Own)),
        ("t", (0.5, Animation)),
    ] {
        doc.set_attribute(id, "class", class);
        doc.resolve_layout(800.0, 600.0);
        assert_eq!(shown(&doc, id, P::Opacity), value, "{class}");
        assert!(doc.tree.animations.active_transitions.is_empty(), "{class}");
    }
}

/// A frame of an animation that changes nothing on its element asks for no
/// drawing and no cascade.
#[test]
fn an_overridden_animation_draws_no_frames() {
    let style = "animation: o 100s linear, f 100s linear; font-size: 9px !important";
    let (mut doc, id, _) = page("i7", style);
    for at in [100.0, 5000.0] {
        doc.set_animation_clock_ms(Some(T0 + at));
        assert!(doc.tick_animations(), "it runs");
        assert!(!doc.animation_tick_drew());
        assert!(!doc.tree.invalidation.styles_dirty);
        assert!(doc.animation_next_tick_due_ms().unwrap() > T0 + at + 100.0);
        doc.resolve_layout(800.0, 600.0);
        assert_eq!(shown(&doc, id, P::Opacity), (0.7, Own));
    }
}

/// A step of a [`SCENARIOS`] row, in seconds: a frame at that time, or a new
/// style (own value, `!important` or not, animation) in the frame just drawn.
enum Step {
    At(f64),
    Set(f32, &'static str, &'static str),
}

/// A step, and the value and source it leaves.
type Shown = (Step, f32, PropertyValueSource);

/// What gives a property its value changes in every way it can, over a
/// `100s linear` transition from 90 to 10 that starts with the first style.
/// The animation goes from 0 to 100. Every value is Chrome 159's, the same
/// for each property of `the_shown_value_follows_its_source`.
#[rustfmt::skip]
const SCENARIOS: &[(&str, &[Shown])] = {
    use Step::{At, Set};
    const IMP: &str = " !important";
    const D: &str = "P 100s linear 50s infinite";
    const PAUSED: &str = "P 100s linear 50s infinite paused";
    const X: &str = "P-x 100s linear 20s infinite";
    const ONCE: &str = "P 10s linear 20s";
    &[
        ("a delay ends", &[(Set(10.0, IMP, D), 90.0, Transition), (At(45.0), 54.0, Transition), (At(55.0), 10.0, Own), (At(120.0), 10.0, Own), (At(170.0), 10.0, Own)]),
        ("a delay and the transition end in one frame", &[(Set(10.0, IMP, D), 90.0, Transition), (At(120.0), 10.0, Own)]),
        ("it ends", &[(Set(10.0, IMP, ONCE), 90.0, Transition), (At(15.0), 78.0, Transition), (At(25.0), 10.0, Own), (At(35.0), 62.0, Transition), (At(110.0), 10.0, Own)]),
        ("it fills", &[(Set(10.0, IMP, "P 10s linear 20s forwards"), 90.0, Transition), (At(15.0), 78.0, Transition), (At(25.0), 10.0, Own), (At(35.0), 10.0, Own), (At(110.0), 10.0, Own)]),
        ("paused in its delay", &[(Set(10.0, IMP, D), 90.0, Transition), (At(40.0), 58.0, Transition), (Set(10.0, IMP, PAUSED), 58.0, Transition), (At(60.0), 42.0, Transition), (Set(10.0, IMP, D), 42.0, Transition), (At(65.0), 38.0, Transition), (At(75.0), 10.0, Own)]),
        ("paused, then removed", &[(Set(10.0, IMP, D), 90.0, Transition), (At(55.0), 10.0, Own), (Set(10.0, IMP, PAUSED), 10.0, Own), (At(60.0), 10.0, Own), (Set(10.0, IMP, D), 10.0, Own), (At(65.0), 10.0, Own), (Set(10.0, IMP, "none"), 38.0, Transition), (At(70.0), 34.0, Transition)]),
        ("replaced", &[(Set(10.0, IMP, D), 90.0, Transition), (At(55.0), 10.0, Own), (Set(10.0, IMP, X), 46.0, Transition), (At(60.0), 42.0, Transition), (At(80.0), 10.0, Own)]),
        ("!important goes and comes", &[(Set(10.0, IMP, D), 90.0, Transition), (At(55.0), 10.0, Own), (Set(10.0, "", D), 5.0, Animation), (At(60.0), 10.0, Animation), (Set(10.0, IMP, D), 10.0, Own), (At(65.0), 10.0, Own), (Set(10.0, "", "none"), 38.0, Transition), (At(70.0), 34.0, Transition)]),
        ("!important goes in the delay", &[(Set(10.0, IMP, D), 90.0, Transition), (At(40.0), 58.0, Transition), (Set(10.0, "", D), 58.0, Transition), (At(45.0), 54.0, Transition), (At(55.0), 5.0, Animation), (Set(10.0, IMP, D), 10.0, Own), (At(60.0), 10.0, Own)]),
        ("two in a row", &[(Set(10.0, IMP, "P 10s linear 20s, P 10s linear 25s"), 90.0, Transition), (At(15.0), 78.0, Transition), (At(22.0), 10.0, Own), (At(27.0), 10.0, Own), (At(32.0), 10.0, Own), (At(40.0), 58.0, Transition)]),
        // The transition turns to the new own value as it shows again. Chrome
        // turns it at the next change of the element's style.
        ("the own value changes under it", &[(Set(10.0, IMP, D), 90.0, Transition), (At(55.0), 10.0, Own), (Set(70.0, IMP, D), 70.0, Own), (At(60.0), 70.0, Own), (Set(70.0, IMP, "none"), 42.0, Transition), (At(65.0), 43.0, Transition), (At(130.0), 62.0, Transition), (At(170.0), 70.0, Own)]),
        ("the own value changes as it goes", &[(Set(10.0, IMP, D), 90.0, Transition), (At(55.0), 10.0, Own), (Set(70.0, IMP, "none"), 46.0, Transition), (At(130.0), 64.0, Transition), (At(170.0), 70.0, Own)]),
        ("the own value changes, then its delay is longer", &[(Set(10.0, IMP, D), 90.0, Transition), (At(55.0), 10.0, Own), (Set(70.0, IMP, "P 100s linear 80s infinite"), 46.0, Transition), (At(65.0), 48.0, Transition), (At(85.0), 70.0, Own)]),
        ("the own value turns back to what shows", &[(Set(10.0, IMP, D), 90.0, Transition), (At(55.0), 10.0, Own), (Set(46.0, IMP, "none"), 46.0, Own), (At(60.0), 46.0, Own)]),
        // Without `!important`.
        ("plain, removed", &[(Set(10.0, "", D), 90.0, Transition), (At(45.0), 54.0, Transition), (At(55.0), 5.0, Animation), (Set(10.0, "", "none"), 46.0, Transition), (At(60.0), 42.0, Transition)]),
        ("plain, replaced", &[(Set(10.0, "", D), 90.0, Transition), (At(55.0), 5.0, Animation), (Set(10.0, "", X), 46.0, Transition), (At(60.0), 42.0, Transition), (At(80.0), 5.0, Animation)]),
        ("plain, it ends", &[(Set(10.0, "", ONCE), 90.0, Transition), (At(15.0), 78.0, Transition), (At(25.0), 50.0, Animation), (At(35.0), 62.0, Transition)]),
        ("plain, the own value changes under it", &[(Set(10.0, "", D), 90.0, Transition), (At(55.0), 5.0, Animation), (Set(70.0, "", D), 5.0, Animation), (At(60.0), 10.0, Animation), (Set(70.0, "", "none"), 42.0, Transition), (At(65.0), 43.0, Transition), (At(130.0), 62.0, Transition), (At(170.0), 70.0, Own)]),
    ]
};

/// Whatever changes the source of a shown value, the new source's value is on
/// the very next frame: on the element, in its layout and on a child that
/// inherits it.
#[test]
fn the_shown_value_follows_its_source() {
    let mut wrong = Vec::new();
    for (property, name) in [
        (P::Opacity, "opacity"),
        (P::MarginLeft, "margin-left"),
        (P::Color, "color"),
        (P::FontSize, "font-size"),
    ] {
        let css = |n: f32| match property {
            P::Opacity => format!("{}", n / 100.0),
            P::Color => format!("rgb({n},{n},{n})"),
            _ => format!("{n}px"),
        };
        for (scenario, steps) in SCENARIOS {
            let (mut doc, id, child) = page("", &format!("{name}: {} !important", css(90.0)));
            for x in ["", "-x"] {
                let (from, to) = (css(0.0), css(100.0));
                doc.load_css(&format!(
                    "@keyframes {name}{x} {{ from {{ {name}: {from} }} to {{ {name}: {to} }} }}"
                ));
            }
            doc.resolve_layout(800.0, 600.0);
            let mut trail = String::new();
            for (step, value, source) in *steps {
                match step {
                    Step::At(s) => {
                        frame(&mut doc, s * 1000.0);
                        trail += &format!(" {s}s");
                    }
                    Step::Set(own, important, animation) => {
                        let animation = animation.replace('P', name);
                        let own = css(*own);
                        doc.set_attribute(id, "style", &format!(
                            "transition: {name} 100s linear; animation: {animation}; {name}: {own}{important}"
                        ));
                        doc.resolve_layout(800.0, 600.0);
                        trail += " set";
                    }
                }
                let mut check = |what: &str, got: String, want: String| {
                    if got != want {
                        wrong.push(format!(
                            "{name}, {scenario},{trail}: {what} {got}, not {want}"
                        ));
                    }
                };
                let (got, by) = shown(&doc, id, property);
                let got = if property == P::Opacity {
                    got * 100.0
                } else {
                    got
                };
                check(
                    "element",
                    format!("{} {by:?}", got.round()),
                    format!("{value} {source:?}"),
                );
                match property {
                    P::MarginLeft => {
                        let x = doc.tree.nodes[id.0].layout.x.round();
                        check("laid out at", x.to_string(), value.to_string());
                    }
                    P::Color | P::FontSize => {
                        let got = shown(&doc, child, property).0.round();
                        check("child", got.to_string(), value.to_string());
                    }
                    _ => {}
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}\n{}", wrong.len(), wrong.join("\n"));
}

/// The frame that hides the transition is drawn, moves what the box contains,
/// and is the last one asked for; a generated box gets it too.
#[test]
fn a_delay_that_ends_hides_the_transition_in_one_frame() {
    let mut doc = RinchDocument::new();
    doc.set_animation_clock_ms(Some(T0));
    doc.load_css(
        "html, body { margin: 0 }
         @keyframes k { from { transform: none; opacity: 0 } to { transform: none; opacity: 1 } }
         .a, .b { margin-left: 50px }
         .a, .g::before { transform: translateX(80px) !important; opacity: 0.9 !important }
         .b, .g.on::before {
             transform: none !important; opacity: 1 !important;
             transition: all 100s linear; animation: k 100s linear 50s infinite;
         }
         .g::before { content: 'x'; display: inline-block; }
         i { position: absolute; left: 0; width: 5px; height: 5px }",
    );
    let id = doc.create_element("div");
    doc.set_attribute(id, "class", "a");
    let child = doc.create_element("i");
    doc.append_child(id, child);
    let generated = doc.create_element("div");
    doc.set_attribute(generated, "class", "g");
    let body = doc.body();
    doc.append_child(body, id);
    doc.append_child(body, generated);
    doc.resolve_layout(800.0, 600.0);
    frame(&mut doc, 0.0);
    doc.set_attribute(id, "class", "b");
    doc.set_attribute(generated, "class", "g on");
    doc.resolve_layout(800.0, 600.0);
    frame(&mut doc, 45_000.0);
    let before = NodeId(doc.tree.nodes[generated.0].children[0]);
    assert!(doc.tree.nodes[before.0].is_pseudo_element);
    assert_eq!(shown(&doc, id, P::Opacity), (0.95, Transition));
    assert_eq!(shown(&doc, before, P::Opacity), (0.95, Transition));
    // The transformed box is the containing block of its child.
    assert_eq!(doc.tree.nodes[child.0].layout.x, 0.0);

    doc.set_animation_clock_ms(Some(T0 + 49_990.0));
    doc.tick_transitions();
    let due = doc.tree.animations.transitions_due_ms.unwrap();
    assert!(due <= T0 + 50_000.0, "due at {}", due - T0);
    doc.set_animation_clock_ms(Some(T0 + 50_000.0));
    doc.tick_transitions();
    doc.tick_animations();
    assert!(doc.animation_tick_drew());
    doc.resolve_layout(800.0, 600.0);
    for node in [id, before] {
        assert_eq!(shown(&doc, node, P::Opacity), (1.0, Own));
        assert!(doc.tree.nodes[node.0].computed_style.transform.is_none);
    }
    assert_eq!(doc.tree.nodes[child.0].layout.x, -50.0);

    doc.set_animation_clock_ms(Some(T0 + 51_000.0));
    doc.tick_transitions();
    doc.tick_animations();
    assert!(!doc.animation_tick_drew());
    assert!(!doc.tree.invalidation.styles_dirty);
}
