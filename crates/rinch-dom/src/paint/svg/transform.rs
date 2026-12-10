//! An SVG element's own transform (#3308, part 3): its computed CSS
//! `transform` about its `transform-origin`, both resolved against its
//! `transform-box`, in its parent's user space.
//!
//! The `transform` attribute is a presentational hint (`crate::svg_hints`),
//! so the computed value is the attribute's unless a rule or the `style`
//! attribute says otherwise, and a transition or an animation of the
//! property moves it as it moves an HTML box's. Lengths are user units (a
//! CSS px is one in the element's user space).
//!
//! The reference box (CSS Transforms 1 §6):
//! - `view-box` (initial): the nearest SVG viewport, its viewBox's size at
//!   the user space's origin, `(0, 0)` (not the viewBox's `x`/`y`);
//! - `fill-box` (and `content-box`): the element's object bounding box in
//!   its own user space, before its own transform: a shape's geometry, a
//!   group's children's boxes under their own transforms;
//! - `stroke-box` (and `border-box`): the same with each stroke's outline.
//!
//! `transform-origin`'s initial value on SVG content is `0 0` (the UA
//! sheet, as in browsers), so `rotate(45deg)` turns a shape about the user
//! space's origin unless it says otherwise.

use peniko::kurbo::{Affine, Rect, Shape, StrokeOpts};

use super::geometry::{shape_geometry, shape_path};
use super::stroke::ShapeStroke;
use super::{ViewportSize, renders, svg_style};
use crate::computed_style::svg::TransformBox;
use crate::node::{Node, NodeKind, RawNodeId};

/// What an SVG element's transform resolves against beyond the element: its
/// `<svg>`'s viewport, and the tree (a group's `fill-box` is its content's).
#[derive(Clone, Copy)]
pub(in crate::paint) struct Resolver<'g, 'a> {
    pub get: &'g dyn Fn(RawNodeId) -> Option<&'a Node>,
    pub viewport: ViewportSize,
}

/// `el`'s own transform in its parent's user space, `None` when it moves
/// nothing (`none`, or a list that composes to the identity). Never read for
/// the `<svg>` itself, whose box `paint_node` transforms.
pub(super) fn own_transform(el: &Node, r: Resolver) -> Option<Affine> {
    let cs = &el.computed_style;
    let tf = &cs.transform;
    if tf.is_identity {
        return None;
    }
    let reference = match cs.transform_box {
        TransformBox::ViewBox => Rect::new(0.0, 0.0, r.viewport.width, r.viewport.height),
        TransformBox::FillBox => bounding_box(el, r, false).unwrap_or(Rect::ZERO),
        TransformBox::StrokeBox => bounding_box(el, r, true).unwrap_or(Rect::ZERO),
    };
    let (w, h) = (reference.width(), reference.height());
    // A percentage translate is of the reference box, each in the frame its
    // place in the list gives it (`TransformValue`'s coefficients, #212).
    let mut m = tf.matrix;
    m[4] += tf.pct_translate_w[0] * w + tf.pct_translate_h[0] * h;
    m[5] += tf.pct_translate_w[1] * w + tf.pct_translate_h[1] * h;
    let origin = (
        reference.x0 + cs.transform_origin_x.resolve(w as f32) as f64,
        reference.y0 + cs.transform_origin_y.resolve(h as f32) as f64,
    );
    Some(Affine::translate(origin) * Affine::new(m) * Affine::translate((-origin.0, -origin.1)))
}

/// Whether `el`'s transform depends on what it holds: a group whose
/// `fill-box` or `stroke-box` moves its origin or a percentage translate
/// when any of its content changes, and with it every child.
pub(super) fn depends_on_content(el: &Node) -> bool {
    el.computed_style.transform_box != TransformBox::ViewBox
        && !el.computed_style.transform.is_identity
        && el.tag() == Some("g")
}

/// `el`'s bounding box in its own user space, before its own transform:
/// the object bounding box, or with `stroke` the stroke bounding box. `None`
/// when it has no geometry (an empty group, a shape that renders nothing).
fn bounding_box(el: &Node, r: Resolver, stroke: bool) -> Option<Rect> {
    let NodeKind::Element(ref e) = el.kind else {
        return None;
    };
    if e.tag == "g" {
        let mut out: Option<Rect> = None;
        for &c in &el.children {
            let Some(child) = (r.get)(c) else {
                continue;
            };
            if !child.tag().is_some_and(rinch_core::dom::is_svg_content_tag)
                || child.tag() == Some("svg")
                || !renders(child)
            {
                continue;
            }
            let Some(b) = bounding_box(child, r, stroke) else {
                continue;
            };
            let b = match own_transform(child, r) {
                Some(t) => t.transform_rect_bbox(b),
                None => b,
            };
            out = Some(out.map_or(b, |o| o.union(b)));
        }
        return out;
    }
    let (shape, _) = shape_geometry(el, &e.tag, r.viewport)?;
    let fill = shape.bounding_box();
    if !stroke {
        return Some(fill);
    }
    let svg = svg_style(el);
    if svg.stroke.resolve(el.computed_style.color).is_none() {
        return Some(fill);
    }
    let s = ShapeStroke::new(svg, el, &shape, r.viewport.diagonal());
    if s.width <= 0.0 {
        return Some(fill);
    }
    let outline = peniko::kurbo::stroke(
        shape_path(&shape),
        &s.kurbo(1.0),
        &StrokeOpts::default(),
        0.01,
    );
    Some(fill.union(outline.bounding_box()))
}
