//! The values a transition or an animation interpolates ([`AnimatableValue`])
//! and how each kind interpolates.

use peniko::Color;
use std::sync::Arc;

use super::transform::{Affine, TransformOp, compose, interpolate_lists, lists_equivalent};
use crate::computed_style::svg::SvgPaintValue;
use crate::computed_style::svg_path::SvgPath;
use crate::computed_style::{
    DimensionValue, LengthPercentageAutoValue, LengthPercentageValue, TransformValue,
    VisibilityValue,
};

// =============================================================================
// AnimatableValue — values that can be interpolated
// =============================================================================

#[derive(Debug, Clone)]
pub enum AnimatableValue {
    Float(f32),
    Color(Color),
    Dimension(DimensionValue),
    LengthPercentage(LengthPercentageValue),
    LengthPercentageAuto(LengthPercentageAutoValue),
    Transform(AnimatableTransform),
    /// A `visibility` value — discrete, see [`interpolate_visibility`].
    Visibility(VisibilityValue),
    /// A `border-*-radius` corner: its horizontal and vertical radius (#977),
    /// each interpolated as a `LengthPercentage`. One value, so the two halves
    /// of a corner start, retarget and finish together.
    CornerRadius(LengthPercentageValue, LengthPercentageValue),
    /// SVG's `fill` or `stroke` (#3308).
    SvgPaint(SvgPaintValue),
    /// SVG's `stroke-dasharray` as written; empty for `none` (#3308).
    DashArray(Arc<[LengthPercentageValue]>),
    /// SVG's `d`; `None` for `none` (#3308).
    Path(Option<SvgPath>),
}

/// A transform captured for interpolation: the computed **function list**
/// (#414).
///
/// It used to be the composed matrix plus the percentage-translate
/// coefficients (#403), lerped entry by entry. That kept a percentage
/// translate alive but made every rotation shrink toward its midpoint; the
/// function list is what CSS interpolates, and a percentage translate rides
/// inside its `Translate` function (see [`super::transform`]).
#[derive(Debug, Clone, PartialEq)]
pub struct AnimatableTransform {
    /// The functions, in list order. Empty is `none`.
    pub functions: Vec<TransformOp>,
}

impl AnimatableTransform {
    /// The interpolable projection of a computed transform.
    pub fn from_style(tf: &TransformValue) -> Self {
        Self {
            functions: tf.functions.clone(),
        }
    }

    /// The composed transform, percentage coefficients included.
    pub fn composed(&self) -> Affine {
        compose(&self.functions)
    }

    /// Write an interpolated transform back into a computed style.
    ///
    /// The value is never `none` (`is_none: false`), even for an empty list,
    /// so the element is a stacking context and an absolute containing block
    /// for as long as a transition or animation writes it, the frames that
    /// happen to compose to the identity included (#415). Chrome 153 agrees
    /// where the two can be compared: an `@keyframes` animation filled
    /// `forwards` at a `transform: none` keyframe reports
    /// `matrix(1, 0, 0, 1, 0, 0)` — the padded identity list, not `none` — and
    /// is still its absolute child's containing block. The one write that is
    /// `none` is a transition *finishing* at `none`, which leaves the cascaded
    /// value; `tick_transitions` writes that itself.
    ///
    /// `is_identity` is `false` for the same reason it always was: an
    /// interpolated frame is drawn through its transform rather than tested
    /// for being a no-op. Since #415 it decides only that, not the stacking
    /// context.
    ///
    /// `origin_z` is the element's `transform-origin` z in CSS px, which the
    /// composed matrix has to be taken about (see
    /// [`compose_about_origin_z`](super::compose_about_origin_z)).
    pub fn to_style(&self, origin_z: f64) -> TransformValue {
        let (c, back_facing) = super::compose_about_origin_z(&self.functions, origin_z);
        TransformValue {
            matrix: c.matrix,
            is_identity: false,
            is_none: false,
            pct_translate_w: c.pct_w,
            pct_translate_h: c.pct_h,
            functions: self.functions.clone(),
            back_facing,
        }
    }

    fn interpolate(&self, to: &AnimatableTransform, t: f64) -> Self {
        Self {
            functions: interpolate_lists(&self.functions, &to.functions, t),
        }
    }
}

impl AnimatableValue {
    /// Interpolate between two values at progress `t` (0.0 to 1.0).
    pub fn interpolate(&self, to: &AnimatableValue, t: f32) -> Option<AnimatableValue> {
        match (self, to) {
            (AnimatableValue::Float(a), AnimatableValue::Float(b)) => {
                Some(AnimatableValue::Float(a + (b - a) * t))
            }
            (AnimatableValue::Color(a), AnimatableValue::Color(b)) => {
                Some(AnimatableValue::Color(lerp_color(*a, *b, t)))
            }
            (
                AnimatableValue::Dimension(DimensionValue::Length(a)),
                AnimatableValue::Dimension(DimensionValue::Length(b)),
            ) => Some(AnimatableValue::Dimension(DimensionValue::Length(
                a + (b - a) * t,
            ))),
            (
                AnimatableValue::LengthPercentage(LengthPercentageValue::Length(a)),
                AnimatableValue::LengthPercentage(LengthPercentageValue::Length(b)),
            ) => Some(AnimatableValue::LengthPercentage(
                LengthPercentageValue::Length(a + (b - a) * t),
            )),
            (
                AnimatableValue::LengthPercentage(LengthPercentageValue::Zero),
                AnimatableValue::LengthPercentage(LengthPercentageValue::Length(b)),
            ) => Some(AnimatableValue::LengthPercentage(
                LengthPercentageValue::Length(b * t),
            )),
            (
                AnimatableValue::LengthPercentage(LengthPercentageValue::Length(a)),
                AnimatableValue::LengthPercentage(LengthPercentageValue::Zero),
            ) => Some(AnimatableValue::LengthPercentage(
                LengthPercentageValue::Length(a * (1.0 - t)),
            )),
            (
                AnimatableValue::LengthPercentageAuto(LengthPercentageAutoValue::Length(a)),
                AnimatableValue::LengthPercentageAuto(LengthPercentageAutoValue::Length(b)),
            ) => Some(AnimatableValue::LengthPercentageAuto(
                LengthPercentageAutoValue::Length(a + (b - a) * t),
            )),

            // Percentage-to-percentage, for all three value types (#255).
            //
            // Until an authored keyframe stop could carry a percentage at all
            // there was nothing to interpolate, so these arms did not exist —
            // and adding `Percent` to the extractor without adding them would
            // have made a percentage stop *step* at 50% instead of animating,
            // via the `_ => None` snap below. Better than being dropped, but
            // not the fix.
            (
                AnimatableValue::Dimension(DimensionValue::Percent(a)),
                AnimatableValue::Dimension(DimensionValue::Percent(b)),
            ) => Some(AnimatableValue::Dimension(DimensionValue::Percent(
                a + (b - a) * t,
            ))),
            (
                AnimatableValue::LengthPercentage(LengthPercentageValue::Percent(a)),
                AnimatableValue::LengthPercentage(LengthPercentageValue::Percent(b)),
            ) => Some(AnimatableValue::LengthPercentage(
                LengthPercentageValue::Percent(a + (b - a) * t),
            )),
            (
                AnimatableValue::LengthPercentageAuto(LengthPercentageAutoValue::Percent(a)),
                AnimatableValue::LengthPercentageAuto(LengthPercentageAutoValue::Percent(b)),
            ) => Some(AnimatableValue::LengthPercentageAuto(
                LengthPercentageAutoValue::Percent(a + (b - a) * t),
            )),

            // `Zero` is unitless, so it pairs with a percentage as readily as
            // with a length — `padding: 0` to `padding: 10%` is a legal
            // animation and must not snap.
            (
                AnimatableValue::LengthPercentage(LengthPercentageValue::Zero),
                AnimatableValue::LengthPercentage(LengthPercentageValue::Percent(b)),
            ) => Some(AnimatableValue::LengthPercentage(
                LengthPercentageValue::Percent(b * t),
            )),
            (
                AnimatableValue::LengthPercentage(LengthPercentageValue::Percent(a)),
                AnimatableValue::LengthPercentage(LengthPercentageValue::Zero),
            ) => Some(AnimatableValue::LengthPercentage(
                LengthPercentageValue::Percent(a * (1.0 - t)),
            )),
            (
                AnimatableValue::LengthPercentage(LengthPercentageValue::Zero),
                AnimatableValue::LengthPercentage(LengthPercentageValue::Zero),
            ) => Some(AnimatableValue::LengthPercentage(
                LengthPercentageValue::Zero,
            )),
            (AnimatableValue::Transform(a), AnimatableValue::Transform(b)) => {
                Some(AnimatableValue::Transform(a.interpolate(b, t as f64)))
            }
            (AnimatableValue::Visibility(a), AnimatableValue::Visibility(b)) => Some(
                AnimatableValue::Visibility(interpolate_visibility(*a, *b, t)),
            ),
            // Each axis as a length-percentage, on its own. Every pair of
            // length-percentages interpolates (a mixed pair as a `calc()`,
            // #767); the fallback to the end value is kept for safety.
            (AnimatableValue::CornerRadius(ax, ay), AnimatableValue::CornerRadius(bx, by)) => {
                let lp = |a: &LengthPercentageValue, b: &LengthPercentageValue| {
                    match AnimatableValue::LengthPercentage(*a)
                        .interpolate(&AnimatableValue::LengthPercentage(*b), t)
                    {
                        Some(AnimatableValue::LengthPercentage(v)) => v,
                        _ => *b,
                    }
                };
                Some(AnimatableValue::CornerRadius(lp(ax, bx), lp(ay, by)))
            }
            // Two colours interpolate; `none` and `currentcolor` are
            // discrete (SVG 2 §13.4: a paint interpolates only as a colour).
            (
                AnimatableValue::SvgPaint(SvgPaintValue::Color(a)),
                AnimatableValue::SvgPaint(SvgPaintValue::Color(b)),
            ) => Some(AnimatableValue::SvgPaint(SvgPaintValue::Color(lerp_color(
                *a, *b, t,
            )))),
            // Item by item, each a length-percentage, when the lists are the
            // same length (`none` against `none` among them); otherwise
            // discrete.
            (AnimatableValue::DashArray(a), AnimatableValue::DashArray(b))
                if a.len() == b.len() =>
            {
                let items = a
                    .iter()
                    .zip(b.iter())
                    .map(|(a, b)| {
                        match AnimatableValue::LengthPercentage(*a)
                            .interpolate(&AnimatableValue::LengthPercentage(*b), t)
                        {
                            Some(AnimatableValue::LengthPercentage(v)) => Some(v),
                            _ => None,
                        }
                    })
                    .collect::<Option<Arc<[_]>>>()?;
                Some(AnimatableValue::DashArray(items))
            }
            // Two paths with the same commands, once made absolute,
            // interpolate number by number; any other pair (`none` among
            // them) is discrete.
            (AnimatableValue::Path(Some(a)), AnimatableValue::Path(Some(b))) => {
                Some(AnimatableValue::Path(Some(a.interpolate(b, t)?)))
            }
            // A length against a percentage (or a `calc()`) interpolates as a
            // `calc()`: its length and percentage parts each go their own way
            // (css-values-4 §3.4.3; #767). Every pair of the same kind was
            // matched above, so these arms see only mixed ones.
            (AnimatableValue::Dimension(a), AnimatableValue::Dimension(b)) => {
                let (px, pct) = lerp_mixed(dimension_parts(a)?, dimension_parts(b)?, t);
                Some(AnimatableValue::Dimension(DimensionValue::Calc { px, pct }))
            }
            (AnimatableValue::LengthPercentage(a), AnimatableValue::LengthPercentage(b)) => {
                let (px, pct) = lerp_mixed(lp_parts(a), lp_parts(b), t);
                Some(AnimatableValue::LengthPercentage(
                    LengthPercentageValue::Calc { px, pct },
                ))
            }
            (
                AnimatableValue::LengthPercentageAuto(a),
                AnimatableValue::LengthPercentageAuto(b),
            ) => {
                let (px, pct) = lerp_mixed(lpa_parts(a)?, lpa_parts(b)?, t);
                Some(AnimatableValue::LengthPercentageAuto(
                    LengthPercentageAutoValue::Calc { px, pct },
                ))
            }
            // Incompatible types — `auto`, a sizing keyword, or two different
            // value kinds — are discrete: an animation flips at the midpoint,
            // and a transition does not start (`Self::transitionable`, #3320).
            _ => None,
        }
    }

    /// Whether `self` and `to` are **transitionable** (css-transitions-1
    /// §3, the precondition of items 1 and 4.2): whether the pair
    /// interpolates rather than being discrete. A pair that is not starts no
    /// transition, and cancels a running one, so the value changes at once:
    /// rinch has no `transition-behavior: allow-discrete`.
    ///
    /// Whether [`Self::interpolate`] answers depends on the two values
    /// alone, never on the progress, so one sample decides it.
    pub fn transitionable(&self, to: &AnimatableValue) -> bool {
        self.interpolate(to, 0.5).is_some()
    }

    /// Whether two animatable values denote the **same computed value**.
    ///
    /// css-transitions-1 §3 "Starting of transitions" compares a running
    /// transition's end value against the value in the after-change style, and
    /// both are computed values off the same resolution path — so this is an
    /// equality test, not a distance test. It uses the tolerances the style
    /// differ uses (a thousandth of a pixel for lengths, exact 8-bit channels
    /// for colours) so that "the differ saw a change" and
    /// "the running transition is already serving that change" are decided on
    /// one notion of sameness.
    ///
    /// Two values of different kinds are never the same value, with one
    /// deliberate exception: `LengthPercentage`'s unitless `Zero` and a zero
    /// `Length` are the same computed value and compare equal. A percentage
    /// compares only against a percentage — resolving one needs a containing
    /// block, which style resolution does not have at diff time.
    ///
    /// Two transforms are the same value by [`lists_equivalent`]: lists of
    /// different lengths (`none` and an identity list among them) never are.
    pub fn same_computed_value(&self, other: &AnimatableValue) -> bool {
        use super::diff::{approx_eq, colors_equal};
        match (self, other) {
            (AnimatableValue::Float(a), AnimatableValue::Float(b)) => approx_eq(*a, *b),
            (AnimatableValue::Color(a), AnimatableValue::Color(b)) => colors_equal(*a, *b),
            (AnimatableValue::Dimension(a), AnimatableValue::Dimension(b)) => dimension_eq(a, b),
            (AnimatableValue::LengthPercentage(a), AnimatableValue::LengthPercentage(b)) => {
                length_percentage_eq(a, b)
            }
            (
                AnimatableValue::LengthPercentageAuto(a),
                AnimatableValue::LengthPercentageAuto(b),
            ) => length_percentage_auto_eq(a, b),
            (AnimatableValue::Transform(a), AnimatableValue::Transform(b)) => {
                lists_equivalent(&a.functions, &b.functions)
            }
            (AnimatableValue::Visibility(a), AnimatableValue::Visibility(b)) => a == b,
            (AnimatableValue::CornerRadius(ax, ay), AnimatableValue::CornerRadius(bx, by)) => {
                length_percentage_eq(ax, bx) && length_percentage_eq(ay, by)
            }
            (
                AnimatableValue::SvgPaint(SvgPaintValue::Color(a)),
                AnimatableValue::SvgPaint(SvgPaintValue::Color(b)),
            ) => colors_equal(*a, *b),
            (AnimatableValue::SvgPaint(a), AnimatableValue::SvgPaint(b)) => a == b,
            (AnimatableValue::DashArray(a), AnimatableValue::DashArray(b)) => {
                a.len() == b.len()
                    && a.iter()
                        .zip(b.iter())
                        .all(|(a, b)| length_percentage_eq(a, b))
            }
            (AnimatableValue::Path(a), AnimatableValue::Path(b)) => a == b,
            _ => false,
        }
    }
}

/// `visibility` at eased progress `p` (css-values-4 §3, "Combining Values":
/// *visibility* is "discrete, except that if one of the values is `visible`,
/// interpolated as a discrete step where values of p between 0 and 1 map to
/// `visible` and other values of p map to the closer endpoint").
///
/// So a closing overlay (`visible → hidden`) stays visible for the whole
/// transition and vanishes at its end, and an opening one (`hidden → visible`)
/// is visible from the first step. Without a `visible` end (`hidden ↔
/// collapse`) it is the ordinary discrete rule, which flips at 50%. A `p`
/// outside `0..=1` (an overshooting `cubic-bezier`) is the closer endpoint.
pub fn interpolate_visibility(
    from: VisibilityValue,
    to: VisibilityValue,
    p: f32,
) -> VisibilityValue {
    let either_visible = from == VisibilityValue::Visible || to == VisibilityValue::Visible;
    if either_visible {
        if p <= 0.0 {
            from
        } else if p >= 1.0 {
            to
        } else {
            VisibilityValue::Visible
        }
    } else if p < 0.5 {
        from
    } else {
        to
    }
}

/// A length-percentage's `(px, fraction)` parts, the shape a `calc()` holds.
fn lp_parts(v: &LengthPercentageValue) -> (f32, f32) {
    match *v {
        LengthPercentageValue::Zero => (0.0, 0.0),
        LengthPercentageValue::Length(px) => (px, 0.0),
        LengthPercentageValue::Percent(p) => (0.0, p),
        LengthPercentageValue::Calc { px, pct } => (px, pct),
    }
}

/// [`lp_parts`] for a size; `None` for `auto` and the sizing keywords, which do
/// not interpolate with a length.
fn dimension_parts(v: &DimensionValue) -> Option<(f32, f32)> {
    match *v {
        DimensionValue::Length(px) => Some((px, 0.0)),
        DimensionValue::Percent(p) => Some((0.0, p)),
        DimensionValue::Calc { px, pct } => Some((px, pct)),
        DimensionValue::Auto | DimensionValue::Intrinsic(_) => None,
    }
}

/// [`lp_parts`] for a margin or inset; `None` for `auto`.
fn lpa_parts(v: &LengthPercentageAutoValue) -> Option<(f32, f32)> {
    match *v {
        LengthPercentageAutoValue::Length(px) => Some((px, 0.0)),
        LengthPercentageAutoValue::Percent(p) => Some((0.0, p)),
        LengthPercentageAutoValue::Calc { px, pct } => Some((px, pct)),
        LengthPercentageAutoValue::Auto => None,
    }
}

fn lerp_mixed(a: (f32, f32), b: (f32, f32), t: f32) -> (f32, f32) {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

fn dimension_eq(a: &DimensionValue, b: &DimensionValue) -> bool {
    use super::diff::approx_eq;
    match (a, b) {
        (DimensionValue::Auto, DimensionValue::Auto) => true,
        // The same sizing keyword is the same value (#2051: the differ now
        // asks this of every size, and `max-content` against itself must not
        // read as a change on each restyle).
        (DimensionValue::Intrinsic(x), DimensionValue::Intrinsic(y)) => x == y,
        (DimensionValue::Length(x), DimensionValue::Length(y)) => approx_eq(*x, *y),
        (DimensionValue::Percent(x), DimensionValue::Percent(y)) => approx_eq(*x, *y),
        (
            DimensionValue::Calc { px: px1, pct: pct1 },
            DimensionValue::Calc { px: px2, pct: pct2 },
        ) => approx_eq(*px1, *px2) && approx_eq(*pct1, *pct2),
        _ => false,
    }
}

fn length_percentage_eq(a: &LengthPercentageValue, b: &LengthPercentageValue) -> bool {
    use super::diff::approx_eq;
    match (a, b) {
        (LengthPercentageValue::Zero, LengthPercentageValue::Zero) => true,
        (LengthPercentageValue::Zero, LengthPercentageValue::Length(v))
        | (LengthPercentageValue::Length(v), LengthPercentageValue::Zero) => approx_eq(*v, 0.0),
        (LengthPercentageValue::Length(x), LengthPercentageValue::Length(y)) => approx_eq(*x, *y),
        (LengthPercentageValue::Percent(x), LengthPercentageValue::Percent(y)) => approx_eq(*x, *y),
        (
            LengthPercentageValue::Calc { px: px1, pct: pct1 },
            LengthPercentageValue::Calc { px: px2, pct: pct2 },
        ) => approx_eq(*px1, *px2) && approx_eq(*pct1, *pct2),
        _ => false,
    }
}

fn length_percentage_auto_eq(a: &LengthPercentageAutoValue, b: &LengthPercentageAutoValue) -> bool {
    use super::diff::approx_eq;
    match (a, b) {
        (LengthPercentageAutoValue::Auto, LengthPercentageAutoValue::Auto) => true,
        (LengthPercentageAutoValue::Length(x), LengthPercentageAutoValue::Length(y)) => {
            approx_eq(*x, *y)
        }
        (LengthPercentageAutoValue::Percent(x), LengthPercentageAutoValue::Percent(y)) => {
            approx_eq(*x, *y)
        }
        (
            LengthPercentageAutoValue::Calc { px: px1, pct: pct1 },
            LengthPercentageAutoValue::Calc { px: px2, pct: pct2 },
        ) => approx_eq(*px1, *px2) && approx_eq(*pct1, *pct2),
        _ => false,
    }
}

/// Linearly interpolate between two colors in sRGB space.
///
/// Per CSS spec, `transparent` interpolates as the other color with alpha 0,
/// not as rgba(0,0,0,0). This avoids dark flashes when transitioning between
/// transparent and a light color.
fn lerp_color(a: Color, b: Color, t: f32) -> Color {
    let mut a = a.to_rgba8();
    let mut b = b.to_rgba8();

    // When one side is fully transparent, inherit RGB from the opaque side
    // so the transition only fades alpha, matching browser behavior.
    if a.a == 0 && b.a != 0 {
        a.r = b.r;
        a.g = b.g;
        a.b = b.b;
    } else if b.a == 0 && a.a != 0 {
        b.r = a.r;
        b.g = a.g;
        b.b = a.b;
    }

    let r = (a.r as f32 + (b.r as f32 - a.r as f32) * t).round() as u8;
    let g = (a.g as f32 + (b.g as f32 - a.g as f32) * t).round() as u8;
    let bl = (a.b as f32 + (b.b as f32 - a.b as f32) * t).round() as u8;
    let alpha = (a.a as f32 + (b.a as f32 - a.a as f32) * t).round() as u8;
    Color::from_rgba8(r, g, bl, alpha)
}
