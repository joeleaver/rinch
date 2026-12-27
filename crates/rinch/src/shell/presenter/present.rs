//! Presenting a frame to the window's surface.

use rinch_platform::RenderError;
#[cfg(test)]
use wgpu::{Extent3d, TextureDescriptor, TextureDimension, TextureUsages};

use super::{UiFrame, WindowPresenter};

/// GPU work the renderer has recorded for a frame and not submitted: the
/// composite goes in the same submission (#2688).
pub(crate) struct FrameWork {
    /// The frame's encoder, from the renderer's `begin_frame`. A partial
    /// frame's copies into the UI texture may be recorded in it.
    pub(crate) encoder: wgpu::CommandEncoder,
    /// The frame rendered something, so a submission has to end it, whether
    /// or not it is presented.
    pub(crate) rendered: bool,
}

/// What became of a frame given to [`WindowPresenter::present`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Presented,
    /// Held for a frame callback (#2669); a redraw was requested.
    Held,
    /// No surface, or one that gave no texture this time.
    Skipped,
}

/// The answer of [`WindowPresenter::present`].
#[must_use = "`end` counts towards the frames in flight"]
pub(crate) struct Done {
    pub(crate) outcome: Outcome,
    /// The submission that ended the frame, if one was made: also of a frame
    /// that was not presented, or failed.
    pub(crate) end: Option<wgpu::SubmissionIndex>,
    pub(crate) result: Result<(), RenderError>,
}

impl WindowPresenter {
    /// Composite `frame` and present it to the window's surface. A surface
    /// that cannot be acquired now skips the present: the renderer still has
    /// the frame, for the next one.
    pub(crate) fn present(&mut self, frame: &UiFrame, work: FrameWork) -> Done {
        let FrameWork { encoder, rendered } = work;
        // Not presented: the frame ends with what is in `encoder`.
        let unpresented = |p: &Self, outcome: Outcome, encoder: wgpu::CommandEncoder| Done {
            outcome,
            end: rendered.then(|| crate::gpu_submit::submit(&p.queue, Some(encoder.finish()))),
            result: Ok(()),
        };
        use wgpu::CurrentSurfaceTexture as Current;
        if !self.can_present() {
            return unpresented(self, Outcome::Skipped, encoder);
        }
        // A Wayland surface whose last frame's callback is outstanding is
        // not presented to: the driver would wait for it on this thread,
        // forever for a surface the compositor does not show (#2669). The
        // frame stays in the UI texture for the redraw this requests.
        let step = self.pacing.gate.step(self.config.present_mode);
        if step == crate::shell::frame_pacing::PresentStep::Hold {
            self.pacing.held();
            return unpresented(self, Outcome::Held, encoder);
        }
        #[cfg(test)]
        if self.surface.is_none() {
            return self.present_to_stand_in(frame, step, encoder);
        }
        // A new present mode (#2095), configured while this window holds no
        // frame of the surface's; or a configure that did not go through.
        if self.reconfigure && !self.configure_surface() {
            return unpresented(self, Outcome::Skipped, encoder);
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
                    return unpresented(self, Outcome::Skipped, encoder);
                }
                match acquire(self) {
                    Current::Success(t) | Current::Suboptimal(t) => t,
                    // Try again on the next redraw.
                    _ => return unpresented(self, Outcome::Skipped, encoder),
                }
            }
            // Transient — skip this frame.
            Current::Timeout | Current::Occluded => {
                return unpresented(self, Outcome::Skipped, encoder);
            }
            Current::Validation => {
                // A destroyed device reports its loss only at a poll (#1788);
                // a frame that cannot be acquired never reaches the one below.
                let _ = self.life.poll(&self.device, wgpu::PollType::Poll);
                return Done {
                    result: Err(RenderError::Internal(
                        "get_current_texture: validation error".to_string(),
                    )),
                    ..unpresented(self, Outcome::Skipped, encoder)
                };
            }
        };

        let end = self.compose_into(encoder, &surface_texture.texture, frame);
        // The frame callback goes in the commit this present makes.
        self.pacing.before_present(step);
        self.queue.present(surface_texture);
        // Not when this very frame lost the device.
        let result = match self.life.poll(&self.device, wgpu::PollType::Poll) {
            Some(Err(e)) => Err(RenderError::Internal(format!("GPU poll failed: {e:?}"))),
            Some(Ok(_)) | None => Ok(()),
        };
        Done {
            outcome: Outcome::Presented,
            end: Some(end),
            result,
        }
    }

    /// The rest of [`Self::present`] for a stand-in swapchain (tests,
    /// #2669), once the pacing let `step` go out: a texture of the surface's
    /// configured size, composed and kept in [`Self::stand_in`].
    #[cfg(test)]
    fn present_to_stand_in(
        &mut self,
        frame: &UiFrame,
        step: crate::shell::frame_pacing::PresentStep,
        encoder: wgpu::CommandEncoder,
    ) -> Done {
        let target = self.device.create_texture(&TextureDescriptor {
            label: Some("swapchain stand-in"),
            size: Extent3d {
                width: self.config.width,
                height: self.config.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: self.config.format,
            usage: TextureUsages::RENDER_ATTACHMENT
                | TextureUsages::COPY_DST
                | TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let end = self.compose_into(encoder, &target, frame);
        self.pacing.before_present(step);
        match &self.shown_to {
            // The test may be over.
            Some(to) => drop(to.send(target)),
            None => self.stand_in.get_or_insert_with(Vec::new).push(target),
        }
        Done {
            outcome: Outcome::Presented,
            end: Some(end),
            result: Ok(()),
        }
    }
}
