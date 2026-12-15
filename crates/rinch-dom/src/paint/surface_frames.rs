//! Frames drawn inside an element's content box: a `RenderSurface`'s GPU
//! image or CPU pixels, a host texture (#2082), and the per-paint registries
//! that hand them to paint.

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
    // that takes it draws nothing here, the compositor does.
    if let Some(image) = &gpu
        && let Some((image_transform, clip_to_content)) = image::fit_image(
            image.width as f64,
            image.height as f64,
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
            extents: (image.width, image.height),
            straight_alpha: false,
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

/// The viewports whose frames the next paints may split out of the scene
/// (#1865): `data-viewport` name to the id their slice is keyed by. `None`
/// (the default, and every host but the desktop GPU window) splits none.
pub fn set_viewport_split_ids(ids: Option<HashMap<String, usize>>) {
    VIEWPORT_SPLIT_IDS.with(|v| *v.borrow_mut() = ids);
}

/// A `GameViewport`'s frame as the GPU window composites it under the UI
/// (#1866): offered to the painter as a base layer
/// ([`painter::BaseSplit`]) where paint reaches the viewport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BaseViewport {
    /// The id the split slice is keyed by.
    pub surface_id: usize,
    /// The frame's size in texels.
    pub extents: (u32, u32),
    /// A CPU frame: fitted `contain` in the box over black (#354). A GPU
    /// texture is stretched over the box (`fill`), as the layer was.
    pub letterbox: bool,
}

/// Hand this paint the `GameViewport`s it may split as base layers (#1866),
/// by `data-viewport` name. A viewport that is in the map and whose split is
/// refused is cleared in the scene instead, and [`take_base_refused`] says
/// so. `None` clears.
pub fn set_base_viewports(viewports: Option<HashMap<String, BaseViewport>>) {
    BASE_VIEWPORTS.with(|v| *v.borrow_mut() = viewports);
}

/// Offer every punching `data-viewport` to the painter as a base layer with
/// no game of its own (#1866): the embed overlay, whose texture the host
/// composites over its game, is then transparent exactly inside each
/// viewport's box, cut by the split compositor rather than erased in the
/// scene. Its slices are keyed by `BASE_WITHOUT_GAME_IDS` plus the node id.
pub fn set_bases_without_game(on: bool) {
    BASES_WITHOUT_GAME.with(|b| b.set(on));
}

/// The ids [`set_bases_without_game`]'s slices are keyed by start here: the
/// viewport's node id is added. Far from any surface id.
pub const BASE_WITHOUT_GAME_IDS: usize = usize::MAX / 2;

/// Whether a base viewport's split was refused since the last call (and
/// its box cleared in the scene instead): the GPU window then composites
/// that frame with the game layers under the UI (#1866).
pub fn take_base_refused() -> bool {
    BASE_REFUSED.with(|r| r.replace(false))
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
/// viewport it may split. A frame with neither is not opened for slicing
/// (#1899 review: a frame opened for slicing copies every clip's shape).
pub fn has_surface_gpu_images() -> bool {
    SURFACE_GPU_IMAGES.with(|g| g.borrow().as_ref().is_some_and(|m| !m.is_empty()))
        || VIEWPORT_SPLIT_IDS.with(|v| v.borrow().as_ref().is_some_and(|m| !m.is_empty()))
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

/// Set surface pixel data for inline painting during the current paint cycle.
///
/// Call with `Some(map)` before `paint_document()` and `None` after.
/// When set, `paint_node()` will draw surface pixels inline at the
/// element's position, like `<img>` elements.
pub fn set_surface_pixels(pixels: Option<HashMap<usize, SurfacePixelData>>) {
    SURFACE_PIXELS.with(|v| *v.borrow_mut() = pixels);
}

/// Set viewport frame data for inline painting during the current paint cycle,
/// keyed by `data-viewport` name.
///
/// This is the **software** backend's path for video (issue #358) and
/// `GameViewport` (issue #361). A `data-viewport` node with an entry here paints
/// its frame inline, during paint, at its own z-order — so anything drawn above
/// it (a drawer, a modal, a dropdown, a game's HUD) covers it by ordinary paint
/// order. A node with no entry — or one that says it is not ready
/// ([`viewport_ready`], issue #348) — falls through to normal element painting, which
/// is what leaves the GPU compositor path untouched: that backend never sets
/// this map, so every `data-viewport` node there still paints as a plain
/// element and gets its hole punched.
///
/// A node that also punches a hole ([`set_active_viewports`]) paints its frame
/// straight into that hole; one that does not paints an opaque black backdrop
/// under it first — the letterbox a browser paints for `<video>`.
///
/// Call with `Some(map)` before `paint_document()` and `None` after.
pub fn set_viewport_pixels(pixels: Option<HashMap<String, SurfacePixelData>>) {
    VIEWPORT_PIXELS.with(|v| *v.borrow_mut() = pixels);
}

/// Whether a **usable** inline frame is available for the viewport named
/// `name`.
///
/// The dimensions are validated here, exactly as the `data-render-surface` arm
/// validates its own before taking the inline path. An entry whose pixels
/// cannot be drawn — zero-sized, or a buffer shorter than `width * height * 4`
/// (`submit_frame` only `debug_assert!`s that, so a release build can deliver
/// one) — must leave the node on the ordinary element path and its `#000`
/// placeholder background, rather than take the inline arm and paint a bare
/// black box with no frame inside it.
pub(super) fn has_viewport_pixels(name: &str) -> bool {
    VIEWPORT_PIXELS.with(|v| {
        v.borrow()
            .as_ref()
            .and_then(|map| map.get(name))
            .is_some_and(|pixels| viewport_frame_bytes(pixels).is_some())
    })
}

/// The byte length a frame must have to be drawable, or `None` if it is not.
pub(super) fn viewport_frame_bytes(pixels: &SurfacePixelData) -> Option<usize> {
    if pixels.width == 0 || pixels.height == 0 {
        return None;
    }
    let needed = pixels.width as usize * pixels.height as usize * 4;
    (pixels.data.len() >= needed).then_some(needed)
}
