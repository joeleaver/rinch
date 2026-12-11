//! SVG element painting.
//!
//! The paint properties (`fill`, `stroke`, the stroke's width, dashes, caps,
//! joins, miter limit and the two opacities) and the geometry ones (`cx`,
//! `cy`, `r`, `rx`, `ry`, `x`, `y`, `d`, a `<rect>`'s `width` and `height`)
//! come from the cascade (`ComputedStyle::svg` and `svg_geometry`, #3308), so
//! a stylesheet rule, the `style` attribute and a presentation attribute
//! apply with CSS precedence, and a transition moves them. What the cascade does not carry is read from the
//! element (`attrs`): `opacity` as a presentation attribute, `paint-order`
//! and `vector-effect`.

mod attrs;
mod geometry;
mod ink;
mod stroke;
#[cfg(test)]
mod tests;
mod transform;
mod units;

use peniko::Fill;
use peniko::kurbo::{Affine, Rect};
use std::sync::LazyLock;

use super::painter::{BlendMode, PaintShape, Painter};
use crate::computed_style::svg::{SvgGeometry, SvgStyle};
use crate::node::{Node, NodeKind, NodeTree};
pub(crate) use attrs::parse_paint_order;
use attrs::{declared, declares_in_style, element_opacity, non_scaling_stroke, parse_alpha};
pub(in crate::paint) use geometry::ViewportSize;
use geometry::{parse_viewbox, shape_geometry, shape_path, viewbox_to_box_transform};
pub(super) use ink::content_damage;
pub(crate) use ink::{content_ink, content_root, record_content_inks};
use stroke::ShapeStroke;
pub(in crate::paint) use stroke::stroke_outset;
pub(in crate::paint) use transform::Resolver;
use transform::own_transform;
pub(crate) use units::{UserUnits, max_stretch, user_units};

/// The SVG properties of an element the cascade gave none (one cascaded
/// before it was known to be SVG): every initial value.
static INITIAL: LazyLock<SvgStyle> = LazyLock::new(SvgStyle::default);

/// The geometry of an element the cascade gave none: every initial value.
static INITIAL_GEOMETRY: LazyLock<SvgGeometry> = LazyLock::new(SvgGeometry::default);

/// `node`'s computed SVG properties.
fn svg_style(node: &Node) -> &SvgStyle {
    node.computed_style.svg.as_deref().unwrap_or(&INITIAL)
}

/// `node`'s computed SVG geometry properties.
fn svg_geometry(node: &Node) -> &SvgGeometry {
    node.computed_style
        .svg_geometry
        .as_deref()
        .unwrap_or(&INITIAL_GEOMETRY)
}

/// Paint an `<svg>` element and its shapes (`path`, `rect` with `rx`/`ry`,
/// `circle`, `ellipse`, `line`, `polyline`, `polygon`), at any depth inside
/// `<g>` groups, each under its own and its groups' `transform` (#1538,
/// #1539), with SVG 2's stroke properties (dashes, `pathLength`, miter limit,
/// opacities, `paint-order`, `vector-effect: non-scaling-stroke`) and
/// `opacity` on shapes and groups.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_svg(
    tree: &NodeTree,
    node: &Node,
    painter: &mut dyn Painter,
    scale: f64,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    css_transform: Affine,
) {
    let Some(viewport) = SvgViewport::new(node, x, y, w, h) else {
        return;
    };
    let transform = css_transform * viewport.user_to_box;

    // The `<svg>`'s own CSS `opacity` is its box's (`paint_node`'s layer);
    // an `opacity` *attribute* on it is the SVG presentation attribute, which
    // only this painter reads.
    let svg_box = PaintShape::Rect(Rect::new(x, y, x + w, y + h));
    let root_opacity = if node.computed_style.opacity < 1.0 || declares_in_style(node, "opacity") {
        1.0
    } else {
        node.attributes()
            .get("opacity")
            .and_then(|v| parse_alpha(v.trim()))
            .unwrap_or(1.0)
    };
    if root_opacity <= 0.0 {
        return;
    }
    let root_layer = root_opacity < 1.0;
    if root_layer {
        painter.push_layer(BlendMode::Normal, root_opacity, css_transform, &svg_box);
    }

    // What the `<svg>` hands its content. The `<svg>`'s own `transform` is
    // its box's (`css_transform`).
    let get = |id| tree.get_live(id);
    let r = Resolver {
        get: &get,
        viewport: viewport.size,
    };
    let root = Inherited {
        transform,
        stroke_first: false,
    }
    .derive(node, r);

    // A depth-first walk in document order, so later shapes paint over
    // earlier ones. Iterative: a group's nesting is the document's, and paint
    // must not run out of stack on it. Each frame remembers whether it pushed
    // an opacity layer, popped with the frame.
    let mut stack: Vec<(&Node, Inherited, usize, bool)> = vec![(node, root, 0, root_layer)];
    while let Some((parent, inherited, next, _)) = stack.last_mut() {
        let Some(&child_id) = parent.children.get(*next) else {
            if let Some((_, _, _, true)) = stack.pop() {
                painter.pop_layer();
            }
            continue;
        };
        *next += 1;
        let inherited = *inherited;
        let Some(child) = tree.get_live(child_id) else {
            continue;
        };
        let NodeKind::Element(ref el) = child.kind else {
            continue;
        };
        let tag = el.tag.as_str();
        if !renders(child) {
            continue;
        }
        // `opacity` does not inherit: a group's or a shape's applies to what
        // it paints as a whole (a stroke over its own fill is not seen
        // through), so it is a layer, not an alpha on each paint.
        let opacity = element_opacity(child);
        if opacity <= 0.0 {
            continue;
        }
        if tag == "g" {
            // A hidden group still paints a child that sets `visibility`
            // back to `visible`, so only shapes ask.
            let derived = inherited.derive(child, r);
            // The group's content is not measured, so its layer is the
            // `<svg>` box, which a browser clips SVG content to anyway.
            let layer = opacity < 1.0;
            if layer {
                painter.push_layer(BlendMode::Normal, opacity, css_transform, &svg_box);
            }
            stack.push((child, derived, 0, layer));
            continue;
        }
        let Some(drawn) = DrawnShape::new(child, tag, inherited, r, scale) else {
            continue;
        };
        let layer = opacity < 1.0;
        if layer {
            painter.push_layer(
                BlendMode::Normal,
                opacity,
                Affine::IDENTITY,
                &PaintShape::Rect(drawn.ink().inflate(1.0, 1.0)),
            );
        }
        drawn.paint(painter);
        if layer {
            painter.pop_layer();
        }
    }
}

/// An `<svg>`'s viewport: the map from its user space to its box, and the
/// size in user units its percentage lengths are of.
#[derive(Clone, Copy)]
pub(super) struct SvgViewport {
    pub user_to_box: Affine,
    /// The viewBox's size.
    pub size: ViewportSize,
}

impl SvgViewport {
    /// `node`'s viewport in the box `(x, y, w, h)`, `None` when it draws
    /// nothing. With no `viewBox`, `0 0 24 24` (most icon SVGs).
    pub(super) fn new(node: &Node, x: f64, y: f64, w: f64, h: f64) -> Option<Self> {
        let viewbox = node
            .attributes()
            .get("viewBox")
            .and_then(parse_viewbox)
            .unwrap_or((0.0, 0.0, 24.0, 24.0));
        let (_, _, vb_w, vb_h) = viewbox;
        if vb_w <= 0.0 || vb_h <= 0.0 || w <= 0.0 || h <= 0.0 {
            return None;
        }
        // Honors `preserveAspectRatio="none"` (stretch x and y
        // independently); any other value (including the SVG default
        // `xMidYMid meet`) collapses to uniform scaling centered in the box.
        let preserve_aspect = node.attributes().get("preserveAspectRatio");
        let (sx, sy, tx, ty) = viewbox_to_box_transform(viewbox, (x, y, w, h), preserve_aspect);
        Some(Self {
            user_to_box: Affine::new([sx, 0.0, 0.0, sy, tx, ty]),
            size: ViewportSize {
                width: vb_w,
                height: vb_h,
            },
        })
    }
}

/// Whether `el` renders at all: `display: none` (the property or the
/// presentation attribute) on a group or a shape renders it and its content
/// not at all.
fn renders(el: &Node) -> bool {
    el.computed_style.display != crate::computed_style::DisplayValue::None
        && !el
            .attributes()
            .get("display")
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("none"))
}

/// What an SVG element hands its content that the cascade does not: the
/// transform from user space to the window, and `paint-order`, which this
/// painter reads itself.
#[derive(Clone, Copy)]
pub(super) struct Inherited {
    pub transform: Affine,
    /// `paint-order` puts the stroke before the fill.
    stroke_first: bool,
}

impl Inherited {
    /// The window transform, `paint-order` unknown: enough for geometry.
    pub(super) fn at(transform: Affine) -> Self {
        Self {
            transform,
            stroke_first: false,
        }
    }

    /// `el`'s own values: its `transform` (the computed CSS one, which the
    /// attribute is a hint of, `transform::own_transform`) composes after its
    /// parent's, and a `paint-order` it declares replaces the inherited one.
    pub(super) fn derive(&self, el: &Node, r: Resolver) -> Self {
        // The `<svg>`'s own transform is its box's, applied by `paint_node`
        // (the caller's is the viewBox one).
        let own = (el.tag() != Some("svg"))
            .then(|| own_transform(el, r))
            .flatten();
        let transform = match own {
            Some(own) => self.transform * own,
            None => self.transform,
        };
        Self {
            transform,
            stroke_first: declared(el, "paint-order", parse_paint_order)
                .unwrap_or(self.stroke_first),
        }
    }
}

/// A shape as it is drawn: its geometry, transform, fill and stroke.
pub(super) struct DrawnShape {
    transform: Affine,
    shape: PaintShape,
    fill: Option<(Fill, peniko::Color)>,
    /// The stroke, the transform it is drawn under, the path it strokes and
    /// its colour.
    stroke: Option<(peniko::kurbo::Stroke, Affine, PaintShape, peniko::Color)>,
    stroke_first: bool,
}

impl DrawnShape {
    /// The shape element `el` (a `tag` that draws) under `inherited`, in an
    /// `<svg>` whose viewport `r` holds; `None` when it draws nothing.
    /// `scale` is the device scale.
    pub(super) fn new(
        el: &Node,
        tag: &str,
        inherited: Inherited,
        r: Resolver,
        scale: f64,
    ) -> Option<Self> {
        let viewport = r.viewport;
        if !matches!(
            tag,
            "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon"
        ) {
            return None; // Unsupported SVG elements (text, defs, use, …)
        }
        // `visibility` inherits into an SVG's shapes and each shape can set it
        // back to `visible`, so the question is the shape's own (#829).
        if super::text::is_hidden(el) {
            return None;
        }
        let (shape, fillable) = shape_geometry(el, tag, viewport)?;
        let own = inherited.derive(el, r);
        // A transform that is no longer finite (a `scale` past `f32`, an
        // infinite composition): nothing to draw.
        if !own.transform.is_finite() {
            return None;
        }
        let svg = svg_style(el);
        // `currentcolor` is the shape's own `color`.
        let current = el.computed_style.color;
        let fill = svg.fill.resolve(current).filter(|_| fillable).map(|c| {
            let rule = if svg.fill_rule_evenodd {
                Fill::EvenOdd
            } else {
                Fill::NonZero
            };
            (rule, c.multiply_alpha(svg.fill_opacity))
        });
        let stroke = svg.stroke.resolve(current).and_then(|color| {
            let s = ShapeStroke::new(svg, el, &shape, viewport.diagonal());
            // A zero width strokes nothing (tiny-skia would draw a hairline).
            if s.width <= 0.0 {
                return None;
            }
            let color = color.multiply_alpha(svg.stroke_opacity);
            // `vector-effect: non-scaling-stroke` strokes the shape's
            // outline in device space with lengths in CSS px (times the
            // device scale); otherwise the stroke is in user space and the
            // transform scales its width and dashes, as in a browser.
            Some(if non_scaling_stroke(el) {
                let mut path = shape_path(&shape);
                path.apply_affine(own.transform);
                (
                    s.kurbo(scale),
                    Affine::IDENTITY,
                    PaintShape::BezPath(path),
                    color,
                )
            } else {
                (s.kurbo(1.0), own.transform, shape.clone(), color)
            })
        });
        if fill.is_none() && stroke.is_none() {
            return None;
        }
        Some(Self {
            transform: own.transform,
            shape,
            fill,
            stroke,
            stroke_first: own.stroke_first,
        })
    }

    /// The shape's ink in the space its `inherited` transform maps to: its
    /// outline grown by the stroke's reach.
    pub(super) fn ink(&self) -> Rect {
        let mut ink = self
            .transform
            .transform_rect_bbox(self.shape.bounding_box());
        if let Some((s, t, path, _)) = &self.stroke {
            let r = stroke::shape_stroke_outset(s, path);
            ink = ink.union(t.transform_rect_bbox(path.bounding_box().inflate(r, r)));
        }
        ink
    }

    fn paint(&self, painter: &mut dyn Painter) {
        let paint_fill = |painter: &mut dyn Painter| {
            if let Some((rule, fc)) = self.fill {
                painter.fill_color(rule, self.transform, fc, &self.shape);
            }
        };
        let paint_stroke = |painter: &mut dyn Painter| {
            if let Some((s, t, path, sc)) = &self.stroke {
                painter.stroke_color(s, *t, *sc, path);
            }
        };
        if self.stroke_first {
            paint_stroke(painter);
            paint_fill(painter);
        } else {
            paint_fill(painter);
            paint_stroke(painter);
        }
    }
}
