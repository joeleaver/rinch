//! `visibility` transitions, and a transition whose property stops matching
//! (issues #759, #693, and through them #413).
//!
//! # What was wrong
//!
//! `TransitionProperty` had no `visibility` variant, so a declared
//! `transition: visibility …` was dropped at extraction and the property
//! flipped discretely on the pass that changed it. An overlay could therefore
//! animate *in* — its hidden state is `visibility: hidden`, which is rendered,
//! so the panel inside it transitions (#751) — and never *out*: the root went
//! `visibility: hidden` in the same pass the panel retargeted, and the slide
//! ran for 300ms behind a box nobody could see. A browser, given the same CSS,
//! keeps the box visible for the length of the transition — css-transitions-1
//! / css-values-4 interpolate `visibility` as a discrete step in which **every
//! progress strictly between 0 and 1 is `visible`** when either end is — so the
//! close animated in Chrome and snapped on desktop.
//!
//! # The three things this file pins
//!
//! 1. `visibility` transitions, with that discrete rule (not a 50% flip, which
//!    is what a plain discrete property does — the fixtures sample at 0.9 and
//!    0.1 of the way, where the two rules disagree).
//! 2. The transitioned value is **inherited**. `visibility` inherits, and a
//!    browser inherits the *animated* value; rinch's descendants take their
//!    style from Stylo, which knows nothing of rinch's transitions, so without
//!    propagation a panel under a root that is still visible would vanish on
//!    the first frame of the close. A descendant that declares its own
//!    `visibility` is not reached — it does not inherit.
//! 3. css-transitions-1 §3 item 3 (#693): a running transition whose property
//!    no longer matches `transition-property` is **cancelled**. That is what
//!    makes the canonical `transition: visibility 0s linear 300ms`-on-the-hidden-
//!    state pattern safe to reopen mid-close: the open state declares no
//!    visibility transition, so the delayed one is cancelled rather than left to
//!    hide the overlay 300ms later.

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::computed_style::VisibilityValue;
use rinch_dom::transition::{AnimatableValue, TransitionProperty};

/// Every size is declared, so no assertion rests on a font metric.
///
/// `.fade` transitions visibility both ways over 300ms linear — so progress is
/// elapsed/300 and a sample at 270ms is progress 0.9.
///
/// `.delayed.shut` is the canonical overlay pattern: the hidden state carries
/// `visibility 0s linear 300ms`, the shown state carries no visibility
/// transition at all.
const CSS: &str = "
    div { font-size: 16px; line-height: 20px; }
    .root  { width: 200px; height: 100px; }
    .fade  { transition: visibility 300ms linear; }
    .shut  { visibility: hidden; }
    .delayed.shut { transition: visibility 0s linear 300ms; }
    .own-hidden { visibility: hidden; }
    .own-visible { visibility: visible; }
    .kid { width: 50px; height: 20px; }
    .kid.tall { height: 30px; }
    .box { width: 10px; height: 10px; }
    .box.anim { transition: width 150ms linear; }
    .box.wide { width: 40px; }
    .box.off { transition: none; }
    .cb { transition: all 150ms linear; }
    #imp.imp-a { visibility: inherit; color: red !important; }
    .imp-b { visibility: hidden !important; }
";

fn vis(doc: &RinchDocument, node: NodeId) -> VisibilityValue {
    doc.tree.get(node.0).unwrap().computed_style.visibility
}

fn running(doc: &RinchDocument, node: NodeId) -> usize {
    doc.tree
        .animations
        .active_transitions
        .get(&node.0)
        .map(|m| m.len())
        .unwrap_or(0)
}

fn start_of(doc: &RinchDocument, node: NodeId, prop: TransitionProperty) -> f64 {
    doc.tree.animations.active_transitions[&node.0][&prop].start_time_ms
}

fn tick(doc: &mut RinchDocument, at_ms: f64) {
    rinch_dom::transition::tick_transitions(&mut doc.tree, at_ms);
}

/// `body > div.root.<class> > [div.kid > div.kid(grandchild)], div.kid.own-hidden`
///
/// Returns `(doc, root, child, grandchild, own_hidden)`.
fn mounted(class: &str) -> (RinchDocument, NodeId, NodeId, NodeId, NodeId) {
    let mut doc = RinchDocument::new();
    doc.set_animation_clock_ms(Some(1_000_000.0)); // pinned: exact samples (#2267)
    doc.load_css(CSS);
    let body = doc.body();
    let root = doc.create_element("div");
    doc.set_attribute(root, "class", class);
    doc.append_child(body, root);
    let child = doc.create_element("div");
    doc.set_attribute(child, "class", "kid");
    doc.append_child(root, child);
    let grandchild = doc.create_element("div");
    doc.set_attribute(grandchild, "class", "kid");
    doc.append_child(child, grandchild);
    let text = doc.create_text("label");
    doc.append_child(grandchild, text);
    let own_hidden = doc.create_element("div");
    doc.set_attribute(own_hidden, "class", "kid own-hidden");
    doc.append_child(root, own_hidden);
    doc.tree.animations.transitions_enabled = true;
    doc.resolve_layout(800.0, 600.0);
    (doc, root, child, grandchild, own_hidden)
}

// ── 1. visibility transitions, with the discrete-with-a-twist rule ──────────

/// Closing: `visible → hidden` over 300ms linear stays visible until the end.
///
/// Sampled at 270ms, progress 0.9 — where a plain discrete property (flip at
/// 50%) would already read `hidden`, so this cannot pass by the generic rule.
#[test]
fn a_visibility_transition_stays_visible_until_it_ends() {
    let (mut doc, root, ..) = mounted("root fade");
    assert_eq!(vis(&doc, root), VisibilityValue::Visible, "precondition");

    doc.set_attribute(root, "class", "root fade shut");
    doc.resolve_layout(801.0, 600.0);

    assert_eq!(
        running(&doc, root),
        1,
        "`transition: visibility` starts a transition (#759)"
    );
    assert_eq!(
        vis(&doc, root),
        VisibilityValue::Visible,
        "at t = 0 the closing box is still visible"
    );

    let start = start_of(&doc, root, TransitionProperty::Visibility);
    tick(&mut doc, start + 270.0);
    assert_eq!(
        vis(&doc, root),
        VisibilityValue::Visible,
        "at progress 0.9 the box is still visible — any progress strictly \
         between 0 and 1 is `visible` when one end is"
    );

    tick(&mut doc, start + 301.0);
    assert_eq!(
        vis(&doc, root),
        VisibilityValue::Hidden,
        "once the transition ends the box takes its after-change value"
    );
    assert_eq!(running(&doc, root), 0, "and the transition is gone");
}

/// Opening: `hidden → visible` is visible as soon as progress leaves 0.
///
/// Sampled at 30ms, progress 0.1 — where a 50% flip would still read `hidden`.
#[test]
fn an_opening_visibility_transition_is_visible_from_the_first_step() {
    let (mut doc, root, ..) = mounted("root fade shut");
    assert_eq!(vis(&doc, root), VisibilityValue::Hidden, "precondition");

    doc.set_attribute(root, "class", "root fade");
    doc.resolve_layout(801.0, 600.0);
    assert_eq!(running(&doc, root), 1, "the opening transition runs");

    let start = start_of(&doc, root, TransitionProperty::Visibility);
    tick(&mut doc, start + 30.0);
    assert_eq!(
        vis(&doc, root),
        VisibilityValue::Visible,
        "at progress 0.1 the opening box is already visible"
    );
}

// ── 2. the animated value is inherited ──────────────────────────────────────

/// The children of a closing box stay visible with it, and vanish with it.
///
/// Without propagation the child takes Stylo's `hidden` on the close pass while
/// its parent reads `visible`: the panel of a closing drawer would disappear on
/// the first frame and leave an empty, visible root sliding nothing.
#[test]
fn descendants_inherit_the_transitioning_visibility() {
    let (mut doc, root, child, grandchild, _) = mounted("root fade");

    doc.set_attribute(root, "class", "root fade shut");
    doc.resolve_layout(801.0, 600.0);

    assert_eq!(
        vis(&doc, child),
        VisibilityValue::Visible,
        "the child inherits the root's still-visible value"
    );
    assert_eq!(
        vis(&doc, grandchild),
        VisibilityValue::Visible,
        "and so does the grandchild, through the child"
    );

    let start = start_of(&doc, root, TransitionProperty::Visibility);
    tick(&mut doc, start + 270.0);
    assert_eq!(vis(&doc, grandchild), VisibilityValue::Visible, "mid-way");

    tick(&mut doc, start + 301.0);
    assert_eq!(
        vis(&doc, child),
        VisibilityValue::Hidden,
        "when the root's transition ends, its children go with it"
    );
    assert_eq!(vis(&doc, grandchild), VisibilityValue::Hidden);
}

/// A descendant that declares its own `visibility` does not inherit, so the
/// root's transition does not reach it.
///
/// The case that matters in practice: a closed `Popover` inside a closing
/// `Drawer` — its dropdown declares `visibility: hidden` and must not flash
/// into view for the drawer's 300ms.
#[test]
fn a_descendant_with_its_own_visibility_is_not_reached() {
    let (mut doc, root, child, _, own_hidden) = mounted("root fade");
    assert_eq!(
        vis(&doc, own_hidden),
        VisibilityValue::Hidden,
        "precondition"
    );

    doc.set_attribute(root, "class", "root fade shut");
    doc.resolve_layout(801.0, 600.0);

    assert_eq!(
        vis(&doc, child),
        VisibilityValue::Visible,
        "positive control: an inheriting sibling IS reached"
    );
    assert_eq!(
        vis(&doc, own_hidden),
        VisibilityValue::Hidden,
        "a box that declares `visibility: hidden` stays hidden"
    );
}

/// A descendant restyled while the root's transition runs still inherits the
/// animated value — the propagation is re-applied after every cascade, not
/// only when the transition starts.
#[test]
fn a_descendant_restyled_mid_transition_keeps_inheriting() {
    let (mut doc, root, child, _, _) = mounted("root fade");

    doc.set_attribute(root, "class", "root fade shut");
    doc.resolve_layout(801.0, 600.0);
    assert_eq!(vis(&doc, child), VisibilityValue::Visible, "precondition");

    doc.set_attribute(child, "class", "kid tall");
    doc.resolve_layout(802.0, 600.0);
    assert_eq!(
        vis(&doc, child),
        VisibilityValue::Visible,
        "the restyled child re-cascades to Stylo's `hidden` and must be \
         brought back to the root's animated value"
    );
}

// ── 3. §3 item 3: a transition whose property stops matching is cancelled ───

/// The canonical overlay pattern: close with a delayed `visibility`, reopen
/// before the delay ends.
///
/// The open state declares no visibility transition, so css-transitions-1 §3
/// item 3 cancels the running one. Without the cancel it stays in the map and,
/// 300ms after the close, hides a box the user has just reopened.
#[test]
fn reopening_during_a_delayed_close_cancels_it() {
    let (mut doc, root, child, ..) = mounted("root delayed");

    doc.set_attribute(root, "class", "root delayed shut");
    doc.resolve_layout(801.0, 600.0);
    assert_eq!(running(&doc, root), 1, "the delayed close is running");
    assert_eq!(
        vis(&doc, root),
        VisibilityValue::Visible,
        "and holds the box visible through its delay"
    );
    let start = start_of(&doc, root, TransitionProperty::Visibility);

    tick(&mut doc, start + 100.0);
    doc.set_attribute(root, "class", "root delayed");
    doc.resolve_layout(802.0, 600.0);
    assert_eq!(
        running(&doc, root),
        0,
        "reopening cancels the close — its property no longer matches any \
         `transition-property` (#693)"
    );

    tick(&mut doc, start + 400.0);
    assert_eq!(
        vis(&doc, root),
        VisibilityValue::Visible,
        "and the reopened box is still visible after the close would have ended"
    );
    assert_eq!(vis(&doc, child), VisibilityValue::Visible);
}

/// #693's own measurement: a width transition whose `transition-property`
/// stops naming `width` part way through (`transition: none`) lands on its
/// target and stays there.
///
/// At HEAD this read 40px on the restyle and jumped back to an interpolated
/// width on the next tick. It used to drop the `transition` declaration
/// instead; that leaves the initial `all 0s`, which still matches `width`, so
/// the transition runs on, as in Chrome (#3416,
/// `crates/rinch/tests/it/transition_zero_list_3416.rs`).
#[test]
fn a_transition_whose_property_stops_matching_is_cancelled() {
    let mut doc = RinchDocument::new();
    doc.set_animation_clock_ms(Some(1_000_000.0)); // pinned: exact samples (#2267)
    doc.load_css(CSS);
    let body = doc.body();
    let boxed = doc.create_element("div");
    doc.set_attribute(boxed, "class", "box anim");
    doc.append_child(body, boxed);
    doc.tree.animations.transitions_enabled = true;
    doc.resolve_layout(800.0, 600.0);

    doc.set_attribute(boxed, "class", "box anim wide");
    doc.resolve_layout(801.0, 600.0);
    assert_eq!(
        running(&doc, boxed),
        1,
        "precondition: the width transition runs"
    );
    let start = start_of(&doc, boxed, TransitionProperty::Width);
    tick(&mut doc, start + 50.0);

    doc.set_attribute(boxed, "class", "box wide off");
    doc.resolve_layout(802.0, 600.0);
    assert_eq!(running(&doc, boxed), 0, "the transition is cancelled");

    tick(&mut doc, start + 75.0);
    let w = match doc.tree.get(boxed.0).unwrap().computed_style.width {
        rinch_dom::computed_style::DimensionValue::Length(px) => px,
        other => panic!("width is not a length: {other:?}"),
    };
    assert_eq!(w, 40.0, "and the box stays at its target, got {w}px");
}

// ── review of #991 ──────────────────────────────────────────────────────────

/// F1: a descendant whose own `transition` covers `visibility` (`transition:
/// all`, as `Checkbox` and `Radio` declare) inherits the held `visible` for the
/// root's whole close, and starts its own hide only when the root flips — as in
/// Chrome. It used to start that hide at t = 0 from Stylo's `hidden`, and
/// vanished half way through the drawer's slide.
#[test]
fn a_transitioning_descendant_hides_after_its_root_not_during() {
    let (mut doc, root, child, grandchild, _) = mounted("root delayed");
    doc.set_attribute(child, "class", "kid cb");
    doc.resolve_layout(801.0, 600.0);

    doc.set_attribute(root, "class", "root delayed shut");
    doc.resolve_layout(802.0, 600.0);
    assert!(
        !doc.tree
            .animations
            .active_transitions
            .get(&child.0)
            .is_some_and(|m| m.contains_key(&TransitionProperty::Visibility)),
        "no visibility transition starts on the child at the close: it \
         inherits the root's held `visible`, so nothing changed for it"
    );
    let start = start_of(&doc, root, TransitionProperty::Visibility);

    tick(&mut doc, start + 200.0);
    assert_eq!(vis(&doc, root), VisibilityValue::Visible, "precondition");
    assert_eq!(
        vis(&doc, child),
        VisibilityValue::Visible,
        "200ms into the root's 300ms close the child is still visible"
    );

    tick(&mut doc, start + 301.0);
    assert_eq!(
        vis(&doc, root),
        VisibilityValue::Hidden,
        "the root has flipped"
    );
    assert_eq!(
        running(&doc, child),
        1,
        "and now the child runs its own 150ms hide, from the flip"
    );
    assert_eq!(
        vis(&doc, child),
        VisibilityValue::Visible,
        "visible through it"
    );
    tick(&mut doc, start + 301.0 + 50.0);
    assert_eq!(
        vis(&doc, grandchild),
        VisibilityValue::Visible,
        "the child's children inherit the child's animated value, not the \
         root's flipped one"
    );
    tick(&mut doc, start + 301.0 + 160.0);
    assert_eq!(vis(&doc, child), VisibilityValue::Hidden, "then hidden");
    assert_eq!(
        vis(&doc, grandchild),
        VisibilityValue::Hidden,
        "and its children"
    );
}

/// `visibility_is_inherited` reads each rule at its own importance. Rule A
/// (`#imp.imp-a`, the more specific) declares `visibility: inherit` *normally*
/// and something else `!important`, so it has an entry at the important level
/// too; rule B declares `visibility: hidden !important`, which wins. Reading
/// A's normal declaration at A's important level answers "inherited" and
/// brings a hidden box into view for the root's close.
#[test]
fn an_important_hidden_beats_a_more_specific_normal_inherit() {
    let (mut doc, root, child, ..) = mounted("root delayed");
    doc.set_attribute(child, "id", "imp");
    doc.set_attribute(child, "class", "kid imp-a imp-b");
    doc.resolve_layout(801.0, 600.0);
    assert_eq!(vis(&doc, child), VisibilityValue::Hidden, "precondition");

    doc.set_attribute(root, "class", "root delayed shut");
    doc.resolve_layout(802.0, 600.0);
    assert_eq!(
        vis(&doc, root),
        VisibilityValue::Visible,
        "precondition: held"
    );
    assert_eq!(
        vis(&doc, child),
        VisibilityValue::Hidden,
        "the `!important` hidden is the child's own value; it is not reached"
    );
}

/// The walk leaves a descendant whose own `visibility` transition is already
/// heading for the value handed down alone: that node's value is its
/// transition's, here a show that waits out its delay. Constructed, so this
/// fixture is the sole witness of it. (One heading elsewhere turns, #3971.)
#[test]
fn the_walk_does_not_overwrite_a_descendants_own_transition() {
    let (mut doc, root, child, ..) = mounted("root delayed");
    doc.set_attribute(child, "style", "transition: visibility 0s linear 300ms");
    doc.set_attribute(root, "class", "root delayed shut");
    doc.resolve_layout(801.0, 600.0);
    let start = start_of(&doc, root, TransitionProperty::Visibility);

    // Give the child a show of its own, still in its delay: `hidden`.
    let mut own =
        doc.tree.animations.active_transitions[&root.0][&TransitionProperty::Visibility].clone();
    own.from = AnimatableValue::Visibility(VisibilityValue::Hidden);
    own.to = AnimatableValue::Visibility(VisibilityValue::Visible);
    own.start_time_ms = start + 100.0;
    own.reversing_adjusted_start_value = own.from.clone();
    doc.tree
        .animations
        .active_transitions
        .entry(child.0)
        .or_default()
        .insert(TransitionProperty::Visibility, own);
    doc.tree.nodes[child.0].computed_style.make_mut().visibility = VisibilityValue::Hidden;

    rinch_dom::transition::propagate_inherited_visibility(&mut doc.tree, root.0, start + 10.0);
    assert_eq!(
        vis(&doc, child),
        VisibilityValue::Hidden,
        "the root's held `visible` does not overwrite the child's own transition"
    );
}

/// A descendant the hand-down changes is pushed paint-dirty: its pixels are its
/// own, and a descendant can paint outside its root's box.
#[test]
fn a_handed_down_change_marks_the_descendant_for_repaint() {
    let (mut doc, root, child, grandchild, _) = mounted("root delayed");
    doc.set_attribute(root, "class", "root delayed shut");
    doc.resolve_layout(801.0, 600.0);
    let start = start_of(&doc, root, TransitionProperty::Visibility);
    doc.tree.damage.paint_dirty_nodes.clear();

    tick(&mut doc, start + 301.0);
    assert_eq!(
        vis(&doc, grandchild),
        VisibilityValue::Hidden,
        "precondition"
    );
    for n in [child, grandchild] {
        assert!(
            doc.tree.damage.paint_dirty_nodes.contains(&n.0),
            "node {} was hidden by the hand-down and must be repainted",
            n.0
        );
    }
}

/// `outer > wrap > mid > a > leaf` under `css`, settled.
fn nested(css: &str) -> (RinchDocument, [NodeId; 5]) {
    let mut doc = RinchDocument::new();
    doc.set_animation_clock_ms(Some(1_000_000.0));
    doc.load_css(css);
    let mut parent = doc.body();
    let ids = ["outer", "wrap", "mid", "a", "leaf"].map(|class| {
        let id = doc.create_element("div");
        doc.set_attribute(id, "class", class);
        doc.append_child(parent, id);
        parent = id;
        id
    });
    doc.resolve_layout(800.0, 600.0);
    doc.resolve_layout(800.0, 600.0);
    (doc, ids)
}

fn set_at(doc: &mut RinchDocument, at_ms: f64, node: NodeId, class: &str) {
    doc.set_animation_clock_ms(Some(1_000_000.0 + at_ms));
    doc.tick_transitions();
    doc.tick_animations();
    doc.set_attribute(node, "class", class);
    doc.resolve_layout(800.0, 600.0);
}

/// Hiding a panel cancels a transition in it, and what that one handed down
/// goes with it (#4018): only the node itself was put right. Below a box that
/// is not rendered, or first is again, the change starts no transition.
#[test]
fn a_cancelled_transition_takes_back_what_it_handed_down() {
    for a in ["", ".a { transition: visibility 100ms linear; }"] {
        let (mut doc, ids) = nested(&format!(
            ".outer.gone {{ display: none; }} .wrap.off {{ visibility: hidden; }}
             .mid {{ transition: visibility 100ms linear; }} {a}"
        ));
        let [outer, wrap, mid, below, leaf] = ids;
        set_at(&mut doc, 0.0, wrap, "wrap off");
        assert_eq!(vis(&doc, leaf), VisibilityValue::Visible, "on its way");
        set_at(&mut doc, 30.0, outer, "outer gone");
        set_at(&mut doc, 40.0, outer, "outer");
        for id in [mid, below, leaf] {
            assert_eq!(vis(&doc, id), VisibilityValue::Hidden, "{a} {id:?}");
        }
        assert!(doc.tree.animations.active_transitions.is_empty(), "{a}");
    }
}

/// Under an animation that has ended and holds `hidden`, a node that gets a
/// `visibility` of its own hands that one to its children (#4018), and the
/// held one again when it loses it.
#[test]
fn an_own_visibility_under_a_filled_animation_reaches_the_children() {
    let (mut doc, [outer, wrap, mid, a, leaf]) = nested(
        "@keyframes tohide { to { visibility: hidden; } }
         .outer.out { animation: tohide 100ms linear forwards; }
         .own { visibility: visible; }",
    );
    set_at(&mut doc, 0.0, outer, "outer out");
    set_at(&mut doc, 200.0, outer, "outer out");
    let all = |doc: &RinchDocument| [wrap, mid, a, leaf].map(|id| vis(doc, id));
    use VisibilityValue::{Hidden, Visible};
    assert_eq!(all(&doc), [Hidden; 4]);
    set_at(&mut doc, 210.0, mid, "mid own");
    assert_eq!(all(&doc), [Hidden, Visible, Visible, Visible]);
    set_at(&mut doc, 220.0, mid, "mid");
    assert_eq!(all(&doc), [Hidden; 4]);
}
