//! Late class rules and swapped HTML views: restyling only what a change matches.

use super::helpers::static_page;
use crate as rinch;
use crate::app::perf_expect::*;
use crate::app::*;
use rinch_core::{Component, Signal};
use rinch_dom::perf::Counter::*;
use rinch_macros::rsx;

/// A sheet loaded after mount whose rule matches no element (#884): Stylo's
/// stylesheet invalidation names no element, so the frame resolves styles and
/// does nothing else — no cascade, no layout, no paint.
#[test]
fn late_class_rule_matching_nothing_restyles_nothing() {
    let mut app = static_page();
    let s = interaction(&mut app, |app| {
        let doc = app.doc.clone().unwrap();
        doc.borrow_mut()
            .load_css(".late { color: rgb(0, 0, 200); }");
    });
    expect_frame(
        "late rule matching nothing",
        &s,
        &[
            (StyleResolves, 1),
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (RepaintNone, 1),
        ],
    );
}

/// The app's sheet for [`html_view_swap_restyles_the_views_not_the_window`].
const MAIL_CSS: &str = "
    body { margin: 0; font-family: sans-serif; font-size: 14px; line-height: 20px; }
    .list { position: absolute; left: 0; top: 0; width: 300px; height: 600px; overflow-y: auto; }
    .mail-row { height: 20px; }
    .reader { position: absolute; left: 320px; top: 0; width: 460px; height: 400px; }
";

/// A mail app (#2636): a 200-row list, a reader showing one email in an
/// `HtmlView` keyed on it, and a footer with an app `<style>` of its own after
/// the reader in tree order, whose `:root` rule Stylo cannot bucket. Each
/// email's sheet is full of rules a browser applies to the whole page (`*`,
/// `:root`, `div`); the cleaner applies them inline.
fn mail_page() -> (RinchApp, Signal<usize>) {
    use crate::app::html_view_swap_2636_tests::DOCS;
    let which = Signal::new(0usize);
    let app = mount_settled(move |__scope: &mut RenderScope| {
        rsx! {
            div {
                style { {MAIL_CSS} }
                div { class: "list",
                    for i in 0..200usize {
                        div { key: i, class: "mail-row", {format!("mail {i}")} }
                    }
                }
                div { class: "reader",
                    for d in vec![which.get()] {
                        div { key: d,
                            {
                                rinch_html::HtmlView {
                                    document: DOCS[d].into(),
                                    ..Default::default()
                                }
                                .render(__scope, &[])
                            }
                        }
                    }
                }
                div { class: "footer",
                    style { ":root { --footer-gap: 4px; }" }
                }
            }
        }
    });
    (app, which)
}

/// Switching the reader to another email restyles the reader's new view and
/// what is in it, not the window (#2636).
///
/// Positive control: the new email's elements are cascaded and laid out
/// (`elements_cascaded`, `taffy_root_computes`). It used to be two
/// whole-window restyles (`full_restyles: 2`, `full_restyle_stylesheet: 2`,
/// 431 elements cascaded, every one on the page): the view's own `<style>`
/// left and came back with `:where(.rinch-html-view…)` rules Stylo cannot
/// bucket, and `sync_style_element_sheets` removed and re-added every
/// `<style>` sheet after the first change, so the footer's `:root` rule
/// re-invalidated the whole document too.
#[test]
fn html_view_swap_restyles_the_views_not_the_window() {
    let (mut app, which) = mail_page();
    let s = interaction(&mut app, |_| which.set(1));
    expect_frame(
        "html view swap",
        &s,
        &[
            // The new view and its document: the view, its `<style>` and
            // body, the document's elements and the keyed wrapper. The list
            // and the footer are not cascaded.
            (StyleResolves, 6),
            (ElementsCascaded, 13),
            (StyleNodesVisited, 23),
            (TaffyStyleSyncs, 13),
            (TaffyStyleChanges, 4),
            (ShapeMeasureIfc, 1),
            (ShapeIfcBuild, 1),
            (IfcMeasureInvalidations, 9),
            (IfcSignatureChanges, 1),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcScopedPasses, 1),
            (IfcScopeContainers, 6),
            (IfcScopeNodes, 9),
            // The `<style>`'s CSS text is hidden (`display: none`), so
            // it keeps a Taffy leaf; since text is born without one, the
            // leaf is made on its first layout (`text_leaf.rs`).
            (TextLeavesMade, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (AbsBoxesVisited, 2),
            (PaintFrames, 1),
            // #2734: a partial repaint of the reader, 189072 px. It was a full
            // one (`repaint_full_region_too_large`, 480000 px, 43 nodes
            // visited, 228 glyph hits): the relayout flipped every text box
            // on the page that had kept the box its lines gave it to `0x0`,
            // and named it, which tipped the damage over half the window.
            (RepaintPartial, 1),
            (DamageRects, 1),
            (RepaintedPx, 189072),
            (SurfacePx, 480000),
            (PaintNodesVisited, 8),
            (RemovalDamageSteps, 30),
            (StackingOrderBuilds, 2),
            (GlyphAtlasMisses, 4),
            (ClipMasks, 1),
            (ClipMaskPx, 191632),
            (EffectRuns, 3),
            (SignalNotifies, 2),
        ],
    );
}

/// A sheet loaded after mount whose rule matches the rows (#884): the rows are
/// restyled and repainted, nothing else.
#[test]
fn late_class_rule_restyles_and_repaints_what_it_matches() {
    let mut app = static_page();
    let s = interaction(&mut app, |app| {
        let doc = app.doc.clone().unwrap();
        doc.borrow_mut().load_css(".row { color: rgb(0, 0, 200); }");
    });
    expect_frame(
        "late rule matching the rows",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 10),
            (StyleNodesVisited, 13),
            (TaffyStyleSyncs, 10),
            (ShapeIfcBuild, 10),
            (IfcMeasureInvalidations, 10),
            (LayoutResolves, 1),
            (LayoutSkippedTextOnly, 1),
            (PaintFrames, 1),
            (RepaintPartial, 1),
            (DamageRects, 1),
            (RepaintedPx, 163200),
            (SurfacePx, 480000),
            (PaintNodesVisited, 12),
            (StackingOrderBuilds, 1),
            (GlyphAtlasHits, 50),
            (ClipMasks, 1),
            (ClipMaskPx, 164800),
            // 0 → 1 (#3314): the damage clip's mask is the size of the
            // damage, larger than any mask an earlier frame of this fixture
            // pooled, so a buffer grows to hold it.
            (PaintSurfaceAllocs, 1),
        ],
    );
}
