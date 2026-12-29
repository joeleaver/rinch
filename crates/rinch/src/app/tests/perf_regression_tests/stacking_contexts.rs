//! Boxes that change place in the paint order, and identity transforms.

use super::helpers::wheel_notch;
use crate::app::tests::perf_expect::*;
use crate::app::*;
use rinch_dom::perf::{Counter::*, FrameStats};

// ── A box that changes place in the paint order (#1384) ───────────────────

const ORDER_CSS: &str = "
    .holder { position: relative; width: 300px; height: 100px; }
    .card { width: 100px; height: 100px; }
    .card.dim { opacity: 0.5; }
    .card.dimmer { opacity: 0.4; }
    .badge { position: relative; left: 150px; z-index: 5; width: 100px; height: 100px;
             background: rgb(200, 0, 0); }
    .cover { position: absolute; left: 150px; top: 0; z-index: 1; width: 100px; height: 100px;
             background: rgb(0, 0, 200); }
";

/// A card whose `z-index` badge overflows it and overlaps a sibling.
fn order_page(card_class: &'static str) -> (RinchApp, NodeHandle) {
    let out: Rc<RefCell<Option<NodeHandle>>> = Rc::new(RefCell::new(None));
    let out2 = out.clone();
    let app = mount_settled(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let style = scope.create_element("style");
        style.append_child(&scope.create_text(ORDER_CSS));
        root.append_child(&style);
        let div = |scope: &mut RenderScope, parent: &NodeHandle, class: &str| {
            let e = scope.create_element("div");
            e.set_attribute("class", class);
            parent.append_child(&e);
            e
        };
        let holder = div(scope, &root, "holder");
        let card = div(scope, &holder, card_class);
        div(scope, &card, "badge");
        div(scope, &holder, "cover");
        *out2.borrow_mut() = Some(card);
        root
    });
    let card = out.borrow().clone().unwrap();
    (app, card)
}

/// The card becomes a stacking context (`opacity` leaves 1), which traps its
/// badge under the sibling it used to cover. The frame repaints the card's
/// subtree reach — 254 x 104, the card through the badge with the damage
/// margin, cut at the window's corner — and not the window: one subtree walk in `compute_damage`, no
/// counter of its own.
#[test]
fn a_box_that_becomes_a_stacking_context_repaints_its_subtrees_reach() {
    let (mut app, card) = order_page("card");
    let s = interaction(&mut app, |_| card.set_attribute("class", "card dim"));
    expect_frame(
        "card becomes a stacking context",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 2),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintFrames, 1),
            (RepaintPartial, 1),
            (DamageRects, 1),
            (RepaintedPx, 26416),
            (SurfacePx, 480000),
            (PaintNodesVisited, 6),
            (StackingOrderBuilds, 2),
            (ClipMasks, 1),
            (PaintLayers, 1),
            (LayerPx, 10608),
            (PaintSurfaceAllocs, 1),
        ],
    );
}

/// The twin that reorders nothing: the same card, already a stacking context,
/// changes only its opacity. The badge past it is composited with it, so the
/// damage is the subtree's reach, as above (#1395; the card's own 104 x 104
/// left the badge at its old opacity).
#[test]
fn a_stacking_context_that_only_changes_opacity_repaints_its_subtrees_reach() {
    let (mut app, card) = order_page("card dim");
    let s = interaction(&mut app, |_| card.set_attribute("class", "card dimmer"));
    expect_frame(
        "stacking context changes opacity only",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 2),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintFrames, 1),
            (RepaintPartial, 1),
            (DamageRects, 1),
            (RepaintedPx, 26416),
            (SurfacePx, 480000),
            (PaintNodesVisited, 6),
            (StackingOrderBuilds, 2),
            (ClipMasks, 1),
            (PaintLayers, 1),
            (LayerPx, 10608),
        ],
    );
}

// ── Identity transforms (#415) ─────────────────────────────────────────────

const IDENTITY_ROWS: usize = 300;

/// A 300x400 scroller of 300 empty 20px rows, each carrying `transform`.
fn mount_transform_rows(transform: &'static str) -> (RinchApp, NodeHandle) {
    let out: Rc<RefCell<Option<NodeHandle>>> = Rc::new(RefCell::new(None));
    let out2 = out.clone();
    let app = mount_settled(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let scroller = scope.create_element("div");
        scroller.set_attribute("style", "width: 300px; height: 400px; overflow-y: auto");
        for _ in 0..IDENTITY_ROWS {
            let row = scope.create_element("div");
            row.set_attribute("style", &format!("height: 20px; transform: {transform}"));
            scroller.append_child(&row);
        }
        root.append_child(&scroller);
        *out2.borrow_mut() = Some(scroller.clone());
        root
    });
    let scroller = out.borrow().clone().unwrap();
    (app, scroller)
}

fn pointer_move(app: &mut RinchApp, x: f32, y: f32) {
    app.handle_event(PlatformEvent::MouseMove { x, y }, SIZE, 1.0);
}

/// The frames of `mount_transform_rows`: the second wheel notch (the first
/// fills the hit cache) and a warm pointer move after it.
fn transform_row_frames(transform: &'static str) -> (FrameStats, FrameStats) {
    let (mut app, scroller) = mount_transform_rows(transform);
    interaction(&mut app, wheel_notch);
    let first = scroller.scroll_top();
    let notch = interaction(&mut app, wheel_notch);
    assert!(
        scroller.scroll_top() > first && first > 0.0,
        "positive control: both notches scrolled"
    );
    interaction(&mut app, |app| pointer_move(app, 50.0, 100.0));
    let warm = interaction(&mut app, |app| pointer_move(app, 51.0, 130.0));
    (notch, warm)
}

/// What an identity transform costs (#415): `transform: translateX(0)` makes
/// each row a stacking context, exactly as `translateX(1px)` or `opacity:
/// 0.99` always has. A stacking context is hoisted into its ancestor's paint
/// sequence; until #1719 neither paint's clip cull nor hit testing's flow
/// extents pruned one, so every one of the 300 rows was visited by paint and
/// by a pointer move, where the `none` twin below visits the ~20 on screen:
/// `PaintNodesVisited` 24 → 303, `StackingOrderBuilds` 2 → 313 and
/// `HitTestNodesVisited` 4 → 291 on a wheel notch, and 4 → 285 nodes on a warm
/// pointer move.
///
/// #1719 prunes them both: paint's loop asks of a stacking-context entry what
/// `paint_node` would have (`subtree_is_entirely_outside`), and hit testing
/// prunes a stacking context whose subtree hoists nothing on its flow extent,
/// since its sequence is then its flow walk. The notch is now the twin's in
/// paint (24 visits), builds 2 sequences (313), and its hit test visits 2
/// nodes (291); the warm move visits 2 (285). A fix to the cull or the prune
/// must *lower* these. The rows are hoisted past the scroller, so its bars are
/// drawn after them by the body's sequence (#1717): 1 deferred scroller.
#[test]
fn identity_transform_rows_cost_what_any_stacking_context_costs() {
    let (notch, warm) = transform_row_frames("translateX(0)");
    expect_frame(
        "second wheel notch, 300 translateX(0) rows",
        &notch,
        &[
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintFrames, 1),
            (RepaintPartial, 1),
            (DamageRects, 1),
            (RepaintedPx, 122816),
            (SurfacePx, 480000),
            (PaintNodesVisited, 24),
            (StackingOrderBuilds, 2),
            (DeferredScrollbarsPainted, 1),
            (ClipMasks, 3),
            (HitTests, 1),
            (HitTestNodesVisited, 2),
        ],
    );
    expect_frame(
        "warm pointer move, 300 translateX(0) rows",
        &warm,
        &[
            (PaintCachedFrames, 1),
            (HitTests, 1),
            (HitTestNodesVisited, 2),
        ],
    );
}

/// The twin: the same rows with `transform: none` are culled and pruned.
#[test]
fn transform_none_rows_are_culled_and_pruned() {
    let (notch, warm) = transform_row_frames("none");
    expect_frame(
        "second wheel notch, 300 transform: none rows",
        &notch,
        &[
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintFrames, 1),
            (RepaintPartial, 1),
            (DamageRects, 1),
            (RepaintedPx, 122816),
            (SurfacePx, 480000),
            (PaintNodesVisited, 24),
            (StackingOrderBuilds, 2),
            (ClipMasks, 2),
            (HitTests, 1),
            (HitTestNodesVisited, 4),
        ],
    );
    expect_frame(
        "warm pointer move, 300 transform: none rows",
        &warm,
        &[
            (PaintCachedFrames, 1),
            (HitTests, 1),
            (HitTestNodesVisited, 4),
        ],
    );
}

const BIG_LIST_CSS: &str = "
    .list { width: 200px; height: 200px; overflow: hidden; }
    .list.dim { opacity: 0.5; }
    .list.tint { background: rgb(9, 9, 9); }
    .row { height: 20px; }
    .dot { width: 50px; height: 10px; background: rgb(0, 160, 0); }
";

/// A 200 x 200 clipped list of 300 two-node rows (601 nodes).
fn big_list_page() -> (RinchApp, NodeHandle) {
    let out: Rc<RefCell<Option<NodeHandle>>> = Rc::new(RefCell::new(None));
    let out2 = out.clone();
    let app = mount_settled(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let style = scope.create_element("style");
        style.append_child(&scope.create_text(BIG_LIST_CSS));
        root.append_child(&style);
        let list = scope.create_element("div");
        list.set_attribute("class", "list");
        root.append_child(&list);
        for _ in 0..300 {
            let row = scope.create_element("div");
            row.set_attribute("class", "row");
            let dot = scope.create_element("div");
            dot.set_attribute("class", "dot");
            row.append_child(&dot);
            list.append_child(&row);
        }
        *out2.borrow_mut() = Some(list);
        root
    });
    let list = out.borrow().clone().unwrap();
    (app, list)
}

/// A clipping box draws nothing past itself, so one that becomes a stacking
/// context repaints its own rect, as the colour change below does, however
/// many nodes it holds. It was a repaint of the window from #1384 to #1395:
/// the walk that measures the subtree gave up at 512 nodes.
#[test]
fn a_large_list_that_becomes_a_stacking_context_repaints_its_own_box() {
    let (mut app, list) = big_list_page();
    let s = interaction(&mut app, |_| list.set_attribute("class", "list dim"));
    expect_frame(
        "large list becomes a stacking context",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 301),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintFrames, 1),
            (RepaintPartial, 1),
            (DamageRects, 1),
            (RepaintedPx, 41616),
            (SurfacePx, 480000),
            (PaintNodesVisited, 25),
            (StackingOrderBuilds, 2),
            (ClipMasks, 2),
            (PaintLayers, 1),
            // The layer composites the rects its rows' dots were drawn in,
            // not the span from the first to the last (#2057: 10504 before).
            (LayerPx, 10088),
            (PaintSurfaceAllocs, 1),
        ],
    );
}

/// The twin: the same list changes colour only, and repaints its own rect.
#[test]
fn a_large_list_that_only_changes_colour_repaints_its_own_box() {
    let (mut app, list) = big_list_page();
    let s = interaction(&mut app, |_| list.set_attribute("class", "list tint"));
    expect_frame(
        "large list changes colour only",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 301),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintFrames, 1),
            (RepaintPartial, 1),
            (DamageRects, 1),
            (RepaintedPx, 41616),
            (SurfacePx, 480000),
            (PaintNodesVisited, 25),
            (StackingOrderBuilds, 1),
            (ClipMasks, 2),
        ],
    );
}

// ── What a step of a fade repaints (#1395) ────────────────────────────────

/// A page of `html`, whose `id="t"` box fades from `opacity: 0.9`.
fn fade_step(html: String) -> FrameStats {
    let out: Rc<RefCell<Option<NodeHandle>>> = Rc::new(RefCell::new(None));
    let out2 = out.clone();
    let mut app = mount_settled(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_inner_html(&html);
        fn find(n: &NodeHandle) -> Option<NodeHandle> {
            if n.get_attribute("id").as_deref() == Some("t") {
                return Some(n.clone());
            }
            n.children().iter().find_map(find)
        }
        *out2.borrow_mut() = find(&root);
        root
    });
    let target = out.borrow().clone().expect("the fading box");
    interaction(&mut app, |_| target.set_style("opacity", "0.8"))
}

/// An `inline-flex` button is a box in the page's text, not text of it: a
/// step of its fade repaints the button, and not the page that holds it.
#[test]
fn a_fading_inline_button_repaints_its_own_box() {
    let s = fade_step(
        "<div style='height: 500px'>\
         <div id='t' style='display: inline-flex; width: 80px; height: 24px; opacity: 0.9; \
         background: rgb(200, 50, 50)'>\
         <div style='width: 12px; height: 12px; background: rgb(50, 50, 200)'></div></div>\
         <div style='position: sticky; top: 0; height: 20px'></div></div>"
            .to_string(),
    );
    expect_frame(
        "a fading inline-flex button",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 2),
            (TaffyStyleSyncs, 1),
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintFrames, 1),
            (RepaintPartial, 1),
            (DamageRects, 1),
            (RepaintedPx, 2520),
            (SurfacePx, 480000),
            (PaintNodesVisited, 7),
            (StackingOrderBuilds, 2),
            (ClipMasks, 1),
            (PaintLayers, 1),
            (LayerPx, 2296),
        ],
    );
}

/// A list that clips its rows draws nothing past its own box, however many
/// rows it holds: a step of its fade repaints that box and visits no row for
/// it.
#[test]
fn a_fading_clipped_list_repaints_its_own_box() {
    let html = format!(
        "<div id='t' style='width: 200px; height: 200px; overflow: hidden; opacity: 0.9; \
         background: rgb(200, 50, 50)'>{}</div>",
        "<div style='height: 4px'></div>".repeat(600)
    );
    let s = fade_step(html);
    expect_frame(
        "a fading clipped list",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 601),
            (TaffyStyleSyncs, 1),
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintFrames, 1),
            (RepaintPartial, 1),
            (DamageRects, 1),
            (RepaintedPx, 41616),
            (SurfacePx, 480000),
            (PaintNodesVisited, 54),
            (StackingOrderBuilds, 2),
            (ClipMasks, 2),
            (PaintLayers, 1),
            (LayerPx, 40804),
        ],
    );
}
