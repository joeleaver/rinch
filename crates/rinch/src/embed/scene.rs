//! Painting the context's scene: the Vello scene, host textures, render
//! surfaces, the caret blink and the next wake.

use rinch_dom::perf::FullRepaintReason;

use super::*;
use crate::app::GpuFrameKind;
use crate::split_frame::SplitChange;

/// An overlay frame's scale, logical size and surface size.
pub(super) type OverlayGeometry = (f64, (u32, u32), (u32, u32));

/// What [`RinchContext::install_host_textures`] did.
#[derive(Default)]
pub(super) struct InstalledTextures {
    /// The images are handed to the paint, to be taken back after it.
    pub(super) installed: bool,
    /// The scene draws other images than the last one painted.
    changed: bool,
    /// The textures with new content under the same image.
    refreshed: Vec<String>,
}

impl RinchContext {
    /// Get the current Vello scene. Rebuilds only if dirty.
    ///
    /// The returned scene contains the full rinch UI, for a host that
    /// renders it with its own Vello setup. [`RinchOverlayRenderer::render`]
    /// takes the context instead, and does not use this.
    ///
    /// Each [`GameViewport`]'s box is cleared **in the scene** (#1866), the
    /// backgrounds of the clipping ancestors around it included. That holds
    /// for the scene rendered at its own origin and size: appended to another
    /// under a transform (other than a move by whole 16px tiles), an
    /// ancestor's background can show along its edges.
    /// `RinchOverlayRenderer::render` cuts the viewports out after Vello
    /// instead.
    ///
    /// **Use `rinch::vello`.** rinch depends on Vello 0.11 from
    /// `joeleaver/vello-fork` at a pinned commit (#1955), which fixes two
    /// image-atlas bugs of stock Vello 0.11. Build Vello types from `rinch::vello`
    /// (and its `peniko`/`kurbo`), and wgpu types from `rinch::wgpu`, instead of
    /// declaring your own `vello`/`wgpu` dependencies, so the versions can never
    /// drift (for an extra wgpu feature, keep `wgpu = "30"` with just that feature;
    /// Cargo unifies it). No `[patch]` line is needed.
    ///
    /// This context's mounted `RenderSurface`s are driven here, as the desktop
    /// paint drives them: each is told its layout size, its render callback
    /// runs, and its latest frame is painted inline at its box. Call it once
    /// per frame: **every** call runs the render callbacks again, so a second
    /// `scene()` in one frame renders each callback-driven surface twice.
    ///
    /// It draws no host texture (#2082): an image drawn in a scene must be
    /// registered with the renderer that renders it, which here is the
    /// host's. Use [`Self::scene_with_textures`] with that renderer instead.
    pub fn scene(&mut self) -> &Scene {
        self.paint_scene();
        self.app.painter.scene()
    }

    /// [`Self::scene`] with the context's host textures (#2082) drawn by
    /// their `data-host-texture` elements, for a host that renders the scene
    /// with its own Vello `renderer`: `images` holds what that renderer has
    /// registered of them (keep one beside each renderer and pass it every
    /// frame; it keeps each context's registrations apart, so one renderer
    /// may draw several contexts in turn). Two renderers taking turns on one
    /// context are drawn correctly, at the price of painting the scene again
    /// at each change of renderer: its images are each renderer's own. The
    /// textures due a copy are converted or marked for Vello to copy again
    /// here, so render the scene with `renderer` before the next call.
    /// [`RinchOverlayRenderer::render`] does this itself.
    pub fn scene_with_textures(
        &mut self,
        device: &Device,
        queue: &Queue,
        renderer: &mut VelloRenderer,
        images: &mut HostTextureImages,
    ) -> &Scene {
        let textures = self.install_host_textures(device, queue, renderer, images);
        if textures.changed {
            self.app.mark_scene_dirty();
        }
        self.paint_scene();
        if textures.installed {
            rinch_dom::paint::set_host_texture_images(None);
        }
        self.app.painter.scene()
    }

    /// Bring `images` up to this context's host textures for `renderer` and
    /// hand them to the next paint. Nothing is installed while neither has a
    /// texture.
    pub(super) fn install_host_textures(
        &mut self,
        device: &Device,
        queue: &Queue,
        renderer: &mut VelloRenderer,
        images: &mut HostTextureImages,
    ) -> InstalledTextures {
        if self.host_textures.is_empty() {
            return InstalledTextures {
                changed: images.clear(renderer, &self.host_textures),
                ..Default::default()
            };
        }
        let synced = images.sync(device, queue, renderer, &self.host_textures);
        // A scene painted with another renderer's images names images this
        // renderer has not registered: paint it again for this one.
        let other = self.host_textures.paint_with(images);
        rinch_dom::paint::set_host_texture_images(Some(synced.images));
        InstalledTextures {
            installed: true,
            changed: synced.changed || other,
            refreshed: synced.refreshed,
        }
    }

    /// Show `texture` in every element with `data-host-texture="<name>"`
    /// (the [`HostTexture`] component), with the default
    /// [`HostTextureOptions`]: see [`Self::register_texture_with`].
    pub fn register_texture(
        &mut self,
        name: impl Into<String>,
        texture: &Texture,
    ) -> Result<(), HostTextureError> {
        self.register_texture_with(name, texture, HostTextureOptions::default())
    }

    /// Show `texture`, a texture the host owns on the device it renders this
    /// context with, in every element with `data-host-texture="<name>"`
    /// (#2082), drawn as `options` says, until it is unregistered or another
    /// is registered under the name.
    ///
    /// - **Replacing.** Registering again under a name replaces its texture.
    ///   One of the same size and options is cheap (the double-buffered
    ///   swap): the scene does not change, the renderer copies from the new
    ///   texture. A new size, alpha mode or route repaints the scene once.
    /// - **Lifetime.** The context keeps a handle to `texture` (and the
    ///   renderer one, until its next render) — the GPU memory is freed only
    ///   once both have let go. Unregister it before you `destroy()` it.
    /// - **Formats and usages.** `Rgba8Unorm` with `COPY_SRC` is copied as it
    ///   is; `Rgba8UnormSrgb`, `Bgra8Unorm`, `Bgra8UnormSrgb` (and
    ///   `Rgba8Unorm` without `COPY_SRC`) need `TEXTURE_BINDING` and go
    ///   through one conversion pass per refresh. Anything else is refused:
    ///   [`HostTextureError`].
    /// - **Refresh.** Copied again at every render unless `options` says
    ///   [`TextureRefresh::OnChange`]; then only after [`Self::texture_changed`]
    ///   or a new registration. Draw into the texture before the render that
    ///   should show it; a host that renders only on demand renders after it
    ///   draws (the context cannot know the texture changed).
    /// - **Drawn by** [`RinchOverlayRenderer::render`] and
    ///   [`Self::scene_with_textures`]; [`Self::scene`] draws none.
    pub fn register_texture_with(
        &mut self,
        name: impl Into<String>,
        texture: &Texture,
        options: HostTextureOptions,
    ) -> Result<(), HostTextureError> {
        self.host_textures.register(name.into(), texture, options)
    }

    /// Stop showing the texture registered under `name`; its elements draw
    /// their background only. `false` when none was.
    pub fn unregister_texture(&mut self, name: &str) -> bool {
        self.host_textures.unregister(name)
    }

    /// Say the texture under `name` was drawn into, so a
    /// [`TextureRefresh::OnChange`] texture is copied at the next render.
    /// `false` when no texture is registered under `name`.
    pub fn texture_changed(&mut self, name: &str) -> bool {
        self.host_textures.changed(name)
    }

    /// Paint the scene [`Self::scene`] returns.
    fn paint_scene(&mut self) {
        // `build_scene`'s size reaches `paint_document` as its `viewport`, which
        // is in **logical** pixels — the unit every other caller passes, and the
        // unit it had to settle on once card K43 gave the parameter a job. This
        // one passed `self.size`, which is physical. That failed safe (an
        // already-physical size multiplied by the scale is a rect at least as
        // large as the real target, so the off-window cull and the
        // covers-the-window clip elision simply never fired) but it failed safe
        // by never optimising an embedded view at all, and it left one parameter
        // with two meanings. `logical_size` is the same conversion `update`
        // already uses.
        let (lw, lh) = self.logical_size();
        let installed = self.install_render_surfaces();
        self.app
            .build_scene(self.scale_factor, (lw as u32, lh as u32));
        if installed {
            rinch_dom::paint::set_surface_pixels(None);
        }
    }

    /// The frame [`RinchOverlayRenderer::render`] draws (#3933): what changed
    /// since the last one, as the desktop window's GPU frame is decided. Each
    /// `GameViewport` is split out of the scene (#1866) as a base layer with
    /// no game, for the split compositor to cut exactly; the second half is
    /// what changed of those, `None` when nothing was painted. The scene is
    /// `self.app.painter`'s.
    ///
    /// `surface` is the renderer's size. `fed` is the stamp of the frame the
    /// calling renderer holds (`0`: none), brought up to this one. Unless it
    /// is this context's last, the frame is painted whole whether or not
    /// anything changed (#1976): a new renderer (the host's step after a
    /// device loss), a renderer that another one took a turn from, or one
    /// that last drew another context. `target` is any other reason the
    /// renderer has for a full frame.
    ///
    /// The frame's surfaces are installed already
    /// ([`Self::install_render_surfaces`]): one frame may be asked for twice,
    /// and their render callbacks run once for it.
    pub(super) fn overlay_frame(
        &mut self,
        surface: (u32, u32),
        fed: &mut u64,
        target: Option<FullRepaintReason>,
        textures: &InstalledTextures,
    ) -> (GpuFrameKind, Option<SplitChange>) {
        let (lw, lh) = self.logical_size();
        let size = (lw as u32, lh as u32);
        let geometry = (self.scale_factor, size, surface);
        let target = target
            .or((*fed == 0 || *fed != self.sliced_stamp || textures.changed)
                .then_some(FullRepaintReason::Invalidated))
            .or((self.overlay_geometry != Some(geometry)).then_some(FullRepaintReason::Resize));
        self.overlay_geometry = Some(geometry);
        let frame = self.app.build_overlay_frame(
            self.scale_factor,
            size,
            surface,
            target,
            &textures.refreshed,
        );
        if frame.1.is_some() {
            self.sliced_stamp = NEXT_SLICED_STAMP.fetch_add(1, Ordering::Relaxed);
            *fed = self.sliced_stamp;
        }
        frame
    }

    /// Drive this context's `RenderSurface`s for this frame
    /// ([`Self::prepare_render_surfaces`]) and hand their pixels to the paints
    /// that follow. Returns whether there are any, to be taken back after the
    /// frame's last paint.
    pub(super) fn install_render_surfaces(&mut self) -> bool {
        let pixels = self.prepare_render_surfaces();
        let any = !pixels.is_empty();
        if any {
            rinch_dom::paint::set_surface_pixels(Some(pixels));
        }
        any
    }

    /// Drive this context's mounted `RenderSurface`s for this frame and return their
    /// pixels for inline painting — the desktop paint's surface steps, in its
    /// order (issue #331): tell each surface its **physical** layout size, run
    /// the render callbacks (which skip a surface not yet measured), then
    /// collect the frames. A surface that delivered a frame since the last
    /// scene marks the scene dirty; one that did not is still installed, so a
    /// scene rebuilt for some other reason draws its last frame.
    ///
    /// Only the inline path. The compositor path — video, and a surface
    /// registered under a `data-viewport` name — is the host's to composite in
    /// an embedded context, like a `GameViewport` hole, and a
    /// `GpuTextureRegistrar` texture is not read back here: the host owns the
    /// device (see the game-engine guide).
    ///
    /// Only **this** context's surfaces — the ones in its own document. The
    /// registry is thread-global, and a pass over every surface would run
    /// another context's render callbacks and take its fresh frame, leaving
    /// that context's own `scene()` cached with the old one.
    ///
    /// A thread with no inline surface registered skips the pass, and with it
    /// the document walk that finds the surfaces: every step would be a no-op,
    /// and the walk is O(document) on a `scene()` that is otherwise a cache
    /// hit.
    fn prepare_render_surfaces(
        &mut self,
    ) -> std::collections::HashMap<usize, rinch_dom::paint::SurfacePixelData> {
        use crate::render_surface as rs;
        if !rs::any_inline_surface_registered() {
            self.surface_ids.clear();
            return Default::default();
        }
        self.surface_passes += 1;
        let s = self.scale_factor as f32;
        self.surface_ids.clear();
        self.surface_ids = self.app.update_render_surface_layouts(s, false);
        rs::note_embedded(&self.surface_ids);
        let _in_context = rinch_core::worker_loop::InContext::new();
        rs::invoke_render_callbacks_for(&self.surface_ids);
        let (pixels, fresh) = rs::collect_surface_pixels_for(&self.surface_ids);
        // Each new frame is its element's damage.
        self.app.mark_fresh_surfaces(&fresh, &[], &[]);
        pixels
    }

    /// How many [`scene`](RinchContext::scene) calls have run the
    /// `RenderSurface` pass, which walks the document to find this context's
    /// surfaces. It is skipped while the thread has no surface registered, so
    /// that a `scene()` on an unchanged document stays a cache hit. A
    /// structural test hook, not a stable API.
    #[doc(hidden)]
    pub fn surface_pass_count(&self) -> u64 {
        self.surface_passes
    }

    /// Advance the focused editor's caret blink and record when it next
    /// toggles. Returns whether the caret toggled (a redraw is owed).
    #[cfg(feature = "windowing")]
    pub(super) fn tick_caret_blink(&mut self) -> bool {
        let focused = self.app.blinking_editor_id();
        match crate::editor::caret_blink_tick(self.app.doc_key(), focused) {
            Some(blink) => {
                self.next_wake = Some(rinch_platform::Instant::now() + blink.next);
                blink.redraw
            }
            None => {
                self.next_wake = None;
                false
            }
        }
    }

    /// No rich-text editor without `windowing`, so nothing blinks.
    #[cfg(not(feature = "windowing"))]
    pub(super) fn tick_caret_blink(&mut self) -> bool {
        false
    }

    /// When this context next needs an [`update`](RinchContext::update) with
    /// no input, or `None` when nothing is scheduled.
    ///
    /// Today that is the focused editor's caret blink (issue #331), or a
    /// pointer resting over an element with a `title`, whose tooltip shows at
    /// that instant (issue #1646): an
    /// editor's caret toggles every 530 ms while it has the keyboard, and it
    /// is what the desktop runtime arms its only timed wake
    /// (`ControlFlow::WaitUntil`) with. A host that renders continuously can
    /// ignore this — every `update` ticks the blink. An event-driven host
    /// schedules a wake for this instant, or its caret toggles only when some
    /// other event happens to arrive. [`needs_update`](RinchContext::needs_update)
    /// answers `true` once it has passed.
    ///
    /// As of the last `update`: it moves when the caret moves (the blink
    /// restarts solid) and becomes `None` when the editor loses the keyboard or
    /// the host window reports `WindowFocus(false)`. A running transition, or
    /// an animation frame that moves something, is not a wake — `update`
    /// answers `RequestRedraw` for each of its frames instead. An animation
    /// whose next sample would be drawn unchanged is (#3318): `update` asks
    /// for no redraw for it, and this is when its next visible change, or the
    /// end of its delay, an iteration or its run, is due. Under
    /// `rinch::set_max_animation_rate` (#3329) a running transition or a
    /// moving animation is a wake too: the end of the cap's interval, or its
    /// end if that is sooner.
    pub fn next_wake(&self) -> Option<rinch_platform::Instant> {
        let soonest =
            |a: Option<rinch_platform::Instant>, b: Option<rinch_platform::Instant>| match (a, b) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
        let wake = soonest(self.next_wake, self.app.title_tooltip_deadline());
        soonest(wake, self.app.animation_deadline())
    }
}
