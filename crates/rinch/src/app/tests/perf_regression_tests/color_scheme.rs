//! A change of the preferred colour scheme in a window whose theme follows it
//! (#3277): one full restyle, not two (#3430).
//!
//! The scheme changes for this test's thread alone
//! (`color_scheme::this_thread`): the process's scheme is shared by every
//! test in the binary, and every window adopts it on its next frame.

#![cfg(feature = "theme")]

use super::helpers::static_page;
use crate::app::tests::perf_expect::*;
use crate::app::*;
use crate::color_scheme::{ColorScheme, this_thread};
use rinch_core::element::ThemeProviderProps;
use rinch_dom::perf::Counter::*;

fn following() -> ThemeProviderProps {
    ThemeProviderProps {
        follow_color_scheme: true,
        ..Default::default()
    }
}

/// The frame a change of scheme makes under a following theme, the same for
/// an owned and the global one. The page's text colour moves with the theme,
/// so every paragraph is shaped again (`shape_ifc_build` 210), as in any
/// theme change that recolours text.
///
/// The repaint is counted under `invalidated`: `adopt_color_scheme`
/// invalidates the previous frame before the theme does, and the first
/// reason is the one counted.
const SCHEME_CHANGE: &[(rinch_dom::perf::Counter, u64)] = &[
    (StyleResolves, 2),
    (ElementsCascaded, 216),
    (StyleNodesVisited, 427),
    (PseudoElementPasses, 432),
    // 2 → 1 (#3430).
    (FullRestyles, 1),
    // 2 → 1 (#3430).
    (FullRestyleTheme, 1),
    (FullStyleWalks, 1),
    (TaffyStyleSyncs, 216),
    (ShapeMeasureIfc, 210),
    (ShapeIfcBuild, 210),
    (TextLayoutsEvicted, 187),
    (ShapePaint, 1),
    (IfcMeasureInvalidations, 210),
    (LayoutResolves, 1),
    (IfcSetupPasses, 1),
    (IfcFullPasses, 1),
    (IfcFullTheme, 1),
    (TaffyRootComputes, 1),
    (TaffyMeasureCalls, 210),
    (AbsBoxesVisited, 2),
    (PaintFrames, 1),
    (RepaintFull, 1),
    (RepaintFullInvalidated, 1),
    (RepaintedPx, 480000),
    (SurfacePx, 480000),
    (PaintNodesVisited, 27),
    (StackingOrderBuilds, 1),
    (GlyphAtlasHits, 109),
    (GlyphAtlasMisses, 27),
    // Both clips are whole-pixel rects, full masks with no bytes (#3660;
    // `clip_mask_px` was 38 656).
    (ClipMasks, 2),
];

/// The frame after the scheme turns dark, in a window settled light.
fn scheme_turns_dark(app: &mut RinchApp) -> rinch_dom::perf::FrameStats {
    assert!(!app.color_scheme_owed(), "precondition: settled light");
    let _dark = this_thread::set(ColorScheme::Dark);
    let theme_before = app.theme_key();
    // What the main thread runs on a change of scheme
    // (`color_scheme::changed_on_main_thread`), drained before the frame.
    crate::theme_css::follow_color_scheme();
    let s = interaction(app, |app| {
        app.resolve_and_repaint(SIZE.0 as f32, SIZE.1 as f32);
    });
    let doc = app.doc.as_ref().expect("mounted");
    assert!(
        doc.borrow().prefers_dark_color_scheme(),
        "positive control: the document took the dark scheme"
    );
    assert_ne!(
        app.theme_key(),
        theme_before,
        "positive control: the theme was generated again"
    );
    s
}

/// The window's own theme follows the scheme (an embed context, a
/// `TestApp`): the Device's change and the regenerated theme are one restyle.
///
/// Both asked for one, for the theme reason, before the frame's walk: the
/// Device (`set_prefers_dark_color_scheme`) and then the theme
/// (`recompute_all_styles_full`). One walk served both (`full_style_walks`
/// 1, every element cascaded once), but `full_restyles` and
/// `full_restyle_theme` counted 2 (#3430).
#[test]
fn a_scheme_change_under_an_owned_following_theme_restyles_once() {
    let mut app = static_page();
    app.set_owned_theme_props(&following());
    settle(&mut app);
    let s = scheme_turns_dark(&mut app);
    expect_frame("scheme change, owned following theme", &s, SCHEME_CHANGE);
}

/// The thread-global theme follows the scheme (`App::theme`,
/// `update_theme`): the same, with the slot generated again by the main
/// thread's callback before the frame.
#[test]
fn a_scheme_change_under_the_global_following_theme_restyles_once() {
    /// The slot is this thread's: leave it as a new thread finds it, a
    /// panic's unwinding included.
    struct SlotReset;
    impl Drop for SlotReset {
        fn drop(&mut self) {
            crate::theme_css::update_theme(&ThemeProviderProps::default());
            rinch_core::set_current_theme(None);
        }
    }
    let _reset = SlotReset;
    crate::theme_css::update_theme(&following());
    let mut app = static_page();
    settle(&mut app);
    let s = scheme_turns_dark(&mut app);
    expect_frame("scheme change, global following theme", &s, SCHEME_CHANGE);
}
