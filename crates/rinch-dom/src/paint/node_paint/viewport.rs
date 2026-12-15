//! An element whose `data-viewport` frame arrives by name: the software
//! backend's video path (#358).

use super::*;

/// [`paint_node_unmasked`]'s `data-viewport` arm: the frame, fitted into the
/// element's box over a black backdrop. Out of line, so its locals are not
/// part of the recursive frame (#3177).
#[inline(never)]
pub(super) fn paint_viewport_element(
    tree: &NodeTree,
    node_id: RawNodeId,
    node: &Node,
    painter: &mut dyn Painter,
    scale: f64,
    phase: Phase,
    b: &NodeBox,
) {
    let NodeBox {
        x,
        y,
        w,
        h,
        device_box,
        node_transform,
        ..
    } = *b;
    // A frame is replaced content: drawn whole in the content pass
    // of a split run (#2276).
    if !phase.draws_content() {
        return;
    }
    let rect = device_box;
    let opacity = node.computed_style.opacity;
    if opacity < 1.0 {
        let bounds = opacity_layer_shape(tree, node_id, scale, x, y);
        painter.push_layer(BlendMode::Normal, opacity, node_transform, &bounds);
    }

    let visible = !matches!(
        node.computed_style.visibility,
        VisibilityValue::Hidden | VisibilityValue::Collapse
    );
    if visible {
        // Opaque black over the whole box, then the frame fitted inside
        // it — so the letterbox bars are black, which is what a browser
        // paints for `<video>` (issue #354's software half).
        //
        // The black is paint's to draw, not the element's `background`:
        // rinch-video flips that to `transparent` the moment a frame
        // arrives, because the GPU backend composites video *under* the
        // UI and an opaque element background would hide it. rinch-video
        // cannot know which backend it is running on, so the backend
        // that paints the frame is the one that owns its backdrop.
        //
        // Rounded like any other background: a `border-radius` on the
        // viewport must not leave square black corners poking out of
        // the shape the author asked for, and the frame is clipped to
        // the same shape.
        let (backdrop, has_radius) = {
            let radii = border_radii(node, scale);
            (radii.shape(rect), !radii.is_square())
        };
        // A `GameViewport` (which stamps no `data-viewport-ready` and
        // punches whenever it has a frame) does not take this arm: it
        // is the base layer (#1866), drawn by the element arm below
        // under its border and children.
        painter.fill_color(
            Fill::NonZero,
            node_transform,
            AlphaColor::<Srgb>::BLACK,
            &backdrop,
        );
        let viewport_name = node.attributes().get("data-viewport");
        // On the GPU window a video frame is offered to the split-layer
        // path first (#1865): taken, it is composited, not drawn here;
        // its black backdrop above stays in the scene beneath it.
        let split_id = viewport_name.and_then(|name| {
            VIEWPORT_SPLIT_IDS.with(|ids| ids.borrow().as_ref()?.get(name).copied())
        });
        let frame_size = VIEWPORT_PIXELS.with(|vp| {
            vp.borrow()
                .as_ref()
                .and_then(|map| map.get(viewport_name?))
                .map(|p| (p.width, p.height))
        });
        let split = split_id.zip(frame_size).and_then(|(id, (fw, fh))| {
            let (image_transform, clip_to_content) = image::fit_image(
                fw as f64,
                fh as f64,
                rect,
                crate::computed_style::ObjectFitValue::Contain,
                node_transform,
            )?;
            Some(painter.split_surface(&painter::SurfaceSplit {
                surface_id: id,
                content: rect,
                node_transform,
                inner: has_radius.then(|| backdrop.clone()),
                clip_to_content,
                image_transform,
                extents: (fw, fh),
                // `draw_image` draws a CPU frame as straight alpha.
                straight_alpha: true,
                ink: node_transform.transform_rect_bbox(ink_rect(tree, node, x, y, w, h, scale)),
                base: None,
            }))
        });
        let taken = split == Some(painter::SplitVerdict::Split);
        if !taken {
            paint_viewport_frame(painter, node, scale, rect, has_radius, node_transform);
        }
    }

    if opacity < 1.0 {
        painter.pop_layer();
    }
}
