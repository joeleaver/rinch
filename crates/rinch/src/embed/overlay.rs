//! [`RinchOverlayRenderer`]: renders a context's scene to a GPU texture.

use super::*;
use crate::app::GpuFrameKind;
use crate::partial_frame::{
    PartialFrame, PartialTargetIdle, UiTextureState, create_render_texture, render_partial_into,
};
use rinch_dom::perf::FullRepaintReason;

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
/// **Only what changed is drawn** (#3933), as in a desktop window. From the
/// first frame that does not have to draw everything, the interface is kept in
/// a texture of the renderer's own, and every `render` writes the whole of
/// [`Self::texture`] from it, so a host may draw into that one as it likes. A
/// host that only reads it says so with [`Self::set_texture_read_only`] and
/// saves that copy, and the second texture where there is no [`GameViewport`].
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
    /// Tests only: [`Self::fail_slices`].
    fail_slices: bool,
    /// Where Vello renders the UI, which `render_texture` is then written
    /// from: by the split compositor, or by a copy with no viewport split.
    /// `None` while the UI is rendered into `render_texture` itself: in one
    /// the host only reads, and until a frame first has something to build on
    /// ([`Self::can_build_on_last`]).
    below: Option<Texture>,
    /// [`Self::set_texture_read_only`].
    texture_read_only: bool,
    /// Whether the texture the UI is rendered into holds the last frame.
    ui_state: UiTextureState,
    /// A partial frame is rendered here, and its rects copied (#3933).
    partial_target: Option<Texture>,
    partial_target_idle: PartialTargetIdle,
    /// The texture is wrong and no `render` has put it right: a frame went
    /// out undrawn (#2071), or a viewport's slices could not be made (#3916).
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
    /// A frame overflowed Vello's buffers and went out undrawn, or what is
    /// painted over a [`GameViewport`] could not be made (#3916), so the
    /// texture is wrong until a [`RinchOverlayRenderer::render`] succeeds.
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

    /// Tests only (#3916): while `fail`, no viewport's slices can be made.
    #[doc(hidden)]
    pub fn fail_slices(&mut self, fail: bool) {
        self.fail_slices = fail;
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
            fail_slices: false,
            below: None,
            texture_read_only: false,
            ui_state: Default::default(),
            partial_target: None,
            partial_target_idle: Default::default(),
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
    /// else changed. So is a failure to make a viewport's slices, which is
    /// reported until a `render` makes them. After each `render`, call this at
    /// `check_again_at` until it is `None`, and `render` when `needs_render`
    /// is true.
    ///
    /// Do not call it after a device loss: see [`vello::Renderer::check_frames`].
    pub fn check_frames(&mut self, device: &Device) -> OverlayCheck {
        let check = self.life.check_frames(&mut self.renderer, device);
        self.ui_state.note_check(check);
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

    /// Promise that nothing but this renderer writes [`Self::texture`]
    /// (#3933). `false` by default.
    ///
    /// Each [`Self::render`] then writes only the pixels that changed, and
    /// none when nothing did; without a [`GameViewport`] the interface needs
    /// no second texture of the surface's size either. Without the promise
    /// every `render` writes the whole texture, from the renderer's own copy
    /// once there is one, so whatever the host drew into it is gone, as a
    /// host that draws its own cursor there expects.
    ///
    /// A host that made the promise and did write to the texture calls
    /// [`Self::repaint_all`].
    pub fn set_texture_read_only(&mut self, read_only: bool) {
        if self.texture_read_only != read_only {
            self.texture_read_only = read_only;
            // The host may have drawn into it until now.
            self.repaint_all();
        }
    }

    /// Have the next [`Self::render`] draw the whole interface again.
    ///
    /// Only for a host that wrote to the texture after
    /// [`Self::set_texture_read_only`]. A resize, a scale change, another
    /// context or a new renderer need no call.
    pub fn repaint_all(&mut self) {
        self.ui_state.begin_render();
    }

    /// Whether the last frame is where a frame that draws only what changed
    /// needs it: apart from the host's texture when the compositor cuts
    /// viewports out of it or the host may have drawn into its own, else in
    /// the host's.
    fn can_build_on_last(&self) -> bool {
        let apart = !self.texture_read_only || !self.split.is_empty();
        apart == self.below.is_some()
    }

    /// Render `ctx`'s UI to a texture.
    ///
    /// Only what changed since this renderer's last `render` of `ctx` is
    /// drawn (#3933): the renderer holds the rest already. A `render` with
    /// nothing changed only copies what it holds to the texture, and does not
    /// even that after [`Self::set_texture_read_only`]. The pixels are those a
    /// whole render gives. The first render, the first after it that could
    /// draw less (not after [`Self::set_texture_read_only`]), one after a
    /// resize, a scale change, [`Self::repaint_all`] or a lost frame, and one
    /// whose changes cover most of the texture draw everything. Frames the
    /// host does not render, or renders and does not show, lose nothing: what
    /// changed is kept until a `render` draws it.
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
    /// scene instead, see [`RinchContext::scene`].)
    ///
    /// Call it once per frame, in place of `ctx.scene()`: it drives the
    /// context's `RenderSurface`s as `scene()` does, each render callback once.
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
    /// A frame that overflowed Vello's buffers goes out undrawn and is found
    /// out from its counters a frame or so later (#2071): the next `render`
    /// then draws it again, slices included, so an overflow shows as a frame
    /// or two without the UI. A host that does not render every frame asks
    /// [`Self::check_frames`] when to.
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
        // Host textures (#2082) first: the paint below reads the images.
        let textures =
            ctx.install_host_textures(device, queue, &mut self.renderer, &mut self.host_images);
        // Once for this frame, which may be painted twice below.
        let surfaces = ctx.install_render_surfaces();
        let target = self.ui_state.invalid_reason(Color::TRANSPARENT);
        let (mut kind, change) =
            ctx.overlay_frame((self.width, self.height), &mut self.fed, target, &textures);
        let painted = change.is_some();
        let mut damage = change.as_ref().map(|c| c.rects.clone());
        let mut fed = self.feed_slices(device, queue, change);
        // Whether a whole frame is kept apart from the host's texture for the
        // next to build on. Until one could have built on it, none is: the
        // copy to the host's texture is one more command encoder alive for
        // each frame in flight, which the driver keeps for good (#2688), and a
        // host whose every frame is whole would pay it for nothing.
        let mut keep_apart = !self.texture_read_only && self.below.is_some();
        // The last frame is in the host's texture, which the host may have
        // drawn into, or a texture it only reads had its first viewport split
        // or its last one go: the UI moves, and nothing of it is there yet.
        if fed && !matches!(kind, GpuFrameKind::Full) && !self.can_build_on_last() {
            keep_apart = !self.texture_read_only;
            if !painted && matches!(kind, GpuFrameKind::Partial { .. }) {
                // Only the host's textures are new: the scene is the whole
                // one it was (`build_overlay_frame`), and is rendered again.
                kind = GpuFrameKind::Full;
            } else {
                let change;
                (kind, change) = ctx.overlay_frame(
                    (self.width, self.height),
                    &mut self.fed,
                    Some(FullRepaintReason::Invalidated),
                    &textures,
                );
                fed = self.feed_slices(device, queue, change);
            }
            damage = None;
        }
        if textures.installed {
            rinch_dom::paint::set_host_texture_images(None);
        }
        if surfaces {
            rinch_dom::paint::set_surface_pixels(None);
        }
        let view = self
            .render_texture
            .create_view(&TextureViewDescriptor::default());
        if !fed {
            // The next `render` starts afresh. A partial frame has nothing to
            // build on without its slices, so the last frame stays.
            self.fed = 0;
            self.render_owed = true;
            self.ui_state.begin_render();
            if !matches!(kind, GpuFrameKind::Full) {
                self.in_flight.end(crate::gpu_submit::submit(queue, None));
                return view;
            }
        }
        if self
            .partial_target_idle
            .note_frame(matches!(kind, GpuFrameKind::Partial { .. }))
        {
            self.partial_target = None;
        }
        // Taken by the frames that record something of their own: one more
        // encoder alive is memory the driver keeps (#2688).
        let new_encoder = || {
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("rinch overlay frame"),
            })
        };
        let mut encoder = None;
        // What the compositor redraws: `None` for everything.
        let composite = match &kind {
            GpuFrameKind::Full => {
                let apart = keep_apart || !self.split.is_empty();
                if apart {
                    // Before Vello takes its own, as a partial frame does:
                    // Vello's long stream then stays in one encoder (#2688).
                    encoder = Some(new_encoder());
                }
                self.render_whole(device, queue, ctx.app.painter.scene(), &view, apart);
                None
            }
            GpuFrameKind::Partial { size, rects } => {
                let ui = self.below.as_ref().unwrap_or(&self.render_texture);
                render_partial_into(
                    &self.life,
                    device,
                    queue,
                    &mut self.renderer,
                    ui,
                    &mut self.partial_target,
                    PartialFrame {
                        scene: ctx.app.painter.scene(),
                        size: *size,
                        rects,
                        base: Color::TRANSPARENT,
                    },
                    encoder.insert(new_encoder()),
                )
                .expect("Vello render_to_texture failed");
                Some(damage.unwrap_or_else(|| rects.clone()))
            }
            // The UI is as it was, but a change over a viewport may be in
            // its slices.
            GpuFrameKind::Unchanged => Some(damage.unwrap_or_default()),
        }
        // Whatever the host wrote to its texture goes.
        .filter(|_| self.texture_read_only);
        if fed {
            self.ui_state.rendered(Color::TRANSPARENT);
        }
        let composites = composite.as_ref().is_none_or(|rects| !rects.is_empty());
        let below = self.below.as_ref().filter(|_| composites);
        if let Some(below) = below
            && self.split.is_empty()
            && below.format() == self.format
        {
            // Nothing to cut out. A copy, and not the compositor's pass: its
            // uniform buffer is written through wgpu's pending-writes
            // encoder, which this submission would then take along, one more
            // encoder alive (#2688).
            encoder
                .get_or_insert_with(new_encoder)
                .copy_texture_to_texture(
                    below.as_image_copy(),
                    self.render_texture.as_image_copy(),
                    below.size(),
                );
        } else if let Some(below) = below {
            let below = below.create_view(&TextureViewDescriptor::default());
            let format = self.format;
            let compositor = self.compositor.get_or_insert_with(|| {
                crate::split_compositor::SplitCompositor::new(device, format)
            });
            self.split.snapshot(Default::default()).composite_with(
                compositor,
                device,
                encoder.get_or_insert_with(new_encoder),
                &below,
                &view,
                (self.width, self.height),
                &Default::default(),
                true,
                composite.as_deref(),
            );
        }
        // The frame's last submission, empty when Vello's own was: Vello does
        // not hand its index back.
        let end = crate::gpu_submit::submit(queue, encoder.map(|e| e.finish()));
        self.in_flight.end(end);
        view
    }

    /// Apply what a frame changed of the viewports' slices; `false` when they
    /// could not be made, and none is held.
    fn feed_slices(
        &mut self,
        device: &Device,
        queue: &Queue,
        change: Option<crate::split_frame::SplitChange>,
    ) -> bool {
        let Some(change) = change else {
            return true;
        };
        let applied = if self.fail_slices {
            Err("a failure a test asked for".to_string())
        } else {
            self.split
                .apply(&self.life, device, queue, &mut self.renderer, change)
        };
        if let Err(e) = &applied {
            if !self.slice_error_logged {
                tracing::error!("rinch: overlay split slices: {e}");
            }
            self.split.clear();
        }
        self.slice_error_logged = applied.is_err();
        applied.is_ok()
    }

    /// Render `scene` over all of the texture the UI goes to: `below` when it
    /// is kept `apart` from the host's, else `view`, the host's.
    fn render_whole(
        &mut self,
        device: &Device,
        queue: &Queue,
        scene: &Scene,
        view: &TextureView,
        apart: bool,
    ) {
        let (width, height) = (self.width, self.height);
        let below = apart.then(|| {
            self.below.take().unwrap_or_else(|| {
                create_render_texture(device, TextureFormat::Rgba8Unorm, width, height)
            })
        });
        let below_view = below
            .as_ref()
            .map(|t| t.create_view(&TextureViewDescriptor::default()));
        self.below = below;
        self.life
            .render(
                &mut self.renderer,
                device,
                queue,
                scene,
                below_view.as_ref().unwrap_or(view),
                &RenderParams {
                    base_color: Color::TRANSPARENT,
                    width,
                    height,
                    antialiasing_method: crate::gpu_antialiasing::scene_aa(),
                },
            )
            .expect("Vello render_to_texture failed");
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
        self.below = None;
        self.partial_target = None;
        self.ui_state.resized();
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
                // A partial frame's rects are copied in (#3933).
                | TextureUsages::COPY_DST
                // The split compositor writes it (#1866).
                | TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
    }
}
