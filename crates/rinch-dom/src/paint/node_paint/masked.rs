//! A box with a `mask-image`: drawn into an isolated layer, then masked.

use super::*;

/// [`paint_node`]'s masked branch. Out of line, so its locals are not on the
/// stack of every level of the paint recursion (#3177).
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(in crate::paint) fn paint_masked(
    tree: &NodeTree,
    node_id: RawNodeId,
    node: &Node,
    painter: &mut dyn Painter,
    scale: f64,
    offset_x: f64,
    offset_y: f64,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<Brush>,
    parent_transform: Affine,
    mask: &[crate::computed_style::BackgroundLayer],
) {
    let layout = &node.layout;
    // A box with no area clips everything it would mask away.
    if layout.width <= 0.0 || layout.height <= 0.0 {
        tree.perf.bump(crate::perf::Counter::PaintNodesVisited);
        return;
    }
    let x = offset_x + layout.x as f64 * scale;
    let y = sticky_y(
        tree,
        node,
        offset_y + layout.y as f64 * scale,
        offset_y,
        scale,
    );
    let (w, h) = (layout.width as f64 * scale, layout.height as f64 * scale);
    let node_transform = compose_node_transform(node, x, y, scale, parent_transform);
    let border_box = Rect::new(x, y, x + w, y + h);
    // Nothing outside the border box shows, so a box off the damage, the
    // window and the open clips paints nothing; under no transform the two
    // layers are cut to the part that can show.
    let device = node_transform.transform_rect_bbox(border_box);
    if !intersects_dirty_region(device.x0, device.y0, device.width(), device.height()) {
        tree.perf.bump(crate::perf::Counter::PaintNodesVisited);
        return;
    }
    let area = if node_transform == Affine::IDENTITY {
        visible_part(border_box).unwrap_or(border_box)
    } else {
        border_box
    };
    let shape = PaintShape::Rect(area);
    painter.push_clip(Fill::NonZero, node_transform, &shape);
    painter.push_isolated_layer(1.0, node_transform, &shape);
    {
        // The mask cuts a fixed descendant too, so its clip and layer — and
        // every clip open beneath them — stay on around one (#549). Its own
        // `overflow` bracket, pushed inside, does not: a mask is not a fixed
        // box's containing block (Chrome 155), unless a transform or a filter
        // on the same box makes it one ([`paint_children_with_stacking`]).
        let _floor = FixedFloor::here();
        paint_node_unmasked(
            tree,
            node_id,
            painter,
            scale,
            offset_x,
            offset_y,
            font_cx,
            layout_cx,
            parent_transform,
        );
    }
    painter.push_layer(BlendMode::DestinationIn, 1.0, node_transform, &shape);
    for layer in mask.iter().rev() {
        if background::covers_border_box(&layer.image, layer.geometry) {
            // A gradient at its initial `mask-size`, `-position` and
            // `-origin` covers the border box: one fill, as #1798 drew it.
            gradient::fill(
                painter,
                &layer.image,
                scale,
                Fill::NonZero,
                node_transform,
                border_box,
                &shape,
            );
        } else {
            // A `url()` layer, or one sized, positioned or tiled away from
            // the border box (#2099): laid out and tiled as a background
            // layer is, over the border box. An image not loaded (yet, or
            // ever) draws nothing, so it masks everything away.
            background::paint_mask_layer(
                painter,
                tree,
                &node.computed_style,
                layer,
                scale,
                border_box,
                &shape,
                node_transform,
            );
        }
    }
    painter.pop_layer();
    painter.pop_layer();
    painter.pop_layer();
}
