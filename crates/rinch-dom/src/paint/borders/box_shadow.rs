//! Outer box shadows.

use peniko::Fill;
use peniko::color::{AlphaColor, Srgb};
use peniko::kurbo::{Affine, BezPath, Rect, Shape, Vec2};

use super::punched;
use crate::paint::painter::Painter;
use crate::paint::radii::BorderRadii;

/// The corner radius of an outer shadow's shape, for a border radius `r`
/// grown by `spread` (css-backgrounds-3 §7.1.1, "Shadow Shape, Spread, and
/// Knockout").
///
/// The radius grows with the spread, as the rect does, and a negative spread
/// shrinks it, floored at zero. But where `r` is less than the spread, the
/// spread is first multiplied by `1 + (r/spread - 1)^3` — so a square corner
/// (`r == 0`, a factor of `0`) stays square however far it is spread, and a
/// small radius grows continuously out of it instead of jumping to
/// `r + spread`. Chrome 153 paints exactly this (#351, measured in
/// `tests/it/paint_and_effects/box_shadow_spread_radius_tests.rs`).
fn spread_corner_radius(r: f64, spread: f64) -> f64 {
    if spread > 0.0 && r < spread {
        let ratio = r / spread;
        r + spread * (1.0 + (ratio - 1.0).powi(3))
    } else {
        (r + spread).max(0.0)
    }
}

/// [`spread_corner_radius`] for all four corners, each axis on its own
/// (§7.1.1 applies the rule to every radius; #977).
pub(super) fn spread_radii(radii: BorderRadii, spread: f64) -> BorderRadii {
    radii.map(|c| {
        Vec2::new(
            spread_corner_radius(c.x, spread),
            spread_corner_radius(c.y, spread),
        )
    })
}

/// Paint CSS box-shadow from typed computed values.
/// Approximates blur by drawing expanded, semi-transparent rounded rects.
#[allow(clippy::too_many_arguments)]
pub(in crate::paint) fn paint_box_shadow(
    painter: &mut dyn Painter,
    shadows: &[crate::computed_style::BoxShadowValue],
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    scale: f64,
    node: &crate::node::Node,
    transform: Affine,
) {
    // The element's corners, as its background draws them (#977: per axis,
    // fitted to the box).
    let radii = crate::paint::border_radii(node, scale);
    let has_radius = !radii.is_square();

    // The element's own border box, which an outer shadow is never painted
    // inside of. Every layer below is drawn as this hole punched out of the
    // layer's expanded rect, wound against it under `Fill::NonZero`
    // (`punched`).
    //
    // It is what CSS says — an outer `box-shadow` is clipped to the outside of
    // the border box — and it is also, on a software rasteriser, the difference
    // between a shadow costing what it looks like it costs and costing what the
    // element covers. A blurred shadow here is approximated by eight concentric
    // layers, and each of those was being filled across the *whole* element,
    // not just the few pixels of ring it contributes to. On the moto g stylus
    // 5G the bottom sheet's panel is 1080×1672 physical pixels, so its shadow
    // was eight fills of 1.8 megapixels each — about 60ms a frame, every frame
    // the sheet was on screen, to darken pixels that the panel's own opaque
    // background then painted over. Punching the hole drops those eight fills
    // to the ring itself, and leaves the ring's own pixels alone: one is
    // outside the hole and inside exactly the same set of layers as before.
    //
    // It is not quite a no-op on screen, and the one place it shows is worth
    // knowing about. Along the element's own anti-aliased edge — the rounded
    // corners of a FAB, say — a pixel is partly inside the border box and
    // partly outside it, so it used to be blended over shadow that had been
    // painted underneath the element and is now blended over whatever is
    // actually behind. Measured on this app's library screen, that is 238
    // pixels of a 491×1065 capture, none of them differing by more than 11 of
    // 255 in any channel, all of them within the 76×76 box the FAB and its
    // shadow occupy. The new pixels are the correct ones: an outer shadow is
    // painted outside the border box, and what shows through an element's
    // anti-aliased edge should be the page, not a shadow the element covers.
    // See card K24.
    //
    // Under a native range Chrome knocks out a box 1px inside the border box,
    // so the shadow shows in that ring too.
    let inset = if crate::paint::is_native_range(node) {
        scale.min(w / 2.0).min(h / 2.0)
    } else {
        0.0
    };
    let element_box = Rect::new(x + inset, y + inset, x + w - inset, y + h - inset);
    let hole_radii = spread_radii(radii, -inset);
    let hole: BezPath = hole_radii.path(element_box);

    /// Whether the hole is wholly inside `outer` — the precondition the punch
    /// needs, and not a rounding detail.
    ///
    /// The punch is the hole wound against the layer (`punched`), so a point
    /// inside the hole and *outside* the layer winds to -1 and fills (under
    /// `Fill::EvenOdd`, which it used to be, it is crossed once and fills
    /// just the same). Where the border box
    /// escapes the layer's rect the punch therefore stops subtracting and
    /// starts adding, painting shadow inside the element that CSS says is not
    /// there. It escapes whenever a shadow is offset further than the layer is
    /// expanded — the near edge of `0 4px 12px`, say, whose first layers are
    /// expanded by less than the 4px they are pushed down — and the strip it
    /// paints only stays hidden while the element's own background is fully
    /// opaque. So the punch is applied only where it provably subtracts; where
    /// it does not, the shadow is filled through a clip that excludes the box
    /// instead (`paint_shadow_layers`, #976).
    fn hole_fits(
        hole_rect: Rect,
        hole_radii: BorderRadii,
        outer_rect: Rect,
        outer_radii: BorderRadii,
    ) -> bool {
        // The test below is for circular corners. With an elliptical one
        // (#977) both shapes are convex, so the hole is inside the layer when
        // every vertex of the hole's outline, flattened finely, is.
        let (Some(hole_radii), Some(outer_radii)) =
            (hole_radii.as_circular(), outer_radii.as_circular())
        else {
            let mut inside = true;
            peniko::kurbo::flatten(hole_radii.path(hole_rect), 0.05, |el| {
                use peniko::kurbo::PathEl;
                if let PathEl::MoveTo(p) | PathEl::LineTo(p) = el {
                    inside &= outer_radii.contains(outer_rect, p);
                }
            });
            return inside;
        };
        if hole_rect.x0 < outer_rect.x0
            || hole_rect.y0 < outer_rect.y0
            || hole_rect.x1 > outer_rect.x1
            || hole_rect.y1 > outer_rect.y1
        {
            return false;
        }
        // Per corner: the hole's arc has to sit inside the layer's. Their
        // centres are `d` apart, so the layer's radius has to beat the hole's
        // by at least that much. A square layer corner (`or == 0`) cuts
        // nothing off, so there the rect check above is the whole story.
        //
        // Nor does a layer corner the hole never reaches. The layer's arc
        // only cuts the quadrant beyond its own centre — for the top-left,
        // `x < oc.0 && y < oc.1` — and a hole whose rect starts at or past
        // that centre on either axis has no point there at all. That is the
        // shape a small radius under a large spread takes (#351): the spread
        // ratio rule makes the shadow's corner *sharper* than `r + spread`, so
        // its arc's centre sits outside the element and the arc-in-arc test
        // below, which assumes the two arcs face each other, fails a hole that
        // is plainly inside.
        //
        // `inward` is the corner's direction into the box: `(1, 1)` for the
        // top-left, `(-1, 1)` for the top-right, and so on.
        let corner = |inward: (f64, f64), hc: (f64, f64), hr: f64, oc: (f64, f64), or: f64| {
            // The hole's rect edges at this corner.
            let edge = (hc.0 - inward.0 * hr, hc.1 - inward.1 * hr);
            or <= 0.0
                || (edge.0 - oc.0) * inward.0 >= 0.0
                || (edge.1 - oc.1) * inward.1 >= 0.0
                || (hc.0 - oc.0).hypot(hc.1 - oc.1) + hr <= or + 1e-6
        };
        corner(
            (1.0, 1.0),
            (
                hole_rect.x0 + hole_radii.top_left,
                hole_rect.y0 + hole_radii.top_left,
            ),
            hole_radii.top_left,
            (
                outer_rect.x0 + outer_radii.top_left,
                outer_rect.y0 + outer_radii.top_left,
            ),
            outer_radii.top_left,
        ) && corner(
            (-1.0, 1.0),
            (
                hole_rect.x1 - hole_radii.top_right,
                hole_rect.y0 + hole_radii.top_right,
            ),
            hole_radii.top_right,
            (
                outer_rect.x1 - outer_radii.top_right,
                outer_rect.y0 + outer_radii.top_right,
            ),
            outer_radii.top_right,
        ) && corner(
            (-1.0, -1.0),
            (
                hole_rect.x1 - hole_radii.bottom_right,
                hole_rect.y1 - hole_radii.bottom_right,
            ),
            hole_radii.bottom_right,
            (
                outer_rect.x1 - outer_radii.bottom_right,
                outer_rect.y1 - outer_radii.bottom_right,
            ),
            outer_radii.bottom_right,
        ) && corner(
            (1.0, -1.0),
            (
                hole_rect.x0 + hole_radii.bottom_left,
                hole_rect.y1 - hole_radii.bottom_left,
            ),
            hole_radii.bottom_left,
            (
                outer_rect.x0 + outer_radii.bottom_left,
                outer_rect.y1 - outer_radii.bottom_left,
            ),
            outer_radii.bottom_left,
        )
    }

    const SQUARE: BorderRadii = BorderRadii::ZERO;

    // Every layer of every outer shadow, in paint order (#976).
    let mut shadow_layers: Vec<ShadowLayer> = Vec::new();

    // css-backgrounds-3 §7.1: the first shadow is on top, so the list is
    // painted back to front (#1009) — as `paint_inset_box_shadow` paints its
    // own.
    for shadow in shadows.iter().rev() {
        // Inset shadows are painted above the background, by
        // `paint_inset_box_shadow`.
        if shadow.inset {
            continue;
        }

        let offset_x = shadow.offset_x as f64 * scale;
        let offset_y = shadow.offset_y as f64 * scale;
        let blur = shadow.blur_radius as f64 * scale;
        let spread = shadow.spread_radius as f64 * scale;
        let spread_shape_radii = spread_radii(radii, spread);
        // `peniko::Color` *is* `AlphaColor<Srgb>`, so the `to_rgba8` round trip
        // this used to do was a re-snap of a value already in the painter's
        // colour space. It was **redundant, not lossy**: a shadow colour
        // reaches `ComputedStyle` through `color_from_absolute`, which has
        // already rounded every channel to 8 bits, so no input exists that the
        // round trip could change — including the `color-mix()` and percentage
        // `rgb()` cases you would expect to be the counterexamples. Removed so
        // there is one fewer quantiser to keep in step, not to recover
        // precision.
        let color: AlphaColor<Srgb> = shadow
            .color
            .unwrap_or_else(|| AlphaColor::<Srgb>::from_rgba8(0, 0, 0, 40));

        if blur > 0.0 {
            // Approximate Gaussian box-shadow blur with concentric layers.
            // The max expansion is empirically tuned to match Chrome's visible
            // shadow extent. Using Gaussian-weighted alpha per layer with the
            // actual shadow color (not hardcoded black).
            let max_expand = blur * 0.5 + spread;
            let layers: usize = 8;

            let base_alpha = color.components[3] as f64;

            for i in 0..layers {
                let t = (i as f64 + 1.0) / layers as f64;
                let layer_expand = max_expand * t;
                let layer_rect = Rect::new(
                    x + offset_x - layer_expand,
                    y + offset_y - layer_expand,
                    x + w + offset_x + layer_expand,
                    y + h + offset_y + layer_expand,
                );
                let alpha_scale = (1.0 - t * 0.7) / layers as f64;
                // Skip a layer only when its alpha *rounds* to zero, i.e. when
                // it would genuinely tint nothing.
                //
                // This is the most visible line in the change, not a cost
                // saving. The threshold used to be `(… * 255.0) as u8 == 0`,
                // which truncates, so it discarded every layer under a *whole*
                // level rather than under half of one — and `alpha_scale` peaks
                // at 0.114, so for a faint shadow that is every layer there is.
                // `box-shadow: 0 0 40px rgba(0,0,0,0.03)` and anything fainter
                // painted **nothing at all**: not a dim shadow, an absent one.
                //
                // (`alpha_scale` peaking at 0.114 also means the product can
                // never exceed 1, so the old `.min(255.0)` clamp was dead.)
                if base_alpha * alpha_scale * 255.0 < 0.5 {
                    continue;
                }
                let layer_color = color.multiply_alpha(alpha_scale as f32);
                let (outer_radii, outer) = if has_radius {
                    // The spread shape's radius, then grown (or shrunk, for
                    // the inner layers) by how far this layer's blur takes it
                    // past the spread. Where `r >= spread` this is the
                    // `r + layer_expand` it always was; it differs only where
                    // the spread ratio rule sharpens a small corner (#351).
                    let grow = |r: f64| (r + layer_expand - spread).max(0.0);
                    let expanded_radii = spread_shape_radii
                        .map(|c| Vec2::new(grow(c.x), grow(c.y)))
                        .fitted(layer_rect.width(), layer_rect.height());
                    (expanded_radii, expanded_radii.path(layer_rect))
                } else {
                    (SQUARE, layer_rect.into_path(0.1))
                };
                let fits = hole_fits(element_box, hole_radii, layer_rect, outer_radii);
                shadow_layers.push((layer_color, layer_rect, outer, fits, true));
            }
        } else {
            // No blur: simple offset shadow
            let total_expand = spread;
            let shadow_rect = Rect::new(
                x + offset_x - total_expand,
                y + offset_y - total_expand,
                x + w + offset_x + total_expand,
                y + h + offset_y + total_expand,
            );
            let (outer_radii, outer) = if has_radius {
                let fitted = spread_shape_radii.fitted(shadow_rect.width(), shadow_rect.height());
                (fitted, fitted.path(shadow_rect))
            } else {
                (SQUARE, shadow_rect.into_path(0.1))
            };
            let fits = hole_fits(element_box, hole_radii, shadow_rect, outer_radii);
            shadow_layers.push((color, shadow_rect, outer, fits, false));
        }
    }

    paint_shadow_layers(painter, transform, &hole, shadow_layers);
}

/// One layer of an outer shadow: its colour, its rect, its shape, whether
/// the element's border box lies inside it (`hole_fits`), and whether it is
/// one of a blur's soft layers (painted with `Painter::set_coarse_curves`:
/// eight layers approximating a blur need no 0.03px edge, #2321).
type ShadowLayer = (AlphaColor<Srgb>, Rect, BezPath, bool, bool);

/// Paint an element's outer-shadow layers, in paint order, outside its border
/// box `hole` (#976).
///
/// Where the hole lies inside every layer, each layer is its ring — the
/// layer's shape with the hole wound against it (`punched`), which subtracts the
/// hole and fills only the pixels the ring covers (see `hole_fits` for why
/// that needs the hole inside the layer).
///
/// Where it does not — a shadow offset further than some layer is expanded,
/// which is every hard offset shadow and the near edge of every blurred one —
/// the even-odd fill would *add* the part of the hole outside the layer, so
/// every layer is filled whole through **one** clip for the element that is
/// everything but the hole: a rect around all the layers and the hole, plus
/// the hole wound against it (`punched`). They used to be filled whole with no clip,
/// which painted the shadow through an element without an opaque background,
/// where CSS clips an outer shadow to the outside of the border box. The hole
/// is the same for every shadow of the element, so a shadow list costs one
/// clip mask, not one per shadow, and all its layers share one edge along the
/// hole.
fn paint_shadow_layers(
    painter: &mut dyn Painter,
    transform: Affine,
    hole: &BezPath,
    layers: Vec<ShadowLayer>,
) {
    if layers.iter().all(|&(_, _, _, fits, _)| fits) {
        for (color, _, layer, _, soft) in layers {
            // The layer with the hole wound against it is what cuts: a
            // point inside both winds to zero and is left alone.
            let ring = punched(layer, hole);
            painter.set_coarse_curves(soft);
            painter.fill_color(Fill::NonZero, transform, color, &ring.into());
        }
        painter.set_coarse_curves(false);
        return;
    }
    let Some(around) = layers
        .iter()
        .map(|(_, rect, _, _, _)| *rect)
        .reduce(|a, b| a.union(b))
    else {
        return;
    };
    // Grown past the layers' anti-aliased edges and around the hole, so the
    // clip has no edge but the hole's anywhere a layer paints. Two *device*
    // pixels: the rect is in the element's own space, and under a downscale
    // (`scale(0.125)`) a pad of two local pixels would sit inside the
    // shadow's own edge pixel and dim it.
    let linear = transform.determinant().abs().sqrt();
    let pad = if linear > 1e-6 { 2.0 / linear } else { 2.0 };
    let around = around.union(hole.bounding_box()).inflate(pad, pad);
    let outside_hole = punched(around.into_path(0.1), hole);
    painter.push_clip(Fill::NonZero, transform, &outside_hole.into());
    for (color, _, outer, _, soft) in layers {
        painter.set_coarse_curves(soft);
        painter.fill_color(Fill::NonZero, transform, color, &outer.into());
    }
    painter.set_coarse_curves(false);
    painter.pop_layer();
}
