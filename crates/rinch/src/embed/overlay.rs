//! [`RinchOverlayRenderer`]: renders a context's scene to a GPU texture.

use super::*;

/// Convenience helper that renders a Vello [`Scene`] to a GPU texture.
///
/// Game engines with their own Vello setup can skip this and render the
/// scene directly. This struct manages a [`vello::Renderer`] and an
/// intermediate render texture sized to the window.
///
/// **The texture holds straight (non-premultiplied) alpha**, which is what
/// Vello writes: composite it over your game with straight-alpha blending
/// (`wgpu::BlendState::ALPHA_BLENDING`, `src * a + dst * (1 - a)`), or
/// premultiply in your shader first. `PREMULTIPLIED_ALPHA_BLENDING` on the
/// raw texture adds the full colour of every translucent pixel. Where a
/// [`GameViewport`] is, the texture is transparent (#1866).
///
/// **Use `rinch::vello`.** rinch depends on Vello 0.11 from
/// `joeleaver/vello-fork` at a pinned commit (#1955), which fixes two
/// image-atlas bugs of stock Vello 0.11. Build Vello types from `rinch::vello`
/// (and its `peniko`/`kurbo`), and wgpu types from `rinch::wgpu`, instead of
/// declaring your own `vello`/`wgpu` dependencies, so the versions can never
/// drift (for an extra wgpu feature, keep `wgpu = "30"` with just that feature;
/// Cargo unifies it). No `[patch]` line is needed.
///
/// # Usage
///
/// ```ignore
/// let mut overlay = RinchOverlayRenderer::new(&device, 1280, 720, TextureFormat::Rgba8Unorm);
///
/// // Each frame:
/// let view = overlay.render(&device, &queue, &mut ctx);
/// // composite `view` on top of your game scene
/// ```
pub struct RinchOverlayRenderer {
    renderer: VelloRenderer,
    render_texture: Texture,
    width: u32,
    height: u32,
    format: TextureFormat,
    /// The `GameViewport`s split out of the last painted frame (#1866).
    split: crate::split_frame::SplitFrame,
    compositor: Option<crate::split_compositor::SplitCompositor>,
    /// The stamp of the context frame whose slices `split` holds, `0` for
    /// none: a context asked by a renderer holding another stamp paints the
    /// frame again for it (#1976).
    fed: u64,
    /// A failed slice apply was logged and none has succeeded since: a
    /// persistent error logs once, not every frame.
    slice_error_logged: bool,
    /// Where Vello renders the UI while a viewport is split: the split
    /// compositor then writes `render_texture` from it.
    below: Option<Texture>,
    /// A frame went out undrawn and no `render` has followed (#2071).
    render_owed: bool,
    /// The context's host textures registered with `renderer` (#2082).
    host_images: HostTextureImages,
    /// The submissions that ended the recent frames, for the limit on
    /// frames in flight (#2688): see [`crate::gpu_frames_in_flight()`].
    pub(crate) in_flight: crate::gpu_frames_in_flight::FramesInFlight,
    /// Never marked lost: the device is the host's, and so is hearing of its
    /// loss. The host stops calling this renderer then, and makes another.
    life: crate::device_life::DeviceLife,
}

/// What became of the frames a [`RinchOverlayRenderer`] rendered, from
/// [`RinchOverlayRenderer::check_frames`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OverlayCheck {
    /// A frame overflowed Vello's buffers and went out undrawn, so the
    /// texture is wrong until the next [`RinchOverlayRenderer::render`].
    pub needs_render: bool,
    /// When to check again, until this is `None`: not every frame's counters
    /// are back from the GPU.
    pub check_again_at: Option<rinch_platform::Instant>,
}

/// How soon a host looks again for Vello's counters: half a 60 Hz frame.
const OVERLAY_CHECK_INTERVAL: std::time::Duration = std::time::Duration::from_millis(8);

impl RinchOverlayRenderer {
    /// Tests only (#2688): how many of this overlay's frames have been
    /// submitted and not yet waited for.
    #[doc(hidden)]
    pub fn frames_in_flight_pending(&self) -> usize {
        self.in_flight.pending()
    }

    /// Create a new overlay renderer from the game engine's wgpu device.
    ///
    /// The `format` should match the texture format you'll composite with
    /// (typically `Rgba8Unorm` or `Bgra8Unorm`).
    pub fn new(device: &Device, width: u32, height: u32, format: TextureFormat) -> Self {
        let width = width.max(1);
        let height = height.max(1);

        let renderer =
            crate::gpu_init::new_renderer(device, crate::gpu_antialiasing::scene_aa_support())
                .expect("Failed to create Vello renderer");

        let render_texture = Self::create_texture(device, format, width, height);

        Self {
            renderer,
            render_texture,
            width,
            height,
            format,
            split: Default::default(),
            compositor: None,
            fed: 0,
            slice_error_logged: false,
            below: None,
            render_owed: false,
            host_images: HostTextureImages::new(),
            life: Default::default(),
            in_flight: Default::default(),
        }
    }

    /// What became of the frames [`Self::render`] submitted (#2071). This
    /// never waits for the GPU.
    ///
    /// A host rendering every frame need not call this: `render` does. A host
    /// that renders only when [`RinchContext::needs_update`] says so does: a
    /// lost frame is a fact about this renderer's buffers, so the context
    /// cannot know of it, and the texture would stay wrong until something
    /// else changed. After each `render`, call this at `check_again_at` until
    /// it is `None`, and `render` when `needs_render` is true.
    ///
    /// Do not call it after a device loss: see [`vello::Renderer::check_frames`].
    pub fn check_frames(&mut self, device: &Device) -> OverlayCheck {
        let check = self.life.check_frames(&mut self.renderer, device);
        if check == vello::FrameCheck::Lost {
            // A stamp no frame has: the next `render` paints the slices again.
            self.fed = 0;
            self.render_owed = true;
        }
        OverlayCheck {
            needs_render: self.render_owed,
            check_again_at: (check != vello::FrameCheck::Settled)
                .then(|| rinch_platform::Instant::now() + OVERLAY_CHECK_INTERVAL),
        }
    }

    /// Keep a [`vello::BumpReport`] of each frame whose counters come back
    /// from now on, at most `capacity` (the newest), until
    /// [`Self::take_bump_reports`] drains them; 0 stops and drops them. Off
    /// by default, and off nothing is kept ([`vello::Renderer::record_bump_reports`]).
    ///
    /// For measuring the rules that size Vello's bump buffers against what
    /// frames need: `examples/bump-calibration` (#2466).
    pub fn record_bump_reports(&mut self, capacity: usize) {
        self.renderer.record_bump_reports(capacity);
    }

    /// The [`vello::BumpReport`]s kept since the last take, oldest first;
    /// recording goes on ([`vello::Renderer::take_bump_reports`]).
    pub fn take_bump_reports(&mut self) -> Vec<vello::BumpReport> {
        self.renderer.take_bump_reports()
    }

    /// Render `ctx`'s UI to a texture.
    ///
    /// Returns a [`TextureView`] that the game can sample/composite.
    /// The texture has a transparent background so it can be alpha-blended
    /// over the game scene; its alpha is straight, not premultiplied (see the
    /// type's docs).
    ///
    /// Each [`GameViewport`] is the base layer (#1866): the texture is
    /// transparent inside its box (its own `border-radius`, clipped and
    /// transformed as the element is), and what is painted after it — its
    /// children, later siblings, popups — is drawn over it. The box is cut
    /// out by a compositor pass after Vello, from the frame's slices, so it is
    /// exact under every clip around the viewport. (Before #1866 this took
    /// `ctx.scene()`; a scene rendered on its own clears the viewports in the
    /// scene, which is approximate inside clips, see [`RinchContext::scene`].)
    ///
    /// Call it once per frame, in place of `ctx.scene()`: it drives the
    /// context's `RenderSurface`s as `scene()` does.
    ///
    /// A renderer may be replaced (after a device loss: the renderer is
    /// bound to its device, the context is not), and several may take turns
    /// on one context or one on several contexts: a renderer that does not
    /// hold the context's last painted frame has it painted again, so its
    /// first `render` is complete with nothing changed in the document
    /// (#1976). Nothing needs marking dirty.
    ///
    /// It waits for the GPU only to keep this renderer's frames in flight at
    /// [`crate::gpu_frames_in_flight()`] (#2688): with the default of 2, a
    /// `render` first waits until every earlier frame but the last has
    /// finished. More frames in flight let more wgpu command encoders be alive
    /// at once, and the driver keeps each one's memory for the life of the
    /// process; [`crate::set_gpu_frames_in_flight`] changes the limit. The
    /// frame's end is a submission made after everything the host has
    /// submitted so far, so the limit holds the host's own frames in flight to
    /// it too; it is one setting for the whole process (`0` lifts it for every
    /// renderer).
    ///
    /// A frame that overflowed Vello's buffers goes out undrawn and is found out from its counters a frame or so
    /// later (#2071): the next `render` then draws it again, slices included,
    /// so an overflow shows as a frame or two without the UI. A host that does
    /// not render every frame asks [`Self::check_frames`] when to.
    pub fn render(
        &mut self,
        device: &Device,
        queue: &Queue,
        ctx: &mut RinchContext,
    ) -> TextureView {
        let limit = self.in_flight.limit();
        self.in_flight.begin(device, &self.life, limit);
        self.check_frames(device);
        self.render_owed = false;
        // Host textures (#2082) first: a change to what the scene draws
        // marks it dirty, and the paint below reads the images.
        let installed =
            ctx.install_host_textures(device, queue, &mut self.renderer, &mut self.host_images);
        let sliced = ctx.sliced_frame(self.fed);
        if installed {
            rinch_dom::paint::set_host_texture_images(None);
        }
        if let Some((stamp, slices)) = sliced {
            self.fed = stamp;
            if let Err(e) = self.split.apply(
                &self.life,
                device,
                queue,
                &mut self.renderer,
                crate::split_frame::SplitChange {
                    drop: Vec::new(),
                    all: true,
                    add: slices,
                },
            ) {
                if !self.slice_error_logged {
                    tracing::error!("rinch: overlay split slices: {e}");
                    self.slice_error_logged = true;
                }
                self.split.clear();
                // Holding none of the frame's slices: ask for it again.
                self.fed = 0;
            } else {
                self.slice_error_logged = false;
            }
        }
        let scene = ctx.app.painter.scene();
        let view = self
            .render_texture
            .create_view(&TextureViewDescriptor::default());
        let split = !self.split.is_empty();
        let below = if split {
            let (w, h) = (self.width, self.height);
            let below = self
                .below
                .take()
                .filter(|t| t.width() == w && t.height() == h)
                .unwrap_or_else(|| {
                    device.create_texture(&TextureDescriptor {
                        label: Some("rinch overlay below"),
                        size: Extent3d {
                            width: w,
                            height: h,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: TextureDimension::D2,
                        format: TextureFormat::Rgba8Unorm,
                        usage: TextureUsages::STORAGE_BINDING | TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    })
                });
            let below_view = below.create_view(&TextureViewDescriptor::default());
            self.below = Some(below);
            Some(below_view)
        } else {
            self.below = None;
            None
        };

        self.life
            .render(
                &mut self.renderer,
                device,
                queue,
                scene,
                below.as_ref().unwrap_or(&view),
                &RenderParams {
                    base_color: Color::TRANSPARENT,
                    width: self.width,
                    height: self.height,
                    antialiasing_method: crate::gpu_antialiasing::scene_aa(),
                },
            )
            .expect("Vello render_to_texture failed");

        if let Some(below) = below {
            let format = self.format;
            let compositor = self.compositor.get_or_insert_with(|| {
                crate::split_compositor::SplitCompositor::new(device, format)
            });
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("rinch overlay split"),
            });
            self.split.snapshot(Default::default()).composite_with(
                compositor,
                device,
                &mut encoder,
                &below,
                &view,
                (self.width, self.height),
                &Default::default(),
                true,
            );
            let end = crate::gpu_submit::submit(queue, Some(encoder.finish()));
            self.in_flight.end(end);
        } else {
            // Vello's own submission is the frame's last, and it does not
            // hand back its index: an empty submission after it does.
            self.in_flight.end(crate::gpu_submit::submit(queue, None));
        }

        view
    }

    /// Resize the render target. Call when the window size changes.
    pub fn resize(&mut self, device: &Device, width: u32, height: u32) {
        let width = width.max(1);
        let height = height.max(1);
        if self.width == width && self.height == height {
            return;
        }
        self.width = width;
        self.height = height;
        self.render_texture = Self::create_texture(device, self.format, width, height);
    }

    /// How many host textures (#2082) this renderer has registered with its
    /// Vello so far. A test hook, not a stable API.
    #[doc(hidden)]
    pub fn host_texture_registrations(&self) -> u64 {
        self.host_images.registration_count()
    }

    /// Get the current render texture (e.g. for binding to a shader).
    pub fn texture(&self) -> &Texture {
        &self.render_texture
    }

    /// Current width in physical pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Current height in physical pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    fn create_texture(device: &Device, format: TextureFormat, width: u32, height: u32) -> Texture {
        device.create_texture(&TextureDescriptor {
            label: Some("rinch overlay texture"),
            size: Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format,
            usage: TextureUsages::STORAGE_BINDING
                | TextureUsages::TEXTURE_BINDING
                | TextureUsages::COPY_SRC
                // The split compositor writes it (#1866).
                | TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
    }
}
