//! Presenting the UI texture, and compositing the layers under it.

use peniko::Color;
use rinch_platform::RenderError;
#[cfg(test)]
use wgpu::CommandEncoderDescriptor;
use wgpu::{Extent3d, Texture, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages};

use super::{PresentStep, WgpuRenderer, present_step, presented_frame};

impl WgpuRenderer {
    /// Present the UI texture (over the composite layers, if any) to the
    /// window surface, with the frame's `encoder` from
    /// [`Self::begin_frame`]. Vello has already rendered into it: a surface
    /// that cannot be acquired this frame skips the present, and the UI
    /// texture still holds the frame for the next one. `rendered`: this frame
    /// submitted GPU work (and may have recorded copies into `encoder`),
    /// which ends the frame whether or not it is presented.
    pub(super) fn present(
        &mut self,
        base_color: Color,
        encoder: wgpu::CommandEncoder,
        rendered: bool,
    ) -> Result<(), RenderError> {
        // Not presented: the frame ends with what is in `encoder`.
        let unpresented = |r: &mut Self, encoder: wgpu::CommandEncoder| {
            if rendered {
                let end = crate::gpu_submit::submit(&r.queue, Some(encoder.finish()));
                r.in_flight.end(end);
            }
            Ok(())
        };
        use wgpu::CurrentSurfaceTexture as Current;
        let has_surface = self.surface.is_some();
        #[cfg(test)]
        let has_surface = has_surface || self.stand_in.is_some();
        if !has_surface {
            // Nothing will composite this frame's textures.
            self.texture_holds.clear();
            return unpresented(self, encoder);
        }
        // A Wayland surface whose last frame's callback is outstanding is
        // not presented to: the driver would wait for it on this thread,
        // forever for a surface the compositor does not show (#2669). The
        // frame stays in the UI texture for the redraw this requests.
        let step = self.pacing.gate.step(self.surface_config.present_mode);
        if step == crate::shell::frame_pacing::PresentStep::Hold {
            self.held = true;
            self.pacing.held();
            return unpresented(self, encoder);
        }
        #[cfg(test)]
        if self.surface.is_none() {
            return self.present_to_stand_in(base_color, step, encoder);
        }
        // A new present mode (#2095), configured while this window holds no
        // frame of the surface's; or a configure that did not go through.
        if self.reconfigure && !self.configure_surface() {
            return unpresented(self, encoder);
        }
        let acquire = |r: &Self| {
            let surface = r.surface.as_ref().expect("checked above");
            surface.get_current_texture()
        };
        let surface_texture = match acquire(self) {
            Current::Success(t) | Current::Suboptimal(t) => t,
            // Swapchain went stale (resize/DPI/occlusion/GPU reset) — recreate it and retry once.
            Current::Outdated | Current::Lost => {
                if !self.configure_surface() {
                    return unpresented(self, encoder);
                }
                match acquire(self) {
                    Current::Success(t) | Current::Suboptimal(t) => t,
                    _ => return unpresented(self, encoder), // try again on the next redraw
                }
            }
            // Transient — skip this frame.
            Current::Timeout | Current::Occluded => return unpresented(self, encoder),
            Current::Validation => {
                // A destroyed device reports its loss only at a poll (#1788);
                // a frame that cannot be acquired never reaches the one below.
                let _ = self.life.poll(&self.device, wgpu::PollType::Poll);
                unpresented(self, encoder)?;
                return Err(RenderError::Internal(
                    "get_current_texture: validation error".to_string(),
                ));
            }
        };

        self.compose_into(encoder, &surface_texture.texture, base_color)?;
        // The frame callback goes in the commit this present makes.
        self.pacing.before_present(step);
        self.queue.present(surface_texture);
        self.presented = true;
        // Not when this very frame lost the device.
        match self.life.poll(&self.device, wgpu::PollType::Poll) {
            Some(Err(e)) => Err(RenderError::Internal(format!("GPU poll failed: {e:?}"))),
            Some(Ok(_)) | None => Ok(()),
        }
    }

    /// Configure the window's surface at `surface_config`. `false` when
    /// threads that submit without a guard kept it from being configured
    /// (#3891): no frame may be acquired, the next present tries again, and
    /// [`Self::check_frames`] has the event loop ask for one.
    pub(super) fn configure_surface(&mut self) -> bool {
        let configured = self.surface.as_ref().is_none_or(|surface| {
            crate::gpu_submit::configure(
                &self.life,
                surface,
                &self.device,
                &self.queue,
                &self.surface_config,
            )
        });
        self.reconfigure = !configured;
        self.configure_failed |= !configured;
        configured
    }

    /// The rest of [`Self::present`] for a stand-in swapchain (tests,
    /// #2669), once the pacing let `step` go out: a texture of the surface's
    /// configured size, composed and kept in [`Self::stand_in`].
    #[cfg(test)]
    fn present_to_stand_in(
        &mut self,
        base_color: Color,
        step: crate::shell::frame_pacing::PresentStep,
        encoder: wgpu::CommandEncoder,
    ) -> Result<(), RenderError> {
        let target = self.device.create_texture(&TextureDescriptor {
            label: Some("swapchain stand-in"),
            size: Extent3d {
                width: self.surface_config.width,
                height: self.surface_config.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: self.surface_config.format,
            usage: TextureUsages::RENDER_ATTACHMENT
                | TextureUsages::COPY_DST
                | TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        self.compose_into(encoder, &target, base_color)?;
        self.pacing.before_present(step);
        self.stand_in.get_or_insert_with(Vec::new).push(target);
        Ok(())
    }

    /// [`Self::compose_into`] with an encoder of its own (tests).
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
        self.compose_into(encoder, target, base_color)
    }

    /// Composite the frame into `target` (the swapchain texture, or a test's
    /// stand-in for it), submit it, and hand the presented texture to the
    /// app's `on_frame_composited` handlers (#2215). Everything
    /// [`Self::present`] does between acquiring the surface texture and
    /// presenting it. The composite is recorded into the frame's `encoder`
    /// after what it holds (a partial frame's copies), and its submission
    /// ends the frame (#2688).
    fn compose_into(
        &mut self,
        mut encoder: wgpu::CommandEncoder,
        target: &Texture,
        base_color: Color,
    ) -> Result<(), RenderError> {
        let has_any_layers = !self.composite_layers.is_empty() || !self.gpu_layers.is_empty();
        let split = !self.split.is_empty();

        if has_any_layers {
            // Composite layers + UI using the compositor pipeline.
            // We render to a composited_texture (not directly to swapchain)
            // so that screenshot capture can read the final composited result.
            let compositor = self.layer_compositor.get_or_insert_with(|| {
                crate::shell::compositor::LayerCompositor::new(
                    &self.device,
                    self.surface_config.format,
                )
            });
            let uploader = self
                .layer_uploader
                .get_or_insert_with(crate::shell::frame_upload::FrameUploader::new);

            // Create/reuse composited texture (RENDER_ATTACHMENT + COPY_SRC)
            let sw = self.surface_config.width;
            let sh = self.surface_config.height;
            let composited = self.composited_texture.get_or_insert_with(|| {
                self.device.create_texture(&TextureDescriptor {
                    label: Some("composited texture"),
                    size: Extent3d {
                        width: sw,
                        height: sh,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: TextureDimension::D2,
                    format: self.surface_config.format,
                    usage: TextureUsages::RENDER_ATTACHMENT
                        | TextureUsages::COPY_SRC
                        | TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
            });
            let composited_view = composited.create_view(&wgpu::TextureViewDescriptor::default());

            // Phase 1a: Upload CPU pixel layer frames and blit into viewport regions.
            // First layer clears to base_color, subsequent layers load (preserve prior).
            let wgpu_base_color = wgpu::Color {
                r: base_color.components[0] as f64,
                g: base_color.components[1] as f64,
                b: base_color.components[2] as f64,
                a: base_color.components[3] as f64,
            };
            let mut layer_idx = 0usize;
            for layer in self.composite_layers.iter() {
                let layer_texture = uploader.upload(
                    layer_idx,
                    &self.device,
                    &self.queue,
                    &layer.pixels,
                    layer.width,
                    layer.height,
                );

                compositor.blit_layer(
                    &self.device,
                    &self.queue,
                    &mut encoder,
                    layer_texture,
                    &composited_view,
                    layer.viewport,
                    (self.surface_config.width, self.surface_config.height),
                    if layer_idx == 0 {
                        Some(wgpu_base_color)
                    } else {
                        None
                    },
                    layer.border_radius,
                    layer.clip_rect,
                );
                layer_idx += 1;
            }

            // Phase 1b: Blit GPU texture layers directly (zero-copy, no upload).
            for gpu_layer in &self.gpu_layers {
                compositor.blit_layer_view(
                    &self.device,
                    &self.queue,
                    &mut encoder,
                    &gpu_layer.view,
                    &composited_view,
                    gpu_layer.viewport,
                    (self.surface_config.width, self.surface_config.height),
                    if layer_idx == 0 {
                        Some(wgpu_base_color)
                    } else {
                        None
                    },
                    gpu_layer.border_radius,
                    gpu_layer.clip_rect,
                );
                layer_idx += 1;
            }

            // Phase 2: Alpha-blend Vello UI on top of all layers.
            compositor.overlay_ui(
                &self.device,
                &mut encoder,
                &self.render_texture,
                &composited_view,
            );

            // Copy the composited result (premultiplied) to the swapchain,
            // converted for the surface's alpha mode (#1523).
            match present_step(self.surface_config.alpha_mode, true, true) {
                PresentStep::Copy => encoder.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: composited,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyTextureInfo {
                        texture: target,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    Extent3d {
                        width: self.surface_config.width,
                        height: self.surface_config.height,
                        depth_or_array_layers: 1,
                    },
                ),
                PresentStep::Pass(alpha) => {
                    let surface_view = target.create_view(&wgpu::TextureViewDescriptor::default());
                    compositor.present(
                        &self.device,
                        &mut encoder,
                        composited,
                        &surface_view,
                        alpha,
                    );
                }
            }
        } else if split {
            // Split surfaces (#1865): below (the UI texture), each surface and
            // its above slices, composited into the composited texture, which
            // is presented as the layered path presents it.
            let sw = self.surface_config.width;
            let sh = self.surface_config.height;
            let format = self.surface_config.format;
            let composited = self.composited_texture.get_or_insert_with(|| {
                self.device.create_texture(&TextureDescriptor {
                    label: Some("composited texture"),
                    size: Extent3d {
                        width: sw,
                        height: sh,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: TextureDimension::D2,
                    format,
                    usage: TextureUsages::RENDER_ATTACHMENT
                        | TextureUsages::COPY_SRC
                        | TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
            });
            let compositor = self.split_compositor.get_or_insert_with(|| {
                crate::shell::split_compositor::SplitCompositor::new(&self.device, format)
            });
            let below = self
                .render_texture
                .create_view(&wgpu::TextureViewDescriptor::default());
            self.split.composite(
                compositor,
                &self.device,
                &mut encoder,
                &below,
                &composited.create_view(&wgpu::TextureViewDescriptor::default()),
                (sw, sh),
                &self.surface_images.textures(),
            );
            match present_step(self.surface_config.alpha_mode, true, true) {
                PresentStep::Copy => encoder.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: composited,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyTextureInfo {
                        texture: target,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    Extent3d {
                        width: sw,
                        height: sh,
                        depth_or_array_layers: 1,
                    },
                ),
                PresentStep::Pass(alpha) => {
                    let present = self.layer_compositor.get_or_insert_with(|| {
                        crate::shell::compositor::LayerCompositor::new(&self.device, format)
                    });
                    let surface_view = target.create_view(&wgpu::TextureViewDescriptor::default());
                    present.present(&self.device, &mut encoder, composited, &surface_view, alpha);
                }
            }
        } else {
            // Standard path (no layers). The composited texture is no longer
            // presented from: let it go (a window-sized texture), so nothing reads
            // the last frame that had layers as the window's (#1799).
            self.composited_texture = None;

            // The render texture is always Rgba8Unorm
            // (Vello's storage-texture requirement) and holds straight alpha; a
            // raw copy is only legal when the surface matches and wants straight
            // (or opaque) pixels. Otherwise one full-surface pass through the
            // compositor converts the channel order and, for a premultiplied
            // surface, the alpha (#1523).
            let rgba_surface = self.surface_config.format == TextureFormat::Rgba8Unorm;
            match present_step(self.surface_config.alpha_mode, false, rgba_surface) {
                PresentStep::Copy => encoder.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &self.render_texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyTextureInfo {
                        texture: target,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    Extent3d {
                        width: self.surface_config.width,
                        height: self.surface_config.height,
                        depth_or_array_layers: 1,
                    },
                ),
                PresentStep::Pass(alpha) => {
                    let compositor = self.layer_compositor.get_or_insert_with(|| {
                        crate::shell::compositor::LayerCompositor::new(
                            &self.device,
                            self.surface_config.format,
                        )
                    });
                    let surface_view = target.create_view(&wgpu::TextureViewDescriptor::default());
                    compositor.present(
                        &self.device,
                        &mut encoder,
                        &self.render_texture,
                        &surface_view,
                        alpha,
                    );
                }
            }
        }

        #[cfg(test)]
        crate::render_surface::read_probe::at(crate::render_surface::read_probe::Point::Held);
        let end = crate::gpu_submit::submit(&self.queue, Some(encoder.finish()));
        self.in_flight.end(end);
        // The reads of the app's textures are submitted: they may come free.
        self.texture_holds.clear();
        // The app's handlers get the texture the window is presented from,
        // after the frame's commands and before the present (#2215). No copy
        // is made for them: the UI texture is the whole frame (a partial
        // frame updated it in place, #1718), and the composited one is what
        // the layered and split paths present.
        if self.hands_over_frames {
            let (texture, alpha) = presented_frame(
                self.composited_texture.as_ref(),
                &self.render_texture,
                has_any_layers || split,
            );
            crate::composited_frame::hand_over_frame(&self.device, &self.queue, texture, alpha);
        }
        Ok(())
    }
}
