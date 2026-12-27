//! The split surfaces of one frame, and compositing them.

use std::collections::HashMap;
use std::sync::Arc;

use wgpu::{CommandEncoder, Device, Texture, TextureFormat, TextureView, TextureViewDescriptor};

use super::render::coverage;
use super::{Kept, KeptCoverage};
use crate::split_compositor::{BaseDraw, Coverage, SplitCompositor, SurfaceDraw};

/// What compositing a frame's split surfaces reads
/// ([`SplitFrame::snapshot`](super::SplitFrame::snapshot)): its slices, shared
/// with the window, and the textures drawn between them. What the window
/// splits or paints later does not change it. The surfaces' textures are
/// handles: a surface drawn into again shows its new content.
pub(crate) struct SplitSnapshot {
    pub(super) kept: Vec<Arc<Kept>>,
    /// Registered `RenderSurface` textures, premultiplied, by id.
    pub(super) textures: HashMap<usize, Texture>,
    /// Uploaded CPU frames, by id. The next frame of one is written into the
    /// same texture (`SplitFrame::upload_split_frames`).
    pub(super) pixels: HashMap<usize, Texture>,
    /// `GameViewport` textures, by id.
    pub(super) base_views: HashMap<usize, TextureView>,
}

impl SplitSnapshot {
    /// Composite `below` (the UI texture) and every kept slice into `target`
    /// (`size`), each surface sampled from its texture. A surface whose texture
    /// is gone is composited without its frame, as in-scene would draw none.
    #[allow(clippy::too_many_arguments)]
    pub fn composite(
        &self,
        compositor: &SplitCompositor,
        device: &Device,
        encoder: &mut CommandEncoder,
        below: &TextureView,
        target: &TextureView,
        size: (u32, u32),
    ) {
        self.composite_with(compositor, device, encoder, below, target, size, false);
    }

    /// [`Self::composite`], into a `target` left in straight alpha when
    /// `straight` (the embed overlay, #1866).
    #[allow(clippy::too_many_arguments)]
    pub fn composite_with(
        &self,
        compositor: &SplitCompositor,
        device: &Device,
        encoder: &mut CommandEncoder,
        below: &TextureView,
        target: &TextureView,
        size: (u32, u32),
        straight: bool,
    ) {
        // The plain `Rgba8Unorm` view: a `RenderSurface` texture also carries
        // an `Rgba8UnormSrgb` view format, which would decode on load.
        let plain = |t: &Texture| {
            t.create_view(&TextureViewDescriptor {
                format: Some(TextureFormat::Rgba8Unorm),
                ..Default::default()
            })
        };
        let views: Vec<_> = self
            .kept
            .iter()
            .map(|k| {
                let view = |c: &KeptCoverage| match c {
                    KeptCoverage::Mask(t) => Some(plain(t)),
                    KeptCoverage::Rect(_) => None,
                };
                (
                    self.textures
                        .get(&k.surface_id)
                        .or_else(|| self.pixels.get(&k.surface_id))
                        .map(plain)
                        .or_else(|| self.base_views.get(&k.surface_id).cloned()),
                    view(&k.own),
                    view(&k.ancestors),
                    k.above_in.as_ref().map(plain),
                    k.above_out.as_ref().map(plain),
                    k.base.as_ref().and_then(|(c, _)| view(c)),
                )
            })
            .collect();
        let draws: Vec<SurfaceDraw<'_>> = self
            .kept
            .iter()
            .zip(&views)
            .map(
                |(k, (texture, own, ancestors, above_in, above_out, clear))| {
                    // A surface without a texture: nothing of it covers R.
                    let (texture, own) = match texture {
                        Some(t) => (t, coverage(&k.own, own.as_ref())),
                        None => (
                            views.iter().find_map(|v| v.0.as_ref()).unwrap_or(below),
                            Coverage::Rect([0; 4]),
                        ),
                    };
                    SurfaceDraw {
                        texture,
                        extents: k.extents,
                        // A registered GPU frame is premultiplied
                        // (`SurfaceImages::sync`); a CPU frame straight.
                        straight_alpha: k.straight_alpha,
                        device_from_image: k.device_from_image,
                        own,
                        ancestors: coverage(&k.ancestors, ancestors.as_ref()),
                        region: k.region,
                        above_in: above_in.as_ref(),
                        above_out: above_out.as_ref(),
                        base: k.base.as_ref().map(|(c, black)| BaseDraw {
                            clear: coverage(c, clear.as_ref()),
                            black_backdrop: *black,
                        }),
                    }
                },
            )
            .collect();
        if straight {
            compositor.composite_straight(device, encoder, below, target, size, &draws);
        } else {
            compositor.composite(device, encoder, below, target, size, &draws);
        }
    }
}
