//! Partial frames (#1718), of the desktop GPU window and the embed overlay
//! (#3933): the partial target, its idle drop (#3334), and
//! the UI texture's state.

use peniko::Color;
use rinch_platform::RenderError;
use vello::{RenderParams, Renderer as VelloRenderer, Scene};
#[cfg(all(test, feature = "gpu-renderer"))]
use wgpu::CommandEncoderDescriptor;
use wgpu::{Device, Extent3d, Queue, Texture, TextureDimension, TextureFormat, TextureUsages};

use crate::device_life::DeviceLife;

/// A partial frame's target grows in steps of this many device pixels, so a
/// hover that moves a few pixels reuses it (#1718).
pub(crate) const PARTIAL_TARGET_STEP: u32 = 128;

/// A partial frame's target is dropped after this many frames in a row that
/// did not use it (#3334), and made again by the next partial frame that needs one.
/// Its damage reaches from the surface origin, so the target is often as
/// large as the UI texture itself: a system monitor whose first frames were
/// partial and every later one full kept a second window-sized texture
/// (4.4 MiB of VRAM at 1280x800) for as long as it ran. 120 frames is two
/// seconds at 60 Hz, the window Vello's own buffers shrink over (#3300).
pub(crate) const PARTIAL_TARGET_IDLE_FRAMES: u32 = 120;

/// Counts the frames since a partial frame used the partial target, and says
/// when to drop it ([`PARTIAL_TARGET_IDLE_FRAMES`]).
#[derive(Debug, Default)]
pub(crate) struct PartialTargetIdle {
    frames: u32,
}

impl PartialTargetIdle {
    /// Note a frame painted: `partial` when it rendered into the partial
    /// target. Answers whether the target is to be dropped now, which it is
    /// once, at the frame that makes [`PARTIAL_TARGET_IDLE_FRAMES`].
    pub(crate) fn note_frame(&mut self, partial: bool) -> bool {
        if partial {
            self.frames = 0;
            return false;
        }
        self.frames = self.frames.saturating_add(1);
        self.frames == PARTIAL_TARGET_IDLE_FRAMES
    }
}

/// Whether the UI texture holds the last frame painted, which a partial or
/// unchanged frame builds on (#1718), and if not, why not.
#[derive(Clone, Copy, Debug)]
pub(crate) struct UiTextureState {
    /// The colour the frame it holds was rendered over; `None` when it holds
    /// no good frame.
    base: Option<Color>,
    /// Why `base` was last cleared, for the full frame that repairs it.
    lost: rinch_dom::perf::FullRepaintReason,
}

impl Default for UiTextureState {
    fn default() -> Self {
        Self {
            base: None,
            lost: rinch_dom::perf::FullRepaintReason::FirstFrame,
        }
    }
}

impl UiTextureState {
    /// Why it cannot take a partial frame over `base`: it holds no frame, or
    /// one rendered over another base colour (layers came or went).
    pub(crate) fn invalid_reason(&self, base: Color) -> Option<rinch_dom::perf::FullRepaintReason> {
        match self.base {
            Some(b) if b == base => None,
            Some(_) => Some(rinch_dom::perf::FullRepaintReason::Invalidated),
            None => Some(self.lost),
        }
    }

    /// A render into it starts; a failure leaves it holding no good frame.
    pub(crate) fn begin_render(&mut self) {
        self.base = None;
        self.lost = rinch_dom::perf::FullRepaintReason::Invalidated;
    }

    /// A render over `base` was submitted.
    pub(crate) fn rendered(&mut self, base: Color) {
        self.base = Some(base);
    }

    /// The texture was replaced at a new size.
    pub(crate) fn resized(&mut self) {
        self.base = None;
        self.lost = rinch_dom::perf::FullRepaintReason::Resize;
    }

    /// What Vello said of the frames it was given (#2071): a lost one went
    /// out undrawn, here or in a slice, so the next frame has to be full.
    pub(crate) fn note_check(&mut self, check: vello::FrameCheck) {
        if check == vello::FrameCheck::Lost {
            self.begin_render();
        }
    }
}

/// A texture Vello renders the UI into, a window's or an overlay's, or a
/// partial frame's target.
pub(crate) fn create_render_texture(
    device: &Device,
    format: TextureFormat,
    width: u32,
    height: u32,
) -> Texture {
    device.create_texture(&wgpu::TextureDescriptor {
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

/// A partial frame for [`render_partial_into`].
pub(crate) struct PartialFrame<'a> {
    pub scene: &'a Scene,
    pub size: (u32, u32),
    pub rects: &'a [(u32, u32, u32, u32)],
    pub base: Color,
}

/// [`render_partial_into`] with an encoder of its own, submitted (tests).
#[cfg(all(test, feature = "gpu-renderer"))]
pub(crate) fn render_partial(
    device: &Device,
    queue: &Queue,
    renderer: &mut VelloRenderer,
    ui: &Texture,
    partial_target: &mut Option<Texture>,
    frame: PartialFrame<'_>,
) -> Result<(), RenderError> {
    let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
        label: Some("rinch-dom partial frame copy"),
    });
    render_partial_into(
        &DeviceLife::default(),
        device,
        queue,
        renderer,
        ui,
        partial_target,
        frame,
        &mut encoder,
    )?;
    crate::gpu_submit::submit(queue, Some(encoder.finish()));
    Ok(())
}

/// Render a partial frame's `scene` into `partial_target` (grown in
/// [`PARTIAL_TARGET_STEP`]s when smaller than `size`, never past `ui`) and
/// copy each of its `rects` from there into `ui` (#1718). The scene is drawn
/// where a full frame draws it, so each rect's pixels are a full render's
/// (`gpu_partial_frame_1718_tests`).
///
/// The copies are recorded into `encoder`, which the caller submits after
/// this returns (Vello's render is submitted here).
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_partial_into(
    life: &DeviceLife,
    device: &Device,
    queue: &Queue,
    renderer: &mut VelloRenderer,
    ui: &Texture,
    partial_target: &mut Option<Texture>,
    frame: PartialFrame<'_>,
    encoder: &mut wgpu::CommandEncoder,
) -> Result<(), RenderError> {
    let PartialFrame {
        scene,
        size,
        rects,
        base,
    } = frame;
    let (uw, uh) = (ui.width(), ui.height());
    let step =
        |v: u32, max: u32| (v.div_ceil(PARTIAL_TARGET_STEP).max(1) * PARTIAL_TARGET_STEP).min(max);
    let (want_w, want_h) = (step(size.0, uw), step(size.1, uh));
    let (have_w, have_h) = partial_target
        .as_ref()
        .filter(|t| t.format() == ui.format())
        .map_or((0, 0), |t| (t.width(), t.height()));
    if have_w < want_w || have_h < want_h {
        *partial_target = Some(create_render_texture(
            device,
            ui.format(),
            want_w.max(have_w),
            want_h.max(have_h),
        ));
    }
    let target = partial_target.as_ref().expect("created above");
    // Rendered over the part of the target the frame needs, which a target
    // grown for an earlier, larger frame may exceed.
    let (tw, th) = (want_w, want_h);
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());
    life.render(
        renderer,
        device,
        queue,
        scene,
        &view,
        &RenderParams {
            base_color: base,
            width: tw,
            height: th,
            antialiasing_method: crate::gpu_antialiasing::scene_aa(),
        },
    )
    .map_err(RenderError::Internal)?;
    for &(x, y, rw, rh) in rects {
        // Clamped to both textures: the surface may have been resized
        // between the app's frame and this render.
        let rw = rw.min(uw.saturating_sub(x)).min(tw.saturating_sub(x));
        let rh = rh.min(uh.saturating_sub(y)).min(th.saturating_sub(y));
        if rw == 0 || rh == 0 {
            continue;
        }
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: target,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyTextureInfo {
                texture: ui,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            Extent3d {
                width: rw,
                height: rh,
                depth_or_array_layers: 1,
            },
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{PARTIAL_TARGET_IDLE_FRAMES, PartialTargetIdle};

    /// #3334: the target is dropped once, at the
    /// `PARTIAL_TARGET_IDLE_FRAMES`-th frame in a row that did not use it,
    /// and a partial frame starts the count again.
    #[test]
    fn the_partial_target_is_dropped_once_after_the_idle_frames() {
        let mut idle = PartialTargetIdle::default();
        for _ in 1..PARTIAL_TARGET_IDLE_FRAMES {
            assert!(!idle.note_frame(false), "dropped too early");
        }
        assert!(!idle.note_frame(true), "a partial frame keeps the target");
        for _ in 1..PARTIAL_TARGET_IDLE_FRAMES {
            assert!(!idle.note_frame(false), "the partial frame reset nothing");
        }
        assert!(idle.note_frame(false), "dropped at the idle frame count");
        for _ in 0..2 * PARTIAL_TARGET_IDLE_FRAMES {
            assert!(!idle.note_frame(false), "dropped a second time");
        }
    }
}
