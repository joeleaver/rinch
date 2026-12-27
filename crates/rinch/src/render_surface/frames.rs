//! Collecting surface frames: which surfaces paint inline, which reach the
//! compositor, and their pixels.

use super::*;

/// Check if any surface has a new frame waiting.
pub fn any_surface_dirty() -> bool {
    SURFACE_REGISTRY.with(|reg| {
        reg.borrow()
            .iter()
            .any(|s| s.needs_redraw.load(Ordering::Acquire))
    })
}

/// Whether the thread's registry holds any **inline** surface (a
/// `RenderSurface` component). When it holds none, an embedded context's
/// surface pass has nothing to size, drive or collect, and skips the document
/// walk that finds its surfaces (issue #331).
#[cfg(any(feature = "windowing", feature = "embed"))]
pub fn any_inline_surface_registered() -> bool {
    SURFACE_REGISTRY.with(|reg| reg.borrow().iter().any(is_inline_surface))
}

/// Whether a surface draws inline from its CPU buffer **in an embedded
/// context**: a `RenderSurface` component whose frames arrive as pixels. A
/// `GpuTextureRegistrar` texture is read back only by the desktop runtime's
/// own device, so in an embedded context it draws nothing, and its
/// `notify_frame_ready` must not be read as a frame to draw.
#[cfg(any(feature = "windowing", feature = "embed"))]
fn draws_cpu_frames_inline(surface: &RenderSurfaceHandle) -> bool {
    #[cfg(feature = "gpu-renderer")]
    if surface.texture_slot.has_texture() {
        return false;
    }
    is_inline_surface(surface)
}

/// Whether one of the surfaces `ids` — one embedded context's own — has a new
/// CPU frame waiting (issue #331). Scoped to the ids because the registry is
/// thread-global and several contexts may share the thread; scoped to inline
/// CPU surfaces because nothing in an embedded context clears a compositor
/// surface's flag.
#[cfg(any(feature = "windowing", feature = "embed"))]
pub fn inline_surfaces_dirty(ids: &[usize]) -> bool {
    if ids.is_empty() {
        return false;
    }
    SURFACE_REGISTRY.with(|reg| {
        reg.borrow().iter().any(|s| {
            ids.contains(&s.id)
                && draws_cpu_frames_inline(s)
                && s.needs_redraw.load(Ordering::Acquire)
        })
    })
}

/// [`collect_surface_pixels_by_id`] for the surfaces `ids` only, clearing only
/// their new-frame flags — one embedded context's own surfaces, so a context
/// sharing the thread keeps its fresh frame for its own scene (issue #331).
/// Returns the pixels and the ids whose frame was new.
#[cfg(any(feature = "windowing", feature = "embed"))]
pub fn collect_surface_pixels_for(
    ids: &[usize],
) -> (
    std::collections::HashMap<usize, rinch_dom::paint::SurfacePixelData>,
    Vec<usize>,
) {
    use std::collections::HashMap;
    SURFACE_REGISTRY.with(|reg| {
        let reg = reg.borrow();
        let mut map = HashMap::new();
        let mut fresh = Vec::new();
        for surface in reg.iter() {
            if !ids.contains(&surface.id) || !is_inline_surface(surface) {
                continue;
            }
            let was_dirty = surface.needs_redraw.swap(false, Ordering::AcqRel);
            if !draws_cpu_frames_inline(surface) {
                continue;
            }
            let buf = surface.buffer.lock().unwrap();
            if !buf.pixels.is_empty() {
                if was_dirty {
                    fresh.push(surface.id);
                }
                map.insert(
                    surface.id,
                    rinch_dom::paint::SurfacePixelData {
                        data: Arc::clone(&buf.pixels),
                        width: buf.width,
                        height: buf.height,
                        opaque: buf.opaque,
                    },
                );
            }
        }
        (map, fresh)
    })
}

/// Check if a surface uses inline painting (RenderSurface component)
/// vs compositor/hole-punch (video, GameViewport).
///
/// Surfaces created by `create_render_surface()` have auto-generated names
/// starting with `__render_surface_` and paint inline. Surfaces created by
/// `create_render_surface_with_name()` have custom names and use the compositor.
///
/// Every caller is behind `windowing` (which `desktop`, `gpu` and `gpu-renderer`
/// imply) or `embed`,
/// so this is dead code on a wasm build without `embed` — gate it the same way
/// rather than warn there.
#[cfg(any(feature = "windowing", feature = "embed"))]
pub(super) fn is_inline_surface(surface: &RenderSurfaceHandle) -> bool {
    surface.viewport_name.starts_with("__render_surface_")
}

/// The device a GPU render callback draws with: rinch's compositor device,
/// while a GPU renderer presents the window (#1768).
#[cfg(feature = "gpu-renderer")]
pub(super) fn gpu_frame_device() -> Option<crate::shell::desktop::GpuHandle> {
    if has_gpu_compositor() {
        crate::shell::desktop::gpu_handle()
    } else {
        None
    }
}

/// How a surface's frame reaches the screen this paint (#1768). **The one
/// decision point** for a `RenderSurface`'s drawing: everything that draws,
/// sizes or collects a surface asks this, so another way of drawing — a
/// split-layer fast path, the UI rendered below and above the surface with the
/// compositor applying clip, radius, opacity and transform — slots in as one
/// more variant behind the same callbacks, not as a second API.
#[derive(Clone)]
pub(crate) enum SurfaceRoute {
    /// CPU pixels (the render callback, a `SurfaceWriter`), painted inline.
    Pixels,
    /// The GPU render callback's texture, drawn as an image in the scene.
    #[cfg(feature = "gpu-renderer")]
    GpuImage(crate::shell::desktop::GpuHandle),
}

/// The route for `surface`. `gpu_images` says whether the host drawing this
/// paint can draw a registered GPU image (the desktop GPU window can; an
/// embedded context's host renders the scene with a renderer of its own, which
/// would panic on one).
pub(super) fn surface_route(surface: &RenderSurfaceHandle, gpu_images: bool) -> SurfaceRoute {
    #[cfg(feature = "gpu-renderer")]
    if gpu_images && surface.gpu_render_callback.borrow().is_some() {
        if let Some(device) = gpu_frame_device() {
            return SurfaceRoute::GpuImage(device);
        }
    }
    let _ = (surface, gpu_images);
    SurfaceRoute::Pixels
}

/// Whether `texture`, given to an inline surface by a registrar, is drawn as
/// it is in a window that a presenter thread presents (#3894): as the GPU
/// render callback's texture is ([`SurfaceRoute::GpuImage`]), so that thread
/// can show the next one alone. Any other texture, and every one in a window
/// presented in line, is read back and painted from the pixels.
#[cfg(feature = "gpu-renderer")]
pub(super) fn draws_as_image(texture: &wgpu::Texture) -> bool {
    use wgpu::TextureUsages as U;
    let side = VELLO_ATLAS_SIDE;
    texture.format() == DESKTOP_GPU_FRAME_FORMAT
        && texture.dimension() == wgpu::TextureDimension::D2
        && texture.sample_count() == 1
        && (1..=side).contains(&texture.width())
        && (1..=side).contains(&texture.height())
        && texture.usage().contains(U::TEXTURE_BINDING | U::COPY_SRC)
}

/// Whether a GPU compositor presents the window: never on a desktop build
/// without `gpu-renderer`, and on a `gpu-renderer` build whenever the GPU
/// renderer started (`shell::renderer`), which is a run-time question since a
/// `gpu-renderer` build can
/// fall back to software. Gated like its callers.
#[cfg(feature = "windowing")]
pub(super) fn has_gpu_compositor() -> bool {
    #[cfg(feature = "gpu-renderer")]
    {
        crate::shell::renderer::gpu_presenting()
    }
    #[cfg(not(feature = "gpu-renderer"))]
    {
        false
    }
}

/// Whether a surface belongs on the **compositor** path — a layer on GPU, a
/// post-paint blit on software — rather than being painted inline during
/// `paint_document`.
///
/// The whole routing table, in one place, decided by backend × purpose:
///
/// | | `RenderSurface` | video | `GameViewport` |
/// |---|---|---|---|
/// | software | inline | inline (#358) | inline (#361) |
/// | GPU | inline (a GPU frame in the scene, #1768) | inline (#1768) | compositor |
///
/// Software has **no** compositor path any more. It used to blit compositor
/// frames onto the *finished* pixel buffer, after the whole UI had been painted
/// and clipped only by the viewport's overflow-clipping ancestors — a write
/// with no notion of occlusion, which destroyed every overlay above a playing
/// video (#358) and every HUD, modal and dropdown above a `GameViewport`
/// (#361). Painted inline, a frame sits at its node's own z-order and ordinary
/// paint order does the occluding. GPU has no such problem: its layers are
/// blitted first and the Vello UI alpha-blends on top, so an opaque drawer
/// already covers the layer there. Video left the GPU compositor with #1768:
/// drawn in the scene it is an element like any other — clipped, rounded,
/// faded, transformed and scrolled with its ancestors — where a layer under
/// the UI showed only through the backgrounds of clipping ancestors.
///
/// A plain `const fn` of booleans rather than a `cfg`-gated branch, so both
/// rows of the table stay reachable to tests whichever backend the crate was
/// built for.
///
/// Gated like `is_inline_surface`: nothing on a wasm build has a compositor to
/// route to.
#[cfg(feature = "windowing")]
pub(crate) const fn surface_takes_compositor_path(
    is_inline: bool,
    is_video: bool,
    gpu: bool,
) -> bool {
    !is_inline && !is_video && gpu
}

/// Collect frames from registered surfaces that use the compositor path
/// (video, GameViewport — NOT RenderSurface components).
///
/// Returns `(viewport_name, pixels, width, height)` for every compositor
/// surface with a non-empty buffer that does NOT have a GPU texture source set.
/// Clears dirty flags as a side effect.
#[cfg(feature = "windowing")]
pub fn collect_surface_frames() -> Vec<(String, Vec<u8>, u32, u32)> {
    SURFACE_REGISTRY.with(|reg| {
        let reg = reg.borrow();
        let mut frames = Vec::new();
        for surface in reg.iter() {
            // Skip anything that paints inline: a `RenderSurface` component on
            // both backends, plus every named viewport on software (#358, #361).
            if !surface_takes_compositor_path(
                is_inline_surface(surface),
                surface.is_video,
                // "a GPU compositor presents", not "has the `gpu-renderer`
                // feature": a `gpu-renderer` build presents with software when the GPU would not
                // start, and software paints every viewport inline.
                has_gpu_compositor(),
            ) {
                continue;
            }
            // Skip surfaces that use GPU texture source
            #[cfg(feature = "gpu-renderer")]
            if surface.texture_slot.has_texture() {
                continue;
            }
            // Clear dirty flag (only used for triggering redraws)
            surface.needs_redraw.store(false, Ordering::Release);
            let buf = surface.buffer.lock().unwrap();
            if !buf.pixels.is_empty() {
                frames.push((
                    surface.viewport_name.clone(),
                    buf.pixels.to_vec(),
                    buf.width,
                    buf.height,
                ));
            }
        }
        frames
    })
}

/// [`collect_surface_frames`]'s frames, shared rather than copied, each
/// with its surface id and whether it is **new** since the last collection:
/// `(id, viewport name, pixels, width, height, fresh)`. The GPU window's
/// `GameViewport` base layers upload a frame only when it is new (#1866).
///
/// Only the surfaces in `ids`, the painting window's
/// (`RinchApp::window_surface_ids`,
/// #2416): another window's are left, flags and frames, for its own paint.
#[cfg(feature = "windowing")]
#[allow(clippy::type_complexity)]
pub fn collect_surface_frames_shared(
    ids: &[usize],
) -> Vec<(usize, String, Arc<Vec<u8>>, u32, u32, bool)> {
    SURFACE_REGISTRY.with(|reg| {
        let reg = reg.borrow();
        let mut frames = Vec::new();
        for surface in reg.iter() {
            if !ids.contains(&surface.id) {
                continue;
            }
            if !surface_takes_compositor_path(
                is_inline_surface(surface),
                surface.is_video,
                has_gpu_compositor(),
            ) {
                continue;
            }
            #[cfg(feature = "gpu-renderer")]
            if surface.texture_slot.has_texture() {
                continue;
            }
            let fresh = surface.needs_redraw.swap(false, Ordering::AcqRel);
            let buf = surface.buffer.lock().unwrap();
            if !buf.pixels.is_empty() {
                frames.push((
                    surface.id,
                    surface.viewport_name.clone(),
                    Arc::clone(&buf.pixels),
                    buf.width,
                    buf.height,
                    fresh,
                ));
            }
        }
        frames
    })
}

/// The id of the surface registered under the `data-viewport` name `name`
/// (a `GameViewport`'s, which the split path keys its base slice by, #1866).
#[cfg(feature = "windowing")]
pub fn surface_id_for_viewport(name: &str) -> Option<usize> {
    SURFACE_REGISTRY.with(|reg| {
        reg.borrow()
            .iter()
            .find(|s| s.viewport_name == name)
            .map(|s| s.id)
    })
}

/// Collect surface pixel data keyed by surface ID for inline painting.
///
/// Returns a HashMap suitable for passing to `rinch_dom::paint::set_surface_pixels()`.
/// Only includes RenderSurface components (not video/GameViewport).
/// For GPU texture surfaces, call [`readback_gpu_textures`] first to
/// populate the CPU buffers.
/// Clears dirty flags as a side effect.
///
/// Only the surfaces in `ids`, the painting window's
/// (`RinchApp::window_surface_ids`,
/// #2416): another window's are left, flags and frames, for its own paint.
#[cfg(any(feature = "windowing", feature = "embed"))]
pub fn collect_surface_pixels_by_id(
    ids: &[usize],
) -> std::collections::HashMap<usize, rinch_dom::paint::SurfacePixelData> {
    use std::collections::HashMap;
    SURFACE_REGISTRY.with(|reg| {
        let reg = reg.borrow();
        let mut map = HashMap::new();
        for surface in reg.iter() {
            if !ids.contains(&surface.id) {
                continue;
            }
            // Only collect inline-paint surfaces (RenderSurface components)
            if !is_inline_surface(surface) {
                continue;
            }
            surface.needs_redraw.store(false, Ordering::Release);
            let buf = surface.buffer.lock().unwrap();
            if !buf.pixels.is_empty() {
                map.insert(
                    surface.id,
                    rinch_dom::paint::SurfacePixelData {
                        data: Arc::clone(&buf.pixels),
                        width: buf.width,
                        height: buf.height,
                        opaque: buf.opaque,
                    },
                );
            }
        }
        map
    })
}

/// The frames a software paint draws **inline** at their `data-viewport`
/// nodes, and the viewports among them that punch a hole. See
/// [`collect_viewport_frames_by_name`].
#[cfg(feature = "windowing")]
#[derive(Default)]
pub struct ViewportFrames {
    /// Every frame to paint inline, keyed by `data-viewport` name — the map
    /// `rinch_dom::paint::set_viewport_pixels()` takes.
    pub frames: std::collections::HashMap<String, rinch_dom::paint::SurfacePixelData>,
    /// The names among [`Self::frames`] that are a `GameViewport`, and so cut a
    /// hole through their ancestors' backgrounds — the set
    /// `rinch_dom::paint::set_active_viewports()` takes. Video is never in it:
    /// it paints its own black letterbox instead (#354).
    pub holes: std::collections::HashSet<String>,
    /// The names among [`Self::frames`] that delivered a **new** frame since
    /// the last collection — the only viewports this paint has to repaint. The
    /// others are in `frames` only so a region that crosses them for another
    /// reason (a hover, a tick) can redraw the frame already on screen.
    pub fresh: std::collections::HashSet<String>,
    /// Each video among [`Self::frames`], by name: its surface id, which a
    /// split slice of it is keyed by (#1865).
    pub ids: std::collections::HashMap<String, usize>,
    /// Every frame among [`Self::frames`], by name: the surface it is from.
    /// Two surfaces registered under one name share its slot, so which one
    /// fills it is a paint input of its own (#1388).
    pub sources: std::collections::HashMap<String, usize>,
}

/// Collect the named viewports' frames that are painted **inline**, in the
/// scene, keyed by `data-viewport` name: on software video (issue #358) and
/// `GameViewport` (issue #361); on the GPU window video only (#1768), while a
/// `GameViewport` stays a compositor layer.
///
/// The named counterpart of [`collect_surface_pixels_by_id`]. The two
/// registries cannot share a key space: a `RenderSurface` component stamps its
/// `usize` surface id into `data-render-surface`, while a named viewport
/// carries only the name its surface was created with, so this one is keyed by
/// name and feeds `rinch_dom::paint::set_viewport_pixels()`.
///
/// Routed by `surface_takes_compositor_path`, so while a GPU compositor
/// presents it answers video alone: there a `GameViewport` is a compositor
/// layer.
/// A surface with a GPU **texture source** is skipped on either backend — the
/// inline path has CPU pixels only, and such a surface belongs to the GPU
/// compositor that `gpu_handle()` exists for.
///
/// Returns every such surface with a non-empty buffer — not only the ones with
/// a *new* frame — because paint redraws the node whenever anything else on the
/// frame does. Clears dirty flags as a side effect, exactly as the other
/// collectors do.
///
/// Only the surfaces in `ids`, the painting window's
/// (`RinchApp::window_surface_ids`,
/// #2416): another window's are left, flags and frames, for its own paint.
#[cfg(feature = "windowing")]
pub fn collect_viewport_frames_by_name(ids: &[usize]) -> ViewportFrames {
    SURFACE_REGISTRY.with(|reg| {
        let reg = reg.borrow();
        let mut out = ViewportFrames::default();
        for surface in reg.iter() {
            if !ids.contains(&surface.id) {
                continue;
            }
            let is_inline = is_inline_surface(surface);
            if is_inline
                || surface_takes_compositor_path(is_inline, surface.is_video, has_gpu_compositor())
            {
                continue;
            }
            #[cfg(feature = "gpu-renderer")]
            if surface.texture_slot.has_texture() {
                continue;
            }
            let fresh = surface.needs_redraw.swap(false, Ordering::AcqRel);
            let buf = surface.buffer.lock().unwrap();
            if !buf.pixels.is_empty() {
                if fresh {
                    out.fresh.insert(surface.viewport_name.clone());
                }
                out.frames.insert(
                    surface.viewport_name.clone(),
                    rinch_dom::paint::SurfacePixelData {
                        data: Arc::clone(&buf.pixels),
                        width: buf.width,
                        height: buf.height,
                        opaque: buf.opaque,
                    },
                );
                out.sources
                    .insert(surface.viewport_name.clone(), surface.id);
                if surface.is_video {
                    out.ids.insert(surface.viewport_name.clone(), surface.id);
                } else {
                    out.holes.insert(surface.viewport_name.clone());
                }
            }
        }
        out
    })
}
