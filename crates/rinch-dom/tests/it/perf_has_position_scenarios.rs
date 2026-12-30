//! What a child-list change costs the `:has()` position hook (#3580,
//! `style_resolution/relative_position.rs`): a list of rows under a `:has()`
//! that reads a row's position, changed one row at a time, each frame
//! asserted whole (`support/perf_expect.rs`, #877's contract).
//!
//! The list is the anchor (`.list:has(> .row:first-child.hot)`), so matching
//! it leaves every row flagged as searched, and a change can reach it from
//! any row. Only the rows whose position the change moved are run through
//! the relative-selector invalidator: for `:first-child` the row that was or
//! becomes first, for `:last-child` the one that was or becomes last, for
//! `:nth-child()` the rows after the change, for `:nth-last-child()` those
//! before it. Before #3580 every searched row was, on every change: a
//! 100-row list paid about 200 `relative_invalidations` per row appended,
//! and building it was quadratic.

use crate::perf_regression_scenarios::{doc_with, el};
use crate::support::perf_expect::expect;
use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::perf::{Counter::*, FrameStats};

const VP: (f32, f32) = (800.0, 600.0);
const ROWS: usize = 100;

/// A list of [`ROWS`] rows under `has`, a `:has()` on the list, laid out
/// once. Answers the list and its rows.
fn list(has: &str) -> (RinchDocument, NodeId, Vec<NodeId>) {
    list_with(&format!("{has} {{ color: rgb(255, 0, 0); }}"))
}

/// [`list`] under the rules `css`.
fn list_with(css: &str) -> (RinchDocument, NodeId, Vec<NodeId>) {
    let mut doc = doc_with(&format!(".row {{ height: 2px; }} {css}"));
    let body = doc.body();
    let list = el(&mut doc, body, "div", "list");
    let rows = (0..ROWS)
        .map(|_| el(&mut doc, list, "div", "row"))
        .collect();
    doc.resolve_layout(VP.0, VP.1);
    doc.tree.perf.reset();
    (doc, list, rows)
}

fn frame(doc: &mut RinchDocument) -> FrameStats {
    doc.resolve_layout(VP.0, VP.1);
    doc.tree.perf.end_frame()
}

/// A row appended under `:first-child`: no row's first-ness moved, so the
/// hook runs nothing. The one run is the insertion's own, the new row. The
/// row before it is not run too (#4002): put last, the new row parts no two
/// neighbours a `:has()` could have read across.
#[test]
fn a_row_appended_under_a_first_child_has() {
    let (mut doc, list, _) = list(".list:has(> .row:first-child.hot)");
    el(&mut doc, list, "div", "row");
    let s = frame(&mut doc);
    expect(
        "append, :first-child",
        &s,
        &[
            (StyleResolves, 2),
            (ElementsCascaded, 3),
            (StyleNodesVisited, 3),
            (RelativeInvalidations, 1),
            (TaffyStyleSyncs, 3),
            (TaffyStyleChanges, 1),
            (IfcMeasureInvalidations, 1),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcScopedPasses, 1),
            (IfcScopeContainers, 2),
            (IfcScopeNodes, 102),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
        ],
    );
}

/// A row inserted at the top under `:first-child`: the row that was first
/// is run through the invalidator, and nothing else.
#[test]
fn a_row_prepended_under_a_first_child_has() {
    let (mut doc, list, rows) = list(".list:has(> .row:first-child.hot)");
    let row = doc.create_element("div");
    doc.set_attribute(row, "class", "row");
    doc.insert_before(list, row, rows[0]);
    let s = frame(&mut doc);
    expect(
        "prepend, :first-child",
        &s,
        &[
            (StyleResolves, 2),
            (ElementsCascaded, 3),
            (StyleNodesVisited, 3),
            (RelativeInvalidations, 3),
            (TaffyStyleSyncs, 3),
            (TaffyStyleChanges, 1),
            (IfcMeasureInvalidations, 1),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcScopedPasses, 1),
            (IfcScopeContainers, 2),
            (IfcScopeNodes, 102),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
        ],
    );
}

/// The first row removed under `:first-child`: the row that becomes first.
#[test]
fn the_first_row_removed_under_a_first_child_has() {
    let (mut doc, list, rows) = list(".list:has(> .row:first-child.hot)");
    doc.remove_child(list, rows[0]);
    let s = frame(&mut doc);
    expect(
        "remove first, :first-child",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 3),
            (StyleNodesVisited, 3),
            (RelativeInvalidations, 3),
            (TaffyStyleSyncs, 3),
            (IfcMeasureInvalidations, 1),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcScopedPasses, 1),
            (IfcScopeContainers, 1),
            (IfcScopeNodes, 100),
            (TaffyRootComputes, 1),
            (RemovalDamageSteps, 1),
        ],
    );
}

/// A row appended under `:last-child`: the row that was last.
#[test]
fn a_row_appended_under_a_last_child_has() {
    let (mut doc, list, _) = list(".list:has(> .row:last-child.hot)");
    el(&mut doc, list, "div", "row");
    let s = frame(&mut doc);
    expect(
        "append, :last-child",
        &s,
        &[
            (StyleResolves, 2),
            (ElementsCascaded, 3),
            (StyleNodesVisited, 3),
            (RelativeInvalidations, 3),
            (TaffyStyleSyncs, 3),
            (TaffyStyleChanges, 1),
            (IfcMeasureInvalidations, 1),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcScopedPasses, 1),
            (IfcScopeContainers, 2),
            (IfcScopeNodes, 102),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
        ],
    );
}

/// A row appended under `:nth-child()`: no row before it moved.
#[test]
fn a_row_appended_under_an_nth_child_has() {
    let (mut doc, list, _) = list(".list:has(> .row:nth-child(3).hot)");
    el(&mut doc, list, "div", "row");
    let s = frame(&mut doc);
    expect(
        "append, :nth-child",
        &s,
        &[
            (StyleResolves, 2),
            (ElementsCascaded, 2),
            (StyleNodesVisited, 2),
            (RelativeInvalidations, 1),
            (TaffyStyleSyncs, 2),
            (TaffyStyleChanges, 1),
            (IfcMeasureInvalidations, 1),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcScopedPasses, 1),
            (IfcScopeContainers, 2),
            (IfcScopeNodes, 102),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
        ],
    );
}

/// A row inserted at the top under `:nth-last-child()`: no row after it
/// moved, counted from the end.
#[test]
fn a_row_prepended_under_an_nth_last_child_has() {
    let (mut doc, list, rows) = list(".list:has(> .row:nth-last-child(3).hot)");
    let row = doc.create_element("div");
    doc.set_attribute(row, "class", "row");
    doc.insert_before(list, row, rows[0]);
    let s = frame(&mut doc);
    expect(
        "prepend, :nth-last-child",
        &s,
        &[
            (StyleResolves, 2),
            (ElementsCascaded, 102),
            (StyleNodesVisited, 102),
            (RelativeInvalidations, 1),
            (TaffyStyleSyncs, 102),
            (TaffyStyleChanges, 1),
            (IfcMeasureInvalidations, 1),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcScopedPasses, 1),
            (IfcScopeContainers, 2),
            (IfcScopeNodes, 102),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
        ],
    );
}

/// A row prepended under an `:nth-child(… of S)` in an ordinary rule, with
/// no `:has()` anywhere: the `of S` flag on the list must not send the
/// position hook through the rows (#3598). Nothing is examined.
#[test]
fn a_row_prepended_under_an_nth_of_rule_without_has() {
    let (mut doc, list, rows) = list(".row:nth-child(odd of .row)");
    let row = doc.create_element("div");
    doc.set_attribute(row, "class", "row");
    doc.insert_before(list, row, rows[0]);
    let s = frame(&mut doc);
    expect(
        "prepend, of S without :has()",
        &s,
        &[
            (StyleResolves, 2),
            (ElementsCascaded, 101),
            (StyleNodesVisited, 101),
            (TaffyStyleSyncs, 101),
            (TaffyStyleChanges, 1),
            (IfcMeasureInvalidations, 1),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcScopedPasses, 1),
            (IfcScopeContainers, 2),
            (IfcScopeNodes, 102),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
        ],
    );
}

/// A row prepended under an `:nth-child(… of S)` in an ordinary rule beside
/// an unrelated `:has()`: no `:has()` argument holds an `of S`, so the
/// position hook walks no row, as with no `:has()` at all (#3605; it walked
/// the 100 rows after the change before).
#[test]
fn a_row_prepended_under_an_nth_of_rule_beside_an_unrelated_has() {
    let (mut doc, list, rows) = list_with(
        ".row:nth-child(odd of .row) { color: rgb(255, 0, 0); } \
         .other:has(> .x) { color: rgb(0, 0, 255); }",
    );
    let row = doc.create_element("div");
    doc.set_attribute(row, "class", "row");
    doc.insert_before(list, row, rows[0]);
    let s = frame(&mut doc);
    expect(
        "prepend, of S beside an unrelated :has()",
        &s,
        &[
            (StyleResolves, 2),
            (ElementsCascaded, 101),
            (StyleNodesVisited, 101),
            (TaffyStyleSyncs, 101),
            (TaffyStyleChanges, 1),
            (IfcMeasureInvalidations, 1),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcScopedPasses, 1),
            (IfcScopeContainers, 2),
            (IfcScopeNodes, 102),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
        ],
    );
}

/// A row appended under a `:has()` whose `of S` counts from the start, beside
/// a plain `:nth-last-child()` that flags the list as counting from the end:
/// no row before the append moved in `S`, so none is run through the
/// invalidator (#3605; before, all 100 were, for 202
/// `relative_invalidations`).
#[test]
fn a_row_appended_under_an_nth_of_has_beside_a_plain_nth_last_child() {
    let (mut doc, list, _) = list_with(
        ".list:has(> .row:nth-child(odd of .hot)) { color: rgb(255, 0, 0); } \
         .row:nth-last-child(2) { color: rgb(0, 0, 255); }",
    );
    el(&mut doc, list, "div", "row");
    let s = frame(&mut doc);
    expect(
        "append, of S :has() beside :nth-last-child",
        &s,
        &[
            (StyleResolves, 2),
            (ElementsCascaded, 102),
            (StyleNodesVisited, 102),
            (RelativeInvalidations, 1),
            (TaffyStyleSyncs, 102),
            (TaffyStyleChanges, 1),
            (IfcMeasureInvalidations, 1),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcScopedPasses, 1),
            (IfcScopeContainers, 2),
            (IfcScopeNodes, 102),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
        ],
    );
}

/// The control for the two above: under a `:has()` whose `of S` counts from
/// the end, an append moves every row before it, and all 100 are run.
#[test]
fn a_row_appended_under_an_nth_last_of_has() {
    let (mut doc, list, _) = list(".list:has(> .row:nth-last-child(odd of .hot))");
    el(&mut doc, list, "div", "row");
    let s = frame(&mut doc);
    expect(
        "append, nth-last of S :has()",
        &s,
        &[
            (StyleResolves, 2),
            (ElementsCascaded, 102),
            (StyleNodesVisited, 102),
            (RelativeInvalidations, 201),
            (TaffyStyleSyncs, 102),
            (TaffyStyleChanges, 1),
            (IfcMeasureInvalidations, 1),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcScopedPasses, 1),
            (IfcScopeContainers, 2),
            (IfcScopeNodes, 102),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
        ],
    );
}
