//! The compositor's passes: layer blits, the UI overlay and the present.

use wgpu::{
    BindGroupDescriptor, BindGroupEntry, BindingResource, CommandEncoder, Device, Queue,
    RenderPipeline, Texture, TextureView, TextureViewDescriptor,
};

use super::shader::Uniforms;
use super::{LayerCompositor, PresentAlpha};

impl LayerCompositor {
    /// Blit a layer frame into its viewport region on the target texture.
    ///
    /// Uses `fs_layer` which discards pixels outside the viewport rect,
    /// so multiple layers can be composited by calling this repeatedly.
    ///
    /// `clear_color`: if Some, clear target first (use for first layer).
    #[allow(clippy::too_many_arguments)]
    pub fn blit_layer(
        &self,
        device: &Device,
        queue: &Queue,
        encoder: &mut CommandEncoder,
        layer_texture: &Texture,
        target: &TextureView,
        viewport: (f32, f32, f32, f32),
        surface_size: (u32, u32),
        clear_color: Option<wgpu::Color>,
        border_radius: [f32; 4],
        clip_rect: Option<(f32, f32, f32, f32)>,
    ) {
        let layer_view = layer_texture.create_view(&TextureViewDescriptor::default());

        // Convert viewport from logical pixels to UV coordinates
        let sw = surface_size.0 as f32;
        let sh = surface_size.1 as f32;
        let clip_uv = match clip_rect {
            Some((cx, cy, cw, ch)) => [cx / sw, cy / sh, cw / sw, ch / sh],
            None => [0.0, 0.0, 0.0, 0.0], // w=0 means inactive
        };
        let uniforms = Uniforms {
            layer_rect: [
                viewport.0 / sw,
                viewport.1 / sh,
                viewport.2 / sw,
                viewport.3 / sh,
            ],
            surface_size: [sw, sh],
            _pad: [0.0, 0.0],
            border_radius,
            clip_rect: clip_uv,
        };

        let pass_uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("layer blit uniforms"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&pass_uniform_buffer, 0, bytemuck::bytes_of(&uniforms));

        let bind_group = device.create_bind_group(&BindGroupDescriptor {
            label: Some("layer blit bind group"),
            layout: &self.bind_group_layout,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::TextureView(&layer_view),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::TextureView(&layer_view), // unused by fs_layer
                },
                BindGroupEntry {
                    binding: 2,
                    resource: BindingResource::Sampler(&self.sampler),
                },
                BindGroupEntry {
                    binding: 3,
                    resource: pass_uniform_buffer.as_entire_binding(),
                },
            ],
        });

        let load_op = if let Some(color) = clear_color {
            wgpu::LoadOp::Clear(color)
        } else {
            wgpu::LoadOp::Load
        };

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("layer blit pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: load_op,
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });

        pass.set_pipeline(&self.layer_pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Blit a GPU texture view directly into its viewport region on the target texture.
    ///
    /// Same as `blit_layer` but takes a `TextureView` directly instead of a
    /// `Texture` reference — used for zero-copy compositing when the source
    /// already lives on the GPU (e.g., a game engine's offscreen render target).
    #[allow(clippy::too_many_arguments)]
    pub fn blit_layer_view(
        &self,
        device: &Device,
        queue: &Queue,
        encoder: &mut CommandEncoder,
        layer_view: &TextureView,
        target: &TextureView,
        viewport: (f32, f32, f32, f32),
        surface_size: (u32, u32),
        clear_color: Option<wgpu::Color>,
        border_radius: [f32; 4],
        clip_rect: Option<(f32, f32, f32, f32)>,
    ) {
        let sw = surface_size.0 as f32;
        let sh = surface_size.1 as f32;
        let clip_uv = match clip_rect {
            Some((cx, cy, cw, ch)) => [cx / sw, cy / sh, cw / sw, ch / sh],
            None => [0.0, 0.0, 0.0, 0.0],
        };
        let uniforms = Uniforms {
            layer_rect: [
                viewport.0 / sw,
                viewport.1 / sh,
                viewport.2 / sw,
                viewport.3 / sh,
            ],
            surface_size: [sw, sh],
            _pad: [0.0, 0.0],
            border_radius,
            clip_rect: clip_uv,
        };

        let pass_uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("layer blit uniforms (gpu)"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&pass_uniform_buffer, 0, bytemuck::bytes_of(&uniforms));

        let bind_group = device.create_bind_group(&BindGroupDescriptor {
            label: Some("layer blit bind group (gpu)"),
            layout: &self.bind_group_layout,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::TextureView(layer_view),
                },
                BindGroupEntry {
                    binding: 1,
                    // Placeholder: binding 1 is the UI texture slot (used by the
                    // overlay pipeline, not the layer blit pipeline). Must be
                    // provided to satisfy the shared bind group layout.
                    resource: BindingResource::TextureView(layer_view),
                },
                BindGroupEntry {
                    binding: 2,
                    resource: BindingResource::Sampler(&self.sampler),
                },
                BindGroupEntry {
                    binding: 3,
                    resource: pass_uniform_buffer.as_entire_binding(),
                },
            ],
        });

        let load_op = if let Some(color) = clear_color {
            wgpu::LoadOp::Clear(color)
        } else {
            wgpu::LoadOp::Load
        };

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("layer blit pass (gpu)"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: load_op,
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });

        pass.set_pipeline(&self.layer_pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Alpha-blend the Vello UI texture on top of the composited layers.
    ///
    /// Vello's straight alpha is premultiplied in the shader and blended
    /// premultiplied, so the target ends up holding premultiplied pixels.
    /// Call this once after all `blit_layer()` passes are done.
    pub fn overlay_ui(
        &self,
        device: &Device,
        encoder: &mut CommandEncoder,
        ui_texture: &Texture,
        target: &TextureView,
    ) {
        self.full_surface_pass(
            device,
            encoder,
            ui_texture,
            target,
            &self.ui_pipeline,
            wgpu::LoadOp::Load, // preserve layers underneath
        );
    }

    /// [`Self::present_at_top_left`] into a `target` of `source`'s size.
    #[cfg(test)]
    pub fn present(
        &self,
        device: &Device,
        encoder: &mut CommandEncoder,
        source: &Texture,
        target: &TextureView,
        alpha: PresentAlpha,
    ) {
        let clear = wgpu::Color::TRANSPARENT;
        self.present_at_top_left(device, encoder, source, target, alpha, clear);
    }

    /// Copy `source` to `target` (the window surface), converting its alpha
    /// encoding as `alpha` says. `target` may be of another size (#3894):
    /// `source` is drawn pixel for pixel from the top left corner, and what
    /// it does not reach is `uncovered`. Every pixel is written, so nothing an
    /// earlier frame left in the target survives.
    pub fn present_at_top_left(
        &self,
        device: &Device,
        encoder: &mut CommandEncoder,
        source: &Texture,
        target: &TextureView,
        alpha: PresentAlpha,
        uncovered: wgpu::Color,
    ) {
        let pipeline = &self.present_pipelines[match alpha {
            PresentAlpha::Straight => 0,
            PresentAlpha::Premultiply => 1,
            PresentAlpha::Unpremultiply => 2,
        }];
        self.full_surface_pass(
            device,
            encoder,
            source,
            target,
            pipeline,
            wgpu::LoadOp::Clear(uncovered),
        );
    }

    /// A fullscreen draw of `pipeline` sampling `ui_texture` into `target`.
    fn full_surface_pass(
        &self,
        device: &Device,
        encoder: &mut CommandEncoder,
        ui_texture: &Texture,
        target: &TextureView,
        pipeline: &RenderPipeline,
        load: wgpu::LoadOp<wgpu::Color>,
    ) {
        let ui_view = ui_texture.create_view(&TextureViewDescriptor::default());

        let dummy_uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("UI overlay dummy uniforms"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&BindGroupDescriptor {
            label: Some("UI overlay bind group"),
            layout: &self.bind_group_layout,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::TextureView(&ui_view), // unused by fs_ui
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::TextureView(&ui_view),
                },
                BindGroupEntry {
                    binding: 2,
                    resource: BindingResource::Sampler(&self.sampler),
                },
                BindGroupEntry {
                    binding: 3,
                    resource: dummy_uniforms.as_entire_binding(),
                },
            ],
        });

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("UI overlay pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                ops: wgpu::Operations {
                    load,
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });

        pass.set_pipeline(pipeline);
        // Pixel for pixel, whatever the target's size.
        let (w, h) = (ui_texture.width() as f32, ui_texture.height() as f32);
        pass.set_viewport(0.0, 0.0, w, h, 0.0, 1.0);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}
