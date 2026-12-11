//! Performance regression scenarios for text writes at the shell (#3313):
//! what a reactive figure costs when its new text measures as the old one
//! did, and when it does not, driven the way the desktop loop drives them.
//!
//! Same contract and harness as `perf_regression_tests.rs` (`perf_expect`):
//! whole frames, every non-timing counter exact, unlisted counters `0`, each
//! scenario with a positive control that it did what it names. The
//! document-level scenarios are
//! `crates/rinch-dom/tests/it/perf_text_cutoff_scenarios.rs`.

use super::perf_expect::*;
use super::*;
use crate as rinch;
use rinch_core::Signal;
use rinch_dom::perf::Counter::*;
use rinch_macros::rsx;

const CARDS: usize = 24;

const CSS: &str = "
    body { font-family: sans-serif; font-size: 14px; line-height: 20px; margin: 0; }
    .grid { display: grid; grid-template-columns: repeat(6, minmax(0, 1fr)); gap: 8px; }
    .card { display: flex; flex-direction: column; padding: 4px; }
    .fig { font-size: 20px; line-height: 24px; }
";

/// "08:45" and "08:54" measure the same in Inter; "108:45:10" does not.
fn clock(tick: u32) -> &'static str {
    match tick {
        0 => "08:45",
        t if t % 2 == 1 => "08:54",
        _ => "08:45",
    }
}

/// A dashboard of `CARDS` cards, each a label and a clock that follows
/// `tick`, settled; then one tick, which arms every clock's measure log (a
/// figure's first write takes the compute). Returns the app and the tick.
fn mount_dashboard(wide: Signal<bool>) -> (RinchApp, Signal<u32>) {
    let tick = Signal::new(0u32);
    let cards: Vec<usize> = (0..CARDS).collect();
    let mut app = mount_settled(move |__scope: &mut RenderScope| {
        rsx! {
            div {
                style { {CSS} }
                div { class: "grid",
                    for i in cards.clone() {
                        div { key: i, class: "card",
                            div { {format!("Metric {i}")} }
                            div { class: "fig",
                                {move || if i == 0 && wide.get() {
                                    "108:45:10".to_string()
                                } else {
                                    clock(tick.get()).to_string()
                                }}
                            }
                        }
                    }
                }
            }
        }
    });
    interaction(&mut app, |_| tick.set(1));
    settle(&mut app);
    (app, tick)
}

/// The text of every `.fig`, in document order: the positive control.
fn figures(app: &RinchApp) -> Vec<String> {
    use rinch_core::dom::{DomContent, NodeId};
    let d = app.doc.as_ref().unwrap().borrow();
    let ids: Vec<u64> = d.tree.nodes.iter().map(|(id, _)| id).collect();
    ids.into_iter()
        .filter(|&id| d.get_attribute(NodeId(id), "class").as_deref() == Some("fig"))
        .filter_map(|id| d.text_content(NodeId(id)))
        .collect()
}

/// Every clock ticks at its width: each write is checked against its box's
/// measures and lays nothing out above it, and only the clocks' lines are
/// built again. Before #3313 the tick was a root compute
/// (`taffy_root_computes` 1 → 0, `layout_skipped_text_only` 0 → 1), and each
/// root's measures were forgotten three times over
/// (`ifc_measure_invalidations` 72 → 24). The measures and the paint are
/// the same.
#[test]
fn a_dashboard_tick_at_the_clocks_widths_lays_out_no_box() {
    let (mut app, tick) = mount_dashboard(Signal::new(false));
    let s = interaction(&mut app, |_| tick.set(2));
    assert!(
        figures(&app).iter().all(|f| f == "08:45"),
        "positive control"
    );
    expect_frame(
        "every clock ticks at its width",
        &s,
        &[
            (ShapeMeasureIfc, 92),
            (ShapeIfcBuild, 24),
            (IfcMeasureCacheHits, 188),
            (IfcMeasureInvalidations, 24),
            (LayoutResolves, 1),
            (LayoutSkippedTextOnly, 1),
            (TextWritesCutOff, 24),
            (TaffyMeasureCalls, 280),
            (PaintFrames, 1),
            (RepaintPartial, 1),
            (DamageRects, 1),
            (RepaintedPx, 169600),
            (SurfacePx, 480000),
            (PaintNodesVisited, 75),
            (StackingOrderBuilds, 1),
            (GlyphAtlasHits, 326),
            (ClipMasks, 1),
            (ClipMaskPx, 172800),
            (EffectRuns, 24),
            (SignalNotifies, 1),
        ],
    );
}

/// One clock grows: its answers change, so the compute runs; the others,
/// at their widths, are still cut off (a compute does not lay out what is
/// not dirty). Against the unchecked path only `ifc_measure_invalidations`
/// moves (72 → 24) and the two outcomes are counted.
#[test]
fn a_clock_that_grows_lays_out_again() {
    let wide = Signal::new(false);
    let (mut app, tick) = mount_dashboard(wide);
    let s = interaction(&mut app, |_| {
        wide.set(true);
        tick.set(2);
    });
    assert_eq!(figures(&app)[0], "108:45:10", "positive control");
    expect_frame(
        "one clock grows",
        &s,
        &[
            (ShapeMeasureIfc, 92),
            (ShapeIfcBuild, 24),
            (IfcMeasureCacheHits, 188),
            (IfcMeasureInvalidations, 24),
            (LayoutResolves, 1),
            (TextWritesCutOff, 23),
            (TextWritesRelaidOut, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 280),
            (PaintFrames, 1),
            (RepaintPartial, 1),
            (DamageRects, 1),
            (RepaintedPx, 169600),
            (SurfacePx, 480000),
            (PaintNodesVisited, 75),
            (StackingOrderBuilds, 1),
            (GlyphAtlasHits, 322),
            (GlyphAtlasMisses, 8),
            (ClipMasks, 1),
            (ClipMaskPx, 172800),
            (EffectRuns, 24),
            (SignalNotifies, 2),
        ],
    );
}
