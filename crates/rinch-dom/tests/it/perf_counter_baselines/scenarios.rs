//! One operation on the list (and table) document, the whole frame pinned:
//! hover, class and attribute writes, inserts and removes, text and resize.

use super::*;

// ── Scenarios ──────────────────────────────────────────────────────────────

/// Nothing dirty: the layout early-returns. The full paint still walks every
/// on-screen node (the rows below the fold are dismissed by their parent's
/// loop without a visit, #910): the shell's dirty region, not rinch-dom, is
/// what makes an idle frame cheap.
#[test]
fn idle_frame() {
    let mut f = build(true);
    let s = frame(&mut f, |_| {});
    expect(
        "idle",
        &s,
        &[
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 50),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// `.row:hover { background-color }` on a row with no `display: contents`
/// inside: a paint-only restyle, no Taffy compute, no IFC setup pass.
///
/// No text is re-shaped: the cascade compares each re-cascaded node's text
/// inputs and finds none changed, so every IFC keeps its Parley layout and
/// the frame takes the paint-only path (`shape_ifc_build` was 2 and the path
/// was the text-only one while every restyle dropped every layout under the
/// restyled node).
///
/// **One element is cascaded** — the row — which is the minimum. Stylo's
/// invalidator (`style_invalidations`, one per snapshotted element) finds that
/// `.row:hover` reaches only the row itself; its new style changes only a reset
/// property, so its children are visited to check for an explicit `inherit`
/// (`style_nodes_visited`) and none is re-cascaded. The whole row subtree used
/// to be re-cascaded (3 elements).
///
/// No `::before` / `::after` pass: no stylesheet here has a rule for either,
/// so no element is matched against them (`pseudo_element_passes` was two per
/// cascaded element).
#[test]
fn hover_colour_only_without_wrapper() {
    let mut f = build(false);
    let row = f.rows[ROWS / 2];
    let s = frame(&mut f, |f| hover(f, Some(row)));
    expect(
        "hover (no wrapper)",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 3),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 50),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// The same hover, on rows that carry a `display: contents` wrapper — what
/// every `rsx!` reactive text produces. One element cascaded (it was 4: the
/// row, its span, its chip and the wrapper). Since #875 the wrapper's re-cascade no
/// longer rewrites its Taffy style, so this reads like the no-wrapper hover
/// plus the wrapper's own cascade: no IFC setup pass, no compute, and — as
/// for the no-wrapper hover — no text re-shaped.
#[test]
fn hover_colour_only_with_contents_wrapper() {
    let mut f = build(true);
    let row = f.rows[ROWS / 2];
    let s = frame(&mut f, |f| hover(f, Some(row)));
    expect(
        "hover (contents wrapper)",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 4),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 50),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// A class toggle that changes only `background-color` (`.row` ↔ `.row.sel`).
/// As for the hover, one element is cascaded: `.row.sel` depends on the class
/// only in its rightmost compound, so Stylo's invalidator restyles the row and
/// nothing under it (the subtree used to be re-cascaded, audit F3).
#[test]
fn colour_only_class_toggle() {
    let mut f = build(false);
    let row = f.rows[ROWS / 2];
    let s = frame(&mut f, |f| f.doc.set_attribute(row, "class", "row sel"));
    expect(
        "class toggle (colour)",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 3),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 50),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// An attribute no selector reads (`data-foo` on a row): **nothing is
/// cascaded**. The node is still marked dirty for paint (an attribute can
/// reach paint without reaching style), so the frame is otherwise a
/// paint-only one. It re-cascaded the row's subtree. Since #3527 the write
/// takes no invalidation snapshot either (no rule names the attribute), so
/// the frame has no style pass at all (`style_resolves`,
/// `style_invalidations` 1 → 0).
#[test]
fn unselected_attribute_write() {
    let mut f = build(false);
    let row = f.rows[ROWS / 2];
    let s = frame(&mut f, |f| f.doc.set_attribute(row, "data-foo", "1"));
    expect(
        "unselected attribute",
        &s,
        &[
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintNodesVisited, 50),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// A class on the list container that a descendant rule depends on
/// (`.list.dense .row`): every row is restyled — through Stylo's descendant
/// invalidation, not a subtree re-cascade — and the rows' own children are
/// visited but not re-cascaded, since only the rows' padding (a reset
/// property) moved.
///
/// No paint layout is built (`shape_ifc_build` 0, 40 until #3243): each
/// row's text is one line that fits the narrower content box too, so it
/// breaks and is placed the same there (`ifc::WidthKeep`).
#[test]
fn container_class_a_descendant_rule_depends_on() {
    let mut f = build_with(ROWS, false, ".list.dense .row { padding: 3px; }");
    let list = f.list;
    let s = frame(&mut f, |f| f.doc.set_attribute(list, "class", "list dense"));
    expect(
        "container class (descendant rule)",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 40),
            (StyleNodesVisited, 121),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 40),
            (TaffyStyleChanges, 40),
            (ShapeMeasureIfc, 40),
            (IfcMeasureCacheHits, 120),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 160),
            (PaintNodesVisited, 48),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// Append one row to the list. The structural pass is **scoped**
/// (`rinch_dom::ifc_scope`): it sets up the list and the new row
/// (`ifc_scope_containers` = 2, `ifc_scope_nodes` = the list, its 41 rows as
/// stop nodes, and the row's text) and nothing else. So:
///
/// - no other row's `display: contents` wrapper is re-spliced, so no row is
///   dirtied, and Taffy asks each old row **once** (`taffy_measure_calls` =
///   ROWS + the new row's 4; it was four per row, 164) — the same as
///   `append_one_row_without_wrappers`, which it now equals counter for
///   counter;
/// - no chip is re-sized (`inline_block_computes` 0, was ROWS = 40, and
///   `shape_atomic_inline` 0, was 40): the new row has none, and every other
///   chip's IFC is outside the scope;
/// - the new row is shaped **once** (`shape_measure_ifc` 1): its four measures
///   in the compute share one shape.
///
/// Still more than the minimum: the ROWS measure calls are Taffy's — the
/// column grew, so the available height every row's final layout is keyed
/// under changed, and a leaf's cache misses on it even when both its own
/// dimensions are known — each answered from rinch's cache.
///
/// The style side is now the minimum: the row is cascaded once and the walk
/// visits the row alone (`style_nodes_visited` 1; a text node carries no
/// style and is not visited). It was 287 — the
/// whole document — because the synchronous insertion restyle consumed its own
/// style root and left `styles_dirty` set, and `resolve_styles` read an empty
/// root list as "walk everything". It now walks everything only when a
/// whole-document restyle asked it to (`Invalidation::full_style_walk`).
/// `taffy_style_syncs` is 1: the row's own cascade. It was 2 while a childless
/// block carried a one-line floor, which a second sync (`note_first_child`)
/// took off when the row's text went in; #296 removed both.
#[test]
fn append_one_row() {
    let mut f = build(true);
    let s = frame(&mut f, |f| {
        let row = f.doc.create_element("div");
        f.doc.set_attribute(row, "class", "row");
        let t = f.doc.create_text("new row");
        f.doc.append_child(row, t);
        let list = f.list;
        f.doc.append_child(list, row);
    });
    expect(
        "append one row",
        &s,
        &[
            (StyleResolves, 2),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 1),
            (TaffyStyleSyncs, 1),
            (TaffyStyleChanges, 1),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureCacheHits, 43),
            (IfcMeasureInvalidations, 2),
            (IfcSignatureChanges, 1),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcScopedPasses, 1),
            (IfcScopeContainers, 2),
            (IfcScopeNodes, 43),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 44),
            (PaintNodesVisited, 50),
            (StackingOrderBuilds, 1),
            // The new row is below the window: shaped by layout, not drawn
            // by the paint, so evicted by the pass after it
            // (`text_residency`).
            (TextLayoutsEvicted, 1),
        ],
    );
}

/// The same append on rows with no `display: contents` wrapper, so nothing
/// re-splices the rows' Taffy nodes. Taffy asks each old row **once**
/// (`taffy_measure_calls` = ROWS + the new row's 4, against
/// `append_one_row`'s four per row), and rinch's cache answers each
/// (`ifc_measure_cache_hits`): the column grew by a row, so the available
/// height every row's final layout is keyed under changed, and Taffy's leaf
/// cache — which keys a final layout on its available space even when both
/// of the leaf's own dimensions are already known — misses and calls the
/// measure function for the content size. That one is Taffy's, not rinch's.
/// No chip is sized at all (`inline_block_computes` 0, was 40 computes that
/// each hit Taffy's cache): the scoped pass sizes only the atomic inlines it
/// placed.
#[test]
fn append_one_row_without_wrappers() {
    let mut f = build(false);
    let s = frame(&mut f, |f| {
        let row = f.doc.create_element("div");
        f.doc.set_attribute(row, "class", "row");
        let t = f.doc.create_text("new row");
        f.doc.append_child(row, t);
        let list = f.list;
        f.doc.append_child(list, row);
    });
    expect(
        "append one row (no wrapper)",
        &s,
        &[
            (StyleResolves, 2),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 1),
            (TaffyStyleSyncs, 1),
            (TaffyStyleChanges, 1),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureCacheHits, 43),
            (IfcMeasureInvalidations, 2),
            (IfcSignatureChanges, 1),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcScopedPasses, 1),
            (IfcScopeContainers, 2),
            (IfcScopeNodes, 43),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 44),
            (PaintNodesVisited, 50),
            (StackingOrderBuilds, 1),
            // The new row is below the window: shaped by layout, not drawn
            // by the paint, so evicted by the pass after it
            // (`text_residency`).
            (TextLayoutsEvicted, 1),
        ],
    );
}

/// Remove one row: a scoped pass over the list alone (`ifc_scope_containers`
/// 1, `ifc_scope_nodes` = the list and its 39 remaining rows). Nothing is
/// shaped, no row's wrapper is re-spliced, so Taffy asks each row once
/// (`taffy_measure_calls` 39, was 156 = four per row), and no chip is sized
/// (`inline_block_computes` 0, was ROWS = 40 — the old scan walked the whole
/// slab, the removed row's detached chip included). The removed subtree is not
/// set up at all.
#[test]
fn remove_one_row() {
    let mut f = build(true);
    let row = f.rows[ROWS / 2];
    let s = frame(&mut f, |f| {
        let list = f.list;
        f.doc.remove_child(list, row);
    });
    expect(
        "remove one row",
        &s,
        &[
            (IfcMeasureCacheHits, 39),
            (IfcMeasureInvalidations, 1),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcScopedPasses, 1),
            (IfcScopeContainers, 1),
            (IfcScopeNodes, 40),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 39),
            (PaintNodesVisited, 50),
            (StackingOrderBuilds, 1),
            // #966: `remove_child` records the removed row's painted rect, as
            // `remove_node` does: one clip-chain walk of 3 steps.
            (RemovalDamageSteps, 3),
            // The row the removal brings up into the window was evicted
            // (`text_residency`): the paint that first draws it shapes it
            // again. The removed row, drawn last frame, is kept for now.
            (TextLayoutsRestored, 1),
        ],
    );
}

/// A CSS table (#1083): `body > div.t (display: table) > [contents wrapper] >
/// n × (row | cell)`, every cell holding one fixed-size block, so nothing is
/// shaped and no number depends on a font. Rows go behind a `display:
/// contents` wrapper, which is what a keyed `for` in `rsx!` emits.
fn build_table(n: usize, rows: bool) -> Fixture {
    let mut doc = RinchDocument::new();
    doc.set_animation_clock_ms(Some(1_000_000.0)); // pinned: exact samples (#2267)
    doc.load_css(CSS);
    doc.load_css(
        ".t { display: table; } .tr { display: table-row; } .td { display: table-cell; }
         .blk { width: 30px; height: 20px; }",
    );
    let body = doc.body();
    let t = doc.create_element("div");
    doc.set_attribute(t, "class", "t");
    let holder = if rows {
        let w = doc.create_element("div");
        doc.set_attribute(w, "style", "display: contents");
        doc.append_child(t, w);
        w
    } else {
        t
    };
    let mut items = Vec::new();
    for _ in 0..n {
        let cell = doc.create_element("div");
        doc.set_attribute(cell, "class", "td");
        let blk = doc.create_element("div");
        doc.set_attribute(blk, "class", "blk");
        doc.append_child(cell, blk);
        let item = if rows {
            let r = doc.create_element("div");
            doc.set_attribute(r, "class", "tr");
            doc.append_child(r, cell);
            r
        } else {
            cell
        };
        doc.append_child(holder, item);
        items.push(item);
    }
    doc.append_child(body, t);
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    let mut f = Fixture {
        doc,
        list: holder,
        rows: items,
        texts: Vec::new(),
        chips: Vec::new(),
        painter: TinySkiaPainter::new(VP.0 as u32, VP.1 as u32),
    };
    paint(&mut f);
    f.doc.tree.perf.reset();
    f
}

/// Reverse 200 table rows, moving each with `append_child` as a keyed `for`
/// reorder does. The table's direction cannot change, and it costs **no**
/// Each cell moved, so each changes its grid row (`taffy_style_changes` 200).
/// Taffy style sync (`taffy_style_syncs` 0): each move owes the table one
/// direction check, deduplicated and answered once for the frame. The review
/// of #1097 measured 200 syncs here — one per move — before the owed set.
/// And no Taffy measure call (`taffy_measure_calls` 0, was 200): each row's
/// cell holds an empty `.blk`, and the structural pass used to `set_style`
/// every childless block it set up (to apply the one-line floor, #296), which
/// dirtied all 200 leaves and made Taffy ask each of them again.
#[test]
fn table_reverse_200_rows() {
    let mut f = build_table(200, true);
    let s = frame(&mut f, |f| {
        let w = f.list;
        for &r in f.rows.clone().iter().rev() {
            f.doc.append_child(w, r);
        }
    });
    expect(
        "table: reverse 200 rows",
        &s,
        &[
            (TaffyStyleChanges, 200),
            (IfcMeasureInvalidations, 200),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcScopedPasses, 1),
            (IfcScopeContainers, 401),
            (IfcScopeNodes, 602),
            (TaffyRootComputes, 1),
            (PaintNodesVisited, 105),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// Remove 499 of a table's 500 bare cells. As above: no Taffy style sync for
/// the table, however many removals — one direction check for the frame.
/// The review of #1097 measured one sync per removal before the owed set.
#[test]
fn table_remove_499_of_500_cells() {
    let mut f = build_table(500, false);
    let s = frame(&mut f, |f| {
        for &c in f.rows.clone().iter().skip(1) {
            f.doc.remove_node(c);
        }
    });
    expect(
        "table: remove 499 of 500 cells",
        &s,
        &[
            (TaffyStyleChanges, 1),
            (IfcMeasureInvalidations, 499),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcScopedPasses, 1),
            (IfcScopeContainers, 1),
            (IfcScopeNodes, 2),
            (TaffyRootComputes, 1),
            (PaintNodesVisited, 4),
            (RemovalDamageSteps, 998),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// Change one text node's content: a text-only layout, no structural pass.
///
/// The row's IFC is re-measured — four calls for its four available spaces,
/// **one** shape (`shape_measure_ifc` 1, the rest `ifc_measure_cache_hits`):
/// the measure function used to bypass the cache for a dirty root on every
/// call, and now drops the root's old sizes once, at the start of the compute,
/// and reuses what it shapes itself. The calls were **0** before #878,
/// which was bug #878: the text sits in a wrapper inside the row, the
/// invalidation dropped the row's cached measure but marked no Taffy node the
/// compute would reach (the wrapper is detached from Taffy), so the compute
/// served the row's old size and a text that grew a line left its box a line
/// short. `invalidate_ifc_root` now marks the root.
#[test]
fn set_text_on_one_row() {
    let mut f = build(true);
    let t = f.texts[ROWS / 2];
    let s = frame(&mut f, |f| f.doc.set_text_content(t, " (changed text)"));
    expect(
        "set_text_content",
        &s,
        &[
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureCacheHits, 3),
            (IfcMeasureInvalidations, 3),
            (TaffyMeasureCalls, 4),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (PaintNodesVisited, 50),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// Resize the viewport by one pixel. No media query in the sheet changes its
/// answer and no rule uses a viewport unit, so **nothing is restyled**: the
/// cascade data is not rebuilt and no element is re-cascaded. Only layout
/// runs, and it re-measures every row at the new width.
///
/// No paint layout is built (`shape_ifc_build` 0, 40 until #3243): each row
/// is one line that fits either width, so its lines are the ones the new
/// width would break and place (`ifc::WidthKeep`).
///
/// It used to be a full-document restyle on every resize event (163 elements
/// cascaded, the stylist's cascade data rebuilt).
#[test]
fn resize_by_1px() {
    let mut f = build(true);
    f.doc.resolve_layout(VP.0 + 1.0, VP.1);
    let s = f.doc.tree.perf.end_frame();
    expect(
        "resize 1px",
        &s,
        &[
            (ShapeMeasureIfc, 40),
            (IfcMeasureCacheHits, 120),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 160),
        ],
    );
}

/// The same resize with the chips sized in `vw`: exactly the 40 chips restyle
/// (`viewport_unit_restyles`, one cascade each), and nothing else does. Their new widths re-size them
/// (`inline_block_computes`).
///
/// No paint layout is built (`shape_ifc_build` 0): a chip is 5vw, 40px at
/// 800 and 40.05px at 801, a row 800px then 801px, and each holds one line
/// that fits both widths, so it breaks and is placed the same at either
/// (`ifc::WidthKeep`, #3243). It was 40 (the rows, whose rounded width
/// moved) while paint broke at the rounded width plus a pixel of slack, and
/// 80 once it broke at the unrounded width and built again on any move of
/// it (#3202).
#[test]
fn resize_by_1px_with_viewport_units() {
    let mut f = build_with(ROWS, true, ".chip { width: 5vw; }");
    f.doc.resolve_layout(VP.0 + 1.0, VP.1);
    let s = f.doc.tree.perf.end_frame();
    expect(
        "resize 1px (vw chips)",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 40),
            (StyleNodesVisited, 40),
            (ViewportUnitRestyles, 40),
            (TaffyStyleSyncs, 40),
            (TaffyStyleChanges, 40),
            (ShapeMeasureIfc, 40),
            (ShapeAtomicInline, 40),
            (IfcMeasureCacheHits, 120),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 160),
            (InlineBlockComputes, 40),
        ],
    );
}
