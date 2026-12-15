//! Wheel and line scrolling, and the rows a scrolled scroller paints.

use super::helpers::{ROW_CSS, wheel_notch};
use crate as rinch;
use crate::app::tests::perf_expect::*;
use crate::app::*;
use rinch_core::Component;
use rinch_dom::perf::Counter::*;
use rinch_macros::rsx;

// ── Scroll ─────────────────────────────────────────────────────────────────

const SCROLL_ROWS: usize = 500;

/// A 300x400 scroller of 500 text rows (narrow for the reason `mount_list` gives).
fn mount_scroller() -> (RinchApp, NodeHandle) {
    let out: Rc<RefCell<Option<NodeHandle>>> = Rc::new(RefCell::new(None));
    let out2 = out.clone();
    let app = mount_settled(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let style = scope.create_element("style");
        let css = scope.create_text(ROW_CSS);
        style.append_child(&css);
        root.append_child(&style);
        let scroller = scope.create_element("div");
        scroller.set_attribute("class", "scroller");
        for i in 0..SCROLL_ROWS {
            let row = scope.create_element("div");
            row.set_attribute("class", "row");
            let t = scope.create_text(&format!("row {i}"));
            row.append_child(&t);
            scroller.append_child(&row);
        }
        root.append_child(&scroller);
        *out2.borrow_mut() = Some(scroller.clone());
        root
    });
    let scroller = out.borrow().clone().unwrap();
    (app, scroller)
}

/// One wheel notch over a 500-row scroller: the scroller's box repaints, no
/// element is restyled, nothing is laid out, nothing is shaped.
///
/// **One hit test** routes the notch (#911 — the render-surface check and the
/// scroll routing used to run one each). It finds the hit cache **cold** — the
/// mount's layout dropped it and nothing has probed since — so it computes
/// **499** extents, once: the next notch keeps them (see
/// `a_second_wheel_notch_recomputes_no_extent`). Paint visits **24** nodes for
/// the ~20 rows on screen; it visited all 504 until #910.
///
/// 498 → 499 (#509, #826): `mount_scroller`'s `<style>` element is
/// `display: none` with its CSS source as a text child, the #509 shape —
/// before the fix that text was wrongly flowed by the `<style>` element's
/// own (dead) IFC, so `flow_extent`'s text-with-an-`ifc_root` skip excused it
/// from its own extent computation; fixed, it is walked once as an ordinary
/// (0x0) child.
#[test]
fn a_wheel_scroll_repaints_the_scroller_and_restyles_nothing() {
    let (mut app, scroller) = mount_scroller();
    let s = interaction(&mut app, |app| {
        app.handle_event(
            PlatformEvent::MouseWheel {
                x: 50.0,
                y: 100.0,
                delta_x: 0.0,
                delta_y: -100.0,
            },
            SIZE,
            1.0,
        );
    });
    assert!(scroller.scroll_top() > 0.0, "positive control: it scrolled");
    expect_frame(
        "wheel scroll, 500 rows",
        &s,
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
            (GlyphAtlasHits, 119),
            (GlyphAtlasMisses, 2),
            (ClipMasks, 2),
            (ClipMaskPx, 245640),
            (PaintSurfaceAllocs, 1),
            (HitTests, 1),
            (HitTestNodesVisited, 4),
            (HitExtentsComputed, 499),
            // The rows the scroll brings into view were evicted
            // (`text_residency`): the paint that first draws them shapes
            // them again.
            (TextLayoutsRestored, 2),
        ],
    );
}

/// The **second** notch of a scroll: the one every notch after the first is.
/// The first notch found the hit cache cold (the mount's layout dropped it)
/// and filled it; this one must not rebuild it.
///
/// #911: a scroll moves the scroller's rows, but no row's *own* extent — an
/// extent is relative to its node's origin, and the scroll offset is applied
/// by the scroller when it places its children — and not the scroller's
/// either, since a box that clips keeps its extent to its own box. So the
/// scroll drops only the stacking sequences, the frame's paint-only layout
/// pass drops nothing, and the notch computes **no** extent at all. It was 2
/// hit tests and 493 extents.
#[test]
fn a_second_wheel_notch_recomputes_no_extent() {
    let (mut app, scroller) = mount_scroller();
    interaction(&mut app, wheel_notch);
    let first = scroller.scroll_top();
    assert!(first > 0.0, "positive control: the first notch scrolled");
    let s = interaction(&mut app, wheel_notch);
    assert!(
        scroller.scroll_top() > first,
        "positive control: the second notch scrolled further"
    );
    expect_frame(
        "second wheel notch, 500 rows",
        &s,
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
            (GlyphAtlasHits, 122),
            (GlyphAtlasMisses, 4),
            (ClipMasks, 2),
            (ClipMaskPx, 245640),
            (HitTests, 1),
            (HitTestNodesVisited, 4),
            // The rows the scroll brings into view were evicted
            // (`text_residency`): the paint that first draws them shapes
            // them again.
            (TextLayoutsRestored, 5),
        ],
    );
}

/// One mouse-wheel notch, 100px, as the desktop shell reports a `LineDelta`
/// (#2287): it glides.
fn line_notch(app: &mut RinchApp) {
    app.handle_event(
        PlatformEvent::MouseWheelLines {
            x: 50.0,
            y: 100.0,
            lines_x: 0.0,
            lines_y: -2.5,
        },
        SIZE,
        1.0,
    );
}

/// One frame of a gliding wheel notch (#2287), mid-curve: a scroll write on
/// the paint-cached path — the scroller's box repaints, no element is
/// restyled or laid out, nothing is shaped — and **no hit test**: the
/// scroller was picked at the notch. The same repaint as a direct notch's
/// (`a_second_wheel_notch_recomputes_no_extent`: the scroller's box, 122816
/// px), less its hit test and the stacking order that hit test built (1, not
/// 2). 25 nodes painted and 122 glyph hits, against its 24 and 126: a
/// mid-glide offset that is not a whole row shows a row more, cut. Every frame
/// of the glide is this frame.
///
/// And the clock stops: once the glide has landed, idle turns ask for no
/// frame.
#[test]
fn a_gliding_wheel_frame_repaints_the_scroller_and_lays_out_nothing() {
    let (mut app, scroller) = mount_scroller();
    let clock = |app: &mut RinchApp, ms: f64| {
        let doc = app.doc.as_ref().unwrap();
        doc.borrow_mut().advance_animation_clock_ms(ms);
    };
    app.doc
        .as_ref()
        .unwrap()
        .borrow_mut()
        .set_animation_clock_ms(Some(1_000_000.0));
    // Warm: the first notch's frame finds the hit cache cold (see above).
    interaction(&mut app, line_notch);
    clock(&mut app, 30.0);
    interaction(&mut app, |_| {});
    let before = scroller.scroll_top();
    clock(&mut app, 30.0);
    let s = interaction(&mut app, |_| {});
    let after = scroller.scroll_top();
    assert!(
        before > 0.0 && after > before && after < 100.0,
        "positive control: mid-glide ({before} -> {after})"
    );
    expect_frame(
        "gliding wheel frame, 500 rows",
        &s,
        &[
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintFrames, 1),
            (RepaintPartial, 1),
            (DamageRects, 1),
            (RepaintedPx, 122816),
            (SurfacePx, 480000),
            (PaintNodesVisited, 25),
            (StackingOrderBuilds, 1),
            (GlyphAtlasHits, 122),
            (ClipMasks, 2),
            (ClipMaskPx, 245640),
        ],
    );
    for _ in 0..30 {
        clock(&mut app, 10.0);
        if !about_to_wait(&mut app) {
            break;
        }
        paint(&mut app);
    }
    assert_eq!(scroller.scroll_top(), 100.0, "the glide landed");
    app.reset_perf();
    let (redraws, idle) = idle_turns(&mut app, 3);
    assert_eq!(redraws, 0, "the clock kept turning after the glide");
    expect_frame("idle after a glide", &idle, &[]);
}

// ── #386: an absolute box written inside a scroller it is not content of ────

/// `a_second_wheel_notch_recomputes_no_extent` with one absolute box that has
/// no positioned ancestor written inside the scroller's first row: the
/// scroller is between the box and its containing block, so every notch
/// writes the box's `layout` again (`out_of_flow::replace_after_scroll`,
/// `abs_boxes_visited`). That moves a box and still recomputes **no**
/// hit-test extent — an absolute box is in no flow extent, and the stacking
/// sequences holding its offset are the ones a scroll drops anyway. PR
/// #1409's first cut invalidated the hit cache in full there: 495 extents per
/// notch. What the box does cost a notch is damage: the re-placed box is
/// pushed paint-dirty, and its rect merges with the scroller's.
#[test]
fn a_second_wheel_notch_with_an_escaping_absolute_recomputes_no_extent() {
    let out: Rc<RefCell<Option<NodeHandle>>> = Rc::new(RefCell::new(None));
    let out2 = out.clone();
    let mut app = mount_settled(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let style = scope.create_element("style");
        let css = scope.create_text(ROW_CSS);
        style.append_child(&css);
        root.append_child(&style);
        let scroller = scope.create_element("div");
        scroller.set_attribute("class", "scroller");
        for i in 0..SCROLL_ROWS {
            let row = scope.create_element("div");
            row.set_attribute("class", "row");
            let t = scope.create_text(&format!("row {i}"));
            row.append_child(&t);
            if i == 0 {
                let b = scope.create_element("div");
                b.set_attribute(
                    "style",
                    "position: absolute; left: 400px; top: 10px; width: 10px; height: 10px",
                );
                row.append_child(&b);
            }
            scroller.append_child(&row);
        }
        root.append_child(&scroller);
        *out2.borrow_mut() = Some(scroller.clone());
        root
    });
    let scroller = out.borrow().clone().unwrap();
    interaction(&mut app, wheel_notch);
    let first = scroller.scroll_top();
    assert!(first > 0.0, "positive control: the first notch scrolled");
    let s = interaction(&mut app, wheel_notch);
    assert!(
        scroller.scroll_top() > first,
        "positive control: the second notch scrolled further"
    );
    expect_frame(
        "a second notch, an escaping absolute box",
        &s,
        &[
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (AbsBoxesVisited, 1),
            (PaintFrames, 1),
            (RepaintPartial, 1),
            (DamageRects, 1),
            (RepaintedPx, 167256),
            (SurfacePx, 480000),
            (PaintNodesVisited, 25),
            (StackingOrderBuilds, 2),
            (GlyphAtlasHits, 122),
            (GlyphAtlasMisses, 4),
            (ClipMasks, 2),
            (ClipMaskPx, 290300),
            (HitTests, 1),
            (HitTestNodesVisited, 4),
            // The rows the scroll brings into view were evicted
            // (`text_residency`): the paint that first draws them shapes
            // them again.
            (TextLayoutsRestored, 5),
        ],
    );
}

// ── Positioned and nested rows in a scroller (#1719) ──────────────────────

/// `branch` children per open folder, `depth` levels, every folder open, every
/// node with an icon (`li > content > icon > svg > path`).
fn open_tree(
    level: usize,
    prefix: &str,
    branch: usize,
    depth: usize,
    open: &mut std::collections::HashSet<String>,
) -> Vec<rinch_components::TreeNodeData> {
    use rinch_components::TreeNodeData;
    (0..branch)
        .map(|i| {
            let v = format!("{prefix}.{i}");
            let mut n = TreeNodeData::new(v.clone(), format!("node {v}"))
                .with_icon(rinch_tabler_icons::TablerIcon::Folder);
            if level + 1 < depth {
                open.insert(v.clone());
                n = n.with_children(open_tree(level + 1, &v, branch, depth, open));
            }
            n
        })
        .collect()
}

/// rinch's own `Tree` — 363 rows, five levels, every folder open — in a
/// 300x400 scroller, with a custom `render_node` written in `rsx!` (an `if`
/// and a reactive text, each a `display: contents` wrapper), the shape of an
/// app's file tree. Returns the app and the scroller.
fn mount_open_tree() -> (RinchApp, NodeHandle) {
    use rinch_components::{
        RenderTreeNode, RenderTreeNodePayload, Tree, UseTreeOptions, UseTreeReturn,
    };
    let out: Rc<RefCell<Option<NodeHandle>>> = Rc::new(RefCell::new(None));
    let out2 = out.clone();
    let app = mount_settled(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let style = scope.create_element("style");
        let css = scope.create_text(&format!(
            "{ROW_CSS} {}",
            rinch_components::generate_component_css()
        ));
        style.append_child(&css);
        root.append_child(&style);
        let mut open = std::collections::HashSet::new();
        let data = open_tree(0, "n", 3, 5, &mut open);
        let state = UseTreeReturn::new(UseTreeOptions {
            initial_expanded: open,
            ..Default::default()
        });
        let render_node: RenderTreeNode = Rc::new(
            |p: &RenderTreeNodePayload, __scope: &mut RenderScope| {
                let label = p.node.label.clone();
                let folder = p.has_children;
                let selected = p.selected_signal;
                let value = p.node_value.to_string();
                rsx! { span {
                    if folder { b { "+" } }
                    {|| if selected.get().contains(&value) { "*".to_string() } else { String::new() }}
                    {label.clone()}
                } }
            },
        );
        let scroller = scope.create_element("div");
        scroller.set_attribute("class", "scroller");
        let tree = Tree {
            data,
            tree: Some(state),
            render_node: Some(render_node),
            ..Default::default()
        }
        .render(scope, &[]);
        scroller.append_child(&tree);
        root.append_child(&scroller);
        *out2.borrow_mut() = Some(scroller.clone());
        root
    });
    let scroller = out.borrow().clone().unwrap();
    (app, scroller)
}

/// The second wheel notch over an open five-level `Tree` (#1719): paint visits
/// the rows on screen and the open folders around them, not the 363 rows.
///
/// `paints_nothing_without_visit` gave up three levels down, and a tree row is
/// deeper than that (`li > content > icon > svg > path`); a `display: contents`
/// wrapper and a `0x0` box answered "visit me" outright. So every row scrolled
/// out of view was entered, and every open folder around it, and a frame cost
/// what the open rows cost: **604** visits on main. The question is now bounded
/// by a count of nodes, a wrapper is looked through, and a box with no area
/// and nothing to walk paints nothing: **172** — the rows on screen, the
/// ink-margin band, and the chain of open folders above them.
///
/// An open folder's chevron is rotated, so a stacking context of its own; the
/// hit test built every one's sequence (**129** builds on main). It now prunes
/// a stacking context that hoists nothing on its flow extent before building
/// its sequence: **9**. The rotated chevrons are still entered (one visit
/// each, 135 nodes) — their transform is inverted on entry. The chevrons are
/// hoisted past the tree's scroller, so its bar is drawn after them, over the
/// rows (#1717 — the app's tree view): 1 deferred scroller.
#[test]
fn a_scrolled_open_tree_paints_the_rows_on_screen() {
    let (mut app, scroller) = mount_open_tree();
    let rows = app
        .doc()
        .unwrap()
        .borrow()
        .tree
        .nodes
        .iter()
        .filter(|(_, n)| n.attributes().get("role") == Some("treeitem"))
        .count();
    assert_eq!(rows, 363, "positive control: every row is mounted");
    interaction(&mut app, wheel_notch);
    let first = scroller.scroll_top();
    let s = interaction(&mut app, wheel_notch);
    assert!(
        scroller.scroll_top() > first && first > 0.0,
        "positive control: both notches scrolled"
    );
    expect_frame(
        "second wheel notch, open five-level tree",
        &s,
        &[
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintFrames, 1),
            (RepaintPartial, 1),
            (DamageRects, 1),
            (RepaintedPx, 122816),
            (SurfacePx, 480000),
            (PaintNodesVisited, 172),
            (StackingOrderBuilds, 9),
            (DeferredScrollbarsPainted, 1),
            (GlyphAtlasHits, 325),
            (ClipMasks, 3),
            (ClipMaskPx, 367044),
            (HitTests, 1),
            (HitTestNodesVisited, 135),
            // The rows the scroll brings into view were evicted
            // (`text_residency`): the paint that first draws them shapes
            // them again: the leaf rows and the folder rows alike, as a
            // folder's `<b>+</b>` no longer keeps its root resident.
            (TextLayoutsRestored, 5),
        ],
    );
}

/// A 500-row scroller whose rows (and the scroller) are stacking contexts
/// (`position: relative; z-index: 0`), each holding one in-flow child.
fn mount_stacking_rows() -> (RinchApp, NodeHandle) {
    let out: Rc<RefCell<Option<NodeHandle>>> = Rc::new(RefCell::new(None));
    let out2 = out.clone();
    let app = mount_settled(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let scroller = scope.create_element("div");
        scroller.set_attribute(
            "style",
            "width: 300px; height: 400px; overflow-y: auto; position: relative; z-index: 0",
        );
        for _ in 0..SCROLL_ROWS {
            let row = scope.create_element("div");
            row.set_attribute("style", "height: 20px; position: relative; z-index: 0");
            let mark = scope.create_element("div");
            mark.set_attribute(
                "style",
                "width: 10px; height: 10px; background: rgb(0, 0, 200)",
            );
            row.append_child(&mark);
            scroller.append_child(&row);
        }
        root.append_child(&scroller);
        *out2.borrow_mut() = Some(scroller.clone());
        root
    });
    let scroller = out.borrow().clone().unwrap();
    (app, scroller)
}

/// Rows that are stacking contexts are entries of the scroller's paint
/// sequence, and neither paint nor hit testing dismissed one without entering
/// it (#1719). On main the notch visited **524** nodes in paint (each row
/// culled on arrival by `subtree_is_entirely_outside`), **492** in its hit
/// test, and built **515** sequences, one per row for the hit test. The loop
/// now asks paint's question itself, and the hit test prunes a stacking
/// context that hoists nothing on its flow extent: **45**, **3** and **26**
/// (the rows paint draws).
#[test]
fn stacking_context_rows_are_culled_like_in_flow_rows() {
    let (mut app, scroller) = mount_stacking_rows();
    interaction(&mut app, wheel_notch);
    let first = scroller.scroll_top();
    let s = interaction(&mut app, wheel_notch);
    assert!(
        scroller.scroll_top() > first && first > 0.0,
        "positive control: both notches scrolled"
    );
    expect_frame(
        "second wheel notch, 500 stacking-context rows",
        &s,
        &[
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintFrames, 1),
            (RepaintPartial, 1),
            (DamageRects, 1),
            (RepaintedPx, 122816),
            (SurfacePx, 480000),
            (PaintNodesVisited, 45),
            (StackingOrderBuilds, 26),
            (ClipMasks, 2),
            (ClipMaskPx, 245640),
            (HitTests, 1),
            (HitTestNodesVisited, 3),
        ],
    );
}
