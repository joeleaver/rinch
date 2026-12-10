//! Where an SVG element's paint reaches (#3308): the rect damage names for a
//! shape or a group that changed, in place of its whole `<svg>` box.
//!
//! SVG content has no box of its own (the `<svg>` is a replaced element and
//! paints its content itself), so a changed shape used to damage the whole
//! `<svg>`: a gauge easing its arc repainted the gauge's box every frame.

use peniko::kurbo::{Affine, Rect};

use super::{DrawnShape, Inherited, SvgViewport, renders};
use crate::node::{Node, NodeKind, NodeTree, RawNodeId};

/// `node`'s `<svg>` and the ink of what `node` draws, in the `<svg>`'s
/// border-box space in CSS px (before the `<svg>`'s own CSS transform):
/// `Some((svg, None))` when it draws nothing. `None` when `node` is not SVG
/// content (the `<svg>` itself included), or has no `<svg>` above it.
///
/// The ink is what the painter draws, measured by the painter's own
/// [`DrawnShape`]: geometry, transforms, stroke reach, dashes or not (a dash
/// never reaches past the solid stroke). A group's is its drawn shapes'
/// union.
pub(crate) fn content_ink<'a>(
    get: &dyn Fn(RawNodeId) -> Option<&'a Node>,
    node: &'a Node,
) -> Option<(RawNodeId, Option<Rect>)> {
    let tag = node.tag()?;
    if !rinch_core::dom::is_svg_content_tag(tag) {
        return None;
    }
    // The chain from `node`'s parent up to its `<svg>`, nearest first.
    let mut chain = Vec::new();
    let mut cur = node.parent;
    let svg_id = loop {
        let id = cur?;
        let el = get(id)?;
        match el.tag()? {
            "svg" => break id,
            t if rinch_core::dom::is_svg_content_tag(t) => chain.push(el),
            _ => return None,
        }
        cur = el.parent;
    };
    let svg = get(svg_id)?;
    let drawn = (|| {
        let viewport = SvgViewport::new(
            svg,
            0.0,
            0.0,
            svg.layout.width as f64,
            svg.layout.height as f64,
        )?;
        // Content under anything but `<g>` groups (a nested `<svg>`, `<defs>`)
        // is not drawn by the painter, nor is a hidden group's.
        if !renders(node) || chain.iter().any(|el| el.tag() != Some("g") || !renders(el)) {
            return None;
        }
        let inherited = chain
            .iter()
            .rev()
            .fold(Inherited::at(viewport.user_to_box).derive(svg), |i, el| {
                i.derive(el)
            });
        drawn_ink(get, node, inherited, viewport.diagonal)
    })();
    Some((svg_id, drawn))
}

/// What `el` draws under `inherited`: a shape's ink, or the union of a
/// group's drawn shapes. `None` when it draws nothing.
fn drawn_ink<'a>(
    get: &dyn Fn(RawNodeId) -> Option<&'a Node>,
    el: &'a Node,
    inherited: Inherited,
    diagonal: f64,
) -> Option<Rect> {
    let mut ink: Option<Rect> = None;
    let mut stack = vec![(el, inherited)];
    while let Some((el, inherited)) = stack.pop() {
        let NodeKind::Element(ref e) = el.kind else {
            continue;
        };
        if !renders(el) {
            continue;
        }
        if e.tag == "g" {
            let derived = inherited.derive(el);
            stack.extend(
                el.children
                    .iter()
                    .filter_map(|&c| get(c))
                    .map(|c| (c, derived)),
            );
            continue;
        }
        // CSS px: a non-scaling stroke's width is in CSS px at scale 1.
        if let Some(shape) = DrawnShape::new(el, &e.tag, inherited, diagonal, 1.0) {
            let r = shape.ink();
            ink = Some(ink.map_or(r, |i| i.union(r)));
        }
    }
    ink
}

/// `compute_damage_impl` for SVG content (#3308): what `node` draws now
/// (`now`, from [`content_ink`]) where its `<svg>` is, and what it drew
/// where its `<svg>` was painted. `add(rect, painted)` answers whether the
/// frame went full. A node with no SVG ink recorded (never painted as SVG
/// content) damages its `<svg>`'s painted box instead.
pub(in crate::paint) fn content_damage(
    tree: &NodeTree,
    node: &Node,
    svg_id: RawNodeId,
    now: Option<Rect>,
    scale: f64,
    add: &mut dyn FnMut(Rect, bool) -> bool,
) -> bool {
    let place = |r: Rect, (x, y, t): (f64, f64, Affine)| {
        t.transform_rect_bbox(Rect::new(
            x + r.x0 * scale,
            y + r.y0 * scale,
            x + r.x1 * scale,
            y + r.y1 * scale,
        ))
    };
    if let Some(r) = now
        && add(
            place(
                r,
                crate::paint::compute_absolute_position_and_transform(tree, svg_id, scale),
            ),
            false,
        )
    {
        return true;
    }
    match node.painted.as_ref().map(|p| p.svg_ink) {
        Some(Some(Some(r))) => add(
            place(
                r,
                crate::paint::position_and_transform_in(
                    tree,
                    svg_id,
                    scale,
                    crate::paint::Frame::Painted,
                ),
            ),
            true,
        ),
        Some(Some(None)) => false,
        _ => crate::paint::painted_rect_with(tree, svg_id, scale, crate::paint::Outsets::ZERO)
            .is_some_and(|r| add(r, true)),
    }
}
