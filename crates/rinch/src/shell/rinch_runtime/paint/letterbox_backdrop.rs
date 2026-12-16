// ── #354: the GPU compositor covers the whole punched box ────────────────
//
// Paint cuts the hole over a viewport's entire layout box; the compositor
// aspect-fits the frame inside it. Whatever the compositor does not draw in
// that box is background-removed *and* frame-free — see-through to the desktop
// on a transparent window. The GPU backend therefore draws a black backdrop
// layer under the frame, the way a browser paints `<video>` bars, from the
// compositor rather than from the element (this backend draws the video *under*
// the UI, so an opaque element background would hide the frame outright).

use super::gpu::{black_backdrop_layer, radii_at_shared_corners};
use super::*;

/// The GPU compositor draws `composite_layers` in order, so the backdrop
/// must cover the **whole box** (not the fitted rect) and carry the frame
/// layer's radii and clip, or the bars are unpainted or the corners square.
///
/// `paint_gpu` itself needs a device and a window, so this covers the one
/// part of it that is pure geometry. It is compiled in every configuration
/// (see `black_backdrop_layer`'s `cfg`), so the default `cargo test` — which
/// builds the software backend — still guards the GPU path's shape.
#[test]
fn gpu_backdrop_layer_covers_the_whole_box_with_black() {
    let box_viewport = (10.0, 20.0, 200.0, 100.0);
    let radii = [8.0, 8.0, 8.0, 8.0];
    let clip = Some((0.0, 0.0, 400.0, 300.0));
    let layer = black_backdrop_layer(box_viewport, radii, clip);

    assert_eq!(
        layer.viewport, box_viewport,
        "the backdrop covers the punched box, not the fitted rect (#354)"
    );
    assert_eq!(layer.border_radius, radii, "and the viewport's corners");
    assert_eq!(layer.clip_rect, clip, "and its ancestors' clipping");
    assert_eq!(
        (layer.width, layer.height),
        (1, 1),
        "one texel is enough — every sample of a 1x1 texture is that texel"
    );
    assert_eq!(
        layer.pixels,
        vec![0, 0, 0, 255],
        "opaque black, so the bars are covered rather than see-through"
    );
}

/// The radii reported for a viewport belong to its *clipping ancestor*, so
/// they only describe corners the two rects share. The UI Zoo shape — a
/// video filling the top of a card whose lower half is the controls bar —
/// is the one that bites: rounding the viewport's bottom edge carves a
/// notch out of the middle of the card that nothing then fills.
#[test]
fn only_corners_shared_with_the_clip_keep_their_radius() {
    let card = Some((0.0, 0.0, 200.0, 300.0));
    // The video occupies the card's top 100px: top corners are real, the
    // bottom edge runs through the middle of the card.
    assert_eq!(
        radii_at_shared_corners((0.0, 0.0, 200.0, 100.0), card, [8.0; 4]),
        [8.0, 8.0, 0.0, 0.0],
        "the bottom corners are not corners — rounding them would cut a \
         see-through notch mid-card (#354)"
    );
    // A viewport filling its clip keeps every corner.
    assert_eq!(
        radii_at_shared_corners((0.0, 0.0, 200.0, 300.0), card, [8.0; 4]),
        [8.0; 4]
    );
    // Floating in the middle of the clip: no corner is shared.
    assert_eq!(
        radii_at_shared_corners((50.0, 50.0, 100.0, 100.0), card, [8.0; 4]),
        [0.0; 4]
    );
    // No clip rect: nothing to compare against, so take the radii as given.
    assert_eq!(
        radii_at_shared_corners((0.0, 0.0, 200.0, 100.0), None, [8.0; 4]),
        [8.0; 4]
    );
    // A pixel of slop, because both rects are truncated from the same
    // layout floats.
    assert_eq!(
        radii_at_shared_corners((1.0, 0.0, 199.0, 300.0), card, [8.0; 4]),
        [8.0; 4]
    );
}
