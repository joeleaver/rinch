//! Tests of the painted border box and the maps into and out of it.

use crate::RinchDocument;
use peniko::kurbo::Affine;
use rinch_core::dom::{DomContent, DomTree};

// The correctness criterion for every test here: `painted_border_box`
// returns the box the node is *painted* in. So the expected rects are
// hand-computed from the CSS — from the padding, the transform, the
// hoisting rule — never from another geometry helper, or the test would
// just re-derive whatever bug is in one.
//
// Each test also asserts the *wrong* answer explicitly: the box the
// unhardened walk produced. A positive assertion alone survives most of
// these regressions, because the two boxes overlap.
use super::super::test_support::{child_of, untransformed_origin};

/// A plain translated ancestor: the painted box is the layout box shifted
/// by the ancestor's translate. This is the case `Drag::percent()` gets
/// wrong on a slider inside a centred modal (#203).
#[test]
fn an_ancestor_translate_moves_the_painted_box() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let panel = child_of(
        &mut doc,
        body,
        "position: relative; width: 400px; height: 300px; \
         transform: translate(-50px, -30px)",
    );
    let track = child_of(
        &mut doc,
        rinch_core::dom::NodeId(panel),
        "position: absolute; left: 100px; top: 60px; width: 200px; height: 20px",
    );
    doc.resolve_layout(800.0, 600.0);

    // Layout box (100,60)-(300,80); translate(-50,-30) paints it at
    // (50,30)-(250,50).
    let r = super::painted_border_box(&doc.tree, track, 1.0);
    assert_eq!((r.x0, r.y0, r.x1, r.y1), (50.0, 30.0, 250.0, 50.0));
    assert_eq!(
        untransformed_origin(&doc, track),
        (100.0, 60.0),
        "the untransformed sum is the box this must NOT report"
    );
}

/// A `scale()` ancestor changes the painted *size*, not just the origin —
/// which is why an AABB helper cannot just offset the layout box.
#[test]
fn an_ancestor_scale_resizes_the_painted_box() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    // transform-origin at the top-left keeps the arithmetic hand-checkable.
    let zoom = child_of(
        &mut doc,
        body,
        "position: relative; width: 400px; height: 300px; \
         transform: scale(2); transform-origin: 0 0",
    );
    let track = child_of(
        &mut doc,
        rinch_core::dom::NodeId(zoom),
        "position: absolute; left: 40px; top: 25px; width: 100px; height: 10px",
    );
    doc.resolve_layout(800.0, 600.0);

    // Layout box (40,25)-(140,35), doubled about (0,0): (80,50)-(280,70).
    let r = super::painted_border_box(&doc.tree, track, 1.0);
    assert_eq!((r.x0, r.y0, r.x1, r.y1), (80.0, 50.0, 280.0, 70.0));
    assert_eq!(
        (r.width(), r.height()),
        (200.0, 20.0),
        "a scaled box is painted at twice its layout size"
    );
}

/// Gap 1. A `display: contents` node generates no box, so `paint_node`'s
/// zero-size branch passes the parent transform straight to the children —
/// a transform declared on it is never applied. The forward walk used to
/// compose it anyway and moved the child somewhere paint does not draw it.
#[test]
fn a_display_contents_ancestor_contributes_no_transform() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let container = child_of(
        &mut doc,
        body,
        "position: relative; width: 400px; height: 300px; padding: 30px 20px",
    );
    let ghost = child_of(
        &mut doc,
        rinch_core::dom::NodeId(container),
        "display: contents; transform: translate(50px, 20px)",
    );
    let child = child_of(
        &mut doc,
        rinch_core::dom::NodeId(ghost),
        "width: 80px; height: 40px",
    );
    doc.resolve_layout(800.0, 600.0);

    // The transform is really declared — otherwise this test proves nothing.
    assert!(
        !doc.tree
            .get(ghost)
            .unwrap()
            .computed_style
            .transform
            .is_identity,
        "the display:contents node must actually carry a transform"
    );

    // The child is flattened into the container's content box: (20,30),
    // and nothing translates it.
    let (_, _, t) = super::compute_absolute_position_and_transform(&doc.tree, child, 1.0);
    assert_eq!(t, Affine::IDENTITY, "no transform reaches the child");
    let r = super::painted_border_box(&doc.tree, child, 1.0);
    assert_eq!((r.x0, r.y0, r.x1, r.y1), (20.0, 30.0, 100.0, 70.0));
    assert_ne!(
        (r.x0, r.y0),
        (70.0, 50.0),
        "the display:contents translate must not displace the child"
    );
}

/// Gap 2. A `position: fixed` box under a transformed ancestor is
/// contained by it (#1372), so this walk composes every transform down to
/// it — the ancestor's and the body's — as paint does. Hit testing agrees
/// (`body_transform_applies_to_a_hoisted_fixed_descendant`). Chrome 151,
/// `body { margin: 0; transform: translate(40px, 30px) }`: the box is
/// `290,190,100,40`. (Before #1372 a fixed box dropped every ancestor
/// transform but the body's, and this walk had to seed the body's: it
/// started from the identity, and disagreed with paint.)
#[test]
fn a_hoisted_fixed_box_paints_under_the_body_transform() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    doc.set_attribute(body, "style", "transform: translate(40px, 30px)");
    let outer = child_of(
        &mut doc,
        body,
        "position: relative; width: 400px; height: 300px; \
         transform: translate(200px, 100px)",
    );
    let fixed = child_of(
        &mut doc,
        rinch_core::dom::NodeId(outer),
        "position: fixed; left: 50px; top: 60px; width: 100px; height: 40px; z-index: 5",
    );
    doc.resolve_layout(800.0, 600.0);

    let r = super::painted_border_box(&doc.tree, fixed, 1.0);
    assert_eq!((r.x0, r.y0, r.x1, r.y1), (290.0, 190.0, 390.0, 230.0));
}

/// Gap 3. An inline-block an IFC positions stores `layout.x`/`layout.y`
/// relative to the IFC root's *content* box, while the parent chain sums
/// border-box origins. Paint bridges the two by handing
/// `paint_inline_layout` the content-box origin, so a walk that omits
/// `ifc_content_box_offset` reports the box one padding+border up-left of
/// where it is drawn.
#[test]
fn an_inline_block_is_placed_against_its_ifc_content_box() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let container = doc.create_element("div");
    doc.set_attribute(
        container,
        "style",
        "width: 400px; padding: 20px; border: 4px solid black; font-size: 16px",
    );
    doc.append_child(body, container);
    let before = doc.create_text("Click the ");
    doc.append_child(container, before);
    let button = doc.create_element("button"); // inline-block by default
    doc.set_attribute(button, "style", "width: 60px; height: 24px");
    doc.append_child(container, button);
    let label = doc.create_text("OK");
    doc.append_child(button, label);
    doc.resolve_layout(800.0, 600.0);

    assert!(
        doc.tree.get(container.0).unwrap().text_layout.is_some(),
        "the container must be the IFC root"
    );
    // The button's own layout.x/y are Parley's, relative to the content
    // box; the chain sum lands on the border-box origin. The painted origin
    // is that sum plus padding (20) + border (4) on each axis.
    let (sum_x, sum_y) = untransformed_origin(&doc, button.0);
    let r = super::painted_border_box(&doc.tree, button.0, 1.0);
    assert_eq!(
        (r.x0 as f32, r.y0 as f32),
        (sum_x + 24.0, sum_y + 24.0),
        "the inline-block paints inside the IFC root's padding and border"
    );
    assert_ne!(
        (r.x0 as f32, r.y0 as f32),
        (sum_x, sum_y),
        "the plain border-box sum is one padding+border off"
    );
}

/// Gaps 2 and 3 meeting. A hoisted `position: fixed` box is painted by
/// `paint_node` from the body's sequence at a zero offset, never by
/// `paint_inline_layout`, so no IFC content-box offset may reach it even
/// when it is written inline in a padded text flow. `hit_test_node` spends
/// an explicit branch on this; the walk here does not need one, because
/// Stylo blockifies an out-of-flow box and `ifc_content_box_offset` then
/// answers `(0, 0)` on its own — which the assertion below states, so that
/// a Stylo change removing that blockification fails here instead of
/// silently displacing every fixed overlay written inside a paragraph.
#[test]
fn a_fixed_inline_block_keeps_its_viewport_origin() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let container = doc.create_element("div");
    doc.set_attribute(
        container,
        "style",
        "width: 400px; padding: 20px; border: 4px solid black; font-size: 16px",
    );
    doc.append_child(body, container);
    let before = doc.create_text("Overlay: ");
    doc.append_child(container, before);
    // Two `<button>`s, inline-block by tag, in the same IFC. The in-flow one
    // is the control: it must take the 24px offset, or the fixed one taking
    // none proves nothing about the exemption.
    let inflow = doc.create_element("button");
    doc.set_attribute(inflow, "style", "width: 60px; height: 24px");
    doc.append_child(container, inflow);
    let overlay = doc.create_element("button");
    doc.set_attribute(
        overlay,
        "style",
        "position: fixed; left: 30px; top: 40px; width: 60px; height: 24px",
    );
    doc.append_child(container, overlay);
    doc.resolve_layout(800.0, 600.0);

    let control = doc.tree.get(inflow.0).unwrap();
    assert_eq!(
        super::ifc_content_box_offset(&doc.tree, control),
        (24.0, 24.0),
        "the control really is an inline-block this IFC displaces"
    );
    let (cx, _) = untransformed_origin(&doc, inflow.0);
    assert_eq!(
        super::painted_border_box(&doc.tree, inflow.0, 1.0).x0 as f32,
        cx + 24.0,
        "the in-flow inline-block paints inside the padding and border"
    );

    // Why the fixed one takes none: `<button>` is inline-block by tag, but
    // out-of-flow blockifies it, so `ifc_content_box_offset` already
    // answers zero and the walk needs no branch of its own.
    let n = doc.tree.get(overlay.0).unwrap();
    assert_eq!(
        super::ifc_content_box_offset(&doc.tree, n),
        (0.0, 0.0),
        "an out-of-flow box takes no IFC content-box offset"
    );

    let r = super::painted_border_box(&doc.tree, overlay.0, 1.0);
    assert_eq!((r.x0, r.y0, r.x1, r.y1), (30.0, 40.0, 90.0, 64.0));
    assert_ne!(
        (r.x0, r.y0),
        (54.0, 64.0),
        "the IFC root's padding+border must not displace a hoisted fixed box"
    );
}

/// The inverse direction, and why it is a separate helper. Under `scale(2)`
/// a point 120 painted pixels right of the box's painted left edge is 60
/// pixels into the box; subtracting the painted AABB's origin would answer
/// 120 and pick the wrong character, the wrong scrollbar position, the wrong
/// pixel of a render surface.
#[test]
fn a_point_maps_into_a_scaled_box_divided_not_merely_offset() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let zoom = child_of(
        &mut doc,
        body,
        "position: relative; width: 400px; height: 300px; \
         transform: scale(2); transform-origin: 0 0",
    );
    let field = child_of(
        &mut doc,
        rinch_core::dom::NodeId(zoom),
        "position: absolute; left: 30px; top: 20px; width: 200px; height: 40px",
    );
    doc.resolve_layout(800.0, 600.0);

    // Layout origin (30,20) → painted (60,40).
    let r = super::painted_border_box(&doc.tree, field, 1.0);
    assert_eq!((r.x0, r.y0), (60.0, 40.0));

    let local = super::point_in_painted_box(&doc.tree, field, 1.0, 180.0, 100.0)
        .expect("an invertible transform");
    assert_eq!(local, (60.0, 30.0), "(180-60)/2 and (100-40)/2");
    assert_ne!(
        local,
        (120.0, 60.0),
        "subtracting the painted origin without dividing is the wrong answer"
    );

    // And back out again.
    assert_eq!(
        super::point_from_painted_box(&doc.tree, field, 1.0, 60.0, 30.0),
        (180.0, 100.0),
        "the forward map is the inverse of the backward one"
    );
}

/// A `scale(0)` subtree paints to zero area, so no screen point corresponds
/// to anything inside it — the same exit `hit_test`'s `local_point` takes.
#[test]
fn a_degenerate_transform_has_no_local_point() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let collapsed = child_of(
        &mut doc,
        body,
        "position: relative; width: 200px; height: 100px; transform: scale(0)",
    );
    let inner = child_of(
        &mut doc,
        rinch_core::dom::NodeId(collapsed),
        "width: 50px; height: 20px",
    );
    doc.resolve_layout(800.0, 600.0);

    assert_eq!(
        super::point_in_painted_box(&doc.tree, inner, 1.0, 10.0, 10.0),
        None
    );
}

/// A `position: fixed` box maps points against its viewport box, not against
/// one displaced by a scrolled ancestor — the exception seven of the walks
/// this PR converted never had.
#[test]
fn a_fixed_box_maps_points_against_its_viewport_origin() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let page = child_of(
        &mut doc,
        body,
        "position: absolute; left: 0; top: 0; width: 400px; height: 300px; overflow: auto",
    );
    child_of(
        &mut doc,
        rinch_core::dom::NodeId(page),
        "width: 100%; height: 2000px",
    );
    let overlay = child_of(
        &mut doc,
        rinch_core::dom::NodeId(page),
        "position: fixed; left: 40px; top: 60px; width: 120px; height: 50px",
    );
    doc.resolve_layout(800.0, 600.0);
    doc.tree.nodes[page].scroll_offset.1 = 150.0;

    assert_eq!(
        super::point_in_painted_box(&doc.tree, overlay, 1.0, 100.0, 80.0),
        Some((60.0, 20.0)),
        "measured from the viewport box (40,60)"
    );
    assert_ne!(
        super::point_in_painted_box(&doc.tree, overlay, 1.0, 100.0, 80.0),
        Some((60.0, 170.0)),
        "the page's scroll must not be added back in"
    );
}
