//! How far a user unit of an SVG element moves on its `<svg>`'s box: what
//! the animation judge needs to tell whether a change of a shape's geometry
//! or stroke would be drawn (#3344).
//!
//! A shape's lengths are user units, which the `<svg>`'s `viewBox` and every
//! `transform` from the `<svg>` down to the shape (the shape's own included)
//! map to the `<svg>`'s box. The largest stretch of that map is how many CSS
//! px of the box a user unit can cover; the judge multiplies it by the
//! device scale and the stretch of the `<svg>`'s HTML ancestors. A dash
//! offset is in the author's `pathLength` units, which the shape's real
//! length rescales again (`stroke::path_length_scale`).

use peniko::kurbo::Affine;

use super::geometry::shape_geometry;
use super::stroke::path_length_scale;
use super::transform::Resolver;
use super::{Inherited, SvgViewport, attrs::non_scaling_stroke};
use crate::computed_style::svg::TransformBox;
use crate::node::{Node, NodeTree, RawNodeId};

/// What one user unit of an SVG element covers on its `<svg>`'s box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct UserUnits {
    /// The largest stretch, in CSS px of the `<svg>`'s box per user unit, of
    /// the map from the element's user space (after its own `transform`) to
    /// that box.
    pub stretch: f64,
    /// What `pathLength` multiplies the dash offset by: `1` with no
    /// `pathLength`; `None` when the element has a `pathLength` and no
    /// geometry to measure it against.
    pub dash: Option<f64>,
    /// `vector-effect: non-scaling-stroke`: the stroke's lengths are CSS px
    /// of the device, not user units, and `stretch` does not apply to them.
    pub non_scaling_stroke: bool,
}

/// [`UserUnits`] for the SVG content element `id`; `None` when the map is
/// not known well enough to judge by (the judge is then exact): not inside
/// an `<svg>`, inside a nested `<svg>`, under a transform resolved against
/// a bounding box (`fill-box`, `stroke-box`), whose origin moves with the
/// very geometry being judged, or a map that is not finite.
pub(crate) fn user_units(tree: &NodeTree, id: RawNodeId) -> Option<UserUnits> {
    let get = |id| tree.get_live(id);
    let el = get(id)?;
    // The chain from the element up to (not including) its `<svg>`.
    let mut chain: Vec<&Node> = Vec::new();
    let mut at = el;
    let root = loop {
        let tag = at.tag()?;
        if tag == "svg" {
            break at;
        }
        if !rinch_core::dom::is_svg_content_tag(tag) {
            return None;
        }
        chain.push(at);
        at = get(at.parent?)?;
    };
    // A nested `<svg>` is laid out by no box of its own.
    if root
        .parent
        .and_then(get)
        .and_then(|p| p.tag())
        .is_some_and(|t| t == "svg" || rinch_core::dom::is_svg_content_tag(t))
    {
        return None;
    }
    if chain.iter().any(|n| {
        let cs = &n.computed_style;
        !cs.transform.is_identity && cs.transform_box != TransformBox::ViewBox
    }) {
        return None;
    }
    let viewport = SvgViewport::new(
        root,
        0.0,
        0.0,
        root.layout.width as f64,
        root.layout.height as f64,
    )?;
    let r = Resolver {
        get: &get,
        viewport: viewport.size,
    };
    let mut inherited = Inherited::at(viewport.user_to_box).derive(root, r);
    for n in chain.iter().rev() {
        inherited = inherited.derive(n, r);
    }
    let stretch = max_stretch(inherited.transform);
    if !stretch.is_finite() {
        return None;
    }
    let dash = if el.attributes().contains_key("pathLength") {
        el.tag()
            .and_then(|tag| shape_geometry(el, tag, viewport.size))
            .map(|(shape, _)| path_length_scale(el, &shape))
            .filter(|s| s.is_finite())
    } else {
        Some(1.0)
    };
    Some(UserUnits {
        stretch,
        dash,
        non_scaling_stroke: non_scaling_stroke(el),
    })
}

/// The largest factor `t`'s linear part stretches any vector by (its largest
/// singular value).
pub(crate) fn max_stretch(t: Affine) -> f64 {
    let [a, b, c, d, _, _] = t.as_coeffs();
    let s = a * a + b * b + c * c + d * d;
    let det = a * d - b * c;
    let root = (s * s - 4.0 * det * det).max(0.0).sqrt();
    ((s + root) / 2.0).sqrt()
}

#[cfg(test)]
#[path = "units_tests.rs"]
mod tests;
