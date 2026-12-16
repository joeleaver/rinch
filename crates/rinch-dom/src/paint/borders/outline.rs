//! The border and outline stroke, and outlines.

use peniko::Fill;
use peniko::kurbo::{Affine, Join, Rect, Stroke};

use super::punched;
use crate::computed_style::BorderStyleValue;
use crate::node::Node;
use crate::paint::border_dashes::{self, Dash};
use crate::paint::painter::Painter;
use crate::paint::radii::BorderRadii;

/// The stroke for a border or outline of `style`.
///
/// Every style takes a **miter** join. A uniform border or an outline is one
/// stroke around the rectangle through the middle of its band, and kurbo's
/// `Stroke::new` defaults to `Join::Round`, which leaves each outer corner
/// square of the band unpainted — a notch `width / 2` on a side, enough to
/// make a 50px border on a 100px box read as rounded (#1022). A 90° miter
/// reaches exactly the corner (ratio √2, under the default limit of 4), so
/// the band is the border box minus the padding box, as CSS draws it. On a
/// rounded rect the path is smooth at every joint and the join is moot.
///
/// `dashed` and `dotted` never reach a painter as a dash pattern: they are
/// laid out by `border_dashes` (#2371, #2372), and this returns them a plain
/// stroke.
pub(super) fn make_border_stroke(width: f64, style: BorderStyleValue) -> Stroke {
    match style {
        BorderStyleValue::Double => {
            // For double, draw at 1/3 width (the caller draws two passes)
            // We approximate by drawing a single thinner stroke
            Stroke::new((width / 3.0).max(1.0)).with_join(Join::Miter)
        }
        _ => Stroke::new(width).with_join(Join::Miter), // Solid and others
    }
}

/// Paint outline outside the box model.
#[allow(clippy::too_many_arguments)]
pub(in crate::paint) fn paint_outline(
    painter: &mut dyn Painter,
    node: &Node,
    scale: f64,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    radii: BorderRadii,
    transform: Affine,
) {
    let cs = &node.computed_style;
    let ow = cs.outline_width as f64 * scale;
    if ow <= 0.0
        || matches!(
            cs.outline_style,
            BorderStyleValue::None | BorderStyleValue::Hidden
        )
    {
        return;
    }

    let color = match cs.outline_color {
        Some(c) => c,
        None => return,
    };

    let offset = cs.outline_offset as f64 * scale;
    let half = ow * 0.5;
    let stroke = make_border_stroke(ow, cs.outline_style);

    // Outline is drawn outside the border box, offset by outline-offset
    let outline_rect = Rect::new(
        x - offset - half,
        y - offset - half,
        x + w + offset + half,
        y + h + offset + half,
    );

    if let Some(dash) = Dash::of(cs.outline_style) {
        // Laid out as a uniform border on the outline's own box (Chrome
        // paints an outline with its border painter, #2371).
        let inner_rect = Rect::new(x - offset, y - offset, x + w + offset, y + h + offset);
        let outer_rect = inner_rect.inflate(ow, ow);
        if radii.is_square() {
            border_dashes::paint_square_uniform(painter, transform, color, outer_rect, ow, dash);
        } else {
            let centre = border_dashes::centre_line(outline_rect, radii.grown(offset + half));
            let mut ring = radii.grown(offset + ow).path(outer_rect);
            if inner_rect.width() > 0.0 && inner_rect.height() > 0.0 {
                ring = punched(ring, &radii.grown(offset).path(inner_rect));
            }
            border_dashes::paint_rounded(
                painter, transform, color, &centre, &ring, None, ow, ow, dash,
            );
        }
    } else if radii.as_circular().is_none() && matches!(cs.outline_style, BorderStyleValue::Solid) {
        // A solid outline round an elliptical corner (#977) is the ring
        // between the border box grown by the offset and that grown by the
        // offset and the width, each radius grown by the same amount on both
        // axes — one even-odd fill, as for a solid border, since an offset
        // ellipse is no ellipse and a stroke of one draws the wrong band. A
        // circular corner keeps the stroke, which is exact for it.
        let inner_rect = Rect::new(x - offset, y - offset, x + w + offset, y + h + offset);
        let outer_rect = inner_rect.inflate(ow, ow);
        let mut ring = radii.grown(offset + ow).path(outer_rect);
        if inner_rect.width() > 0.0 && inner_rect.height() > 0.0 {
            ring = punched(ring, &radii.grown(offset).path(inner_rect));
        }
        painter.fill_color(Fill::NonZero, transform, color, &ring.into());
    } else if !radii.is_square() {
        // Each radius grows by how far the outline's centre line is from the
        // border edge, on both axes (an elliptical corner stays elliptical).
        let outline_radii = radii.grown(offset + half);
        painter.stroke_color(
            &stroke,
            transform,
            color,
            &outline_radii.shape(outline_rect),
        );
    } else {
        painter.stroke_color(&stroke, transform, color, &outline_rect.into());
    }
}
