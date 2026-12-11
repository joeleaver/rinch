//! Painting a scene into the UI texture.

use peniko::Color;
use rinch_platform::{PlatformRenderer, RenderError};
use vello::{RenderParams, Scene};
use wgpu::{
    CommandEncoderDescriptor, Device, Extent3d, Texture, TextureDescriptor, TextureDimension,
    TextureFormat, TextureUsages,
};

use super::{PartialFrame, WgpuRenderer, render_partial_into, ui_base_color};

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
        self.render_scene(
            scene,
            self.surface_config.width,
            self.surface_config.height,
            base_color,
        )
        .map_err(|e| format!("{e}"))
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
    /// [`Pending`](vello::FrameCheck::Pending) looks again later.
    pub fn check_frames(&mut self) -> vello::FrameCheck {
        let check = self.renderer.check_frames(&self.device);
        self.ui_state.note_check(check);
        check
    }

    /// Render and present a frame [`crate::app::RinchApp::build_gpu_frame`]
    /// built (#1718). A full frame renders the whole UI texture; a partial
    /// one renders its scene into a target the size of its damage and copies
    /// each damage rect into the UI texture; an unchanged one renders
    /// nothing. Each then presents the UI texture (over the layers). The
    /// partial target is dropped after
    /// [`PARTIAL_TARGET_IDLE_FRAMES`](super::partial_frame::PARTIAL_TARGET_IDLE_FRAMES)
    /// frames that did not use it.
    pub fn paint_frame(
        &mut self,
        frame: crate::app::GpuFrame<'_>,
        transparent: bool,
    ) -> Result<(), String> {
        use crate::app::GpuFrame;
        let base_color = Self::window_base_color(transparent);
        let (w, h) = (self.surface_config.width, self.surface_config.height);
        let mut encoder = self.begin_frame();
        self.presented = false;
        self.held = false;
        let partial = matches!(frame, GpuFrame::Partial { .. });
        if self.partial_target_idle.note_frame(partial) {
            self.partial_target = None;
        }
        match frame {
            GpuFrame::Full(scene) => self.render_ui(scene, w, h, base_color).map(|()| true),
            GpuFrame::Partial { scene, size, rects } => self
                .render_ui_partial(scene, size, &rects, base_color, &mut encoder)
                .map(|()| true),
            GpuFrame::Unchanged => Ok(false),
        }
        .and_then(|rendered| {
            // The device was lost while Vello drew (#1788): the rest of the
            // frame is not drawn on it. The event loop replaces it next,
            // with the renderer and its frames in flight.
            if crate::shell::gpu_device::GPU.current_is_lost() {
                return Ok(());
            }
            self.present(base_color, encoder, rendered)
        })
        .map_err(|e| format!("{e}"))
    }

    /// Start a frame's GPU work (#2688): wait while the frames in flight are
    /// at [`crate::gpu_frames_in_flight()`], poll so the finished frames'
    /// command encoders are back in wgpu's free list, and take the encoder
    /// the frame ends with (a partial frame's copies and the composite, one
    /// submission).
    ///
    /// The encoder is taken before Vello takes its own, so that each frame
    /// takes its encoders from wgpu's free list (a stack) in the order the
    /// last frame put them back: Vello's long command stream goes to the
    /// encoder that held the last one, not to a different encoder each
    /// frame, every one of which the driver would then keep at that size.
    pub(super) fn begin_frame(&mut self) -> wgpu::CommandEncoder {
        let limit = self.in_flight.limit();
        self.in_flight.begin(&self.device, limit);
        self.device
            .create_command_encoder(&CommandEncoderDescriptor {
                label: Some("rinch-dom frame encoder"),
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
        self.renderer
            .render_to_texture(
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
            .map_err(|e| RenderError::Internal(format!("render_to_texture failed: {:?}", e)))?;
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
