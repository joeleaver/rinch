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
    /// Keeps a published texture from coming free while this is there
    /// (`None` for one given through `set_texture_source`).
    pub(crate) _hold: Option<Arc<TextureHold>>,
}

#[cfg(feature = "gpu-renderer")]
impl TextureSource {
    /// Another hold on the same texture.
    pub(crate) fn share(&self) -> Self {
        Self {
            texture: self.texture.clone(),
            view: self.view.clone(),
            width: self.width,
            height: self.height,
            generation: self.generation,
            _hold: self._hold.clone(),
        }
    }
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

#[cfg(surface_gpu)]
impl GpuSurfaceFrame<'_> {
    /// Submit `commands` to the frame's queue: `queue.submit` under a
    /// [`gpu_submit_guard`](crate::gpu_submit_guard), which a thread other
    /// than the interface's needs on the desktop.
    pub fn submit(
        &self,
        commands: impl IntoIterator<Item = wgpu::CommandBuffer>,
    ) -> wgpu::SubmissionIndex {
        crate::gpu_submit::submit(self.queue, commands)
    }
}

/// The format of the texture a desktop GPU render callback draws into.
#[cfg(surface_gpu)]
pub const DESKTOP_GPU_FRAME_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// A GPU render callback, as stored on the handle.
#[cfg(surface_gpu)]
pub(super) type GpuRenderCallback = Box<dyn FnMut(&GpuSurfaceFrame<'_>)>;

// ── GpuTextureRegistrar (desktop only) ──────────────────────────────────────

/// A `Send + Sync` handle for handing GPU textures to a render surface from
/// a background thread.
///
/// Obtained via [`RenderSurfaceHandle::gpu_registrar`]. Wraps only the surface's
/// thread-safe parts — the main-thread `Rc` event handler is excluded.
///
/// Two ways to hand a texture over, and the last one given is shown:
///
/// - [`publish`](Self::publish) a finished texture, and learn from
///   [`take_free`](Self::take_free) and [`on_free`](Self::on_free) when it may
///   be drawn into again. With two or three textures a thread draws the next
///   frame while the window shows the last, and neither waits for the other.
/// - [`set_texture_source`](Self::set_texture_source) one texture, drawn into
///   over and over and announced with
///   [`notify_frame_ready`](Self::notify_frame_ready). The window may read it
///   between two of the thread's submissions.
#[cfg(feature = "gpu-renderer")]
#[derive(Clone)]
pub struct GpuTextureRegistrar {
    /// The surface's texture and the free ones.
    pub(super) texture_slot: Arc<TextureSlot>,
    /// Dirty flag — set to wake the compositor.
    pub(super) needs_redraw: Arc<AtomicBool>,
    /// Layout size in physical pixels, updated by compositor.
    pub(super) layout_size: Arc<Mutex<(u32, u32)>>,
    /// The surface's id: which window a wake redraws (#2416).
    pub(super) surface_id: usize,
    /// The interface thread the surface is on.
    pub(super) home: rinch_core::HostThread,
    pub(super) shared: Arc<SurfaceShared>,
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
        self.texture_slot.set(TextureSource {
            texture,
            view,
            width,
            height,
            generation,
            _hold: None,
        });
        self.needs_redraw.store(true, Ordering::Release);
        texture_ready(self.surface_id, self.home);
        true
    }

    /// Hand over a finished texture: the surface shows it from its window's
    /// next paint until another replaces it, through a hide, an unmount or a
    /// new window. Never waits; call it from any thread, after submitting the
    /// work that draws the texture.
    ///
    /// The texture is rinch's from here: leave it alone until
    /// [`take_free`](Self::take_free) hands it back, which it does once
    /// another texture has replaced it and the last submission that reads it
    /// has been made. Work submitted to the shared queue after that runs after
    /// the read. One replaced before anything read it comes back at once.
    ///
    /// `Err` hands back a texture of a device that has been
    /// [replaced](crate::shell::desktop::gpu_generation): make new ones on the
    /// new device. Once the last [`RenderSurfaceHandle`] is dropped nothing can
    /// show a texture: `publish` then drops it, and it does not come back.
    ///
    /// ```ignore
    /// let registrar = surface.gpu_registrar();
    /// let (freed, wait) = std::sync::mpsc::sync_channel(1);
    /// registrar.on_free(move || { let _ = freed.try_send(()); });
    /// std::thread::spawn(move || {
    ///     let mut free: Vec<SurfaceTexture> = (0..3).map(make_texture).collect();
    ///     loop {
    ///         let Some(target) = free.pop() else {
    ///             if wait.recv().is_err() { return } // the surface is gone
    ///             free.extend(registrar.take_free());
    ///             continue;
    ///         };
    ///         draw_and_submit(&target.view);
    ///         if registrar.publish(target).is_err() { return } // a new device
    ///         free.extend(registrar.take_free());
    ///     }
    /// });
    /// ```
    #[expect(
        clippy::result_large_err,
        reason = "the texture itself is handed back; a box would allocate to refuse it"
    )]
    pub fn publish(&self, frame: SurfaceTexture) -> Result<(), SurfaceTexture> {
        self.texture_slot.publish(frame)?;
        self.notify_frame_ready();
        Ok(())
    }

    /// The [published](Self::publish) textures rinch no longer reads, each
    /// handed back once. Never waits; call it from any thread.
    ///
    /// The newest texture is not among them: it stays the surface's until
    /// another replaces it, the last [`RenderSurfaceHandle`] is dropped, or its
    /// device is replaced. After a replaced device they come back with
    /// their old [`generation`](SurfaceTexture::generation), to be dropped.
    ///
    /// While the surface is not [visible](Self::is_visible), replaced textures
    /// come back one a second, so a producer that waits for them slows down
    /// instead of spinning, and the rest as soon as it is shown again.
    pub fn take_free(&self) -> Vec<SurfaceTexture> {
        self.texture_slot.take_free()
    }

    /// Call `f` whenever [`take_free`](Self::take_free) has something new, on
    /// whichever thread freed it: the interface thread, one that publishes, or
    /// the window's presenter thread
    /// ([`App::presenter_thread`](crate::App::presenter_thread)), which
    /// presents nothing until `f` returns.
    /// One callback a surface; this replaces the one before. Textures freed
    /// earlier are not announced, so set it before the first `publish`.
    ///
    /// `f` must not block: `try_send` on a channel of one, or set a flag (an
    /// unbounded channel grows while the producer finds textures without
    /// waiting). It may call this
    /// registrar, `publish` included; what its own calls free is there for
    /// `take_free` when they return and does not call it again.
    ///
    /// After the last [`RenderSurfaceHandle`] is dropped, `f` is called for the
    /// textures the surface still had and then dropped itself, which
    /// disconnects a channel whose sender it owns.
    pub fn on_free(&self, f: impl Fn() + Send + Sync + 'static) {
        self.texture_slot.set_on_free(Arc::new(f));
    }

    /// Whether the surface is in a window that is shown: `false` before its
    /// first paint, while the window is hidden, and while the surface is
    /// unmounted. A producer may stop drawing then. Never waits; call it from
    /// any thread.
    ///
    /// With [`App::presenter_thread`](crate::App::presenter_thread) it is
    /// `false` too while the system says the window is minimised or covered,
    /// and turns true again when the window can be seen, whatever the
    /// interface is doing. Without, such a window counts as shown.
    pub fn is_visible(&self) -> bool {
        self.texture_slot.is_visible()
    }

    /// Signal the compositor that the texture content has been updated.
    ///
    /// Call this after each frame render. The engine writes new content to the
    /// same `TextureView` every frame — this calls `window.request_redraw()`
    /// directly without routing through the event loop queue.
    pub fn notify_frame_ready(&self) {
        self.needs_redraw.store(true, Ordering::Release);
        texture_ready(self.surface_id, self.home);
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
pub(crate) fn scale_to_fit((w, h): (u32, u32), max: u32) -> (u32, u32) {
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
