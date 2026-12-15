//! A keyed `for` of 200 rows: move, insert, remove, replace and clear.

use super::helpers::ROW_CSS;
use crate as rinch;
use crate::app::tests::perf_expect::*;
use crate::app::*;
use rinch_core::Signal;
use rinch_dom::perf::Counter::*;
use rinch_macros::rsx;

// ── Keyed `for`, 200 rows ──────────────────────────────────────────────────

const LIST_ROWS: usize = 200;

#[derive(Clone, PartialEq, Debug)]
struct Item {
    id: usize,
    label: String,
}

fn items(range: std::ops::Range<usize>) -> Vec<Item> {
    range
        .map(|id| Item {
            id,
            label: format!("item {id}"),
        })
        .collect()
}

/// A 200-row keyed list in a 300x400 scroller — narrow enough that damage
/// confined to it stays a partial repaint (the full-repaint threshold is half
/// the window), so the repainted area is part of what is pinned.
fn mount_list() -> (RinchApp, Signal<Vec<Item>>) {
    let list = Signal::new(items(0..LIST_ROWS));
    let app = mount_settled(move |__scope: &mut RenderScope| {
        rsx! {
            div {
                style { {ROW_CSS} }
                div { class: "scroller",
                    for item in list.get() {
                        div { key: item.id, class: "row", {item.label.clone()} }
                    }
                }
            }
        }
    });
    (app, list)
}

/// Connected nodes carrying `class="row"`.
fn row_count(app: &RinchApp) -> usize {
    use rinch_core::dom::NodeId;
    let d = app.doc.as_ref().unwrap().borrow();
    let ids: Vec<u64> = d.tree.nodes.iter().map(|(id, _)| id).collect();
    ids.into_iter()
        .filter(|&id| d.get_attribute(NodeId(id), "class").as_deref() == Some("row"))
        .filter(|&id| {
            let mut cur = Some(id);
            while let Some(c) = cur {
                if c == d.tree.root_id {
                    return true;
                }
                cur = d.tree.nodes[c].parent;
            }
            false
        })
        .count()
}

/// Move one row (the 150th to position 10): the reconcile repositions one
/// node and re-renders none (`effect_runs` 1: the `for` itself).
///
/// **Findings shared by all four `for` scenarios, pinned as they are; a fix must LOWER this number, and its PR updates the pin:**
///
/// - **#910, fixed: paint visits the rows the scroller shows** (24: html,
///   body, the chain down to the scroller, and the rows its clip and ink
///   margin let through), where it visited all 205. The clip the painter has
///   open is a cull, and a row it cuts away is dismissed by the scroller's
///   loop without a visit. 25 → 24 (#1719): a `0x0` text node beside the
///   `<style>`, which paints nothing, is no longer entered to find that out.
/// - **#909, fixed: the damage is clipped by the scroller.** `repainted_px` is
///   122 816 = 304 x 404 — the scroller's box and its 4px margin — where it
///   was 182 400 = 304 x 600, down to the window's bottom edge: rows the
///   change moved below the scroller's viewport, invisible, named damage.
///   Each rect is now intersected with its node's clip chain
///   (`paint::clip_chain_bounds`). The glyphs of the rows in the band that
///   no longer repaints went with it (`glyph_atlas_hits` 201 → 138 over both
///   fixes).
/// - **Two clip masks cover 245 640 px** for that 122 816 px repaint: the
///   damage's own clip (124 236 with its pad) and the scroller's (121 404),
///   each filled over its bounds (since #907 the scroller's is not
///   intersected with the damage's). Before #909 the damage mask alone was
///   183 600.
/// - **#914, fixed:** the moved row is neither re-cascaded nor re-shaped
///   (`elements_cascaded` 0, `shape_*` 0): a move within one parent keeps its
///   style (`keeps_style_across_move`) and its own IFC layout
///   (`invalidate_ifc_left_by`). The one `ifc_measure_invalidations` left is
///   the parent's (`invalidate_parent_ifc`).
#[test]
fn a_keyed_for_moves_one_row() {
    let (mut app, list) = mount_list();
    let s = interaction(&mut app, |_| {
        list.update(|v| {
            let r = v.remove(150);
            v.insert(10, r);
        })
    });
    assert_eq!(row_count(&app), LIST_ROWS, "positive control");
    expect_frame(
        "for: move one row",
        &s,
        &[
            (IfcMeasureInvalidations, 1),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcScopedPasses, 1),
            (IfcScopeContainers, 2),
            (IfcScopeNodes, 203),
            (TaffyRootComputes, 1),
            (PaintFrames, 1),
            (RepaintPartial, 1),
            (DamageRects, 1),
            (RepaintedPx, 122816),
            (SurfacePx, 480000),
            (PaintNodesVisited, 24),
            (StackingOrderBuilds, 1),
            (GlyphAtlasHits, 138),
            (ClipMasks, 2),
            (ClipMaskPx, 245640),
            (PaintSurfaceAllocs, 1),
            (EffectRuns, 1),
            (SignalNotifies, 1),
            // The moved row was out of view, its lines evicted
            // (`text_residency`): in view now, the paint that draws it shapes
            // them again from its kept text. The row the move pushed out,
            // drawn last frame, is kept for now.
            (TextLayoutsRestored, 1),
        ],
    );
}

/// Insert one row in the middle.
#[test]
fn a_keyed_for_inserts_one_row_in_the_middle() {
    let (mut app, list) = mount_list();
    let s = interaction(&mut app, |_| {
        list.update(|v| {
            v.insert(
                100,
                Item {
                    id: 10_000,
                    label: "new".into(),
                },
            )
        })
    });
    assert_eq!(row_count(&app), LIST_ROWS + 1, "positive control");
    expect_frame(
        "for: insert one row mid-list",
        &s,
        &[
            (StyleResolves, 2),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 1),
            (TaffyStyleSyncs, 1),
            (TaffyStyleChanges, 1),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 2),
            (IfcSignatureChanges, 1),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcScopedPasses, 1),
            (IfcScopeContainers, 2),
            (IfcScopeNodes, 204),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (PaintFrames, 1),
            (RepaintPartial, 1),
            (DamageRects, 1),
            (RepaintedPx, 122816),
            (SurfacePx, 480000),
            (PaintNodesVisited, 24),
            (StackingOrderBuilds, 1),
            (GlyphAtlasHits, 137),
            (ClipMasks, 2),
            (ClipMaskPx, 245640),
            (PaintSurfaceAllocs, 1),
            (EffectRuns, 1),
            (SignalNotifies, 1),
            // The new row is below the scroller's view: shaped by layout,
            // not drawn by the paint, so evicted by the pass after it
            // (`text_residency`).
            (TextLayoutsEvicted, 1),
        ],
    );
}

/// Remove one row from the middle.
#[test]
fn a_keyed_for_removes_one_row_from_the_middle() {
    let (mut app, list) = mount_list();
    let s = interaction(&mut app, |_| {
        list.update(|v| {
            v.remove(100);
        })
    });
    assert_eq!(row_count(&app), LIST_ROWS - 1, "positive control");
    expect_frame(
        "for: remove one row mid-list",
        &s,
        &[
            (IfcMeasureInvalidations, 1),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcScopedPasses, 1),
            (IfcScopeContainers, 1),
            (IfcScopeNodes, 201),
            (TaffyRootComputes, 1),
            (PaintFrames, 1),
            (RepaintPartial, 1),
            (DamageRects, 1),
            (RepaintedPx, 122816),
            (SurfacePx, 480000),
            (RemovalDamageSteps, 9),
            (PaintNodesVisited, 24),
            (StackingOrderBuilds, 1),
            (GlyphAtlasHits, 137),
            (ClipMasks, 2),
            (ClipMaskPx, 245640),
            (PaintSurfaceAllocs, 1),
            (EffectRuns, 1),
            (SignalNotifies, 1),
        ],
    );
}

/// Replace every row with new keys: 200 removals and 200 renders.
#[test]
fn a_keyed_for_replaces_every_row() {
    let (mut app, list) = mount_list();
    let s = interaction(&mut app, |_| list.set(items(LIST_ROWS..2 * LIST_ROWS)));
    assert_eq!(row_count(&app), LIST_ROWS, "positive control");
    expect_frame(
        "for: replace all rows",
        &s,
        &[
            (StyleResolves, 201),
            (ElementsCascaded, 200),
            (StyleNodesVisited, 200),
            (TaffyStyleSyncs, 200),
            (TaffyStyleChanges, 200),
            (ShapeMeasureIfc, 200),
            (ShapeIfcBuild, 200),
            (IfcMeasureInvalidations, 600),
            (IfcSignatureChanges, 200),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcScopedPasses, 1),
            (IfcScopeContainers, 201),
            (IfcScopeNodes, 402),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 200),
            (PaintFrames, 1),
            (RepaintPartial, 1),
            (DamageRects, 1),
            (RepaintedPx, 122816),
            (SurfacePx, 480000),
            (RemovalDamageSteps, 1800),
            (PaintNodesVisited, 24),
            (StackingOrderBuilds, 1),
            (GlyphAtlasHits, 158),
            (GlyphAtlasMisses, 10),
            (ClipMasks, 2),
            (ClipMaskPx, 245640),
            (PaintSurfaceAllocs, 1),
            (EffectRuns, 1),
            (SignalNotifies, 1),
            // Of the new rows, the 179 the paint does not draw (outside the
            // scroller's view) are evicted by the pass after it
            // (`text_residency`).
            (TextLayoutsEvicted, 179),
        ],
    );
}

/// Recording a removal's old pixels costs what was removed, not what else is
/// pending (#909's review). `rows` plain 20px rows in a scroller, every one
/// restyled (so every one is pending paint-dirty), then removed one at a time
/// in the same frame. Returns that frame's `removal_damage_steps`.
fn clear_rows_one_by_one(rows: usize) -> u64 {
    let out: Rc<RefCell<Vec<NodeHandle>>> = Rc::new(RefCell::new(Vec::new()));
    let out2 = out.clone();
    let mut app = mount_settled(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let scroller = scope.create_element("div");
        scroller.set_attribute("style", "width: 300px; height: 400px; overflow-y: auto");
        let mut v = Vec::new();
        for _ in 0..rows {
            let row = scope.create_element("div");
            row.set_attribute("style", "height: 20px; background: rgb(0, 0, 200)");
            scroller.append_child(&row);
            v.push(row);
        }
        root.append_child(&scroller);
        *out2.borrow_mut() = v;
        root
    });
    let rows_h = out.borrow().clone();
    let s = interaction(&mut app, |_| {
        for r in &rows_h {
            r.set_style("background", "rgb(0, 200, 0)");
        }
        for r in &rows_h {
            r.remove();
        }
    });
    assert!(
        s.get(RemovalDamageSteps) > 0,
        "positive control: removals recorded"
    );
    s.get(RemovalDamageSteps)
}

/// **Linear, pinned at two sizes.** Each removed row records itself (1) and
/// walks its clip chain — the scroller, the root, the body (3) — whatever
/// else is pending: 4 steps a row at 100 rows and at 400. Round one of #958
/// rebuilt a set of every pending paint-dirty node per removal, O(n²) in a
/// list clear, and no counter saw it. This one sees the walk the path does
/// now; work added to it later has to count itself in the same counter, or
/// it is as invisible as that set was.
#[test]
fn clearing_a_list_row_by_row_costs_linear_removal_damage() {
    assert_eq!(clear_rows_one_by_one(100), 100 * STEPS_PER_ROW);
    assert_eq!(clear_rows_one_by_one(400), 400 * STEPS_PER_ROW);
}
const STEPS_PER_ROW: u64 = 4;
