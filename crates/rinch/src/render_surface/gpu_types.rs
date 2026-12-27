//! The GPU-facing types: an app's texture source, the GPU render callback's
//! frame and its size, and the registrar that hands an app's textures to the
//! compositor.

use super::*;

// ── TextureSource (desktop only) ────────────────────────────────────────────

/// A GPU texture source for compositing or readback.
///
/// When set on a [`RenderSurfaceHandle`], the runtime reads this texture
/// each frame. For inline-paint surfaces (RenderSurface), the texture is
/// read back to CPU pixels for inline painting. The texture must be created
/// on the same wgpu Device (available via [`crate::shell::desktop::gpu_handle`]).
#[cfg(feature = "gpu-renderer")]
pub struct TextureSource {
    /// The underlying texture (needed for GPU→CPU readback).
    pub texture: wgpu::Texture,
    /// The texture view (used by the compositor for video/GameViewport).
    pub view: wgpu::TextureView,
    /// Texture width in pixels.
    pub width: u32,
    /// Texture height in pixels.
    pub height: u32,
    /// The shared device's [generation](crate::shell::desktop::gpu_generation)
    /// the texture was made on (#1788): a texture of a device that has been
    /// replaced is dropped wherever it would be used.
    pub(crate) generation: u64,
}

/// Whether a GPU resource made on the shared device of `generation` (#1788)
/// may still be used: the device it was made on is the current one. `0`, a
/// resource made before rinch published any device (an app's own
/// [`App::external_gpu`](crate::App::external_gpu) device, at startup), is
/// on the first device.
#[cfg(feature = "gpu-renderer")]
pub(crate) fn made_on_current_device(generation: u64) -> bool {
    let current = crate::shell::desktop::gpu_generation();
    generation == current || (generation == 0 && current <= 1)
}

/// A surface's registered texture, with one made on a device that has been
/// replaced dropped first (#1788): a render thread may register a texture of
/// the old device after `forget_gpu_device` cleared the slot, and a surface
/// unmounted during the replacement was never cleared.
#[cfg(feature = "gpu-renderer")]
pub(crate) fn live_texture_source(
    slot: &Mutex<Option<TextureSource>>,
) -> std::sync::MutexGuard<'_, Option<TextureSource>> {
    let mut source = slot.lock().unwrap();
    if source
        .as_ref()
        .is_some_and(|ts| !made_on_current_device(ts.generation))
    {
        tracing::debug!("rinch: a texture registered on a replaced GPU device is dropped");
        *source = None;
    }
    source
}

/// One frame of a surface's [GPU render callback](RenderSurfaceHandle::set_gpu_render_callback)
/// (#1768): the device to draw with and the target to draw this surface's frame into.
///
/// On desktop the target is a texture rinch allocates on its own device at the
/// surface's size, and the frame is drawn **in the scene** as the surface
/// element's content, like an image. On the web (the `web-gpu` feature) it is
/// the surface's `<canvas>`'s current texture, on the page's WebGPU device
/// (`rinch::web_gpu`), and the browser composites the canvas with
/// the page. On both, draw into it with `queue.submit` before the callback
/// returns; the texture is valid only during the callback. Its colour values
/// are drawn as premultiplied alpha, so clear an opaque viewport to an opaque
/// colour; they are sRGB-encoded bytes (`format` is a non-sRGB format): for
/// linear-light blending create a view of `texture` with the matching `…Srgb`
/// format, which the texture allows. The texture can also be sampled, copied
/// from and copied into (`TEXTURE_BINDING | COPY_SRC | COPY_DST`) on both.
#[cfg(surface_gpu)]
#[non_exhaustive]
pub struct GpuSurfaceFrame<'a> {
    /// The device the target lives on.
    pub device: &'a wgpu::Device,
    /// The device's queue.
    pub queue: &'a wgpu::Queue,
    /// The texture behind `target`.
    pub texture: &'a wgpu::Texture,
    /// The view to render this frame into.
    pub target: &'a wgpu::TextureView,
    /// `target`'s format. Build pipelines for this format: `Rgba8Unorm` on
    /// desktop ([`DESKTOP_GPU_FRAME_FORMAT`]); on the web the browser's
    /// preferred canvas format, `Bgra8Unorm` or `Rgba8Unorm`.
    pub format: wgpu::TextureFormat,
    /// The target's size in physical pixels: `layout_size()`, scaled down
    /// (aspect kept) when that is past the device's `max_texture_dimension_2d`;
    /// the scene (desktop) or the browser (web) scales the frame up into the
    /// surface's box.
    pub size: (u32, u32),
    /// Changes when the device is new: rebuild every pipeline, buffer and
    /// texture made on the previous one. On desktop it is the device's
    /// [`GpuHandle::generation`](crate::shell::desktop::GpuHandle::generation),
    /// which moves on when rinch replaces a lost device (#1788); `target` is
    /// then a new texture on the new device. On the web it moves when rinch
    /// requests a new device after a loss, or the app hands over another
    /// (`rinch::web_gpu`).
    pub generation: u64,
}

/// The format of the texture a desktop GPU render callback draws into.
#[cfg(surface_gpu)]
pub const DESKTOP_GPU_FRAME_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// A GPU render callback, as stored on the handle.
#[cfg(surface_gpu)]
pub(super) type GpuRenderCallback = Box<dyn FnMut(&GpuSurfaceFrame<'_>)>;

// ── GpuTextureRegistrar (desktop only) ──────────────────────────────────────

/// A `Send + Sync` handle for registering GPU textures on a render surface from
/// a background thread.
///
/// Obtained via [`RenderSurfaceHandle::gpu_registrar`]. Wraps only the thread-safe
/// `Arc<Mutex<>>` fields — the main-thread `Rc` event handler is excluded.
#[cfg(feature = "gpu-renderer")]
#[derive(Clone)]
pub struct GpuTextureRegistrar {
    /// GPU texture source for zero-copy compositing.
    pub(super) texture_source: Arc<Mutex<Option<TextureSource>>>,
    /// Dirty flag — set to wake the compositor.
    pub(super) needs_redraw: Arc<AtomicBool>,
    /// Layout size in physical pixels, updated by compositor.
    pub(super) layout_size: Arc<Mutex<(u32, u32)>>,
    /// The surface's id: which window a wake redraws (#2416).
    pub(super) surface_id: usize,
    /// The interface thread the surface is on.
    pub(super) home: rinch_core::HostThread,
}

#[cfg(feature = "gpu-renderer")]
impl GpuTextureRegistrar {
    /// Register a GPU texture as the frame source.
    ///
    /// Safe to call from any thread. Requests a repaint directly.
    ///
    /// The texture is taken as made on the device
    /// [`gpu_handle`](crate::shell::desktop::gpu_handle) hands out at the
    /// call. A render thread that made it from a [`GpuHandle`](crate::shell::desktop::GpuHandle)
    /// it held for a while uses [`Self::set_texture_source_on`] instead, so a
    /// texture of a device replaced meanwhile (#1788) is dropped, not drawn
    /// on the new one.
    pub fn set_texture_source(
        &self,
        texture: wgpu::Texture,
        view: wgpu::TextureView,
        width: u32,
        height: u32,
    ) {
        self.set_texture_source_on(
            crate::shell::desktop::gpu_generation(),
            texture,
            view,
            width,
            height,
        );
    }

    /// [`Self::set_texture_source`] for a texture made on the device of
    /// `generation`: the [`GpuHandle::generation`](crate::shell::desktop::GpuHandle::generation)
    /// of the handle the thread made it with (#1788). A texture of a device
    /// that has been replaced is dropped (here, or when the surface is next
    /// drawn, should the device be replaced in between); register one made
    /// on the new device once [`gpu_handle`](crate::shell::desktop::gpu_handle)
    /// has it. Answers whether the texture was registered.
    pub fn set_texture_source_on(
        &self,
        generation: u64,
        texture: wgpu::Texture,
        view: wgpu::TextureView,
        width: u32,
        height: u32,
    ) -> bool {
        if !made_on_current_device(generation) {
            tracing::debug!(
                "rinch: a texture made on a replaced GPU device (generation {generation}) \
                 is not registered"
            );
            return false;
        }
        *self.texture_source.lock().unwrap() = Some(TextureSource {
            texture,
            view,
            width,
            height,
            generation,
        });
        self.needs_redraw.store(true, Ordering::Release);
        request_repaint(self.surface_id, self.home);
        true
    }

    /// Signal the compositor that the texture content has been updated.
    ///
    /// Call this after each frame render. The engine writes new content to the
    /// same `TextureView` every frame — this calls `window.request_redraw()`
    /// directly without routing through the event loop queue.
    pub fn notify_frame_ready(&self) {
        self.needs_redraw.store(true, Ordering::Release);
        request_repaint(self.surface_id, self.home);
    }

    /// Get the current layout size in physical pixels.
    ///
    /// Updated by the compositor each frame. Returns `(0, 0)` before
    /// the first paint.
    pub fn layout_size(&self) -> (u32, u32) {
        *self.layout_size.lock().unwrap()
    }
}

/// `(w, h)` scaled down (aspect kept) so neither side passes `max`, warning
/// once when it is: the size of a GPU frame's target, desktop and web.
#[cfg(surface_gpu)]
pub(super) fn scale_to_fit((w, h): (u32, u32), max: u32) -> (u32, u32) {
    if w <= max && h <= max {
        return (w, h);
    }
    warn_once(
        &GPU_FRAME_CLAMP_WARNED,
        format_args!(
            "a RenderSurface of {w}x{h} px is past the largest GPU frame ({max} px a side); \
             it is drawn at a smaller size, scaled up"
        ),
    );
    let k = (max as f64 / w as f64).min(max as f64 / h as f64);
    let scaled = |v: u32| ((v as f64 * k).floor() as u32).clamp(1, max);
    (scaled(w), scaled(h))
}

#[cfg(surface_gpu)]
static GPU_FRAME_CLAMP_WARNED: AtomicBool = AtomicBool::new(false);

#[cfg(surface_gpu)]
pub(super) fn warn_once(flag: &AtomicBool, message: std::fmt::Arguments<'_>) {
    if !flag.swap(true, Ordering::Relaxed) {
        tracing::warn!("{message}");
    }
}
