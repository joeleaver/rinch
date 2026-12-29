//! Painting an `<img>` element: its box around the picture, the picture
//! fitted into its content box (or its #2309 placeholder), and its border.

use super::*;

/// The `<img>` arm of [`paint_node_unmasked`]: its colour background, its
/// picture (or #2309 placeholder) in the content box, and its border. Out of
/// line so its locals do not grow `paint_node_unmasked`'s frame, which every
/// level of a deep tree's paint recursion pays for
/// (#3177; `deep_nesting_stack_3177_tests` paints 256 levels on 2 MiB).
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_img(
    tree: &NodeTree,
    node_id: RawNodeId,
    node: &Node,
    painter: &mut dyn Painter,
    scale: f64,
    (x, y, w, h): (f64, f64, f64, f64),
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<Brush>,
    node_transform: Affine,
) {
    let rect = Rect::new(x, y, x + w, y + h);

    let fit = node.computed_style.object_fit;

    // Opacity. Bounds as in the general element arm below: the
    // subtree's painted extent, not this element's border box.
    let opacity = node.computed_style.opacity;
    if opacity < 1.0 {
        let bounds = opacity_layer_shape(tree, node_id, scale, x, y);
        painter.push_layer(BlendMode::Normal, opacity, node_transform, &bounds);
    }

    // Paint background (if any) before image
    let visible = !matches!(
        node.computed_style.visibility,
        VisibilityValue::Hidden | VisibilityValue::Collapse
    );
    if visible {
        // An `<img>` is a box like any other around its picture (#2335): its
        // outer shadow, its background (every layer, images and gradients
        // too), its inset shadow, then the picture, its border and its
        // outline, in the element arm's order. Rounded as any box's
        // background and border are; the picture is clipped to the content
        // edge's curve below.
        let radii = border_radii(node, scale);
        let cs = &node.computed_style;
        if !cs.box_shadow.is_empty() {
            paint_box_shadow(
                painter,
                &cs.box_shadow,
                x,
                y,
                w,
                h,
                scale,
                node,
                node_transform,
            );
        }
        let paints_a_background = !cs.background_layers.is_empty()
            || match &cs.background {
                BackgroundValue::None => false,
                BackgroundValue::Color(c) => c.components[3] > 0.0,
                _ => true,
            };
        if paints_a_background {
            let refused = crate::image_minify::refusals();
            background::paint_background(
                painter,
                tree,
                cs,
                scale,
                rect,
                Fill::NonZero,
                &radii.shape(rect),
                node_transform,
                None,
            );
            defer_if_refused(tree, node_id, refused);
        }
        if !cs.box_shadow.is_empty() {
            borders::paint_inset_box_shadow(
                painter,
                &cs.box_shadow,
                x,
                y,
                w,
                h,
                scale,
                radii,
                node,
                node_transform,
                &tree.perf,
            );
        }

        // The picture: a replaced element's content, so it is fitted
        // into the content box (inside the padding and border, #2311)
        // and clipped to the content edge's curve, as a browser draws
        // it. A placeholder (#2309) is drawn in the same box under the
        // same clip. The insets are the resolved ones, so a percentage
        // padding counts.
        let decoded = node
            .attributes()
            .get("src")
            .and_then(|src| tree.image_cache.get(src));
        let owes_placeholder = decoded.is_none()
            && crate::img_placeholder::placeholder(tree, node)
                != crate::img_placeholder::Placeholder::None;
        if decoded.is_some() || owes_placeholder {
            let (l, t, r, b) = content_box_insets_in(tree, node);
            let (l, t, r, b) = (
                f64::from(l) * scale,
                f64::from(t) * scale,
                f64::from(r) * scale,
                f64::from(b) * scale,
            );
            let content = Rect::new(x + l, y + t, (x + w - r).max(x + l), (y + h - b).max(y + t));
            let inner = radii.inner(t, r, b, l);
            let rounded = !inner.is_square();
            if rounded {
                painter.push_clip(Fill::NonZero, node_transform, &inner.shape(content));
            }
            if let Some(decoded) = decoded {
                let refused = crate::image_minify::refusals();
                let sampling = painter::ImageSampling::of(node.computed_style.image_rendering);
                let drew = image::paint_image(
                    painter,
                    decoded,
                    content,
                    scale,
                    fit,
                    node_transform,
                    sampling,
                );
                if let Some(file_to_device) = drew {
                    // The size it is drawn at, which the cache keeps the
                    // picture at (#3234).
                    if let Some(src) = node.attributes().get("src") {
                        tree.image_cache
                            .note_draw(src, decoded, file_to_device, sampling);
                    }
                    if can_show(node_transform, content) {
                        tree.perf.bump(crate::perf::Counter::ImageDraws);
                    }
                }
                defer_if_refused(tree, node_id, refused);
            } else {
                img_placeholder::paint_img_placeholder(
                    tree,
                    node,
                    painter,
                    scale,
                    content,
                    font_cx,
                    layout_cx,
                    node_transform,
                );
            }
            if rounded {
                painter.pop_layer();
            }
        }

        paint_borders(painter, node, scale, x, y, w, h, radii, node_transform);
        // The read-only selection's tint, over the picture and the border and
        // under the outline, inside the image's transform and `opacity`
        // (#3853, #3866, #3868).
        if let Some((top, bottom)) =
            contenteditable::selected_image_tint(node, |id| tree.get_live(id))
        {
            let top = f64::from(top) * scale;
            let bottom = f64::from(bottom - node.layout.height) * scale;
            contenteditable::paint_selection_rects(
                painter,
                node_transform,
                vec![(0.0, top as f32, w as f32, (h - top + bottom) as f32)],
                x,
                y,
                1.0,
            );
        }
        paint_outline(painter, node, scale, x, y, w, h, radii, node_transform);
    }

    if opacity < 1.0 {
        painter.pop_layer();
    }
}
