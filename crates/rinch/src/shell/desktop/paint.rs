//! Painting a scene into the UI texture.

use peniko::Color;
use rinch_platform::{PlatformRenderer, RenderError};
use vello::{RenderParams, Scene};
use wgpu::{
    CommandEncoderDescriptor, Device, Extent3d, Texture, TextureDescriptor, TextureDimension,
    TextureFormat, TextureUsages,
};

use super::{PartialFrame, WgpuRenderer, render_partial_into, ui_base_color};
use crate::shell::presenter::{FrameWork, Outcome, Painted, UiFrame};

impl WgpuRenderer {
    pub(super) fn create_render_texture(
        device: &Device,
        format: TextureFormat,
        width: u32,
        height: u32,
    ) -> Texture {
        device.create_texture(&TextureDescriptor {
            label: Some("rinch-dom render texture"),
            size: Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format,
            // COPY_DST: a partial frame's rects are copied in (#1718).
            usage: TextureUsages::STORAGE_BINDING
                | TextureUsages::TEXTURE_BINDING
                | TextureUsages::COPY_SRC
                | TextureUsages::COPY_DST,
            view_formats: &[],
        })
    }

    /// Paint the given scene to the window surface.
    pub fn paint(&mut self, scene: &Scene, transparent: bool) -> Result<(), String> {
        let base_color = if transparent {
            Color::TRANSPARENT
        } else {
            Color::WHITE
        };
        let (width, height) = self.size();
        self.render_scene(scene, width, height, base_color)
            .map_err(|e| format!("{e}"))
    }

    /// The UI texture's size: the window's surface's, in device pixels.
    pub(super) fn size(&self) -> (u32, u32) {
        (self.render_texture.width(), self.render_texture.height())
    }

    /// The colour Vello renders the UI over this frame: transparent under
    /// composite layers (they show through), else the window's base.
    fn vello_base_color(&self, base_color: Color) -> Color {
        ui_base_color(
            base_color,
            !self.composite_layers.is_empty(),
            !self.gpu_layers.is_empty(),
        )
    }

    fn window_base_color(transparent: bool) -> Color {
        if transparent {
            Color::TRANSPARENT
        } else {
            Color::WHITE
        }
    }

    /// Why the UI texture cannot take a partial frame this frame (#1718):
    /// it holds no frame, or one rendered over another base colour (layers
    /// came or went). `None` when it holds the last frame painted.
    pub fn ui_invalid_reason(
        &self,
        transparent: bool,
    ) -> Option<rinch_dom::perf::FullRepaintReason> {
        self.ui_state
            .invalid_reason(self.vello_base_color(Self::window_base_color(transparent)))
    }

    /// What has become of the frames Vello was given (#2071), without waiting
    /// for the GPU. A frame that overflowed Vello's buffers reached the UI
    /// texture or a slice undrawn, so [`Self::ui_invalid_reason`] then asks for
    /// a full frame, which paints every split slice again as well. It takes a
    /// redraw to get one: the caller requests that on
    /// [`Lost`](vello::FrameCheck::Lost), and on
    /// [`Pending`](vello::FrameCheck::Pending) looks again later. On a lost
    /// device nothing is pending. A frame not presented because the surface
    /// could not be configured (#3891) is [`Lost`](vello::FrameCheck::Lost)
    /// too, once for each time.
    pub fn check_frames(&mut self) -> vello::FrameCheck {
        let check = self.life.check_frames(&mut self.renderer, &self.device);
        self.ui_state.note_check(check);
        if self.presenter.take_configure_failed() {
            // The UI texture is good; only its present is owed.
            return vello::FrameCheck::Lost;
        }
        check
    }

    /// Render and present a frame [`crate::app::RinchApp::build_gpu_frame`]
    /// built (#1718). A full frame renders the whole UI texture; a partial
    /// one renders its scene into a target the size of its damage and copies
    /// each damage rect into the UI texture; an unchanged one renders
    /// nothing. Each then presents the UI texture (over the layers). The
    /// partial target is dropped after `PARTIAL_TARGET_IDLE_FRAMES` frames
    /// that did not use it (#3334).
    ///
    /// On a device known to be lost (#1788), before the frame or partway
    /// through it, the rest is not drawn, and that is no error: what replaces
    /// the device drops this renderer and draws the window again.
    pub fn paint_frame(
        &mut self,
        frame: crate::app::GpuFrame<'_>,
        transparent: bool,
    ) -> Result<(), String> {
        use crate::app::GpuFrame;
        let base_color = Self::window_base_color(transparent);
        let (w, h) = self.size();
        self.presented = false;
        self.held = false;
        let Some(mut encoder) = self.begin_frame() else {
            self.paint_timer.cancel();
            return Ok(());
        };
        let partial = matches!(frame, GpuFrame::Partial { .. });
        if self.partial_target_idle.note_frame(partial) {
            self.partial_target = None;
        }
        let painted = match &frame {
            GpuFrame::Full(_) => Painted::All,
            GpuFrame::Partial { rects, .. } => Painted::Rects(rects.to_vec()),
            GpuFrame::Unchanged => Painted::Rects(Vec::new()),
        };
        let draws = !matches!(frame, GpuFrame::Unchanged);
        if draws {
            self.paint_timer.open(&self.life, &self.device, &self.queue);
        }
        let drawn = match frame {
            GpuFrame::Full(scene) => self.render_ui(scene, w, h, base_color).map(|()| true),
            GpuFrame::Partial { scene, size, rects } => self
                .render_ui_partial(scene, size, &rects, base_color, &mut encoder)
                .map(|()| true),
            GpuFrame::Unchanged => Ok(false),
        };
        if drawn.is_err() {
            self.paint_timer.cancel();
        }
        if draws {
            self.paint_timer
                .close(&self.life, &self.device, &self.queue);
        }
        self.paint_timer
            .finish(&self.life, &self.device, &self.queue);
        drawn
            .and_then(|rendered| {
                // Lost while Vello drew.
                if self.life.is_lost() {
                    return Ok(());
                }
                self.present(base_color, encoder, rendered, painted)
            })
            .or_else(|e| self.unless_lost(e))
            .map_err(|e| format!("{e}"))
    }

    /// What compositing the UI texture as it is now reads (#3894).
    pub(crate) fn ui_frame(&self, base_color: Color) -> UiFrame {
        UiFrame {
            ui: self.render_texture.clone(),
            base_color,
            layers: self.composite_layers.clone(),
            gpu_layers: self.gpu_layers.clone(),
            split: (!self.split.is_empty())
                .then(|| self.split.snapshot(self.surface_images.textures())),
            serial: 0,
            generation: 0,
            slot: None,
            surfaces: Vec::new(),
            in_scene: Vec::new(),
        }
    }

    /// Present the UI texture (over the composite layers, if any) to the
    /// window, with the frame's `encoder` from [`Self::begin_frame`]. Vello
    /// has already rendered into it: a frame that is not presented is still
    /// there for the next present. `rendered`: this frame submitted GPU work
    /// (and may have recorded copies into `encoder`), which ends the frame
    /// whether or not it is presented. `painted`: what it changed there.
    pub(super) fn present(
        &mut self,
        base_color: Color,
        encoder: wgpu::CommandEncoder,
        rendered: bool,
        painted: Painted,
    ) -> Result<(), RenderError> {
        if self.thread.is_some() {
            self.hand_to_thread(base_color, encoder, &painted);
            return Ok(());
        }
        let frame = self.ui_frame(base_color);
        let done = self
            .presenter
            .present(&frame, FrameWork { encoder, rendered });
        if let Some(end) = done.end {
            self.in_flight.end(end);
        }
        self.presented = done.outcome == Outcome::Presented;
        self.held = done.outcome == Outcome::Held;
        // The reads of the app's textures are submitted, so they may come
        // free; or there is no surface to composite them for. A present that
        // was held, or skipped this time, reads them when it goes out (#3894).
        if self.presented || (!self.held && !self.presenter.can_present()) {
            self.texture_holds.clear();
        }
        done.result
    }

    /// Composite the frame into `target`, a stand-in for the swapchain's
    /// texture (tests).
    #[cfg(test)]
    pub(crate) fn compose(
        &mut self,
        target: &Texture,
        base_color: Color,
    ) -> Result<(), RenderError> {
        let encoder = self
            .device
            .create_command_encoder(&CommandEncoderDescriptor {
                label: Some("rinch-dom copy encoder"),
            });
        let frame = self.ui_frame(base_color);
        let end = self.presenter.compose_into(encoder, target, &frame);
        self.in_flight.end(end);
        self.texture_holds.clear();
        Ok(())
    }

    /// `error`, unless the device is lost: then it is the loss's doing, and
    /// the frame is only not drawn.
    pub(super) fn unless_lost<E>(&self, error: E) -> Result<(), E> {
        if self.life.is_lost() {
            Ok(())
        } else {
            Err(error)
        }
    }

    /// Start a frame's GPU work (#2688): wait while the frames in flight are
    /// at [`crate::gpu_frames_in_flight()`], poll so the finished frames'
    /// command encoders are back in wgpu's free list, and take the encoder
    /// the frame ends with (a partial frame's copies and the composite, one
    /// submission). `None` on a lost device: there is no frame.
    ///
    /// The encoder is taken before Vello takes its own, so that each frame
    /// takes its encoders from wgpu's free list (a stack) in the order the
    /// last frame put them back: Vello's long command stream goes to the
    /// encoder that held the last one, not to a different encoder each
    /// frame, every one of which the driver would then keep at that size.
    pub(super) fn begin_frame(&mut self) -> Option<wgpu::CommandEncoder> {
        let limit = self.in_flight.limit();
        self.in_flight.begin(&self.device, &self.life, limit);
        // Asked after the poll, which reports a destroyed device.
        (!self.life.is_lost()).then(|| {
            self.device
                .create_command_encoder(&CommandEncoderDescriptor {
                    label: Some("rinch-dom frame encoder"),
                })
        })
    }

    /// Render `scene` into the whole UI texture.
    pub(super) fn render_ui(
        &mut self,
        scene: &Scene,
        width: u32,
        height: u32,
        base_color: Color,
    ) -> Result<(), RenderError> {
        let base = self.vello_base_color(base_color);
        let view = self
            .render_texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        self.ui_state.begin_render();
        self.life
            .render(
                &mut self.renderer,
                &self.device,
                &self.queue,
                scene,
                &view,
                &RenderParams {
                    base_color: base,
                    width,
                    height,
                    antialiasing_method: crate::gpu_antialiasing::scene_aa(),
                },
            )
            .map_err(RenderError::Internal)?;
        self.ui_state.rendered(base);
        Ok(())
    }

    /// Render a partial frame into the UI texture: see [`render_partial_into`].
    fn render_ui_partial(
        &mut self,
        scene: &Scene,
        size: (u32, u32),
        rects: &[(u32, u32, u32, u32)],
        base_color: Color,
        encoder: &mut wgpu::CommandEncoder,
    ) -> Result<(), RenderError> {
        let base = self.vello_base_color(base_color);
        debug_assert_eq!(
            self.ui_state.invalid_reason(base),
            None,
            "a partial frame over an invalid UI texture"
        );
        self.ui_state.begin_render();
        render_partial_into(
            &self.life,
            &self.device,
            &self.queue,
            &mut self.renderer,
            &self.render_texture,
            &mut self.partial_target,
            PartialFrame {
                scene,
                size,
                rects,
                base,
            },
            encoder,
        )?;
        self.ui_state.rendered(base);
        Ok(())
    }
}
