//! Where an SVG element's paint reaches (#3308): the rect damage names for a
//! shape or a group that changed, in place of its whole `<svg>` box.
//!
//! SVG content has no box of its own (the `<svg>` is a replaced element and
//! paints its content itself), so a changed shape used to damage the whole
//! `<svg>`: a gauge easing its arc repainted the gauge's box every frame.

use peniko::kurbo::{Affine, Rect};

use super::transform::depends_on_content;
use super::{DrawnShape, Inherited, Resolver, SvgViewport, renders};
use crate::node::{Node, NodeKind, NodeTree, RawNodeId};

/// `node`'s `<svg>` and the ink of what `node`'s *subject* draws (below), in
/// the `<svg>`'s border-box space in CSS px (before the `<svg>`'s own CSS
/// transform): `Some((svg, None))` when it draws nothing. `None` when `node`
/// is not SVG content (the `<svg>` itself included), or has no `<svg>` above
/// it.
///
/// The ink is what the painter draws, measured by the painter's own
/// [`DrawnShape`]: geometry, transforms, stroke reach, dashes or not (a dash
/// never reaches past the solid stroke). A group's is its drawn shapes'
/// union.
pub(crate) fn content_ink<'a>(
    get: &dyn Fn(RawNodeId) -> Option<&'a Node>,
    node: &'a Node,
) -> Option<(RawNodeId, Option<Rect>)> {
    let Subject {
        svg_id,
        subject,
        chain,
    } = subject(get, node)?;
    let svg = get(svg_id)?;
    let drawn = (|| {
        let viewport = SvgViewport::new(
            svg,
            0.0,
            0.0,
            svg.layout.width as f64,
            svg.layout.height as f64,
        )?;
        let r = Resolver {
            get,
            viewport: viewport.size,
        };
        // Content under anything but `<g>` groups (a nested `<svg>`, `<defs>`)
        // is not drawn by the painter, nor is a hidden group's.
        if !renders(subject) || chain.iter().any(|el| el.tag() != Some("g") || !renders(el)) {
            return None;
        }
        let inherited = chain.iter().rev().fold(
            Inherited::at(viewport.user_to_box).derive(svg, r),
            |i, el| i.derive(el, r),
        );
        drawn_ink(subject, inherited, r)
    })();
    Some((svg_id, drawn))
}

/// The element whose ink a change of `node` names, with its `<svg>` and the
/// SVG content between them.
struct Subject<'a> {
    svg_id: RawNodeId,
    /// `node` itself, unless a group above it resolves its `transform`
    /// against its content (`transform-box: fill-box` or `stroke-box`,
    /// #3308 part 3): a change of `node` moves that group's origin, and with
    /// it every other child, so the outermost such group is the subject.
    subject: &'a Node,
    /// The subject's ancestors below the `<svg>`, nearest first.
    chain: Vec<&'a Node>,
}

/// [`Subject`] of `node`; `None` when `node` is not SVG content under an
/// `<svg>`.
fn subject<'a>(get: &dyn Fn(RawNodeId) -> Option<&'a Node>, node: &'a Node) -> Option<Subject<'a>> {
    if !rinch_core::dom::is_svg_content_tag(node.tag()?) {
        return None;
    }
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
    Some(match chain.iter().rposition(|el| depends_on_content(el)) {
        Some(i) => Subject {
            svg_id,
            subject: chain[i],
            chain: chain.split_off(i + 1),
        },
        None => Subject {
            svg_id,
            subject: node,
            chain,
        },
    })
}

/// What `el` draws under `inherited`: a shape's ink, or the union of a
/// group's drawn shapes. `None` when it draws nothing.
fn drawn_ink(el: &Node, inherited: Inherited, r: Resolver) -> Option<Rect> {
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
            let derived = inherited.derive(el, r);
            stack.extend(
                el.children
                    .iter()
                    .filter_map(|&c| (r.get)(c))
                    .map(|c| (c, derived)),
            );
            continue;
        }
        // CSS px: a non-scaling stroke's width is in CSS px at scale 1.
        if let Some(shape) = DrawnShape::new(el, &e.tag, inherited, r, 1.0) {
            let b = shape.ink();
            ink = Some(ink.map_or(b, |i| i.union(b)));
        }
    }
    ink
}

/// The `<svg>` whose content `node` is, or `node` itself when it is an
/// `<svg>`: the root whose inks [`record_content_inks`] renews when `node`'s
/// paint changed. `None` for anything else.
pub(crate) fn content_root<'a>(
    get: &dyn Fn(RawNodeId) -> Option<&'a Node>,
    node: &'a Node,
) -> Option<RawNodeId> {
    let mut el = node;
    loop {
        match el.tag()? {
            "svg" => return Some(el.id),
            t if rinch_core::dom::is_svg_content_tag(t) => el = get(el.parent?)?,
            _ => return None,
        }
    }
}

/// Record the ink of every element of `svg_id`'s content, as
/// [`content_ink`] answers it, into `out`, in one walk. Called for each
/// `<svg>` the paint just consumed a change in (`consume_paint_dirty`): a
/// shape's ink depends on its `<g>`s and its `<svg>` (their transforms, the
/// viewBox, the box size) and a group's on its shapes, so the record of every
/// element in it is renewed together, or a later change would damage where
/// one of them no longer is (#3308 review).
pub(crate) fn record_content_inks<'a>(
    get: &dyn Fn(RawNodeId) -> Option<&'a Node>,
    svg_id: RawNodeId,
    out: &mut std::collections::HashMap<RawNodeId, Option<Rect>>,
) {
    let Some(svg) = get(svg_id) else {
        return;
    };
    let viewport = SvgViewport::new(
        svg,
        0.0,
        0.0,
        svg.layout.width as f64,
        svg.layout.height as f64,
    );
    let root = viewport.map(|v| {
        let r = Resolver {
            get,
            viewport: v.size,
        };
        (Inherited::at(v.user_to_box).derive(svg, r), r)
    });
    for &c in &svg.children {
        record(get, c, root, out);
    }
}

/// [`record_content_inks`] for `id` and its content, drawn under `drawn`
/// (`None` when the painter draws nothing here); answers its ink.
fn record<'a>(
    get: &dyn Fn(RawNodeId) -> Option<&'a Node>,
    id: RawNodeId,
    drawn: Option<(Inherited, Resolver<'_, 'a>)>,
    out: &mut std::collections::HashMap<RawNodeId, Option<Rect>>,
) -> Option<Rect> {
    let el = get(id)?;
    let NodeKind::Element(ref e) = el.kind else {
        return None;
    };
    // A nested `<svg>` is its own root; anything else that is not SVG
    // content is not drawn, and neither is what it holds.
    if !rinch_core::dom::is_svg_content_tag(&e.tag) {
        return None;
    }
    let drawn = drawn.filter(|_| renders(el));
    let ink = if e.tag == "g" {
        let below = drawn.map(|(i, r)| (i.derive(el, r), r));
        let mut ink: Option<Rect> = None;
        for &c in &el.children {
            if let Some(b) = record(get, c, below, out) {
                ink = Some(ink.map_or(b, |i| i.union(b)));
            }
        }
        ink
    } else {
        for &c in &el.children {
            record(get, c, None, out);
        }
        drawn.and_then(|(inherited, r)| {
            DrawnShape::new(el, &e.tag, inherited, r, 1.0).map(|s| s.ink())
        })
    };
    out.insert(id, ink);
    ink
}

/// `compute_damage_impl` for SVG content (#3308): what `node`'s subject
/// ([`Subject`]) draws now (`now`, from [`content_ink`]) where its `<svg>`
/// is, and what it drew where its `<svg>` was painted. `add(rect, painted)`
/// answers whether the frame went full. A node with no SVG ink recorded (never painted as SVG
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
    let node = subject(&|id| tree.get_live(id), node).map_or(node, |s| s.subject);
    let recorded = node
        .painted
        .as_ref()
        .and_then(|_| tree.damage.painted_svg_ink.get(&node.id));
    match recorded.copied() {
        Some(Some(r)) => add(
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
        Some(None) => false,
        None => crate::paint::painted_rect_with(tree, svg_id, scale, crate::paint::Outsets::ZERO)
            .is_some_and(|r| add(r, true)),
    }
}
