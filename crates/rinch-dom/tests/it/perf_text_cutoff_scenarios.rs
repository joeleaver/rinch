//! What a text write costs when its box keeps its size, and when it does
//! not (#3313, `layout_engine/text_cutoff.rs`): one scenario per outcome of
//! the check, on a dashboard of figures, each frame asserted whole
//! (`support/perf_expect.rs`, #877's contract).
//!
//! A write to a figure whose box can be checked is measured again under the
//! questions its box was asked in the last compute. Same answers: nothing
//! above the box is laid out (`text_writes_cut_off`, no
//! `taffy_root_computes`), and only its lines are built again
//! (`layout_skipped_text_only`). Any answer changed: the compute runs as it
//! did before (`text_writes_relaid_out`), served the answers the check took.
//! A figure's first write arms its box's log and takes the compute.
//!
//! The figures are clocks, set in the bundled Inter (`doc_with`): "08:45"
//! and "08:54" measure the same on any host. The answers are compared
//! exactly, so a figure whose new text differs by a kerning pair (Inter kerns
//! a digit before "%") is laid out again, sub-pixel as the change is: the
//! cards' grid asks each figure its min-content width.

use crate::perf_regression_scenarios::{doc_with, el, text};
use crate::support::perf_expect::expect;
use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::perf::Counter::*;

const VP: (f32, f32) = (1180.0, 1060.0);
const CARDS: usize = 72;

/// A dashboard: a grid of cards, each a column of a label and a figure.
/// Laid out twice and every figure written once, which arms their logs.
fn dashboard() -> (RinchDocument, Vec<NodeId>) {
    let mut doc = doc_with(
        ".grid { display: grid; grid-template-columns: repeat(6, minmax(0, 1fr)); gap: 8px; }
         .card { display: flex; flex-direction: column; padding: 4px; }
         .fig { font-size: 20px; line-height: 24px; }",
    );
    let body = doc.body();
    let grid = el(&mut doc, body, "div", "grid");
    let mut figures = Vec::new();
    for i in 0..CARDS {
        let card = el(&mut doc, grid, "div", "card");
        let label = el(&mut doc, card, "div", "");
        text(&mut doc, label, &format!("Metric {i}"));
        let fig = el(&mut doc, card, "div", "fig");
        figures.push(text(&mut doc, fig, "08:45"));
    }
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    for &f in &figures {
        doc.set_text_content(f, "08:54");
    }
    doc.resolve_layout(VP.0, VP.1);
    doc.tree.perf.reset();
    (doc, figures)
}

fn frame(doc: &mut RinchDocument) -> rinch_dom::perf::FrameStats {
    doc.resolve_layout(VP.0, VP.1);
    doc.tree.perf.end_frame()
}

/// One clock rewritten at its width: its box is measured again
/// under the questions it was asked, every answer is the same, and nothing
/// is laid out; its lines are built again. Before #3313 this was a root
/// compute (`taffy_root_computes` 1 → 0), which ran every ancestor's
/// algorithm again and read every box back; the measures are the same ten
/// (the check asks what the compute asked), and the root's measures are
/// forgotten once rather than three times over.
#[test]
fn a_figure_rewritten_at_its_width_lays_out_nothing_above_it() {
    let (mut doc, figures) = dashboard();
    doc.set_text_content(figures[7], "08:45");
    let s = frame(&mut doc);
    expect(
        "one figure, same width",
        &s,
        &[
            (ShapeMeasureIfc, 3),
            (ShapeIfcBuild, 1),
            (IfcMeasureCacheHits, 7),
            (IfcMeasureInvalidations, 1),
            (LayoutResolves, 1),
            (LayoutSkippedTextOnly, 1),
            (TextWritesCutOff, 1),
            (TaffyMeasureCalls, 10),
        ],
    );
}

/// Every figure rewritten in one frame, all at their widths: each is checked,
/// none lays anything out. Before #3313: one root compute, the same 720
/// measures, and 216 measure invalidations.
#[test]
fn every_figure_rewritten_at_its_width_lays_out_nothing() {
    let (mut doc, figures) = dashboard();
    for &f in &figures {
        doc.set_text_content(f, "08:45");
    }
    let s = frame(&mut doc);
    expect(
        "every figure, same width",
        &s,
        &[
            (ShapeMeasureIfc, 216),
            (ShapeIfcBuild, 72),
            (IfcMeasureCacheHits, 504),
            (IfcMeasureInvalidations, 72),
            (LayoutResolves, 1),
            (LayoutSkippedTextOnly, 1),
            (TextWritesCutOff, 72),
            (TaffyMeasureCalls, 720),
        ],
    );
}

/// A figure that grows: its answers change, so the compute runs, at what it
/// cost before #3313. The check's one measure is the compute's first: the
/// box's cache is given it, and the root keeps the size it measured.
#[test]
fn a_figure_that_grows_is_laid_out_again() {
    let (mut doc, figures) = dashboard();
    doc.set_text_content(figures[7], "108:45:10");
    let s = frame(&mut doc);
    expect(
        "one figure grows",
        &s,
        &[
            (ShapeMeasureIfc, 3),
            (ShapeIfcBuild, 1),
            (IfcMeasureCacheHits, 7),
            (IfcMeasureInvalidations, 1),
            (LayoutResolves, 1),
            (TextWritesRelaidOut, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 10),
        ],
    );
}
