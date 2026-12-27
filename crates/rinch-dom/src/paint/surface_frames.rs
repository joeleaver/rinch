//! Frames drawn inside an element's content box: a `RenderSurface`'s GPU
//! image or CPU pixels and a host texture (#2082), with the per-paint
//! registries that hand them to paint, and the paint-order watch.

use super::*;

/// Draw a `RenderSurface` element's frame — its GPU image or its CPU pixels,
/// whichever this paint was handed — into its content box, `contain`-fitted,
/// clipped to the inner (content-edge) radius (#1768). The border box is
/// `x, y, w, h` (scaled) with `radii`; the background, border and outline are
/// the element's, painted around it by the caller as for any element.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_surface_frame(
    painter: &mut dyn Painter,
    node: &Node,
    scale: f64,
    (x, y, w, h): (f64, f64, f64, f64),
    ink: Rect,
    radii: BorderRadii,
    node_transform: Affine,
) {
    let Some(surface_id) = node
        .attributes()
        .get("data-render-surface")
        .and_then(|id| id.parse::<usize>().ok())
    else {
        return;
    };
    let (l, t, r, b) = content_box_insets(node);
    let (l, t, r, b) = (
        l as f64 * scale,
        t as f64 * scale,
        r as f64 * scale,
        b as f64 * scale,
    );
    let content = Rect::new(x + l, y + t, (x + w - r).max(x + l), (y + h - b).max(y + t));
    if content.width() <= 0.0 || content.height() <= 0.0 {
        return;
    }
    let inner = radii.inner(t, r, b, l);
    let rounded = !inner.is_square();
    let fit = crate::computed_style::ObjectFitValue::Contain;
    let gpu = SURFACE_GPU_IMAGES.with(|g| {
        g.borrow()
            .as_ref()
            .and_then(|m| m.get(&surface_id).cloned())
    });
    // A GPU frame is offered to the split-layer path first (#1865): a painter
    // that takes it draws nothing here, the compositor does. So is a CPU
    // frame of a window that says so (#3894).
    let offered = match &gpu {
        Some(image) => Some((
            (image.width, image.height),
            image.alpha_type == peniko::ImageAlphaType::Alpha,
        )),
        None => split_pixels_extents(surface_id).map(|extents| (extents, true)),
    };
    if let Some((extents, straight_alpha)) = offered
        && let Some((image_transform, clip_to_content)) = image::fit_image(
            extents.0 as f64,
            extents.1 as f64,
            content,
            fit,
            node_transform,
        )
        && painter.split_surface(&painter::SurfaceSplit {
            surface_id,
            content,
            node_transform,
            inner: rounded.then(|| inner.shape(content)),
            clip_to_content,
            image_transform,
            extents,
            straight_alpha,
            ink,
            base: None,
        }) == painter::SplitVerdict::Split
    {
        return;
    }
    if rounded {
        painter.push_clip(Fill::NonZero, node_transform, &inner.shape(content));
    }
    if let Some(image) = gpu {
        image::paint_gpu_image(painter, &image, content, fit, node_transform);
    } else {
        // Over the borrowed buffer: a live frame source must not be cloned
        // into a `DecodedImage` first, a whole frame of memcpy per frame.
        SURFACE_PIXELS.with(|sp| {
            let guard = sp.borrow();
            if let Some(pixels) = guard.as_ref().and_then(|m| m.get(&surface_id))
                && pixels.width > 0
                && pixels.height > 0
                && !pixels.data.is_empty()
            {
                image::paint_frame_data(
                    painter,
                    &pixels.data,
                    &pixels.data,
                    pixels.width,
                    pixels.height,
                    pixels.opaque,
                    content,
                    scale,
                    fit,
                    node_transform,
                );
            }
        });
    }
    if rounded {
        painter.pop_layer();
    }
}

/// Draw a `data-host-texture` element's texture (#2082) into its content
/// box, fitted by its `object-fit` (`fill`, the initial value, as for a
/// `<canvas>` or `<video>`), clipped to the inner (content-edge) radius. The
/// border box is `x, y, w, h` (scaled) with `radii`; the background, border
/// and outline are the element's, painted around it by the caller. A name
/// with no texture this paint draws nothing, so the background shows.
pub(super) fn paint_host_texture(
    painter: &mut dyn Painter,
    node: &Node,
    scale: f64,
    (x, y, w, h): (f64, f64, f64, f64),
    radii: BorderRadii,
    node_transform: Affine,
) {
    let Some(name) = node.attributes().get("data-host-texture") else {
        return;
    };
    let Some(image) =
        HOST_TEXTURE_IMAGES.with(|g| g.borrow().as_ref().and_then(|m| m.get(name).cloned()))
    else {
        return;
    };
    let (l, t, r, b) = content_box_insets(node);
    let (l, t, r, b) = (
        l as f64 * scale,
        t as f64 * scale,
        r as f64 * scale,
        b as f64 * scale,
    );
    let content = Rect::new(x + l, y + t, (x + w - r).max(x + l), (y + h - b).max(y + t));
    if content.width() <= 0.0 || content.height() <= 0.0 {
        return;
    }
    let inner = radii.inner(t, r, b, l);
    let rounded = !inner.is_square();
    if rounded {
        painter.push_clip(Fill::NonZero, node_transform, &inner.shape(content));
    }
    image::paint_gpu_image(
        painter,
        &image,
        content,
        node.computed_style.object_fit,
        node_transform,
    );
    if rounded {
        painter.pop_layer();
    }
}

/// Hand this paint the host-owned GPU textures (#2082) that
/// `data-host-texture` elements draw, by name. Each image must be registered
/// with the renderer that renders the scene
/// (`vello::Renderer::register_texture`); only the Vello painter draws them.
/// `None` clears.
pub fn set_host_texture_images(images: Option<HashMap<String, peniko::ImageData>>) {
    HOST_TEXTURES_ON.with(|on| on.set(images.as_ref().is_some_and(|m| !m.is_empty())));
    HOST_TEXTURE_IMAGES.with(|v| *v.borrow_mut() = images);
}

/// Watch `nodes` (or stop, with `on` false) on the next paints: each time
/// paint starts one, it tells the painter (`Painter::note_node_start`), which
/// places it against the surfaces split so far (#1865 S4,
/// `VelloPainter::node_starts`).
pub fn set_paint_order_watch(tree: &NodeTree, nodes: &[RawNodeId], on: bool) {
    crate::visibility::set_paint_watching(on && !nodes.is_empty());
    for &id in nodes {
        if let Some(node) = tree.get(id) {
            node.paint_watch.set(on);
        }
    }
}

/// Whether this paint has anything to split: a GPU surface frame, or a video
/// viewport or a surface's CPU frame it may split. A frame with neither is not opened for slicing
/// (#1899 review: a frame opened for slicing copies every clip's shape).
pub fn has_surface_gpu_images() -> bool {
    SURFACE_GPU_IMAGES.with(|g| g.borrow().as_ref().is_some_and(|m| !m.is_empty()))
        || VIEWPORT_SPLIT_IDS.with(|v| v.borrow().as_ref().is_some_and(|m| !m.is_empty()))
        || SURFACE_SPLIT_IDS.with(|v| v.borrow().as_ref().is_some_and(|m| !m.is_empty()))
        || BASE_VIEWPORTS.with(|v| v.borrow().as_ref().is_some_and(|m| !m.is_empty()))
}

/// Hand this paint the `RenderSurface` GPU frames to draw in the scene, keyed
/// by surface ID (#1768). Each image must be registered with the renderer that
/// renders the scene (`vello::Renderer::register_texture`); only the Vello
/// painter draws them. A surface with an image here draws it in place of its
/// CPU pixels. `None` clears.
pub fn set_surface_gpu_images(images: Option<HashMap<usize, peniko::ImageData>>) {
    SURFACE_GPU_IMAGES.with(|v| *v.borrow_mut() = images);
}

/// The size of surface `id`'s CPU frame, when this paint may split it.
fn split_pixels_extents(id: usize) -> Option<(u32, u32)> {
    let may = SURFACE_SPLIT_IDS.with(|v| v.borrow().as_ref().is_some_and(|m| m.contains(&id)));
    if !may {
        return None;
    }
    SURFACE_PIXELS.with(|sp| {
        let guard = sp.borrow();
        let px = guard.as_ref()?.get(&id)?;
        (px.width > 0 && px.height > 0 && !px.data.is_empty()).then_some((px.width, px.height))
    })
}

/// The `RenderSurface`s whose CPU frames the next paints may split out of the
/// scene (#3894), by surface id. `None` (the default, and every host but a
/// desktop GPU window with a presenter thread) splits none.
pub fn set_surface_split_ids(ids: Option<HashSet<usize>>) {
    SURFACE_SPLIT_IDS.with(|v| *v.borrow_mut() = ids);
}

/// Set surface pixel data for inline painting during the current paint cycle.
///
/// Call with `Some(map)` before `paint_document()` and `None` after.
/// When set, `paint_node()` will draw surface pixels inline at the
/// element's position, like `<img>` elements.
pub fn set_surface_pixels(pixels: Option<HashMap<usize, SurfacePixelData>>) {
    SURFACE_PIXELS.with(|v| *v.borrow_mut() = pixels);
}
