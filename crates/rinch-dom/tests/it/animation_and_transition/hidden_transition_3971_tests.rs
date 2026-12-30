//! A transition that an animation of the property hides runs on without a
//! frame of its own, and shows at its place the moment nothing hides it; and
//! `visibility` in `@keyframes` (#3971). The values are Chrome 159's.
//!
//! What shows after each change of source is in
//! `important_over_animation_3958_tests.rs`; the event loop's sleep and
//! wake-up in rinch's `transition_pacing_tests.rs`.

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::computed_style::{DimensionValue, VisibilityValue};
use rinch_dom::transition::TransitionProperty as P;

const T0: f64 = 1_000_000.0;

fn page(css: &str) -> (RinchDocument, NodeId, NodeId) {
    let mut doc = RinchDocument::new();
    doc.set_animation_clock_ms(Some(T0));
    doc.load_css(css);
    let id = doc.create_element("div");
    let child = doc.create_element("i");
    let text = doc.create_text("text");
    doc.append_child(child, text);
    doc.append_child(id, child);
    let body = doc.body();
    doc.append_child(body, id);
    doc.resolve_layout(800.0, 600.0);
    (doc, id, child)
}

/// A tick at `at_ms`, without the layout after it.
fn tick(doc: &mut RinchDocument, at_ms: f64) {
    doc.set_animation_clock_ms(Some(T0 + at_ms));
    doc.tick_transitions();
    doc.tick_animations();
}

fn frame(doc: &mut RinchDocument, at_ms: f64) {
    tick(doc, at_ms);
    doc.resolve_layout(800.0, 600.0);
}

fn set(doc: &mut RinchDocument, id: NodeId, style: &str) {
    doc.set_attribute(id, "style", style);
    doc.resolve_layout(800.0, 600.0);
}

/// Every second of a 100 s transition under an animation that holds the
/// property still draws, cascades and lays out nothing, and the next tick
/// wanted is the transition's end.
#[test]
fn a_hidden_transition_draws_no_frame() {
    for (name, from, to) in [
        ("opacity", "0.1", "0.9"),
        ("width", "10px", "90px"),
        ("margin-left", "10px", "90px"),
        ("color", "rgb(10,10,10)", "rgb(90,90,90)"),
        ("font-size", "10px", "90px"),
        ("transform", "translateX(10px)", "translateX(90px)"),
        ("visibility", "visible", "hidden"),
    ] {
        for (animation, important) in [
            ("k 1s linear paused", ""),
            ("k 1s linear forwards", ""),
            ("k 1s linear paused", " !important"),
        ] {
            let what = format!("{name}{important} under {animation}");
            let (mut doc, id, _) =
                page(&format!("@keyframes k {{ from, to {{ {name}: {from} }} }}"));
            // Without a transition to this first value.
            set(&mut doc, id, &format!("{name}: {from}"));
            set(
                &mut doc,
                id,
                &format!("{name}: {from}; transition: {name} 100s linear"),
            );
            frame(&mut doc, 0.0);
            set(
                &mut doc,
                id,
                &format!(
                    "{name}: {to}{important}; transition: {name} 100s linear; animation: {animation}"
                ),
            );
            // The animation starts, and one that fills has its end.
            frame(&mut doc, 0.0);
            frame(&mut doc, 2_000.0);
            frame(&mut doc, 2_000.0);
            let running = |doc: &RinchDocument| {
                let all = &doc.tree.animations.active_transitions;
                all.get(&id.0).map_or(0, |m| m.len())
            };
            assert_eq!(running(&doc), 1, "{what}: it runs");
            doc.clear_dirty_nodes(); // As the app does after its layout.
            for second in 3..=100 {
                tick(&mut doc, f64::from(second) * 1000.0);
                let owed = &doc.tree.invalidation;
                let frame = [
                    ("drew", doc.animation_tick_drew()),
                    ("cascade", owed.styles_dirty),
                    ("layout", owed.layout_dirty),
                    ("dirty node", !owed.dirty_nodes.is_empty()),
                ];
                let quiet = frame.iter().all(|(_, owed)| !owed);
                assert!(quiet, "{what}: {frame:?} at {second}s");
                let due = doc.animation_next_tick_due_ms();
                let end = (second < 100).then_some(T0 + 100_000.0);
                assert_eq!(due, end, "{what}: due after {second}s");
            }
            assert_eq!(running(&doc), 0, "{what}: its end is recorded");
        }
    }
}

/// A visible transition beside a hidden one costs its own frames only.
#[test]
fn a_hidden_transition_adds_nothing_to_the_frames_of_another() {
    let (mut doc, id, _) = page("@keyframes k { from, to { font-size: 10px } }");
    let transition = "transition: all 100s linear";
    // Without a transition to these first values.
    set(&mut doc, id, "font-size: 10px; opacity: 0");
    set(
        &mut doc,
        id,
        &format!("font-size: 10px; opacity: 0; {transition}"),
    );
    frame(&mut doc, 0.0);
    set(
        &mut doc,
        id,
        &format!("font-size: 90px; opacity: 1; {transition}; animation: k 1s paused"),
    );
    frame(&mut doc, 0.0);
    for second in [10.0, 20.0, 30.0] {
        tick(&mut doc, second * 1000.0);
        assert!(doc.animation_tick_drew());
        assert!(
            !doc.tree.invalidation.styles_dirty,
            "a cascade at {second}s"
        );
        assert!(!doc.tree.invalidation.layout_dirty, "a layout at {second}s");
        doc.resolve_layout(800.0, 600.0);
    }
}

/// Uncovered by a cascade, it shows where it is, turned to the own value
/// given since, and wants a tick at once rather than at its far-off end.
#[test]
fn an_uncovered_transition_shows_at_its_place_and_wakes_the_loop() {
    let width = |doc: &RinchDocument, id: NodeId| match doc.tree.nodes[id.0].computed_style.width {
        DimensionValue::Length(px) => (px * 100.0).round() / 100.0,
        other => panic!("{other:?}"),
    };
    for (own, timing, at_once, a_second_on) in [
        ("90px", "width 100s linear", 50.0, 50.8),
        // The own value changed under the animation: from 50px to it.
        ("10px", "width 100s linear", 50.0, 49.2),
        // A negative delay starts part of the way along. Of the 100 s way
        // back, 50 s are left (it turns at half way), the delay halves too.
        ("10px", "width 100s linear -20s", 42.0, 41.2),
    ] {
        let (mut doc, id, _) = page("@keyframes k { from, to { width: 5px } }");
        set(&mut doc, id, "width: 10px; transition: width 100s linear");
        frame(&mut doc, 0.0);
        let hidden = "transition: width 100s linear; animation: k 1s paused";
        set(&mut doc, id, &format!("width: 90px; {hidden}"));
        frame(&mut doc, 0.0);
        set(&mut doc, id, &format!("width: {own}; {hidden}"));
        frame(&mut doc, 50_000.0);
        assert_eq!(width(&doc, id), 5.0);
        set(&mut doc, id, &format!("width: {own}; transition: {timing}"));
        let what = format!("{own}, {timing}");
        assert_eq!(width(&doc, id), at_once, "{what}");
        assert_eq!(
            doc.tree.nodes[id.0].layout.width, at_once,
            "{what}: laid out"
        );
        let due = doc.animation_next_tick_due_ms().unwrap();
        assert!(due <= T0 + 50_000.0, "{what}: due at {}", due - T0);
        frame(&mut doc, 51_000.0);
        assert_eq!(width(&doc, id), a_second_on, "{what}, a second on");
    }
}

use VisibilityValue::{Collapse, Hidden, Visible};

const KEYFRAMES: &str = "
    @keyframes hv { from { visibility: hidden } to { visibility: visible } }
    @keyframes vh { from { visibility: visible } to { visibility: hidden } }
    @keyframes hc { from { visibility: hidden } to { visibility: collapse } }
    @keyframes to-h { to { visibility: hidden } }
    @keyframes to-v { to { visibility: visible } }
    .own { visibility: visible }
    .slow { transition: visibility 10s linear }
";

fn vis(doc: &RinchDocument, id: NodeId) -> VisibilityValue {
    let v = doc.tree.nodes[id.0].computed_style.visibility;
    let told = doc.property_value(id.0, P::Visibility).unwrap().current;
    assert_eq!(format!("{told:?}"), format!("Visibility({v:?})"));
    v
}

/// At 0, 0.1, 49.9, 50.1, 99.9 and 100 s of 100: the element and a child that
/// inherits it, in a document ticked there and in one cascaded there.
#[test]
fn a_keyframed_visibility_steps_as_chrome_s() {
    #[rustfmt::skip]
    let rows: &[(&str, [VisibilityValue; 6])] = &[
        ("animation: hv A linear B", [Hidden, Visible, Visible, Visible, Visible, Visible]),
        ("animation: vh A linear B", [Visible, Visible, Visible, Visible, Visible, Hidden]),
        ("animation: hc A linear B", [Hidden, Hidden, Hidden, Collapse, Collapse, Collapse]),
        ("animation: to-h A linear B", [Visible, Visible, Visible, Visible, Visible, Hidden]),
        ("visibility: hidden; animation: to-v A linear B", [Hidden, Visible, Visible, Visible, Visible, Visible]),
        ("animation: vh A steps(1, start) B", [Hidden; 6]),
        ("visibility: hidden !important; animation: hv A linear B", [Hidden; 6]),
    ];
    for (style, expected) in rows {
        let ticked = style.replace('A', "100s").replace('B', "both");
        let (mut doc, id, child) = page(KEYFRAMES);
        set(&mut doc, id, &ticked);
        for (at, want) in [0.0, 0.1, 49.9, 50.1, 99.9, 100.0]
            .into_iter()
            .zip(expected)
        {
            frame(&mut doc, at * 1000.0);
            assert_eq!(
                (vis(&doc, id), vis(&doc, child)),
                (*want, *want),
                "{ticked} at {at}s"
            );

            let (mut cascaded, id, child) = page(KEYFRAMES);
            let style = style
                .replace('A', "100s")
                .replace('B', &format!("-{at}s both paused"));
            set(&mut cascaded, id, &style);
            assert_eq!(
                (vis(&cascaded, id), vis(&cascaded, child)),
                (*want, *want),
                "{style}"
            );
            // A child restyled alone inherits it still.
            cascaded.set_attribute(child, "style", "color: red");
            cascaded.resolve_layout(800.0, 600.0);
            assert_eq!(vis(&cascaded, child), *want, "{style}, the child restyled");
            // The animation taken away.
            set(&mut cascaded, id, "");
            assert_eq!(
                (vis(&cascaded, id), vis(&cascaded, child)),
                (Visible, Visible)
            );
        }
    }
}

/// What a descendant makes of it: its own declaration, transition or
/// animation, and an end that holds nothing.
#[test]
fn descendants_of_a_keyframed_visibility() {
    let (mut doc, id, child) = page(KEYFRAMES);
    let grandchild = doc.create_element("b");
    doc.append_child(child, grandchild);
    let all = |doc: &RinchDocument| [id, child, grandchild].map(|n| vis(doc, n));
    let transitions = |doc: &RinchDocument| doc.tree.animations.active_transitions.len();

    doc.set_attribute(child, "class", "own");
    set(&mut doc, id, "animation: vh 1s linear both");
    frame(&mut doc, 0.0);
    frame(&mut doc, 2_000.0);
    assert_eq!(all(&doc), [Hidden, Visible, Visible], "its own value");

    // A sample starts no transition below; the end of the animation does.
    set(&mut doc, id, "");
    doc.set_attribute(child, "class", "slow");
    doc.resolve_layout(800.0, 600.0);
    set(&mut doc, id, "animation: hc 1s linear");
    frame(&mut doc, 2_000.0);
    assert_eq!((all(&doc), transitions(&doc)), ([Hidden; 3], 0));
    frame(&mut doc, 2_900.0);
    assert_eq!((all(&doc), transitions(&doc)), ([Collapse; 3], 0));
    frame(&mut doc, 3_100.0);
    assert_eq!((vis(&doc, id), transitions(&doc)), (Visible, 1));
    frame(&mut doc, 4_000.0);
    assert_eq!(all(&doc), [Visible; 3], "on its way");
    frame(&mut doc, 20_000.0);
    assert_eq!((all(&doc), transitions(&doc)), ([Visible; 3], 0));

    // An animation whose `from` is what it inherits, the animated value.
    doc.set_attribute(child, "class", "");
    doc.set_attribute(child, "style", "animation: to-v 100s linear paused");
    set(&mut doc, id, "animation: vh 100s linear -100s both paused");
    assert_eq!(all(&doc), [Hidden; 3]);
    set(&mut doc, id, "animation: vh 100s linear -1s both paused");
    assert_eq!(all(&doc), [Visible; 3]);
    set(&mut doc, id, "animation: vh 100s linear -100s both paused");
    doc.set_attribute(child, "style", "animation: to-v 100s linear -1s paused");
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(all(&doc), [Hidden, Visible, Visible]);
}

/// A child's own transition of what it inherits, 1 s to `visible` or to
/// `rgb(100, 0, 0)`, under a panel whose animation is over before it, holding
/// another value: it goes on, and leaves the child at the panel's.
#[test]
fn a_transition_ends_at_what_an_animation_above_it_holds() {
    #[rustfmt::skip]
    let rows = [
        (P::Visibility, "visibility: hidden", "visibility: visible", "visibility: hidden", ["Hidden", "Visible", "Hidden"]),
        (P::Color, "color: rgb(0, 0, 0)", "color: rgb(100, 0, 0)", "color: rgb(200, 0, 0)", ["200", "50", "200"]),
    ];
    for (property, from, to, out, [held, half_way, end]) in rows {
        let (mut doc, id, child) = page(&format!(
            "@keyframes out {{ to {{ {out} }} }}
             i {{ transition: all 1s linear }}",
        ));
        let shown = |doc: &RinchDocument, id: NodeId| {
            let style = &doc.tree.nodes[id.0].computed_style;
            match property {
                P::Visibility => format!("{:?}", style.visibility),
                _ => style.color.unwrap().to_rgba8().r.to_string(),
            }
        };
        set(&mut doc, id, from);
        frame(&mut doc, 2_000.0);
        set(&mut doc, id, to);
        frame(&mut doc, 2_200.0);
        set(
            &mut doc,
            id,
            &format!("{to}; animation: out 100ms linear forwards"),
        );
        for at in [2_250.0, 2_300.0, 2_500.0] {
            frame(&mut doc, at);
        }
        let both = |doc: &RinchDocument| [shown(doc, id), shown(doc, child)];
        assert_eq!(both(&doc), [held, half_way], "{property:?}, on its way");
        for at in [3_000.0, 5_000.0] {
            frame(&mut doc, at);
            assert_eq!(both(&doc), [held, end], "{property:?} at {at}");
            assert!(doc.tree.animations.active_transitions.is_empty());
        }
    }
}
