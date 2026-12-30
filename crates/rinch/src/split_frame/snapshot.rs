//! The split surfaces of one frame, and compositing them.

use std::collections::HashMap;
use std::sync::Arc;

use wgpu::{CommandEncoder, Device, Texture, TextureFormat, TextureView, TextureViewDescriptor};

use super::render::coverage;
use super::{Kept, KeptCoverage};
use crate::split_compositor::{BaseDraw, Coverage, SplitCompositor, SurfaceDraw};

/// The textures a presenter thread composites in place of the snapshot's own,
/// by surface: the newest one of each, with its size.
pub(crate) type LiveTextures = HashMap<usize, (TextureView, (u32, u32))>;

/// `device_from_image`, made for an image of `old` pixels, for one of `new`
/// pixels in the same place: it is stretched to fill it.
pub(crate) fn fitted(m: [f64; 6], old: (u32, u32), new: (u32, u32)) -> [f64; 6] {
    if old == new || new.0 == 0 || new.1 == 0 {
        return m;
    }
    let x = f64::from(old.0) / f64::from(new.0);
    let y = f64::from(old.1) / f64::from(new.1);
    [m[0] * x, m[1] * x, m[2] * y, m[3] * y, m[4], m[5]]
}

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
    /// same texture (`SplitFrame::upload_split_frames`); a presenter thread
    /// has its own.
    pub(super) pixels: HashMap<usize, Texture>,
    /// `GameViewport` textures, by id.
    pub(super) base_views: HashMap<usize, TextureView>,
}

impl SplitSnapshot {
    /// Show the `GameViewport`s and the surfaces `ids` only with the textures
    /// given to [`Self::composite`], not with the ones painted with: nothing
    /// holds those for this snapshot.
    #[cfg(feature = "gpu-renderer")]
    pub(crate) fn forget_live(&mut self, ids: impl Iterator<Item = usize>) {
        self.base_views.clear();
        for id in ids {
            self.textures.remove(&id);
        }
    }

    /// Composite `below` (the UI texture) and every kept slice into `target`
    /// (`size`), each surface sampled from its texture, or the one `live` has
    /// for it. A surface whose texture is gone is composited without its
    /// frame, as in-scene would draw none.
    #[allow(clippy::too_many_arguments)]
    pub fn composite(
        &self,
        compositor: &SplitCompositor,
        device: &Device,
        encoder: &mut CommandEncoder,
        below: &TextureView,
        target: &TextureView,
        size: (u32, u32),
        live: &LiveTextures,
    ) {
        self.composite_with(
            compositor, device, encoder, below, target, size, live, false, None,
        );
    }

    /// [`Self::composite`], into a `target` left in straight alpha when
    /// `straight` (the embed overlay, #1866), and only inside the rects of
    /// `only`, when given: the rest of `target` keeps its pixels (#3933).
    #[allow(clippy::too_many_arguments)]
    pub fn composite_with(
        &self,
        compositor: &SplitCompositor,
        device: &Device,
        encoder: &mut CommandEncoder,
        below: &TextureView,
        target: &TextureView,
        size: (u32, u32),
        live: &LiveTextures,
        straight: bool,
        only: Option<&[(u32, u32, u32, u32)]>,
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
                    live.get(&k.surface_id)
                        .map(|(view, _)| view.clone())
                        .or_else(|| self.textures.get(&k.surface_id).map(plain))
                        .or_else(|| self.pixels.get(&k.surface_id).map(plain))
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
                    let extents = live.get(&k.surface_id).map_or(k.extents, |(_, e)| *e);
                    SurfaceDraw {
                        texture,
                        extents,
                        // A registered GPU frame is premultiplied
                        // (`SurfaceImages::sync`); a CPU frame straight.
                        straight_alpha: k.straight_alpha,
                        device_from_image: fitted(k.device_from_image, k.extents, extents),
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
            compositor.composite_straight(device, encoder, below, target, size, &draws, only);
        } else {
            compositor.composite(device, encoder, below, target, size, &draws);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fitted;

    /// Every corner of the new image lands where the old one's did.
    #[test]
    fn an_image_of_another_size_fills_the_same_place() {
        // Turned, scaled and moved.
        let m = [0.0, 2.0, -3.0, 0.5, 7.0, 9.0];
        let at =
            |m: [f64; 6], x: f64, y: f64| (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
        let new = fitted(m, (40, 10), (20, 80));
        for (x, y) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
            assert_eq!(at(m, x * 40.0, y * 10.0), at(new, x * 20.0, y * 80.0));
        }
        assert_eq!(fitted(m, (40, 10), (40, 10)), m);
        assert_eq!(fitted(m, (40, 10), (0, 10)), m, "no image");
    }
}
