//! Compositing a frame: the layers and split surfaces with its UI texture,
//! and the result into the window's surface.

use wgpu::{Extent3d, Texture, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages};

use super::picture::{Lease, Picture};
use super::ui_frame::HeldTextures;
use super::{UiFrame, WindowPresenter};
use crate::composited_frame::FrameAlpha;
use crate::shell::compositor::LayerCompositor;
use crate::shell::desktop::{PresentStep, present_step, presented_frame};

fn wgpu_color(color: peniko::Color) -> wgpu::Color {
    let [r, g, b, a] = color.components.map(f64::from);
    wgpu::Color { r, g, b, a }
}

impl WindowPresenter {
    /// Composite `frame` into `target` (the swapchain texture, or a test's
    /// stand-in for it), submit it, and hand the presented texture to the
    /// app's `on_frame_composited` handlers (#2215). Everything
    /// [`Self::present`] does between acquiring the surface texture and
    /// presenting it. The composite is recorded into the frame's `encoder`
    /// after what it holds (a partial frame's copies), and its submission,
    /// the answer, ends the frame (#2688).
    pub(crate) fn compose_into(
        &mut self,
        mut encoder: wgpu::CommandEncoder,
        target: &Texture,
        frame: &UiFrame,
    ) -> wgpu::SubmissionIndex {
        // Taken as late as can be, and kept until the read is submitted.
        let held = self.hold(frame);
        self.compose_picture(&mut encoder, frame, &held);
        self.place(&mut encoder, frame, target);
        let mut copier = self.copier.take();
        let copy = copier.as_mut().and_then(|copier| {
            let (texture, alpha) = self.composited(frame);
            copier.copy(&self.device, &mut encoder, texture, alpha)
        });

        #[cfg(test)]
        crate::render_surface::read_probe::at(crate::render_surface::read_probe::Point::Held);
        let end = crate::gpu_submit::submit(&self.queue, Some(encoder.finish()));
        // Their drops may call the app's `on_free`.
        drop(held);
        if let (Some(copy), Some(copier)) = (copy, &copier) {
            copier.hand_over(copy);
        }
        self.copier = copier;
        // The app's handlers get the texture the window is presented from,
        // after the frame's commands and before the present (#2215). No copy
        // is made for them: the UI texture is the whole frame (a partial
        // frame updated it in place, #1718), and the composited one is what
        // the layered and split paths present.
        if self.hands_over_frames {
            let (texture, alpha) = self.composited(frame);
            crate::composited_frame::hand_over_frame(&self.device, &self.queue, texture, alpha);
        }
        if let Some(handlers) = &self.handlers {
            let (texture, alpha) = self.composited(frame);
            handlers.hand_over(&self.device, &self.queue, texture, alpha);
        }
        end
    }

    /// The newest texture of every surface placed in `frame`, the CPU frames
    /// that are new uploaded.
    fn hold(&mut self, frame: &UiFrame) -> HeldTextures {
        let mut held = frame.hold_textures();
        self.uploads.update(&self.device, &self.queue, frame);
        held.add_uploads(frame, &self.uploads);
        held
    }

    /// Composite `frame` without presenting it, for a screenshot.
    pub(super) fn compose_offscreen(&mut self, frame: &UiFrame) -> Picture {
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("rinch screenshot encoder"),
            });
        let held = self.hold(frame);
        self.compose_picture(&mut encoder, frame, &held);
        crate::gpu_submit::submit(&self.queue, Some(encoder.finish()));
        drop(held);
        let (texture, alpha) = self.composited(frame);
        Picture {
            texture: texture.clone(),
            alpha,
            _lease: match alpha {
                FrameAlpha::Straight => Lease::Ui(frame.slot.clone()),
                FrameAlpha::Premultiplied => Lease::None,
            },
        }
    }

    /// The texture `frame` was just composited into.
    fn composited<'a>(&'a self, frame: &'a UiFrame) -> (&'a Texture, FrameAlpha) {
        presented_frame(
            self.composited_texture.as_ref(),
            &frame.ui,
            frame.layered() || frame.split.is_some(),
        )
    }

    /// The texture that layers and split surfaces are composited into with
    /// the UI, `size` pixels: not the swapchain's, so that a screenshot can
    /// read the finished picture.
    fn picture_texture(&mut self, (width, height): (u32, u32)) -> Texture {
        self.composited_texture
            .take_if(|t| (t.width(), t.height()) != (width, height));
        self.composited_texture
            .get_or_insert_with(|| {
                self.device.create_texture(&TextureDescriptor {
                    label: Some("composited texture"),
                    size: Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: TextureDimension::D2,
                    format: self.config.format,
                    usage: TextureUsages::RENDER_ATTACHMENT
                        | TextureUsages::COPY_SRC
                        | TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
            })
            .clone()
    }

    /// Composite `frame`, at its own size, into the composited texture. A
    /// frame with nothing under its UI is its UI texture already.
    fn compose_picture(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        frame: &UiFrame,
        held: &HeldTextures,
    ) {
        let size = frame.size();
        if frame.layered() {
            let composited = self.picture_texture(size);
            let compositor = self
                .layer_compositor
                .get_or_insert_with(|| LayerCompositor::new(&self.device, self.config.format));
            let uploader = self
                .layer_uploader
                .get_or_insert_with(crate::shell::frame_upload::FrameUploader::new);
            let composited_view = composited.create_view(&wgpu::TextureViewDescriptor::default());

            // Phase 1a: Upload CPU pixel layer frames and blit into viewport regions.
            // First layer clears to base_color, subsequent layers load (preserve prior).
            let mut clear = Some(wgpu_color(frame.base_color));
            for (index, layer) in frame.layers.iter().enumerate() {
                if let Some(placed) = frame.pixel_layer_view(index, held) {
                    if let Some(view) = placed {
                        compositor.blit_layer_view(
                            &self.device,
                            &self.queue,
                            encoder,
                            view,
                            &composited_view,
                            layer.viewport,
                            size,
                            clear.take(),
                            layer.border_radius,
                            layer.clip_rect,
                        );
                    }
                    continue;
                }
                if layer.pixels.is_empty() {
                    // A surface's frame that is not placed: no texture holds it.
                    continue;
                }
                let layer_texture = uploader.upload(
                    index,
                    &self.device,
                    &self.queue,
                    &layer.pixels,
                    layer.width,
                    layer.height,
                );
                compositor.blit_layer(
                    &self.device,
                    &self.queue,
                    encoder,
                    layer_texture,
                    &composited_view,
                    layer.viewport,
                    size,
                    clear.take(),
                    layer.border_radius,
                    layer.clip_rect,
                );
            }

            // Phase 1b: Blit GPU texture layers directly (zero-copy, no upload).
            for (index, gpu_layer) in frame.gpu_layers.iter().enumerate() {
                let Some(view) = frame.layer_view(index, held) else {
                    continue;
                };
                compositor.blit_layer_view(
                    &self.device,
                    &self.queue,
                    encoder,
                    view,
                    &composited_view,
                    gpu_layer.viewport,
                    size,
                    clear.take(),
                    gpu_layer.border_radius,
                    gpu_layer.clip_rect,
                );
            }
            if let Some(color) = clear {
                // No layer had a texture.
                clear_to(encoder, &composited, color);
            }

            // Phase 2: Alpha-blend Vello UI on top of all layers.
            compositor.overlay_ui(&self.device, encoder, &frame.ui, &composited_view);
        } else if let Some(split) = &frame.split {
            // Split surfaces (#1865): below (the UI texture), each surface and
            // its above slices, composited into the composited texture, which
            // is presented as the layered path presents it.
            let composited = self.picture_texture(size);
            let compositor = self.split_compositor.get_or_insert_with(|| {
                crate::shell::split_compositor::SplitCompositor::new(
                    &self.device,
                    self.config.format,
                )
            });
            split.composite(
                compositor,
                &self.device,
                encoder,
                &frame
                    .ui
                    .create_view(&wgpu::TextureViewDescriptor::default()),
                &composited.create_view(&wgpu::TextureViewDescriptor::default()),
                size,
                &held.split(),
            );
        } else {
            // The composited texture is no longer presented from: let it go (a
            // window-sized texture), so nothing reads the last frame that had
            // layers as the window's (#1799).
            self.composited_texture = None;
        }
    }

    /// Bring the picture [`Self::compose_picture`] made of `frame` to
    /// `target`, converted for the surface's format and alpha mode (#1523):
    /// from the top left corner, pixel for pixel, with the window's base
    /// colour where a larger `target` goes on (#3894: the window grew since
    /// the interface painted).
    fn place(&mut self, encoder: &mut wgpu::CommandEncoder, frame: &UiFrame, target: &Texture) {
        // The composited texture holds premultiplied colour in the surface's
        // format. The UI texture is always Rgba8Unorm (Vello's
        // storage-texture requirement) and holds straight alpha; a raw copy
        // is only legal when the surface matches and wants straight (or
        // opaque) pixels. Otherwise one full-surface pass through the
        // compositor converts the channel order and the alpha.
        let (source, alpha) = self.composited(frame);
        let source = source.clone();
        let step = present_step(
            self.config.alpha_mode,
            alpha == FrameAlpha::Premultiplied,
            self.config.format == TextureFormat::Rgba8Unorm,
        );
        let base = wgpu_color(frame.base_color);
        match step {
            PresentStep::Copy => {
                let width = source.width().min(target.width());
                let height = source.height().min(target.height());
                if (width, height) != (target.width(), target.height()) {
                    clear_to(encoder, target, base);
                }
                encoder.copy_texture_to_texture(
                    source.as_image_copy(),
                    target.as_image_copy(),
                    Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                );
            }
            PresentStep::Pass(alpha) => {
                let format = self.config.format;
                self.layer_compositor
                    .get_or_insert_with(|| LayerCompositor::new(&self.device, format))
                    .present_at_top_left(
                        &self.device,
                        encoder,
                        &source,
                        &target.create_view(&wgpu::TextureViewDescriptor::default()),
                        alpha,
                        base,
                    );
            }
        }
    }
}

/// Fill `target` with `color`: a window's base, white or nothing at all,
/// which is the same in every alpha encoding.
fn clear_to(encoder: &mut wgpu::CommandEncoder, target: &Texture, color: wgpu::Color) {
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("rinch base colour"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &view,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(color),
                store: wgpu::StoreOp::Store,
            },
            depth_slice: None,
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
}
