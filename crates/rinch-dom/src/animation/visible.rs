//! Whether an animation's new sample would change what the painter draws
//! (#3318).
//!
//! A tick used to write every running animation's sample into
//! `computed_style` and mark its node dirty, so every animation cost a restyle
//! check, a paint and a present at the display's full rate, however little it
//! moved. A graph scrolled by `transform: translateX` one sample a second —
//! less than a device pixel a second — was painted 142 times a second.
//!
//! `Judge::differs` answers, for one property, whether the value about to
//! be written would be drawn differently from the value `computed_style`
//! holds now (which is what the last frame drew from: every write to it marks
//! the node dirty). It is a comparison against the *presented* value, never
//! against a remembered quantised one, so motion below the threshold
//! accumulates until it crosses it and nothing drifts.
//!
//! What "drawn differently" means, per family:
//!
//! - **Colours** (`color`, `background-color`, the border colours, SVG
//!   `fill`/`stroke` colours): both renderers draw 8 bits a channel, and the
//!   interpolation already rounds to them, so two colours with the same RGBA8
//!   are the same pixels.
//! - **Opacities** (`opacity`, `fill-opacity`, `stroke-opacity`): an alpha
//!   below 1/255 apart moves no blended channel by a whole level, so the
//!   value rounded to 8 bits is compared.
//! - **`transform`**: the composed matrix, about the node's
//!   `transform-origin` and with percentages resolved against its box, as
//!   paint composes it, is compared by how far it moves any point of the box
//!   (and, when the rotation, scale or skew changes, any point within a
//!   viewport's diagonal of the origin) in **device pixels**, with every
//!   ancestor's scale and the display scale applied. Below
//!   the judge's tolerance it is the same frame. See [`DEFAULT_TOLERANCE_PX`]
//!   for why a quarter of a device pixel.
//! - **Box lengths** (`width`, `height`, `min-*`/`max-*`, `flex-basis`,
//!   the insets and gaps, padding, margins, border widths, corner radii,
//!   `background-position`): the same device-pixel tolerance, a
//!   percentage resolved against the largest box it may resolve against (the
//!   node's own and its nearest boxed ancestor's; for an absolute or fixed
//!   node, every ancestor's and the viewport's, since its containing block can
//!   be any of them). A change this small moves a box edge by less than the tolerance in
//!   ordinary layout; layout that multiplies a length (an `aspect-ratio`
//!   child, a child sized at several hundred percent) can show it a little
//!   earlier than the tolerance says, and an app that minds sets the tolerance
//!   to `0`.
//! - **SVG lengths** (#3344): `stroke-width`, `stroke-dashoffset`, `cx`,
//!   `cy`, `r`, `rx`, `ry`, `x`, `y`, and a shape's `width` and `height`, on
//!   an element inside an `<svg>`. They are user units, which the `viewBox`
//!   and every `transform` from the `<svg>` down to the element magnify
//!   (`paint::svg::user_units`): a change moves an edge by at most the
//!   change times that map's largest stretch, times the device scale and
//!   the `<svg>`'s ancestors' stretch, and is drawn from the same tolerance
//!   as a box length. A dash offset is in `pathLength` units, which the
//!   shape's real length rescales; a `stroke-width` change moves a miter's
//!   tip by up to half the change times `stroke-miterlimit`. A percentage
//!   that changes, a `non-scaling-stroke`'s lengths, and a map that cannot
//!   be known (a nested `<svg>`, a `fill-box` or `stroke-box` transform,
//!   whose origin moves with the geometry) stay exact.
//! - **Exact** (any change is drawn): `font-size` (it scales every glyph of a
//!   line, so a tiny change moves the line's end by its length times the
//!   change), `visibility`, the non-colour SVG paints, `stroke-dasharray`
//!   (a change of one entry moves the n-th dash by n times it) and `d`. On an
//!   element inside an `<svg>`, a `transform` and any length not listed above
//!   are exact too; colours and opacities keep their 8-bit rule.

use peniko::kurbo::{Affine, Point};

use crate::computed_style::{
    BackgroundValue, ComputedStyle, DimensionValue, DisplayValue, LengthPercentageAutoValue,
    LengthPercentageValue, PositionValue,
};
use crate::node::{NodeTree, RawNodeId};
use crate::paint::SvgUserUnits;
use crate::transition::{AnimatableTransform, AnimatableValue, TransitionProperty};

/// How far, in device pixels, an animated position may drift from the frame
/// on screen before a new frame is drawn: a quarter of a device pixel.
///
/// That is the precision the painters already place content at. The GPU
/// renderer's glyph atlas places a glyph at one of four horizontal sub-pixel
/// positions (`paint::glyph_atlas::SUBPIXEL_BUCKETS`), and the software
/// renderer places each glyph on the whole pixel nearest it, so text cannot
/// show a smaller move on either. tiny-skia, the software renderer, rasterises
/// a filled path at four sub-samples a pixel (`SUPERSAMPLE_SHIFT = 2`), so an
/// edge it draws moves in quarter-pixel steps too. Vello's default analytic
/// coverage is continuous, and there a quarter-pixel step changes an edge
/// pixel's coverage by at most a quarter: the same step a glyph takes, and
/// smooth to the eye. An app that wants every sub-pixel change drawn sets
/// `0` ([`crate::RinchDocument::set_animation_motion_tolerance`]).
pub const DEFAULT_TOLERANCE_PX: f32 = 0.25;

/// What one node's animated values are judged against: its box, the scale
/// from its CSS pixels to device pixels, and the tolerance.
pub(crate) struct Judge {
    /// The node's border box, in CSS px.
    size: (f32, f32),
    /// The largest box side a percentage length of this node may resolve
    /// against: its own, its nearest boxed ancestor's, and for an absolute or
    /// fixed node every ancestor's and the viewport's.
    percent_basis: f32,
    /// The node's `transform-origin`, resolved, in CSS px.
    origin: (f32, f32),
    /// The viewport's diagonal, in CSS px: how far from the origin a rotated
    /// or scaled subtree's content is taken to reach.
    reach: f64,
    /// Device pixels per CSS pixel of this node: the display scale times the
    /// largest stretch of every transformed ancestor.
    scale: f64,
    /// [`DEFAULT_TOLERANCE_PX`] or the document's own, in device pixels.
    tolerance_px: f64,
    /// The node is inside an `<svg>`, where lengths are user units that the
    /// `viewBox` can magnify by any factor.
    in_svg: bool,
    /// What a user unit covers, for a node inside an `<svg>` whose map to its
    /// `<svg>`'s box is known; `None` judges its lengths exactly.
    svg_units: Option<SvgUserUnits>,
}

impl Judge {
    /// The judge for `node` as the tree has it now.
    pub(crate) fn of(tree: &NodeTree, node: RawNodeId) -> Self {
        let n = &tree.nodes[node];
        let size = (n.layout.width, n.layout.height);
        let cs = &n.computed_style;
        let origin = (
            cs.transform_origin_x.resolve(size.0),
            cs.transform_origin_y.resolve(size.1),
        );
        let out_of_flow = matches!(cs.position, PositionValue::Absolute | PositionValue::Fixed);
        let in_svg = is_svg_content(tree, n);
        let mut scale = if tree.device_scale > 0.0 {
            tree.device_scale
        } else {
            1.0
        };
        // The box a percentage resolves against: an in-flow node's nearest
        // ancestor that has a box (a `display: contents` one has none); an
        // out-of-flow node's containing block, which may be any ancestor or
        // the viewport, so the largest of them all. `relative` and `sticky`
        // are in flow. A larger basis only draws more.
        let vp = &tree.viewport;
        let mut percent_basis = size.0.max(size.1);
        if out_of_flow {
            percent_basis = percent_basis.max(vp.width).max(vp.height);
        }
        let mut basis_found = false;
        let mut up = n.parent;
        while let Some(id) = up {
            let Some(a) = tree.get(id) else { break };
            // An SVG ancestor's transform is in `svg_units`' map, with its
            // origin and reference box resolved as paint resolves them.
            if a.has_applied_transform() && !is_svg_content(tree, a) {
                scale *= max_stretch(&a.computed_style.transform.matrix);
            }
            if out_of_flow || (!basis_found && a.computed_style.display != DisplayValue::Contents) {
                percent_basis = percent_basis.max(a.layout.width.max(a.layout.height));
                basis_found = true;
            }
            up = a.parent;
        }
        if !basis_found {
            // The root, or a node under only `display: contents` boxes: its
            // containing block is the viewport.
            percent_basis = percent_basis.max(vp.width).max(vp.height);
        }
        Self {
            size,
            percent_basis,
            origin,
            reach: f64::from(vp.width).hypot(f64::from(vp.height)),
            scale,
            tolerance_px: f64::from(tree.animations.motion_tolerance_px.max(0.0)),
            in_svg,
            svg_units: if in_svg {
                crate::paint::svg_user_units(tree, node)
            } else {
                None
            },
        }
    }

    /// Whether writing `value` to `prop` in `style` would change what is
    /// drawn.
    pub(crate) fn differs(
        &self,
        style: &ComputedStyle,
        prop: TransitionProperty,
        value: &AnimatableValue,
    ) -> bool {
        use AnimatableValue as V;
        use TransitionProperty as P;
        let Some(now) = presented(style, prop) else {
            // Nothing to compare with (an SVG property on a box that is no SVG
            // element, a background that is an image): the write decides.
            return true;
        };
        match (prop, &now, value) {
            (P::Opacity | P::FillOpacity | P::StrokeOpacity, V::Float(a), V::Float(b)) => {
                alpha8(*a) != alpha8(*b)
            }
            (P::FontSize, ..) | (P::Visibility, ..) => !now.same_computed_value(value),
            // Inside an `<svg>` a length or a transform is in user units:
            // judged through the map to the `<svg>`'s box where it is known.
            _ if self.in_svg => self.svg_length_moves(style, prop, &now, value),
            (P::Transform, V::Transform(_), V::Transform(new)) => self.transform_moves(style, new),
            (P::StrokeWidth | P::StrokeDasharray | P::StrokeDashoffset, ..) => {
                !now.same_computed_value(value)
            }
            (p, ..) if p.is_svg_geometry() => !now.same_computed_value(value),
            (_, V::Dimension(a), V::Dimension(b)) => match (dimension(a), dimension(b)) {
                (Some(a), Some(b)) => self.length_moves(a, b),
                _ => !now.same_computed_value(value),
            },
            (_, V::LengthPercentage(a), V::LengthPercentage(b)) => self.length_moves(lp(a), lp(b)),
            (_, V::LengthPercentageAuto(a), V::LengthPercentageAuto(b)) => match (lpa(a), lpa(b)) {
                (Some(a), Some(b)) => self.length_moves(a, b),
                _ => !now.same_computed_value(value),
            },
            (_, V::CornerRadius(ax, ay), V::CornerRadius(bx, by)) => {
                self.length_moves(lp(ax), lp(bx)) || self.length_moves(lp(ay), lp(by))
            }
            // Colours (RGBA8, which `same_computed_value` compares), SVG
            // paints, and anything of a kind not listed: exact.
            _ => !now.same_computed_value(value),
        }
    }

    /// Whether a length moving from `a` to `b` (`(px, fraction)`) moves an
    /// edge by the tolerance or more.
    fn length_moves(&self, a: (f32, f32), b: (f32, f32)) -> bool {
        if self.tolerance_px == 0.0 {
            return a != b;
        }
        let css = f64::from((b.0 - a.0).abs()) + f64::from((b.1 - a.1).abs() * self.percent_basis);
        css * self.scale >= self.tolerance_px
    }

    /// Whether an SVG element's `prop` moving from `now` to `value` (both in
    /// user units) moves an edge by the tolerance or more (#3344); exact
    /// where the module docs say so.
    fn svg_length_moves(
        &self,
        style: &ComputedStyle,
        prop: TransitionProperty,
        now: &AnimatableValue,
        value: &AnimatableValue,
    ) -> bool {
        use AnimatableValue as V;
        use TransitionProperty as P;
        let exact = || !now.same_computed_value(value);
        let Some(units) = self.svg_units else {
            return exact();
        };
        // How many user units an edge moves per user unit of change.
        let factor = match prop {
            P::StrokeWidth if units.non_scaling_stroke => return exact(),
            // Half the change each side, a miter's tip `miterlimit` times
            // that (a bevel or a round join moves less).
            P::StrokeWidth => {
                let limit = style.svg.as_ref().map_or(4.0, |s| s.stroke_miterlimit);
                f64::from(limit.max(1.0)) / 2.0
            }
            P::StrokeDashoffset if units.non_scaling_stroke => return exact(),
            P::StrokeDashoffset => match units.dash {
                Some(d) => d,
                None => return exact(),
            },
            P::Cx | P::Cy | P::R | P::Rx | P::Ry | P::X | P::Y | P::Width | P::Height => 1.0,
            _ => return exact(),
        };
        let pair = match (now, value) {
            (V::LengthPercentage(a), V::LengthPercentage(b)) => Some((lp(a), lp(b))),
            (V::LengthPercentageAuto(a), V::LengthPercentageAuto(b)) => lpa(a).zip(lpa(b)),
            (V::Dimension(a), V::Dimension(b)) => dimension(a).zip(dimension(b)),
            _ => None,
        };
        // A percentage of the viewport that changes is resolved by paint
        // alone: exact.
        let Some(((a_px, a_pct), (b_px, b_pct))) = pair.filter(|(a, b)| a.1 == b.1) else {
            return exact();
        };
        debug_assert_eq!(a_pct, b_pct);
        if self.tolerance_px == 0.0 {
            return a_px != b_px;
        }
        let moved = f64::from((b_px - a_px).abs()) * factor * units.stretch * self.scale;
        moved >= self.tolerance_px
    }

    /// Whether `new` moves any drawn point of the node by the tolerance or
    /// more, against the transform `style` holds.
    fn transform_moves(&self, style: &ComputedStyle, new: &AnimatableTransform) -> bool {
        let new = new.to_style(f64::from(style.transform_origin_z));
        let compose = |tf| {
            crate::paint::compose_transform_parts(
                tf,
                self.origin,
                self.size,
                style.backface_visibility_hidden,
                0.0,
                0.0,
                self.scale,
                Affine::IDENTITY,
            )
        };
        let before = compose(&style.transform).as_coeffs();
        let after = compose(&new).as_coeffs();
        if self.tolerance_px == 0.0 {
            return before != after;
        }
        let delta: [f64; 6] = std::array::from_fn(|i| after[i] - before[i]);
        let delta = Affine::new(delta);
        let (w, h) = (f64::from(self.size.0), f64::from(self.size.1));
        let mut points = vec![
            Point::new(0.0, 0.0),
            Point::new(w, 0.0),
            Point::new(0.0, h),
            Point::new(w, h),
        ];
        let linear_moved = delta.as_coeffs()[..4].iter().any(|c| *c != 0.0);
        if linear_moved {
            // A rotation, scale or skew moves points in proportion to their
            // distance from the origin, and a descendant can overflow the box:
            // take everything within a viewport's diagonal of the origin.
            let (ox, oy) = (f64::from(self.origin.0), f64::from(self.origin.1));
            let r = self.reach;
            points.extend([
                Point::new(ox - r, oy - r),
                Point::new(ox + r, oy - r),
                Point::new(ox - r, oy + r),
                Point::new(ox + r, oy + r),
            ]);
        }
        // The difference is affine, so its largest move over the convex hull
        // of these points is at one of them.
        points
            .iter()
            .any(|p| (delta * *p).to_vec2().hypot() >= self.tolerance_px)
    }
}

/// The value `style` holds for `prop`, in the shape an animation writes it
/// (the read half of [`crate::transition::apply_value_to_style`]).
pub(crate) fn presented(
    style: &ComputedStyle,
    prop: TransitionProperty,
) -> Option<AnimatableValue> {
    use AnimatableValue as V;
    use TransitionProperty as P;
    let colour = |c: Option<peniko::Color>| c.map(V::Color);
    Some(match prop {
        P::All => return None,
        P::Opacity => V::Float(style.opacity),
        P::BackgroundColor => match &style.background {
            BackgroundValue::Color(c) => V::Color(*c),
            _ => return None,
        },
        P::Color => return colour(style.color),
        P::BorderTopColor => return colour(style.border_top_color),
        P::BorderRightColor => return colour(style.border_right_color),
        P::BorderBottomColor => return colour(style.border_bottom_color),
        P::BorderLeftColor => return colour(style.border_left_color),
        P::Width => V::Dimension(style.width),
        P::Height => V::Dimension(style.height),
        P::PaddingTop => V::LengthPercentage(style.padding_top),
        P::PaddingRight => V::LengthPercentage(style.padding_right),
        P::PaddingBottom => V::LengthPercentage(style.padding_bottom),
        P::PaddingLeft => V::LengthPercentage(style.padding_left),
        P::MarginTop => V::LengthPercentageAuto(style.margin_top),
        P::MarginRight => V::LengthPercentageAuto(style.margin_right),
        P::MarginBottom => V::LengthPercentageAuto(style.margin_bottom),
        P::MarginLeft => V::LengthPercentageAuto(style.margin_left),
        P::BorderTopWidth => V::LengthPercentage(style.border_top_width),
        P::BorderRightWidth => V::LengthPercentage(style.border_right_width),
        P::BorderBottomWidth => V::LengthPercentage(style.border_bottom_width),
        P::BorderLeftWidth => V::LengthPercentage(style.border_left_width),
        P::BorderRadiusTopLeft => {
            V::CornerRadius(style.border_radius_top_left, style.border_radius_top_left_y)
        }
        P::BorderRadiusTopRight => V::CornerRadius(
            style.border_radius_top_right,
            style.border_radius_top_right_y,
        ),
        P::BorderRadiusBottomRight => V::CornerRadius(
            style.border_radius_bottom_right,
            style.border_radius_bottom_right_y,
        ),
        P::BorderRadiusBottomLeft => V::CornerRadius(
            style.border_radius_bottom_left,
            style.border_radius_bottom_left_y,
        ),
        P::FontSize => V::Float(style.font_size),
        P::Transform => V::Transform(AnimatableTransform::from_style(&style.transform)),
        P::Visibility => V::Visibility(style.visibility),
        P::BackgroundPositionX => V::LengthPercentage(style.background_position_x),
        P::BackgroundPositionY => V::LengthPercentage(style.background_position_y),
        P::Fill => V::SvgPaint(style.svg.as_ref()?.fill),
        P::Stroke => V::SvgPaint(style.svg.as_ref()?.stroke),
        P::FillOpacity => V::Float(style.svg.as_ref()?.fill_opacity),
        P::StrokeOpacity => V::Float(style.svg.as_ref()?.stroke_opacity),
        P::StrokeWidth => V::LengthPercentage(style.svg.as_ref()?.stroke_width),
        P::StrokeDasharray => V::DashArray(style.svg.as_ref()?.stroke_dasharray.clone()),
        P::StrokeDashoffset => V::LengthPercentage(style.svg.as_ref()?.stroke_dashoffset),
        P::Cx => V::LengthPercentage(style.svg_geometry.as_ref()?.cx),
        P::Cy => V::LengthPercentage(style.svg_geometry.as_ref()?.cy),
        P::R => V::LengthPercentage(style.svg_geometry.as_ref()?.r),
        P::Rx => V::LengthPercentageAuto(style.svg_geometry.as_ref()?.rx),
        P::Ry => V::LengthPercentageAuto(style.svg_geometry.as_ref()?.ry),
        P::X => V::LengthPercentage(style.svg_geometry.as_ref()?.x),
        P::Y => V::LengthPercentage(style.svg_geometry.as_ref()?.y),
        P::D => V::Path(style.svg_geometry.as_ref()?.d.clone()),
        P::MinWidth
        | P::MinHeight
        | P::MaxWidth
        | P::MaxHeight
        | P::Top
        | P::Right
        | P::Bottom
        | P::Left
        | P::RowGap
        | P::ColumnGap
        | P::FlexBasis => return crate::transition::layout_props::read(style, prop),
    })
}

/// An alpha as the 8 bits a renderer blends with.
fn alpha8(a: f32) -> u8 {
    (a.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// The largest factor a 2D matrix stretches any vector by (its largest
/// singular value).
fn max_stretch(m: &[f64; 6]) -> f64 {
    crate::paint::affine_max_stretch(Affine::new(*m))
}

/// Whether `n` is an element of an `<svg>`'s content, not the `<svg>`'s box.
fn is_svg_content(tree: &NodeTree, n: &crate::node::Node) -> bool {
    n.computed_style.svg.is_some()
        && n.parent
            .and_then(|p| tree.get(p))
            .is_some_and(|p| p.computed_style.svg.is_some())
}

fn lp(v: &LengthPercentageValue) -> (f32, f32) {
    match *v {
        LengthPercentageValue::Zero => (0.0, 0.0),
        LengthPercentageValue::Length(px) => (px, 0.0),
        LengthPercentageValue::Percent(p) => (0.0, p),
        LengthPercentageValue::Calc { px, pct } => (px, pct),
    }
}

fn dimension(v: &DimensionValue) -> Option<(f32, f32)> {
    match *v {
        DimensionValue::Length(px) => Some((px, 0.0)),
        DimensionValue::Percent(p) => Some((0.0, p)),
        DimensionValue::Calc { px, pct } => Some((px, pct)),
        DimensionValue::Auto | DimensionValue::Intrinsic(_) => None,
    }
}

fn lpa(v: &LengthPercentageAutoValue) -> Option<(f32, f32)> {
    match *v {
        LengthPercentageAutoValue::Length(px) => Some((px, 0.0)),
        LengthPercentageAutoValue::Percent(p) => Some((0.0, p)),
        LengthPercentageAutoValue::Calc { px, pct } => Some((px, pct)),
        LengthPercentageAutoValue::Auto => None,
    }
}

#[cfg(test)]
#[path = "visible_tests.rs"]
mod tests;
