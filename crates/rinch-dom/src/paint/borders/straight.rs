//! The straight sides of a border: Blink's side order, its mitre cuts, and
//! one side painted with its dashes.

use peniko::Fill;
use peniko::color::{AlphaColor, Srgb};
use peniko::kurbo::{Affine, BezPath, Cap, Join, Rect, Stroke, Vec2};

use super::bevel;
use super::outline::make_border_stroke;
use super::{punched, style_priority};
use crate::computed_style::BorderStyleValue;
use crate::paint::border_dashes::{self, Dash};
use crate::paint::painter::{BlendMode, Painter};
use crate::paint::radii::BorderRadii;

/// The straight sides of a border whose sides differ, in Blink's order
/// ([`style_priority`]). A dashed or dotted side is cut on a corner's
/// diagonal where Blink mitres it ([`blink_cuts`]), and so is a solid side
/// beside a dashed or dotted one (Blink mitres it there, so the dashed
/// side's dot or dash keeps its half of the corner). With `ring`, the sides
/// are drawn under that clip (a rounded border whose inner edge has no arc).
///
/// When a side is dashed or dotted, the sides of each alpha below 1 are drawn
/// opaque into one layer of that opacity, lowest first, as Blink's opacity
/// groups are, so the corners they share do not darken twice.
pub(super) fn paint_straight_sides(
    painter: &mut dyn Painter,
    sides: &[(f32, Option<AlphaColor<Srgb>>, BorderStyleValue); 4],
    widths: [f64; 4],
    outer: Rect,
    ring: Option<&BezPath>,
    transform: Affine,
) {
    const SIDES: [bevel::Side; 4] = [
        bevel::Side::Top,
        bevel::Side::Right,
        bevel::Side::Bottom,
        bevel::Side::Left,
    ];
    let mut order = [0usize, 1, 2, 3];
    order.sort_by_key(|&i| style_priority(sides[i].2));
    let edges = border_dashes::BoxEdges {
        rect: outer,
        widths,
    };
    let painted = |i: usize| {
        widths[i] > 0.0
            && sides[i].1.is_some()
            && !matches!(
                sides[i].2,
                BorderStyleValue::None | BorderStyleValue::Hidden
            )
    };
    let any_dash = (0..4).any(|i| painted(i) && Dash::of(sides[i].2).is_some());
    let alpha = |i: usize| sides[i].1.map_or(1.0, |c| c.components[3]);
    // Blink's opacity groups: the sides of one alpha below 1 paint opaque
    // into one layer of it, the lowest opacity first, so two of them meeting
    // in a corner do not darken it twice. Only where a side is dashed or
    // dotted: elsewhere this painter keeps its own solid-side corners.
    let mut groups: Vec<f32> = Vec::new();
    if any_dash {
        for i in (0..4).filter(|&i| painted(i)) {
            let a = alpha(i);
            if a < 1.0 && !groups.contains(&a) {
                groups.push(a);
            }
        }
        groups.sort_by(f32::total_cmp);
    }
    // The opaque sides last, with no layer.
    let layers: Vec<Option<f32>> = groups.iter().map(|&a| Some(a)).chain([None]).collect();
    if let Some(r) = ring {
        painter.push_clip(Fill::NonZero, transform, &r.clone().into());
    }
    let (x, y, w, h) = (outer.x0, outer.y0, outer.width(), outer.height());
    let mut done = [false; 4];
    for layer in layers {
        let in_layer = |i: usize| match layer {
            Some(a) => alpha(i) == a,
            None => !groups.contains(&alpha(i)),
        };
        if let Some(a) = layer {
            painter.push_layer(BlendMode::Normal, a, transform, &outer.into());
        }
        for &i in order.iter().filter(|&&i| in_layer(i)) {
            let (_, color, style) = sides[i];
            let Some(mut bc) = color else {
                done[i] = true;
                continue;
            };
            if layer.is_some() {
                bc = bc.with_alpha(1.0);
            }
            if let Some(dash) = Dash::of(style) {
                let cuts = blink_cuts(sides, &widths, &done, &edges, i);
                let mut path = BezPath::new();
                border_dashes::straight_side(&mut path, &edges, DASH_SIDES[i], dash, &cuts);
                if !path.is_empty() {
                    painter.fill_color(Fill::NonZero, transform, bc, &path.into());
                }
            } else if matches!(style, BorderStyleValue::Solid)
                && widths[i] > 0.0
                && let cuts = solid_cuts(sides, &widths, &done, &edges, i)
                && !cuts.is_empty()
            {
                let mut path = BezPath::new();
                border_dashes::solid_side(&mut path, &edges, DASH_SIDES[i], &cuts);
                painter.fill_color(Fill::NonZero, transform, bc, &path.into());
            } else {
                paint_border_side(
                    painter, SIDES[i], widths[i], style, bc, x, y, w, h, transform,
                );
            }
            done[i] = true;
        }
        if layer.is_some() {
            painter.pop_layer();
        }
    }
    if ring.is_some() {
        painter.pop_layer();
    }
}

/// Whether side `a` is drawn at all.
fn side_present(
    sides: &[(f32, Option<AlphaColor<Srgb>>, BorderStyleValue); 4],
    widths: &[f64; 4],
    a: usize,
) -> bool {
    widths[a] > 0.0
        && !matches!(
            sides[a].2,
            BorderStyleValue::None | BorderStyleValue::Hidden
        )
}

/// Blink's `ComputeMiter` for side `i` at each of its corners: no cut where
/// the neighbour is absent, or is still to be painted and fills its whole
/// band (it will cover the corner); otherwise a cut where the colours differ
/// or the styles need one (`BorderStylesRequireMiter`: any two different
/// styles, or a double, groove or ridge neighbour). `done` says which sides
/// are painted already.
pub(super) fn blink_cuts(
    sides: &[(f32, Option<AlphaColor<Srgb>>, BorderStyleValue); 4],
    widths: &[f64; 4],
    done: &[bool; 4],
    edges: &border_dashes::BoxEdges,
    i: usize,
) -> Vec<border_dashes::Cut> {
    let (_, color, style) = sides[i];
    let mut cuts = Vec::new();
    for a in [(i + 3) % 4, (i + 1) % 4] {
        if !side_present(sides, widths, a) {
            continue;
        }
        let (_, a_color, a_style) = sides[a];
        let fills = !matches!(
            a_style,
            BorderStyleValue::Dashed | BorderStyleValue::Dotted | BorderStyleValue::Double
        );
        if !done[a] && fills {
            continue;
        }
        let styles_need = style != a_style
            || matches!(
                a_style,
                BorderStyleValue::Double | BorderStyleValue::Groove | BorderStyleValue::Ridge
            )
            || matches!(style, BorderStyleValue::Double);
        if a_color != color || styles_need {
            cuts.push(edges.miter(DASH_SIDES[i], DASH_SIDES[a]));
        }
    }
    cuts
}

/// [`blink_cuts`] for a solid side, kept to the corners it shares with a
/// dashed or dotted side: elsewhere a solid side keeps its whole-band stroke.
fn solid_cuts(
    sides: &[(f32, Option<AlphaColor<Srgb>>, BorderStyleValue); 4],
    widths: &[f64; 4],
    done: &[bool; 4],
    edges: &border_dashes::BoxEdges,
    i: usize,
) -> Vec<border_dashes::Cut> {
    // A neighbour that is not dashed or dotted is not a corner this concerns:
    // treat it as absent.
    let mut masked = *sides;
    for (a, side) in masked.iter_mut().enumerate() {
        if a != i && Dash::of(side.2).is_none() {
            side.2 = BorderStyleValue::None;
        }
    }
    blink_cuts(&masked, widths, done, edges, i)
}

/// [`bevel::Side`]'s order, as `border_dashes` names it.
pub(super) const DASH_SIDES: [border_dashes::Side; 4] = [
    border_dashes::Side::Top,
    border_dashes::Side::Right,
    border_dashes::Side::Bottom,
    border_dashes::Side::Left,
];

/// [`bevel::Side`] in `[top, right, bottom, left]` order.
pub(super) const ARC_SIDES: [bevel::Side; 4] = [
    bevel::Side::Top,
    bevel::Side::Right,
    bevel::Side::Bottom,
    bevel::Side::Left,
];

/// Per side, top, right, bottom, left: whether the padding box is rounded at
/// either of that side's corners (Blink's `BorderWillArcInnerEdge`). A
/// dashed or dotted side whose inner edge has no arc is drawn straight, as
/// Blink draws it, even when its outer corners are rounded (a radius no
/// larger than the border width).
pub(super) fn inner_edge_arcs(radii: BorderRadii, widths: [f64; 4]) -> [bool; 4] {
    let [t, r, b, l] = widths;
    let inner = radii.inner(t, r, b, l);
    let arcs = |c: Vec2| c.x > 0.0 && c.y > 0.0;
    let (tl, tr, br, bl) = (
        arcs(inner.top_left),
        arcs(inner.top_right),
        arcs(inner.bottom_right),
        arcs(inner.bottom_left),
    );
    [tl || tr, tr || br, br || bl, bl || tl]
}

/// The ring a border covers, the border box less the padding box, for a
/// clip: `widths` top, right, bottom, left.
pub(super) fn border_ring(outer: Rect, radii: BorderRadii, widths: [f64; 4]) -> BezPath {
    let [t, r, b, l] = widths;
    let ring = radii.path(outer);
    let inner = Rect::new(outer.x0 + l, outer.y0 + t, outer.x1 - r, outer.y1 - b);
    if inner.width() > 0.0 && inner.height() > 0.0 {
        punched(ring, &radii.inner(t, r, b, l).path(inner))
    } else {
        ring
    }
}

/// The straight-line path of one border side at `(x, y, w, h)`, offset
/// `offset_from_outer` logical units in from that side's own outer edge
/// (toward the box's content), perpendicular to the edge.
fn side_perpendicular_line(
    side: bevel::Side,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    offset_from_outer: f64,
) -> peniko::kurbo::Line {
    use peniko::kurbo::Line;
    match side {
        bevel::Side::Top => Line::new((x, y + offset_from_outer), (x + w, y + offset_from_outer)),
        bevel::Side::Bottom => Line::new(
            (x, y + h - offset_from_outer),
            (x + w, y + h - offset_from_outer),
        ),
        bevel::Side::Left => Line::new((x + offset_from_outer, y), (x + offset_from_outer, y + h)),
        bevel::Side::Right => Line::new(
            (x + w - offset_from_outer, y),
            (x + w - offset_from_outer, y + h),
        ),
    }
}

/// Paint one straight (non-rounded) border side, splitting it into two
/// differently-shaded halves for `groove`/`ridge` and resolving the
/// whole-edge shade for `inset`/`outset` (#731). `width` is already scaled.
#[allow(clippy::too_many_arguments)]
fn paint_border_side(
    painter: &mut dyn Painter,
    side: bevel::Side,
    width: f64,
    style: BorderStyleValue,
    color: AlphaColor<Srgb>,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    transform: Affine,
) {
    if width <= 0.0 || matches!(style, BorderStyleValue::None | BorderStyleValue::Hidden) {
        return;
    }
    // Chromium's `BorderEdge::EffectiveStyle`: a groove/ridge edge one
    // (device) pixel thick has no room for two visible halves and paints
    // solid, in its own undarkened colour.
    let style =
        if width <= 1.0 && matches!(style, BorderStyleValue::Groove | BorderStyleValue::Ridge) {
            BorderStyleValue::Solid
        } else {
            style
        };
    match style {
        BorderStyleValue::Groove | BorderStyleValue::Ridge => {
            let groove = matches!(style, BorderStyleValue::Groove);
            let (outer_color, inner_color) = bevel::groove_or_ridge(groove, side, color);
            // The outer half gets the extra pixel on an odd width, matching
            // Chromium's `(y1 + y2 + 1) / 2` midpoint rounding.
            let outer_w = (width * 0.5).ceil();
            let inner_w = width - outer_w;
            // `Stroke::new`'s default cap is `Round`, which bleeds a
            // half-width half-disc beyond each open line's endpoint. The
            // `all_same` fast path strokes a closed rect/rrect instead
            // (where "cap" doesn't apply), so this round bleed was never
            // visible for a uniform border until this per-side path — which
            // every bevel style now always takes (see the comment on
            // `all_same` above) — started drawing open line segments for
            // what used to be a single rect stroke. `Butt` reaches exactly
            // to each line's own endpoint, which is already the box's own
            // corner, so the perpendicular side fills in the rest with no
            // gap and no bleed, the same "reach exactly the corner" result
            // `make_border_stroke`'s doc comment already relies on `Miter`
            // for on a closed path.
            let outer_line = side_perpendicular_line(side, x, y, w, h, outer_w * 0.5);
            painter.stroke_color(
                &Stroke::new(outer_w)
                    .with_join(Join::Miter)
                    .with_caps(Cap::Butt),
                transform,
                outer_color,
                &outer_line.into(),
            );
            if inner_w > 0.0 {
                let inner_line = side_perpendicular_line(side, x, y, w, h, outer_w + inner_w * 0.5);
                painter.stroke_color(
                    &Stroke::new(inner_w)
                        .with_join(Join::Miter)
                        .with_caps(Cap::Butt),
                    transform,
                    inner_color,
                    &inner_line.into(),
                );
            }
        }
        BorderStyleValue::Inset | BorderStyleValue::Outset => {
            let resolved =
                bevel::inset_or_outset(matches!(style, BorderStyleValue::Inset), side, color);
            // `Butt`, not whatever `make_border_stroke` returns (`Round`):
            // see the long comment on the groove/ridge case above.
            let stroke = make_border_stroke(width, style).with_caps(Cap::Butt);
            let line = side_perpendicular_line(side, x, y, w, h, width * 0.5);
            painter.stroke_color(&stroke, transform, resolved, &line.into());
        }
        _ => {
            // `Butt`: a round cap reached half the width past each end, so a
            // side beside an absent one (an inline fragment's open end, a
            // box with only a `border-top`) drew past the box (#2607). Its
            // ends are on whole device pixels, as Chrome snaps a box's
            // edges: two boxes meeting at a fractional pixel (the cells of a
            // collapsed table, `flex: 1` siblings) share the pixel their
            // sides end and start in, where two partly covered ends left a
            // lighter seam (review of #2623; the round caps overlapped it).
            let stroke = make_border_stroke(width, style).with_caps(Cap::Butt);
            let mut line = side_perpendicular_line(side, x, y, w, h, width * 0.5);
            snap_side_ends(&mut line, side, transform);
            painter.stroke_color(&stroke, transform, color, &line.into());
        }
    }
}

/// Move a straight side's two ends along it to whole device pixels, when
/// `transform` maps the side's axis straight onto the device's (no rotation
/// or skew); otherwise leave them.
fn snap_side_ends(line: &mut peniko::kurbo::Line, side: bevel::Side, transform: Affine) {
    let [a, b, c, d, e, f] = transform.as_coeffs();
    if b != 0.0 || c != 0.0 || a == 0.0 || d == 0.0 {
        return;
    }
    let horizontal = matches!(side, bevel::Side::Top | bevel::Side::Bottom);
    let snap = |v: f64, k: f64, t: f64| ((k * v + t).round() - t) / k;
    for p in [&mut line.p0, &mut line.p1] {
        if horizontal {
            p.x = snap(p.x, a, e);
        } else {
            p.y = snap(p.y, d, f);
        }
    }
}
