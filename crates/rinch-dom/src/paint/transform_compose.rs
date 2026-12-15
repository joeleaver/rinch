//! Composing a node's CSS transform onto its parent's: the single source of
//! truth that paint, the dirty-region cull and hit testing share.

use super::*;

/// Compose a node's CSS transform onto `parent_transform`, applied about the
/// node's transform-origin. Percentage-based translate values are resolved
/// against the node's layout box (so they resolve to 0 on a collapsed axis).
/// Returns `parent_transform` unchanged for identity transforms.
///
/// `x`/`y` are the node's absolute position in physical pixels. This is the
/// single source of truth for transform composition — the paint arms, the
/// dirty-region cull test, dirty-region tracking, and hit testing must all
/// agree on it (#142, #143, #199).
///
/// The result is covariant in `scale`: composing at `(s·x, s·y, s)` equals
/// `S · compose(x, y, 1) · S⁻¹` for `S = scale(s)`, which is what lets hit
/// testing pass `scale = 1.0` and work in layout pixels (#202).
pub fn compose_node_transform(
    node: &Node,
    x: f64,
    y: f64,
    scale: f64,
    parent_transform: Affine,
) -> Affine {
    // A non-atomic inline element is not transformable (#1080): its
    // `transform` moves nothing, so its descendants paint untransformed.
    if !node.has_applied_transform() {
        return parent_transform;
    }
    let tf = &node.computed_style.transform;
    let cs = &node.computed_style;
    let origin = (
        cs.transform_origin_x.resolve(node.layout.width),
        cs.transform_origin_y.resolve(node.layout.height),
    );
    compose_transform_parts(
        tf,
        origin,
        (node.layout.width, node.layout.height),
        cs.backface_visibility_hidden,
        x,
        y,
        scale,
        parent_transform,
    )
}

/// The arithmetic of [`compose_node_transform`], over explicit inputs: the
/// transform, its origin resolved in CSS px, and the box it resolves a
/// percentage translate against. The painted frame
/// ([`Frame::Painted`]) composes the transform a node was *painted* with this
/// way, from [`crate::node::PaintedState`].
///
/// A transform that turns the element's back to the viewer under
/// `backface_hidden` (`backface-visibility: hidden`, #997) composes to the zero
/// matrix, the path `scale(0)` and a plane behind the viewer already take: the
/// element and its subtree are neither drawn nor hit, a `position: fixed`
/// descendant included: the transformed element is its containing block, so
/// it paints under this transform (#1372).
#[allow(clippy::too_many_arguments)]
pub(crate) fn compose_transform_parts(
    tf: &crate::computed_style::TransformValue,
    origin: (f32, f32),
    size: (f32, f32),
    backface_hidden: bool,
    x: f64,
    y: f64,
    scale: f64,
    parent_transform: Affine,
) -> Affine {
    if backface_hidden && tf.back_facing {
        return parent_transform * Affine::new([0.0; 6]);
    }
    let mut m = tf.matrix;
    // A percentage translate resolves against the element's own border box —
    // but *in the frame its position in the function list establishes*, so its
    // contribution is a linear form in the box's width and height, not a pair
    // of pixel offsets added to the end of the composed matrix (#212).
    // `TransformValue` carries the four coefficients; this is where the box
    // they multiply finally arrives.
    let (w, h) = (size.0 as f64, size.1 as f64);
    m[4] += tf.pct_translate_w[0] * w + tf.pct_translate_h[0] * h;
    m[5] += tf.pct_translate_w[1] * w + tf.pct_translate_h[1] * h;
    // The translate components are *lengths*: `m[4]`/`m[5]` come from the
    // stylesheet in CSS px and the percentage part resolves against the CSS-px
    // layout box, so both need converting to the physical-pixel space this
    // function composes in (its `x`/`y` inputs and the origin below already
    // are). The linear part (a, b, c, d) is a pure ratio — unit-invariant —
    // and must NOT be scaled (#202).
    m[4] *= scale;
    m[5] *= scale;
    let cx = x + origin.0 as f64 * scale;
    let cy = y + origin.1 as f64 * scale;
    parent_transform * Affine::translate((cx, cy)) * Affine::new(m) * Affine::translate((-cx, -cy))
}

/// [`compose_node_transform`], plus the one case paint never asks it about.
///
/// A `display: contents` node generates no box, so `paint_node`'s zero-size
/// branch hands `parent_transform` straight down to the children rather than
/// composing anything for it — a transform declared on such a node has no box
/// to apply about and is simply not drawn. Hit testing makes the same exception
/// (`local_point`, `crates/rinch/src/app/hit_testing/walk.rs`); a forward walk that
/// composed it anyway would place the node's descendants somewhere paint never
/// puts them.
pub(super) fn compose_transform_step(
    node: &Node,
    x: f64,
    y: f64,
    scale: f64,
    parent_transform: Affine,
    frame: Frame,
) -> Affine {
    let layout = frame.layout(node);
    if node.computed_style.display == DisplayValue::Contents
        && (layout.width == 0.0 || layout.height == 0.0)
    {
        return parent_transform;
    }
    match frame.painted(node) {
        Some(painted) => match &painted.transform {
            Some(t) => compose_transform_parts(
                &t.value,
                t.origin,
                (layout.width, layout.height),
                t.backface_hidden,
                x,
                y,
                scale,
                parent_transform,
            ),
            None => parent_transform,
        },
        None => compose_node_transform(node, x, y, scale, parent_transform),
    }
}
