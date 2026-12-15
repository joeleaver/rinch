//! The paint cull: the render target and dirty region a paint may skip
//! work outside of ([`set_dirty_region`], [`set_dirty_rects`]), and the
//! tests against them ([`can_show`], [`intersects_dirty_region`]).

use super::*;

/// The render target, and the rect outside which paint emits nothing.
///
/// Two rects rather than one because the two questions want different answers.
/// `target` is the window exactly, and a clip that contains it is removing only
/// discarded pixels. `cull` is `target` grown by [`INK_MARGIN_CSS_PX`], because
/// a node's layout box is not its ink: a `box-shadow`, an `outline`, or a text
/// run that overflows its own box all reach past the rect being tested, and
/// none of them are in it. Deriving both once, here, is what keeps the margin
/// out of the comparison sites — where it was a bare physical-pixel constant
/// that shrank to a third of its intended size on a 3x display.
#[derive(Clone, Copy)]
pub(super) struct Viewport {
    pub(super) target: Rect,
    pub(super) cull: Rect,
}

/// How far past the window a box may be and still paint ink inside it, in
/// **CSS** pixels — the units the thing it protects is authored in.
///
/// The framework's own largest shadow (`--rinch-shadow-xl`) reaches
/// `36 + 28 - 7 = 57` CSS px past its box, and `paint_box_shadow` stops
/// shorter than that again (`blur * 0.5 + spread`), so this clears it with
/// room. It is not a bound on what an *application* can author: a
/// `box-shadow: 0 0 200px` on a box 100px below the fold will be culled and
/// its shadow lost. Computing each node's true ink extent instead — which
/// `layer_bounds` knows how to do — costs more per frame than the cull saves,
/// which is why this is a margin and not a measurement.
pub(super) const INK_MARGIN_CSS_PX: f64 = 64.0;

/// Set the dirty region for incremental painting.
///
/// When set, `paint_node` will skip subtrees whose bounds are entirely
/// outside this rect, avoiding expensive glyph rasterization and path
/// operations for unchanged content. Set to `None` for full repaint.
pub fn set_dirty_region(region: Option<Rect>) {
    DIRTY_REGION.with(|v| *v.borrow_mut() = region.map(|r| vec![r]));
}

/// [`set_dirty_region`] for several rects: a node is painted when it touches
/// any of them. `None` means a full repaint; an empty slice culls everything.
pub fn set_dirty_rects(rects: Option<&[Rect]>) {
    DIRTY_REGION.with(|v| *v.borrow_mut() = rects.map(<[Rect]>::to_vec));
}

/// The part of the device that anything drawn right now can show on: the
/// render target, the clips the painter has open and the damage, intersected.
/// `None` when none of them bounds it (a `paint_subtree` with no clip open).
/// What a blurred `text-shadow` crops its mask to (#980).
#[cfg(feature = "software-renderer")]
pub(super) fn visible_device_rect() -> Option<Rect> {
    let mut r = VIEWPORT.with(|v| v.get().map(|vp| vp.target));
    let mut meet = |b: Rect| r = Some(r.map_or(b, |a| a.intersect(b)));
    if let Some(c) = open_clip_cull() {
        meet(c);
    }
    let damage = DIRTY_REGION.with(|v| {
        v.borrow().as_ref().map(|rects| {
            rects.iter().fold(Rect::ZERO, |acc: Rect, d| {
                if acc.area() == 0.0 { *d } else { acc.union(*d) }
            })
        })
    });
    if let Some(d) = damage {
        meet(d);
    }
    r
}

/// Whether `rect` (shape space, placed on the device by `transform`) can put
/// anything on screen this paint: [`intersects_dirty_region`] for its device
/// bounding box. What an image must pass to count in `image_draws` (#2769).
pub(super) fn can_show(transform: Affine, rect: Rect) -> bool {
    let d = transform.transform_rect_bbox(rect);
    d.width() > 0.0
        && d.height() > 0.0
        && intersects_dirty_region(d.x0, d.y0, d.width(), d.height())
}

/// Check whether a node rect can put anything on screen this paint: it must
/// touch the dirty region (always, on a full repaint), the window's cull rect,
/// and the cull rect of the clips the painter has open ([`CLIP_CULL`], #910).
pub(super) fn intersects_dirty_region(x: f64, y: f64, w: f64, h: f64) -> bool {
    if !intersects_dirty_region_unclipped(x, y, w, h) {
        return false;
    }
    // …and against every clip the painter has open (#910). A scroller's rows
    // below its viewport are on the window and, often, inside the dirty rect —
    // and are clipped away all the same, so drawing them is work with no
    // output. See [`ClipTrackingPainter`].
    open_clip_cull()
        .is_none_or(|clip| x < clip.x1 && x + w > clip.x0 && y < clip.y1 && y + h > clip.y0)
}

/// [`intersects_dirty_region`] without the open clips: the bounds of a
/// partial repaint's damage and the render target only. Asked of a
/// `position: fixed` entry before the clips it escapes are popped (#549).
pub(super) fn intersects_dirty_region_unclipped(x: f64, y: f64, w: f64, h: f64) -> bool {
    let inside_dirty = DIRTY_REGION.with(|v| {
        let guard = v.borrow();
        match guard.as_ref() {
            None => true, // No dirty region → full repaint, paint everything
            Some(rects) => rects
                .iter()
                .any(|dr| x < dr.x1 && x + w > dr.x0 && y < dr.y1 && y + h > dr.y0),
        }
    });
    if !inside_dirty {
        return false;
    }

    // …and the same test against the render target, which is a dirty region
    // that is always there. A node that falls entirely off the window cannot
    // be seen however clean the frame is, and on the GPU path it is not free
    // to emit: vello culls invisible paths in its coarse stage, but it has
    // already flattened every one of them on the way there.
    //
    // The library screen is the case that motivated this. Its scroller holds
    // all 25 songs whether or not they are on screen, and it carries three
    // bottom sheets parked below the fold, so a frame mid-fling was handing
    // vello 793 glyphs to draw about 240 of, 82 text runs for 28, and 41 clip
    // layers for 21. On the moto g stylus 5G (Adreno 619, 1080x2460) that
    // costs 1.4ms of a 17.8ms frame — measured by waiting on vello's own
    // submission before any swapchain image is involved, which is card K42's
    // technique and the only one that has not lied about this pipeline yet.
    // See card K43.
    //
    // The rect this tests against is deliberately larger than the window; see
    // [`INK_MARGIN_CSS_PX`] for how much larger and why a box's layout rect is
    // not the last word on where it puts ink.
    VIEWPORT.with(|v| match v.get() {
        None => true,
        Some(vp) => x < vp.cull.x1 && x + w > vp.cull.x0 && y < vp.cull.y1 && y + h > vp.cull.y0,
    })
}
