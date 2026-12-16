//! `transform` and `transform-origin` Stylo conversion.

use crate::computed_style::values::*;

/// A computed `transform`, composed about a `transform-origin` whose z is
/// `origin_z` CSS px (#997; the x and y are applied at paint).
pub(in crate::computed_style::from_stylo) fn transform_from_stylo(
    transform: &style::values::computed::Transform,
    origin_z: f64,
) -> TransformValue {
    use crate::transition::{Affine, TransformOp, compose_about_origin_z};
    use style::values::generics::transform::GenericTransformOperation;

    if transform.0.is_empty() {
        return TransformValue::default();
    }

    // The percentage part of a translate cannot be resolved here — the
    // element's border box is not known until Taffy has run — so a
    // `Translate` function carries it beside its pixel part, and composing the
    // list accumulates its *linear form* in (width, height), each translate in
    // the frame the functions before it establish (#212; see `Affine::then`).
    let split = |lp: Option<&style::values::computed::LengthPercentage>| {
        lp.map_or((0.0, 0.0), length_or_pct_split)
    };
    let translate = |x: Option<&style::values::computed::LengthPercentage>,
                     y: Option<&style::values::computed::LengthPercentage>,
                     z: f64| {
        let (px, pct_x) = split(x);
        let (py, pct_y) = split(y);
        TransformOp::Translate {
            px: [px, py],
            pct: [pct_x, pct_y],
            z,
        }
    };
    let functions: Vec<TransformOp> = transform
        .0
        .iter()
        .map(|op| match op {
            GenericTransformOperation::Matrix(mat) => TransformOp::Matrix(Affine::from_matrix([
                mat.a as f64,
                mat.b as f64,
                mat.c as f64,
                mat.d as f64,
                mat.e as f64,
                mat.f as f64,
            ])),
            GenericTransformOperation::Matrix3D(m) => TransformOp::matrix3d(
                [
                    m.m11, m.m12, m.m13, m.m14, m.m21, m.m22, m.m23, m.m24, m.m31, m.m32, m.m33,
                    m.m34, m.m41, m.m42, m.m43, m.m44,
                ]
                .map(f64::from),
            ),
            GenericTransformOperation::Rotate(angle)
            | GenericTransformOperation::RotateZ(angle) => TransformOp::Rotate(angle.radians64()),
            GenericTransformOperation::RotateX(angle) => {
                TransformOp::rotate3d(1.0, 0.0, 0.0, angle.radians64())
            }
            GenericTransformOperation::RotateY(angle) => {
                TransformOp::rotate3d(0.0, 1.0, 0.0, angle.radians64())
            }
            GenericTransformOperation::Rotate3D(x, y, z, angle) => {
                TransformOp::rotate3d(*x as f64, *y as f64, *z as f64, angle.radians64())
            }
            GenericTransformOperation::Scale(sx, sy) => {
                TransformOp::Scale(*sx as f64, *sy as f64, 1.0)
            }
            GenericTransformOperation::ScaleX(sx) => TransformOp::Scale(*sx as f64, 1.0, 1.0),
            GenericTransformOperation::ScaleY(sy) => TransformOp::Scale(1.0, *sy as f64, 1.0),
            GenericTransformOperation::ScaleZ(sz) => TransformOp::Scale(1.0, 1.0, *sz as f64),
            GenericTransformOperation::Scale3D(sx, sy, sz) => {
                TransformOp::Scale(*sx as f64, *sy as f64, *sz as f64)
            }
            GenericTransformOperation::TranslateX(tx) => translate(Some(tx), None, 0.0),
            GenericTransformOperation::TranslateY(ty) => translate(None, Some(ty), 0.0),
            GenericTransformOperation::Translate(tx, ty) => translate(Some(tx), Some(ty), 0.0),
            // `translate3d()` carries two `LengthPercentage`s, and goes
            // through the same percentage split as `translate()` (#212).
            GenericTransformOperation::Translate3D(tx, ty, tz) => {
                translate(Some(tx), Some(ty), tz.px() as f64)
            }
            GenericTransformOperation::TranslateZ(tz) => translate(None, None, tz.px() as f64),
            GenericTransformOperation::SkewX(angle) => TransformOp::SkewX(angle.radians64()),
            GenericTransformOperation::SkewY(angle) => TransformOp::SkewY(angle.radians64()),
            GenericTransformOperation::Skew(ax, ay) => {
                TransformOp::Skew(ax.radians64(), ay.radians64())
            }
            GenericTransformOperation::Perspective(p) => {
                TransformOp::perspective(p.infinity_or(|l| l.px()) as f64)
            }
            // `InterpolateMatrix` / `AccumulateMatrix` are stylo's own
            // animation intermediates; rinch interpolates function lists
            // itself (#414) and never computes one.
            _ => TransformOp::Matrix(Affine::IDENTITY),
        })
        .collect();

    let (composed, back_facing) = compose_about_origin_z(&functions, origin_z);
    let (m, pct_w, pct_h) = (composed.matrix, composed.pct_w, composed.pct_h);
    let has_pct = pct_w.iter().chain(&pct_h).any(|c| c.abs() > 1e-9);

    let is_identity = !has_pct
        && (m[0] - 1.0).abs() < 1e-6
        && m[1].abs() < 1e-6
        && m[2].abs() < 1e-6
        && (m[3] - 1.0).abs() < 1e-6
        && m[4].abs() < 1e-6
        && m[5].abs() < 1e-6;

    TransformValue {
        matrix: m,
        is_identity,
        // The empty list returned `TransformValue::default()` above.
        is_none: false,
        pct_translate_w: pct_w,
        pct_translate_h: pct_h,
        functions,
        back_facing,
    }
}

/// Split a LengthPercentage into (px_value, percentage_fraction).
///
/// Returns `(px, 0.0)` for a plain length, `(0.0, fraction)` for a plain
/// percentage, and the recovered affine pair for a genuinely mixed `calc()` —
/// `translateX(calc(50% - 10px))` yields `(-10.0, 0.5)` (#404; it used to
/// yield `(0.0, 0.0)`, no translation at all). See `from_stylo/calc.rs`.
fn length_or_pct_split(lp: &style::values::computed::LengthPercentage) -> (f64, f64) {
    let (px, pct) = super::super::calc::split_length_percentage(lp);
    (px as f64, pct as f64)
}

pub(in crate::computed_style::from_stylo) fn transform_origin_component_from_stylo(
    origin: &style::values::computed::LengthPercentage,
) -> LengthPercentageValue {
    if let Some(len) = origin.to_length() {
        LengthPercentageValue::Length(len.px())
    } else if let Some(pct) = origin.to_percentage() {
        LengthPercentageValue::Percent(pct.0)
    } else {
        // A mixed calc used to degrade to the 50% default; carry the pair
        // and let paint resolve it against the box (#278/#404 family).
        let (px, pct) = super::super::calc::split_length_percentage(origin);
        LengthPercentageValue::Calc { px, pct }
    }
}
