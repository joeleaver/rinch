//! A `::before` keeps its box, its animation clock and its style across every
//! pass that drops the document's cached styles (#3433).
//!
//! #1023 keeps a generated box across a cascade of its originator, and finds it
//! there again. It used to find it by the box's cached pseudo style, which a
//! full restyle clears on every node: a colour-scheme change, a device pixel
//! ratio change, a media query flipped by a resize, a stylesheet or
//! `prefers-reduced-motion` change, and a subtree invalidation (a viewport-unit
//! user's). Only the theme restyle and the root-font-size restyle skipped
//! generated boxes. Everywhere else the box was taken for a list marker,
//! freed and minted again: a new node, its `@keyframes` clock back at the
//! restyle, a transition with no before-change style. Chrome keeps the box
//! and the animation's `currentTime` through all of them (#1023).
//!
//! Each case changes the `::before`'s width under the new device or sheet, so
//! the test also shows that the kept box took its new style, and backdates the
//! clock by 400ms so "kept" and "restarted" are far apart.

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::perf::Counter;

const VW: f32 = 400.0;
const VH: f32 = 200.0;

const CSS: &str = "\
    @keyframes k { from { background-color: rgb(255, 0, 0); } to { background-color: rgb(0, 0, 255); } } \
    .w { font-size: 16px; line-height: 20px; } \
    .w::before { content: \"x\"; display: inline-block; width: 13px; \
                 animation: k 10s linear infinite; } \
    .p.vw { padding-left: 1vw; } \
    @media (prefers-color-scheme: dark) { .w::before { width: 21px; } } \
    @media (min-resolution: 2dppx) { .w::before { width: 23px; } } \
    @media (min-width: 500px) { .w::before { width: 25px; } } \
    @media (prefers-reduced-motion: reduce) { .w::before { width: 29px; } }";

/// `body > div.p > div.w`, laid out once.
fn doc_with(p_class: &str) -> (RinchDocument, NodeId) {
    let mut doc = RinchDocument::new();
    doc.set_animation_clock_ms(Some(1_000_000.0)); // pinned: exact samples (#2267)
    doc.load_css(CSS);
    let body = doc.body();
    let p = doc.create_element("div");
    doc.set_attribute(p, "class", p_class);
    doc.append_child(body, p);
    let w = doc.create_element("div");
    doc.set_attribute(w, "class", "w");
    let mid = doc.create_text("mid");
    doc.append_child(w, mid);
    doc.append_child(p, w);
    doc.resolve_layout(VW, VH);
    (doc, w)
}

/// The element's `::before` box.
fn before(doc: &RinchDocument, owner: NodeId) -> u64 {
    let first = *doc.tree.get(owner.0).unwrap().children.first().unwrap();
    assert!(
        doc.tree.get(first).unwrap().is_generated_box(),
        "the element generates a ::before"
    );
    first
}

fn start_time(doc: &RinchDocument, node: u64) -> f64 {
    doc.tree
        .animations
        .active_animations
        .get(&node)
        .expect("the ::before runs an animation")[0]
        .start_time_ms
}

fn width(doc: &RinchDocument, node: u64) -> f32 {
    doc.tree.get(node).unwrap().layout.width
}

/// Lay the document out once, backdate the `::before`'s clock, run `change`,
/// lay out again at `vw`, and check the box, its clock and its new `width`.
/// `counter` is the change's positive control: the pass it must have run.
/// Returns the document, its counters still holding the change's frame, for
/// a case's own controls.
fn assert_kept_across(
    p_class: &str,
    vw: f32,
    counter: Counter,
    want_width: f32,
    change: impl FnOnce(&mut RinchDocument),
) -> RinchDocument {
    let (mut doc, w) = doc_with(p_class);
    let b = before(&doc, w);
    assert_eq!(width(&doc, b), 13.0, "the ::before's base width");
    let started = {
        let anim = &mut doc
            .tree
            .animations
            .active_animations
            .get_mut(&b)
            .expect("the ::before runs an animation")[0];
        anim.start_time_ms -= 400.0;
        anim.start_time_ms
    };

    doc.tree.perf.reset();
    change(&mut doc);
    doc.resolve_layout(vw, VH);

    assert!(
        doc.tree.perf.get(counter) >= 1,
        "positive control: the change ran {counter:?}"
    );
    assert_eq!(before(&doc, w), b, "the ::before is the same node");
    assert_eq!(
        start_time(&doc, b),
        started,
        "its animation keeps its clock"
    );
    assert_eq!(
        doc.tree.animations.active_animations.len(),
        1,
        "no stray animation"
    );
    assert_eq!(
        width(&doc, b),
        want_width,
        "the kept box took its style under the change"
    );
    assert_eq!(
        doc.tree.get(w.0).unwrap().children.len(),
        2,
        "one ::before and the text: no second box"
    );
    doc
}

#[test]
fn a_colour_scheme_change_keeps_the_before_and_its_clock() {
    let doc = assert_kept_across("p", VW, Counter::FullRestyleTheme, 21.0, |doc| {
        doc.set_prefers_dark_color_scheme(true);
    });
    // The scheme change alone leaves the whole-document IFC pass alone, so
    // the next case's control below tells the theme restyle apart from it.
    assert_eq!(
        doc.tree.perf.get(Counter::IfcFullTheme),
        0,
        "a scheme change alone runs no theme IFC pass"
    );
}

/// A following theme: the scheme flips and the theme sheet is re-cascaded in
/// the same frame, the shape #3430 counts once.
#[test]
fn a_colour_scheme_change_with_a_theme_restyle_keeps_the_before() {
    let doc = assert_kept_across("p", VW, Counter::FullRestyleTheme, 21.0, |doc| {
        doc.set_prefers_dark_color_scheme(true);
        doc.recompute_all_styles_full();
    });
    // `FullRestyleTheme` cannot show that the theme restyle ran: the scheme
    // change already counts it, and #3430 counts the pair once (#3480). Only
    // `recompute_all_styles_full` asks for the whole-document IFC pass with
    // the theme reason, so this is its own positive control. It shows the
    // call ran, not that its own re-cascade did anything here: the scheme
    // change already owes a full walk, which the next layout runs either way.
    assert_eq!(
        doc.tree.perf.get(Counter::FullRestyleTheme),
        1,
        "the scheme change and the theme restyle count one full restyle"
    );
    assert_eq!(
        doc.tree.perf.get(Counter::IfcFullTheme),
        1,
        "positive control: recompute_all_styles_full ran (it asked for the theme IFC pass)"
    );
}

#[test]
fn a_device_pixel_ratio_change_keeps_the_before_and_its_clock() {
    assert_kept_across("p", VW, Counter::FullRestyleDpr, 23.0, |doc| {
        doc.set_device_pixel_ratio(2.0);
    });
}

#[test]
fn a_media_query_flipped_by_a_resize_keeps_the_before() {
    assert_kept_across("p", 600.0, Counter::FullRestyleViewport, 25.0, |_| {});
}

#[test]
fn a_reduced_motion_change_keeps_the_before_and_its_clock() {
    assert_kept_across("p", VW, Counter::FullRestyleStylesheet, 29.0, |doc| {
        doc.set_prefers_reduced_motion(true);
    });
}

/// A resize with no media flip restyles only the viewport-unit users, with
/// their subtrees (`invalidate_subtree_styles`), which drops the cached style
/// of every node below — the `::before` included.
#[test]
fn a_viewport_unit_restyle_of_an_ancestor_keeps_the_before() {
    assert_kept_across("p vw", 450.0, Counter::ViewportUnitRestyles, 13.0, |_| {});
}

/// A sheet that restyles the whole document drops every cached style.
#[test]
fn a_whole_document_stylesheet_restyle_keeps_the_before() {
    assert_kept_across("p", VW, Counter::FullRestyleStylesheet, 31.0, |doc| {
        doc.load_css("html .w::before { width: 31px; } :root { --any: 1; }");
    });
}
