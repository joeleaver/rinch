//! Painting the whole document: [`paint_document`], and the software
//! renderer's partial frame, [`paint_document_damage`], which paints a
//! frame's damage one rect at a time (#3312).
//!
//! Both are one painted frame on every per-frame clock (text residency, the
//! raster and background-tile caches, SVG rasters, minified images) however
//! many passes the frame takes: [`begin_frame`] and [`end_frame`] run once,
//! [`paint_pass`] once per pass.

use super::*;

/// Paint the entire document using a Painter.
///
/// `scale` is the DPI scale factor (1.0 = 96dpi).
///
/// `viewport` is the viewport size in **logical (CSS) pixels** — the layout
/// viewport, which is what every caller already has to hand. The parameter was
/// documented as *physical* and then ignored, so the two never disagreed about
/// anything; card K43 gave it a job (it is now the rect outside which nothing
/// is drawn) and the unit had to be settled. Logical, because that is what
/// `logical_size()` returns at every desktop, DevTools and Android call site,
/// and because `embed` — the one caller that passed physical — is a one-line
/// change rather than a fleet of them.
///
/// Passing a zero in either axis means "no target", and disables the cull and
/// the covers-the-window clip elision rather than culling the whole document.
pub fn paint_document(
    tree: &NodeTree,
    painter: &mut dyn Painter,
    scale: f64,
    viewport: (f32, f32),
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<Brush>,
) {
    begin_frame(tree, scale, viewport);
    paint_pass(tree, painter, scale, font_cx, layout_cx);
    end_frame(tree, scale, layout_cx);
}

/// Paint a partial software frame: each of `damage`'s rects in a pass of its
/// own, under a damage clip of that rect alone (#3312).
///
/// The caller has cleared the rects (they are disjoint, so clearing them all
/// first is clearing each before its pass). Every pass walks the tree pruned
/// to its rect ([`set_dirty_rects`]) and draws through
/// [`TinySkiaPainter::push_damage_clip`](crate::paint::skia_painter::TinySkiaPainter::push_damage_clip) of that rect. The frame's other
/// state is set up once, with the dirty region the whole damage, and the
/// dirty region is `None` again when this returns.
///
/// Why passes, and not one walk through one clip of every rect's union: a
/// dashboard's tick damages dozens of small, scattered rects, and one clip of
/// all of them is a mask whose bounds are most of the window. Every
/// `overflow: hidden` box or rounded panel the walk enters then filled and
/// intersected a mask the size of its own box (#3314: 3.5 Mpx a frame at
/// 1180×1060). A pass's clip is one small rect, and a clip that covers it
/// changes nothing and makes no mask at all ([`Painter::push_clip`]'s #907
/// skip), so only a clip whose edge crosses the rect works, over the rect.
///
/// The pixels are those of one walk through the union, which are those of
/// a full repaint wherever #1007 makes them so: a pixel in rect `i` is
/// written only by pass `i`, by the same draws in the same order, through
/// masks holding the same coverage there. What reads back pixels (a
/// `backdrop-filter`'s backdrop, `backdrop::grow_damage`) has its reach in
/// the damage already, and rects that overlap are merged, so a read lies in
/// the rect of the pass that makes it.
#[cfg(feature = "software-renderer")]
pub fn paint_document_damage(
    tree: &NodeTree,
    painter: &mut skia_painter::TinySkiaPainter,
    scale: f64,
    viewport: (f32, f32),
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<Brush>,
    damage: &DamageRegion,
) {
    if damage.is_empty() {
        return;
    }
    set_dirty_rects(Some(damage.rects()));
    begin_frame(tree, scale, viewport);
    for (i, rect) in damage.rects().iter().enumerate() {
        set_dirty_rects(Some(std::slice::from_ref(rect)));
        // Not a plain `push_clip`: a box inside the damage has to be drawn
        // the way the full repaint draws it (#1007).
        painter.push_damage_clip(&damage.rect_region(i));
        paint_pass(tree, painter, scale, font_cx, layout_cx);
        painter.pop_layer();
    }
    set_dirty_rects(Some(damage.rects()));
    end_frame(tree, scale, layout_cx);
    set_dirty_region(None);
}

/// What a painted frame does once before its first pass.
fn begin_frame(tree: &NodeTree, scale: f64, viewport: (f32, f32)) {
    // The window, in the physical pixels paint works in, plus the margin the
    // cull tests against. Nothing outside the second is emitted; see
    // [`intersects_dirty_region`] and [`INK_MARGIN_CSS_PX`].
    //
    // A zero in either axis means "no target given" and disables both the cull
    // and the covers-the-window elision, rather than culling everything.
    VIEWPORT.with(|v| {
        v.set(if viewport.0 > 0.0 && viewport.1 > 0.0 {
            let target = Rect::new(
                0.0,
                0.0,
                viewport.0 as f64 * scale,
                viewport.1 as f64 * scale,
            );
            Some(Viewport {
                target,
                cull: target.inflate(INK_MARGIN_CSS_PX * scale, INK_MARGIN_CSS_PX * scale),
            })
        } else {
            None
        })
    });
    viewport_frames::expect_erases(tree.paint_features.viewports);
    // One painted frame on text residency's clock, with what it repaints:
    // the roots this frame would have drawn and does not reach are the ones
    // that left the view (`crate::text_residency`).
    DIRTY_REGION.with(|d| tree.text_residency.begin_frame(d.borrow().as_deref()));
    // Kept rasters a change made stale (#2719), for a caller that paints
    // before it drains the change lists; the shell drains first, and
    // `consume_paint_dirty` has already done this.
    raster_cache::invalidate(tree);
    tree.damage
        .raster_serial
        .set(tree.damage.raster_serial.get() + 1);
    // One painted frame on the background-tile cache's clock: tiles unused
    // for a while are forgotten (#1157).
    #[cfg(feature = "software-renderer")]
    tree.damage.background_tiles.borrow_mut().begin_frame();
    // And the SVG rasters (#2111): ones this frame draws are kept.
    crate::svg_image::begin_frame();
    // And the minified image copies (#2456).
    crate::image_minify::begin_frame();
}

/// One walk of the tree, from `<body>`, through `painter`.
fn paint_pass(
    tree: &NodeTree,
    painter: &mut dyn Painter,
    scale: f64,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<Brush>,
) {
    // Nothing is held over from a paint that did not finish (#2666), nor
    // from the pass before: a walk replays only what it painted itself.
    HELD_HIGHLIGHTS.with(|h| h.borrow_mut().clear());
    PAINTED_HIGHLIGHTS.with(|h| h.borrow_mut().clear());
    // The document is the outermost backdrop root (#2719).
    let _backdrop_root = tree
        .paint_features
        .backdrop_filters
        .then(|| backdrop::RootGuard::push(tree.body_id, 0.0, 0.0, Affine::IDENTITY));
    ClipTrackingPainter::run(painter, scale, &tree.perf, |painter| {
        paint_node(
            tree,
            tree.body_id,
            painter,
            scale,
            0.0,
            0.0,
            font_cx,
            layout_cx,
            Affine::IDENTITY,
        )
    });
}

/// What a painted frame does once after its last pass.
fn end_frame(tree: &NodeTree, scale: f64, layout_cx: &mut parley::LayoutContext<Brush>) {
    // What paint shaped itself is counted in this frame, not at the next
    // layout (#3835).
    tree.perf.count_size_adjust_searches(layout_cx);
    // Rasters kept for boxes now far from the window are dropped (#2719).
    if let Some(vp) = VIEWPORT.with(|v| v.get()) {
        raster_cache::sweep(tree, scale, vp.target);
    }
    // Cleared, not left behind. `paint_subtree` renders into a pixmap sized to
    // one element and never sets this, so a stale window from the last frame
    // would have it culling against a rect that has nothing to do with what it
    // is drawing into.
    VIEWPORT.with(|v| v.set(None));
    viewport_frames::expect_erases(false);
    fold_span_line_visits(tree);
}
