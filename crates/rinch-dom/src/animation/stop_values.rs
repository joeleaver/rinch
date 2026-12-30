//! One authored keyframe declaration as an animatable value
//! ([`convert_declaration`]), and the specified-value resolution it needs.

use style::properties::PropertyDeclaration;
use style::values::specified::Color as SpecifiedColor;

use crate::computed_style::{
    DimensionValue, LengthPercentageAutoValue, LengthPercentageValue, color_from_specified,
    visibility_from_stylo,
};
use crate::transition::transform::{Affine, TransformOp};
use crate::transition::types::{AnimatableTransform, AnimatableValue, TransitionProperty};

use super::keyframes::StopBasis;

/// Convert a single PropertyDeclaration to our (TransitionProperty, AnimatableValue).
///
/// Every arm reads the **typed** specified value stylo already parsed. This
/// used to serialise each declaration back to CSS text with `to_css()` and
/// re-parse it with a private mini-parser that understood `px` and nothing
/// else — so `width: 10em`, `padding: 1.25rem`, `height: 5%`,
/// `transform: rotate(calc(45deg))` and `transform: translate(50%, 0)` all
/// returned `None` and the whole stop was dropped on the floor (#255).
///
/// `border-*-width` is the one property still going through its serialisation:
/// stylo's `BorderSideWidth` is a newtype over a **private** `LineWidth` field
/// with no accessor, so there is no typed value to match from outside the
/// crate. See `border_width_px`.
pub(super) fn convert_declaration(
    declaration: &PropertyDeclaration,
    basis: &StopBasis,
) -> Option<(TransitionProperty, AnimatableValue)> {
    if let Some((property, color)) = color_declaration(declaration) {
        let color = match color {
            // On `color` itself, `currentcolor` means `inherit` (CSS Color 4
            // §7.1): the parent's colour, not the element's own.
            SpecifiedColor::CurrentColor if property == TransitionProperty::Color => {
                basis.parent_color().or_else(|| basis.color())?
            }
            // The element's own colour, as for every other `currentcolor`.
            SpecifiedColor::CurrentColor => basis.color()?,
            other => color_from_specified(other)?,
        };
        return Some((property, AnimatableValue::Color(color)));
    }

    if let Some(svg) = super::svg_stop_values::svg_declaration(declaration, basis) {
        return Some(svg);
    }

    let len = |lp: &SpecLengthPercentage| StopLength::resolve(lp, basis);

    match declaration {
        // `Opacity` is the second stylo newtype with a private field (see
        // `border_width`), but it always serialises as a bare number — its
        // `Parse` converts a `<percentage>` to a `<number>` up front — so
        // reading the serialisation loses nothing here.
        PropertyDeclaration::Opacity(_) => {
            let mut css = String::new();
            declaration.to_css(&mut css).ok()?;
            let v: f32 = css.trim().parse().ok()?;
            Some((
                TransitionProperty::Opacity,
                AnimatableValue::Float(v.clamp(0.0, 1.0)),
            ))
        }

        PropertyDeclaration::Visibility(v) => Some((
            TransitionProperty::Visibility,
            AnimatableValue::Visibility(visibility_from_stylo(v)),
        )),

        PropertyDeclaration::Width(w) => Some((
            TransitionProperty::Width,
            AnimatableValue::Dimension(size(w, basis)?),
        )),
        PropertyDeclaration::Height(h) => Some((
            TransitionProperty::Height,
            AnimatableValue::Dimension(size(h, basis)?),
        )),

        // `min-*`, `max-*`, `flex-basis`, the insets and the gaps (#3399),
        // each keyword (`auto`, `none`, `content`, `normal`) carried as a
        // keyword, as `layout_props` carries the base style's.
        PropertyDeclaration::MinWidth(w) => Some((
            TransitionProperty::MinWidth,
            AnimatableValue::Dimension(size(w, basis)?),
        )),
        PropertyDeclaration::MinHeight(h) => Some((
            TransitionProperty::MinHeight,
            AnimatableValue::Dimension(size(h, basis)?),
        )),
        PropertyDeclaration::MaxWidth(w) => Some((
            TransitionProperty::MaxWidth,
            AnimatableValue::Dimension(max_size(w, basis)?),
        )),
        PropertyDeclaration::MaxHeight(h) => Some((
            TransitionProperty::MaxHeight,
            AnimatableValue::Dimension(max_size(h, basis)?),
        )),
        PropertyDeclaration::FlexBasis(b) => Some((
            TransitionProperty::FlexBasis,
            AnimatableValue::Dimension(match &**b {
                style::values::generics::flex::GenericFlexBasis::Content => {
                    DimensionValue::Intrinsic(crate::computed_style::IntrinsicSize::Content)
                }
                style::values::generics::flex::GenericFlexBasis::Size(s) => size(s, basis)?,
            }),
        )),
        PropertyDeclaration::Top(i) => Some((TransitionProperty::Top, inset(i, basis)?)),
        PropertyDeclaration::Right(i) => Some((TransitionProperty::Right, inset(i, basis)?)),
        PropertyDeclaration::Bottom(i) => Some((TransitionProperty::Bottom, inset(i, basis)?)),
        PropertyDeclaration::Left(i) => Some((TransitionProperty::Left, inset(i, basis)?)),
        PropertyDeclaration::RowGap(g) => Some((TransitionProperty::RowGap, gap(g, basis)?)),
        PropertyDeclaration::ColumnGap(g) => Some((TransitionProperty::ColumnGap, gap(g, basis)?)),

        PropertyDeclaration::PaddingTop(p) => Some((
            TransitionProperty::PaddingTop,
            AnimatableValue::LengthPercentage(len(&p.0)?.length_percentage()),
        )),
        PropertyDeclaration::PaddingRight(p) => Some((
            TransitionProperty::PaddingRight,
            AnimatableValue::LengthPercentage(len(&p.0)?.length_percentage()),
        )),
        PropertyDeclaration::PaddingBottom(p) => Some((
            TransitionProperty::PaddingBottom,
            AnimatableValue::LengthPercentage(len(&p.0)?.length_percentage()),
        )),
        PropertyDeclaration::PaddingLeft(p) => Some((
            TransitionProperty::PaddingLeft,
            AnimatableValue::LengthPercentage(len(&p.0)?.length_percentage()),
        )),

        PropertyDeclaration::MarginTop(m) => Some((
            TransitionProperty::MarginTop,
            AnimatableValue::LengthPercentageAuto(margin(m, basis)?),
        )),
        PropertyDeclaration::MarginRight(m) => Some((
            TransitionProperty::MarginRight,
            AnimatableValue::LengthPercentageAuto(margin(m, basis)?),
        )),
        PropertyDeclaration::MarginBottom(m) => Some((
            TransitionProperty::MarginBottom,
            AnimatableValue::LengthPercentageAuto(margin(m, basis)?),
        )),
        PropertyDeclaration::MarginLeft(m) => Some((
            TransitionProperty::MarginLeft,
            AnimatableValue::LengthPercentageAuto(margin(m, basis)?),
        )),

        PropertyDeclaration::BorderTopWidth(_) => Some((
            TransitionProperty::BorderTopWidth,
            AnimatableValue::LengthPercentage(border_width(declaration, basis)?),
        )),
        PropertyDeclaration::BorderRightWidth(_) => Some((
            TransitionProperty::BorderRightWidth,
            AnimatableValue::LengthPercentage(border_width(declaration, basis)?),
        )),
        PropertyDeclaration::BorderBottomWidth(_) => Some((
            TransitionProperty::BorderBottomWidth,
            AnimatableValue::LengthPercentage(border_width(declaration, basis)?),
        )),
        PropertyDeclaration::BorderLeftWidth(_) => Some((
            TransitionProperty::BorderLeftWidth,
            AnimatableValue::LengthPercentage(border_width(declaration, basis)?),
        )),

        // `font-size` resolves `em` and `%` against the *parent's* font size
        // (#2056; they used to be declined, when the extractor had only the
        // element's own). The keywords (`larger`, `medium`, …) are declined.
        PropertyDeclaration::FontSize(f) => {
            use style::values::specified::FontSize;
            let px = match f {
                FontSize::Length(lp) => match StopLength::resolve_font_size(lp, basis)? {
                    StopLength::Px(px) => px,
                    StopLength::Percent(p) => p * basis.parent_em(),
                },
                _ => return None,
            };
            Some((TransitionProperty::FontSize, AnimatableValue::Float(px)))
        }

        PropertyDeclaration::Transform(t) => Some((
            TransitionProperty::Transform,
            AnimatableValue::Transform(AnimatableTransform {
                functions: transform_ops(t, basis)?,
            }),
        )),

        // `background-position-x`/`-y` (#468): the first layer's component.
        // The `background-position` shorthand in a stop arrives as these two.
        PropertyDeclaration::BackgroundPositionX(list) => Some((
            TransitionProperty::BackgroundPositionX,
            AnimatableValue::LengthPercentage(position_component(list.0.first()?, basis)?),
        )),
        PropertyDeclaration::BackgroundPositionY(list) => Some((
            TransitionProperty::BackgroundPositionY,
            AnimatableValue::LengthPercentage(position_component(list.0.first()?, basis)?),
        )),

        _ => None, // Unsupported property — silently skip
    }
}

/// One `<position>` component as a `LengthPercentageValue`, the way stylo
/// computes it: `center` is `50%`, a bare side is `0%`/`100%`, a start side
/// with an offset is the offset, and an end side with an offset is
/// `calc(100% - offset)`. That last one is a `Calc`, which interpolates
/// against nothing and snaps — the same as every other mixed pair.
fn position_component<S: style::values::specified::position::Side>(
    c: &style::values::specified::position::PositionComponent<S>,
    basis: &StopBasis,
) -> Option<LengthPercentageValue> {
    use style::values::specified::position::PositionComponent;
    Some(match c {
        PositionComponent::Center => LengthPercentageValue::Percent(0.5),
        PositionComponent::Side(side, None) => {
            if side.is_start() {
                LengthPercentageValue::Zero
            } else {
                LengthPercentageValue::Percent(1.0)
            }
        }
        PositionComponent::Side(side, Some(lp)) if !side.is_start() => {
            match StopLength::resolve(lp, basis)? {
                StopLength::Px(px) => LengthPercentageValue::Calc { px: -px, pct: 1.0 },
                StopLength::Percent(p) => LengthPercentageValue::Percent(1.0 - p),
            }
        }
        PositionComponent::Side(_, Some(lp)) | PositionComponent::Length(lp) => {
            StopLength::resolve(lp, basis)?.length_percentage()
        }
    })
}

/// `width`/`height`: `auto`, a length or a percentage. `min-content` and its
/// siblings are `#[animation(error)]` in stylo and are declined here too.
fn size(s: &style::values::specified::Size, basis: &StopBasis) -> Option<DimensionValue> {
    use style::values::generics::length::GenericSize;
    match s {
        GenericSize::Auto => Some(DimensionValue::Auto),
        GenericSize::LengthPercentage(lp) => Some(StopLength::resolve(&lp.0, basis)?.dimension()),
        _ => None,
    }
}

/// `max-width`/`max-height`: `none` (held as `auto`, as `ComputedStyle`
/// holds it), a length or a percentage. The sizing keywords are declined, as
/// in [`size`].
fn max_size(s: &style::values::specified::MaxSize, basis: &StopBasis) -> Option<DimensionValue> {
    use style::values::generics::length::GenericMaxSize;
    match s {
        GenericMaxSize::None => Some(DimensionValue::Auto),
        GenericMaxSize::LengthPercentage(lp) => {
            Some(StopLength::resolve(&lp.0, basis)?.dimension())
        }
        _ => None,
    }
}

/// `top`/`right`/`bottom`/`left`: `auto`, a length or a percentage. The
/// anchor functions need an anchor element and are declined.
fn inset(i: &style::values::specified::Inset, basis: &StopBasis) -> Option<AnimatableValue> {
    use style::values::generics::position::GenericInset;
    Some(AnimatableValue::LengthPercentageAuto(match i {
        GenericInset::Auto => LengthPercentageAutoValue::Auto,
        GenericInset::LengthPercentage(lp) => {
            StopLength::resolve(lp, basis)?.length_percentage_auto()
        }
        _ => return None,
    }))
}

/// `row-gap`/`column-gap`: `normal` (carried as `auto`, as
/// `transition::layout_props` carries it), a length or a percentage.
fn gap(
    g: &style::values::specified::length::NonNegativeLengthPercentageOrNormal,
    basis: &StopBasis,
) -> Option<AnimatableValue> {
    use style::values::generics::length::GenericLengthPercentageOrNormal;
    Some(AnimatableValue::LengthPercentageAuto(match g {
        GenericLengthPercentageOrNormal::Normal => LengthPercentageAutoValue::Auto,
        GenericLengthPercentageOrNormal::LengthPercentage(lp) => {
            StopLength::resolve(&lp.0, basis)?.length_percentage_auto()
        }
    }))
}

/// `margin-*`: `auto`, a length or a percentage. The two anchor-positioning
/// variants need an anchor element and are declined.
fn margin(
    m: &style::values::specified::length::Margin,
    basis: &StopBasis,
) -> Option<LengthPercentageAutoValue> {
    use style::values::generics::length::GenericMargin;
    match m {
        GenericMargin::Auto => Some(LengthPercentageAutoValue::Auto),
        GenericMargin::LengthPercentage(lp) => {
            Some(StopLength::resolve(lp, basis)?.length_percentage_auto())
        }
        _ => None,
    }
}

/// The animatable colour longhands, with their typed specified value.
///
/// Typed on purpose: stylo serialises an authored keyword verbatim, so
/// re-parsing the CSS text needs a colour parser of its own — and the private
/// one that used to live here knew eleven names, which is how a
/// `rebeccapurple` stop silently dropped out of its animation (#250).
fn color_declaration(
    declaration: &PropertyDeclaration,
) -> Option<(TransitionProperty, &SpecifiedColor)> {
    Some(match declaration {
        PropertyDeclaration::BackgroundColor(c) => (TransitionProperty::BackgroundColor, c),
        PropertyDeclaration::Color(c) => (TransitionProperty::Color, &c.0),
        PropertyDeclaration::BorderTopColor(c) => (TransitionProperty::BorderTopColor, c),
        PropertyDeclaration::BorderRightColor(c) => (TransitionProperty::BorderRightColor, c),
        PropertyDeclaration::BorderBottomColor(c) => (TransitionProperty::BorderBottomColor, c),
        PropertyDeclaration::BorderLeftColor(c) => (TransitionProperty::BorderLeftColor, c),
        _ => return None,
    })
}

// =============================================================================
// Specified-value resolution
// =============================================================================

pub(super) type SpecLengthPercentage = style::values::specified::LengthPercentage;

/// A `<length-percentage>` from an authored keyframe stop, resolved as far as
/// the extractor can take it.
///
/// It is deliberately *not* total. A keyframe stop is read before layout, with
/// no stylo `Context`, so anything needing more than a font size is declined —
/// by name, so the gaps are a list rather than a shrug:
///
/// - `calc()` — may mix lengths and percentages, and flattening needs the
///   containing block.
/// - `vw`/`vh`/`vmin`/`vmax`/`svh`/… — needs the viewport (stylo's `Device` is
///   not threaded into the extractor).
/// - `cqw`/`cqh`/… — needs a query container.
/// - every font-relative unit but `em` and `rem`: `ex`, `ch`, `cap`, `ic`,
///   `lh` and their `r` forms need font metrics we do not carry here.
///
/// A declined value means the whole stop is dropped for that property, exactly
/// as before — the point of #255 is that the *list above* used to also contain
/// `em`, `rem` and every percentage.
#[derive(Clone, Copy)]
pub(super) enum StopLength {
    Px(f32),
    Percent(f32),
}

impl StopLength {
    pub(super) fn resolve(lp: &SpecLengthPercentage, basis: &StopBasis) -> Option<Self> {
        use style::values::specified::length::LengthUnit;
        match lp {
            SpecLengthPercentage::Length(len) => {
                let px = match len.length_unit() {
                    LengthUnit::Em => len.unitless_value() * basis.em(),
                    LengthUnit::Rem => len.unitless_value() * basis.rem(),
                    _ => len.to_px_if_absolute()?,
                };
                // `em`/`rem` were never finite-checked (an overflowing
                // product reads as a length, as it did in 0.11).
                (px.is_finite() || len.length_unit().is_font_relative()).then_some(Self::Px(px))
            }
            SpecLengthPercentage::Percentage(pct) => Some(Self::Percent(pct.get())),
            _ => None,
        }
    }

    /// `resolve` for `font-size`, whose `em` is the parent's font size.
    fn resolve_font_size(lp: &SpecLengthPercentage, basis: &StopBasis) -> Option<Self> {
        use style::values::specified::length::LengthUnit;
        if let SpecLengthPercentage::Length(len) = lp
            && len.length_unit() == LengthUnit::Em
        {
            return Some(Self::Px(len.unitless_value() * basis.parent_em()));
        }
        Self::resolve(lp, basis)
    }

    fn dimension(self) -> DimensionValue {
        match self {
            Self::Px(px) => DimensionValue::Length(px),
            Self::Percent(p) => DimensionValue::Percent(p),
        }
    }

    pub(super) fn length_percentage(self) -> LengthPercentageValue {
        match self {
            // A zero length is unitless, and `LengthPercentageValue` has a
            // variant that says so. It matters: `Zero` interpolates against a
            // percentage as well as against a length, so `padding: 0` to
            // `padding: 20%` animates instead of snapping.
            Self::Px(0.0) => LengthPercentageValue::Zero,
            Self::Px(px) => LengthPercentageValue::Length(px),
            Self::Percent(p) => LengthPercentageValue::Percent(p),
        }
    }

    pub(super) fn length_percentage_auto(self) -> LengthPercentageAutoValue {
        match self {
            Self::Px(px) => LengthPercentageAutoValue::Length(px),
            Self::Percent(p) => LengthPercentageAutoValue::Percent(p),
        }
    }
}

/// `border-*-width`, the one property that has to go through its own CSS
/// serialisation.
///
/// `style::values::specified::BorderSideWidth` is `struct BorderSideWidth(LineWidth)`
/// with a **private** field and no accessor, so there is no way to match its
/// typed value from outside stylo — `to_css()` or a full `computed::Context`
/// are the only doors, and building a `Context` here is the larger change this
/// extractor still wants. `border-width` takes no percentage in CSS, so the
/// grammar this has to cover is just `thin | medium | thick | <length>`.
fn border_width(
    declaration: &PropertyDeclaration,
    basis: &StopBasis,
) -> Option<LengthPercentageValue> {
    let mut css = String::new();
    declaration.to_css(&mut css).ok()?;
    let css = css.trim();
    // The CSS 2.1 keyword widths, as stylo computes them.
    let px = match css {
        "thin" => 1.0,
        "medium" => 3.0,
        "thick" => 5.0,
        _ => serialised_length_px(css, basis)?,
    };
    Some(LengthPercentageValue::Length(px))
}

/// A length from stylo's own serialisation: `10px`, `1.5em`, `0.5rem`, `0`.
/// Anything else — a `calc()`, a viewport unit, a container unit — is declined,
/// same as [`StopLength::resolve`].
fn serialised_length_px(css: &str, basis: &StopBasis) -> Option<f32> {
    let css = css.trim();
    if css == "0" {
        return Some(0.0);
    }
    // `rem` before `em`: it ends in "em" too.
    let (num, scale) = if let Some(num) = css.strip_suffix("px") {
        (num, 1.0)
    } else if let Some(num) = css.strip_suffix("rem") {
        (num, basis.rem())
    } else {
        (css.strip_suffix("em")?, basis.em())
    };
    let v: f32 = num.trim().parse().ok()?;
    (v * scale).is_finite().then_some(v * scale)
}

/// A specified `transform` list as the function list the cascade would compute
/// for it (`transform_from_stylo`), so a keyframe stop and a computed style
/// pair function by function (#414). A percentage translate rides in its
/// `Translate` function, as it does there.
///
/// Percentage translates are why this is typed now: `translate(50%, 0)` used to
/// be parsed by a `strip_suffix("px")` and dropped, taking the whole transform
/// with it (#412). `calc(45deg)` came back the same way — `Angle::degrees()`
/// resolves a `calc()` angle with no context, where `strip_suffix("deg")`
/// could not.
///
/// The 3D functions map to the same [`TransformOp`]s `transform_from_stylo`
/// builds (#405), so a keyframed `rotateX()` interpolates exactly as a
/// transitioned one. A `translateZ`/`translate3d` z or a `perspective()` depth
/// in a unit this extractor cannot resolve (`vw`, a `calc()`) drops the stop,
/// as an unresolvable translate always has.
fn transform_ops(
    transform: &style::values::specified::Transform,
    basis: &StopBasis,
) -> Option<Vec<TransformOp>> {
    use style::values::generics::transform::GenericTransformOperation as Op;

    // A translate's pixel and percentage parts, `(px, fraction)`; an absent
    // axis is `(0, 0)`.
    let split = |lp: Option<&SpecLengthPercentage>| match lp {
        None => Some((0.0, 0.0)),
        Some(lp) => match StopLength::resolve(lp, basis)? {
            StopLength::Px(px) => Some((px as f64, 0.0)),
            StopLength::Percent(p) => Some((0.0, p as f64)),
        },
    };
    let translate = |x: Option<&SpecLengthPercentage>, y: Option<&SpecLengthPercentage>, z: f64| {
        let (px, pct_x) = split(x)?;
        let (py, pct_y) = split(y)?;
        Some(TransformOp::Translate {
            px: [px, py],
            pct: [pct_x, pct_y],
            z,
        })
    };
    // A `<length>` (a z, a perspective depth): the same units `split`
    // resolves, and no percentage.
    let length = |l: &style::values::specified::Length| match StopLength::resolve(
        &SpecLengthPercentage::from(l.clone()),
        basis,
    )? {
        StopLength::Px(px) => Some(px as f64),
        StopLength::Percent(_) => None,
    };

    // `transform: none` is the empty list, which pads to identity functions of
    // whatever the other stop holds.
    transform
        .0
        .iter()
        .map(|op| {
            Some(match op {
                Op::Matrix(mat) => TransformOp::Matrix(Affine::from_matrix([
                    mat.a.resolve()? as f64,
                    mat.b.resolve()? as f64,
                    mat.c.resolve()? as f64,
                    mat.d.resolve()? as f64,
                    mat.e.resolve()? as f64,
                    mat.f.resolve()? as f64,
                ])),
                Op::Matrix3D(m) => {
                    let mut v = [0.0f64; 16];
                    for (out, n) in v.iter_mut().zip([
                        &m.m11, &m.m12, &m.m13, &m.m14, &m.m21, &m.m22, &m.m23, &m.m24, &m.m31,
                        &m.m32, &m.m33, &m.m34, &m.m41, &m.m42, &m.m43, &m.m44,
                    ]) {
                        *out = n.resolve()? as f64;
                    }
                    TransformOp::matrix3d(v)
                }
                Op::Rotate(angle) | Op::RotateZ(angle) => {
                    TransformOp::Rotate(angle.degrees()?.to_radians() as f64)
                }
                Op::RotateX(angle) => {
                    TransformOp::rotate3d(1.0, 0.0, 0.0, angle.degrees()?.to_radians() as f64)
                }
                Op::RotateY(angle) => {
                    TransformOp::rotate3d(0.0, 1.0, 0.0, angle.degrees()?.to_radians() as f64)
                }
                Op::Rotate3D(x, y, z, angle) => TransformOp::rotate3d(
                    x.resolve()? as f64,
                    y.resolve()? as f64,
                    z.resolve()? as f64,
                    angle.degrees()?.to_radians() as f64,
                ),
                Op::Scale(sx, sy) => {
                    TransformOp::Scale(sx.resolve()? as f64, sy.resolve()? as f64, 1.0)
                }
                Op::ScaleX(sx) => TransformOp::Scale(sx.resolve()? as f64, 1.0, 1.0),
                Op::ScaleY(sy) => TransformOp::Scale(1.0, sy.resolve()? as f64, 1.0),
                Op::ScaleZ(sz) => TransformOp::Scale(1.0, 1.0, sz.resolve()? as f64),
                Op::Scale3D(sx, sy, sz) => TransformOp::Scale(
                    sx.resolve()? as f64,
                    sy.resolve()? as f64,
                    sz.resolve()? as f64,
                ),
                Op::SkewX(angle) => TransformOp::SkewX(angle.degrees()?.to_radians() as f64),
                Op::SkewY(angle) => TransformOp::SkewY(angle.degrees()?.to_radians() as f64),
                Op::Skew(ax, ay) => TransformOp::Skew(
                    ax.degrees()?.to_radians() as f64,
                    ay.degrees()?.to_radians() as f64,
                ),
                Op::TranslateX(tx) => translate(Some(tx), None, 0.0)?,
                Op::TranslateY(ty) => translate(None, Some(ty), 0.0)?,
                Op::Translate(tx, ty) => translate(Some(tx), Some(ty), 0.0)?,
                Op::Translate3D(tx, ty, tz) => translate(Some(tx), Some(ty), length(tz)?)?,
                Op::TranslateZ(tz) => translate(None, None, length(tz)?)?,
                Op::Perspective(p) => match p {
                    style::values::generics::transform::GenericPerspectiveFunction::None => {
                        TransformOp::perspective(f64::INFINITY)
                    }
                    style::values::generics::transform::GenericPerspectiveFunction::Length(l) => {
                        TransformOp::perspective(length(l)?)
                    }
                },
                // stylo's own interpolation intermediates, which a specified
                // value never holds.
                _ => TransformOp::Matrix(Affine::IDENTITY),
            })
        })
        .collect()
}
