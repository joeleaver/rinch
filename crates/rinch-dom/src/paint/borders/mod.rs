//! Border, outline, and box-shadow painting.

use peniko::Fill;
use peniko::color::{AlphaColor, Srgb};
use peniko::kurbo::{Affine, BezPath, Rect, Shape};

use super::border_dashes::{self, Dash};
use super::painter::{BlendMode, Painter};
use super::radii::BorderRadii;
use crate::computed_style::BorderStyleValue;
use crate::node::Node;
use ring_split::side_quad;
use rounded::{ARC_SIDES, border_ring, inner_edge_arcs, paint_borders_arc_per_side};
use straight::{DASH_SIDES, paint_straight_sides};

/// Shading math for the four "3D" border styles (`inset`/`outset`/`groove`/
/// `ridge`, #731).
///
/// This is Chromium's own `CalculateInsetOutsetColor` /
/// `Color::Light`/`Color::Dark` (the `TableDefaultBorderColorCurrentColorEnabled`
/// path, which has shipped at `status: "stable"` since before Chrome 153 —
/// read from `box_border_painter.cc` and `color.cc` directly rather than
/// re-derived, because the two colour functions are not CSS-spec text: they
/// are Chromium's own tuned constants). Measuring a 1px border against this
/// is unreliable (antialiasing blends the computed shade with whatever is
/// behind it — the #731 issue's own measured `(154, 238)` for a 1px `<hr>` is
/// such a blend of this module's `(44, 212)` with the white page behind it,
/// not a different formula), which is exactly why the fixtures in
/// `border_bevel_tests.rs` use a several-px-wide border.
mod bevel;
mod box_shadow;
mod inset_shadow;
mod outline;
mod ring_split;
mod rounded;
mod straight;

pub(super) use box_shadow::paint_box_shadow;
pub(super) use inset_shadow::paint_inset_box_shadow;
use outline::make_border_stroke;
pub(super) use outline::paint_outline;

/// Paint a CSS box-shadow effect.
///
/// Paint per-side borders with style support (solid, dashed, dotted, double).
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_borders(
    painter: &mut dyn Painter,
    node: &Node,
    scale: f64,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    radii: BorderRadii,
    transform: Affine,
) {
    let cs = &node.computed_style;
    let sides = [
        // (width, color, style) for each side
        (
            cs.border_top_width.to_px(),
            cs.border_top_color,
            cs.border_top_style,
        ),
        (
            cs.border_right_width.to_px(),
            cs.border_right_color,
            cs.border_right_style,
        ),
        (
            cs.border_bottom_width.to_px(),
            cs.border_bottom_color,
            cs.border_bottom_style,
        ),
        (
            cs.border_left_width.to_px(),
            cs.border_left_color,
            cs.border_left_style,
        ),
    ];
    paint_border_sides(painter, &sides, scale, x, y, w, h, radii, transform);
}

/// A border's four sides, `(width in CSS px, colour, style)` each, top,
/// right, bottom, left, around the border box `x, y, w, h` (device px) with
/// `radii`: [`paint_borders`] for a box, and each fragment of an inline
/// element (#2396), whose open ends are sides of width 0.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_border_sides(
    painter: &mut dyn Painter,
    sides: &[(f32, Option<AlphaColor<Srgb>>, BorderStyleValue); 4],
    scale: f64,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    radii: BorderRadii,
    transform: Affine,
) {
    // Fast path: if all sides have the same width, color, and style, use single stroke.
    // Excluded for the four "3D" styles even when every side's (width, color,
    // style) tuple is literally equal: the PAINTED colour still differs per
    // side (and per half, for groove/ridge), so a single stroke in one colour
    // would be #731 all over again.
    let all_same = sides
        .windows(2)
        .all(|pair| pair[0].0 == pair[1].0 && pair[0].1 == pair[1].1 && pair[0].2 == pair[1].2)
        && !matches!(
            sides[0].2,
            BorderStyleValue::Inset
                | BorderStyleValue::Outset
                | BorderStyleValue::Groove
                | BorderStyleValue::Ridge
        );

    if all_same {
        let (bw, color, style) = sides[0];
        if bw <= 0.0 || matches!(style, BorderStyleValue::None | BorderStyleValue::Hidden) {
            return;
        }
        if let Some(bc) = color {
            let bw = bw as f64 * scale;
            let stroke = make_border_stroke(bw, style);
            let half = bw * 0.5;
            let border_rect = Rect::new(x + half, y + half, x + w - half, y + h - half);

            if let Some(dash) = Dash::of(style) {
                // Chrome's dash layout (#2371, #2372): `border_dashes`.
                let outer = Rect::new(x, y, x + w, y + h);
                if radii.is_square() {
                    border_dashes::paint_square_uniform(painter, transform, bc, outer, bw, dash);
                } else {
                    let centre = border_dashes::centre_line(
                        border_rect,
                        radii.inner(half, half, half, half),
                    );
                    let ring = border_ring(outer, radii, [bw; 4]);
                    let curved = inner_edge_arcs(radii, [bw; 4]);
                    if curved.iter().all(|&c| c) {
                        border_dashes::paint_rounded(
                            painter, transform, bc, &centre, &ring, None, bw, bw, dash,
                        );
                    } else {
                        // Blink draws a side whose inner edge has no arc as a
                        // straight side under the outer clip (its dashes
                        // fitted to the side), and the others as the whole
                        // dashed path clipped to their part.
                        //
                        // The two kinds of side overlap where they meet, so
                        // a translucent border paints them opaque into one
                        // layer of its alpha (Blink's opacity group), or
                        // that corner darkens twice.
                        let alpha = bc.components[3];
                        let layered = alpha < 1.0;
                        let bc = if layered {
                            painter.push_layer(BlendMode::Normal, alpha, transform, &outer.into());
                            bc.with_alpha(1.0)
                        } else {
                            bc
                        };
                        let edges = border_dashes::BoxEdges {
                            rect: outer,
                            widths: [bw; 4],
                        };
                        let mut straight = BezPath::new();
                        for i in (0..4).filter(|&i| !curved[i]) {
                            border_dashes::straight_side(
                                &mut straight,
                                &edges,
                                DASH_SIDES[i],
                                dash,
                                &[],
                            );
                        }
                        painter.push_clip(Fill::NonZero, transform, &ring.clone().into());
                        painter.fill_color(Fill::NonZero, transform, bc, &straight.into());
                        painter.pop_layer();
                        for i in (0..4).filter(|&i| curved[i]) {
                            let clip = side_quad(outer, ARC_SIDES[i]);
                            border_dashes::paint_rounded(
                                painter,
                                transform,
                                bc,
                                &centre,
                                &ring,
                                Some(&clip),
                                bw,
                                bw,
                                dash,
                            );
                        }
                        if layered {
                            painter.pop_layer();
                        }
                    }
                }
            } else if radii.is_square() {
                painter.stroke_color(&stroke, transform, bc, &border_rect.into());
            } else if matches!(style, BorderStyleValue::Solid) {
                // A solid rounded border is exactly the ring between the
                // border box's shape and the padding box's (css-backgrounds-3
                // §5.5, #977), elliptical corners included — one even-odd
                // fill, which a stroke of an ellipse cannot draw (an offset
                // ellipse is no ellipse). Non-zero, the hole wound against
                // the outline (`punched`).
                let outer = Rect::new(x, y, x + w, y + h);
                let mut ring = radii.path(outer);
                let inner = outer.inset(-bw);
                if inner.width() > 0.0 && inner.height() > 0.0 {
                    ring = punched(ring, &radii.inner(bw, bw, bw, bw).path(inner));
                }
                painter.fill_color(Fill::NonZero, transform, bc, &ring.into());
            } else {
                // The double stroke runs along the border's centre line,
                // whose radii are the outer ones less half the width — the
                // stroke's outer edge then has the border box's radius. (It
                // used to stroke the centre line with the outer radii, half
                // a width too round, #977.)
                let centre = radii.inner(half, half, half, half);
                painter.stroke_color(&stroke, transform, bc, &centre.shape(border_rect));
            }
        }
        return;
    }

    // Per-side rendering
    let top_w = sides[0].0 as f64 * scale;
    let right_w = sides[1].0 as f64 * scale;
    let bottom_w = sides[2].0 as f64 * scale;
    let left_w = sides[3].0 as f64 * scale;

    // When widths are uniform and border-radius is present, draw arc paths per side
    // instead of straight lines. This is needed for spinners (border-radius: 50%
    // with only one side colored).
    let has_radius = !radii.is_square();
    let widths_uniform = (top_w - right_w).abs() < 0.01
        && (top_w - bottom_w).abs() < 0.01
        && (top_w - left_w).abs() < 0.01;

    // groove/ridge split each edge into two differently-coloured halves along
    // its own thickness, which the arc path below has no way to express (it
    // strokes one whole-edge colour per side) — so a radius combined with
    // groove/ridge falls through to the straight-line path instead, which
    // loses the rounding at the corners but keeps the two-tone split. That is
    // a narrower version of the pre-existing limitation just above (per-side
    // rendering already ignores `border-radius` whenever widths aren't
    // uniform); not covered by this issue.
    let has_split_style = sides
        .iter()
        .any(|s| matches!(s.2, BorderStyleValue::Groove | BorderStyleValue::Ridge));

    if widths_uniform && has_radius && top_w > 0.0 && !has_split_style {
        paint_borders_arc_per_side(painter, sides, scale, x, y, w, h, radii, top_w, transform);
        return;
    }

    // Fallback: straight lines per side (no border-radius).
    let widths = [top_w, right_w, bottom_w, left_w];
    paint_straight_sides(
        painter,
        sides,
        widths,
        Rect::new(x, y, x + w, y + h),
        None,
        transform,
    );
}

/// Blink's `kStylePriority`: dashed, dotted and double sides paint first,
/// then the 3D styles, then solid, so a side painted later and filling its
/// whole band covers the corner the earlier one left whole.
pub(super) fn style_priority(style: BorderStyleValue) -> u8 {
    match style {
        BorderStyleValue::Dashed | BorderStyleValue::Dotted | BorderStyleValue::Double => 1,
        BorderStyleValue::Inset
        | BorderStyleValue::Outset
        | BorderStyleValue::Groove
        | BorderStyleValue::Ridge => 2,
        BorderStyleValue::Solid => 3,
        _ => 0,
    }
}

/// `outer` with `hole` cut out of it under `Fill::NonZero`: the hole's
/// contours are appended wound against `outer`'s, so a point inside both
/// winds to zero. `hole` must lie inside `outer` — a part of it outside
/// winds to -1 and fills — which every caller ensures (a border's padding
/// box, an outline's border box, a shadow's hole that `hole_fits`, the rects
/// grown around a hole).
///
/// Not `Fill::EvenOdd`, which gives the same coverage for a hole inside
/// `outer` (#1865 D9). Vello's MSAA even-odd fill (`fill_path_ms_evenodd` in
/// `vello_shaders`' `fine.wgsl`, 0.7 and upstream `main`) clears its
/// workgroup winding arrays at the start of a fill with no barrier after the
/// previous fill's last reads of them, so a subgroup narrower than the
/// 64-invocation workgroup can zero a row another subgroup has not read yet.
/// Lavapipe (8-wide subgroups, run one after another) does it every time:
/// a rounded border came out as a 1/8-coverage wash over its whole corner
/// tile. A GPU whose subgroups are narrower than the workgroup has the same
/// race in principle (it did not show on RADV, whose wave runs the whole
/// workgroup). The
/// non-zero path reads only its own quad's words after its last barrier, and
/// a hole wound against its outline is also what Vello's analytic area
/// coverage needs (`BorderRadii::path_with_holes`).
pub(super) fn punched(mut outer: BezPath, hole: &BezPath) -> BezPath {
    if (outer.area() > 0.0) == (hole.area() > 0.0) {
        outer.extend(hole.reverse_subpaths().iter());
    } else {
        outer.extend(hole.iter());
    }
    outer
}
