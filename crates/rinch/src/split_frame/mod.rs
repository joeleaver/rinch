//! The split surfaces a window composites (#1865,
//! `docs/design/split-layer-gpu-surfaces.md`, *Damage per slice*).
//!
//! Paint hands the window, frame by frame, a [`SplitChange`]: the surfaces
//! whose regions the frame repainted (their slices are replaced) and the
//! slices the painter produced (`rinch_dom::paint::slicing::SurfaceSlice`).
//! [`SplitFrame`] renders each new slice's scenes (the above slices and the
//! coverage masks) into region-sized textures once, and keeps them: a frame
//! in which only a surface drew renders nothing with Vello and composites
//! from what is kept.
// The embed overlay uses only slices and the composite (#1866).
#![cfg_attr(not(feature = "gpu-renderer"), allow(dead_code))]

use std::collections::HashMap;
use std::sync::Arc;

use rinch_dom::paint::slicing::{BaseSlice, SliceCoverage, SurfaceSlice};
use vello::{Renderer, Scene};
use wgpu::{Device, Queue, Texture, TextureFormat, TextureUsages, TextureView};

#[cfg(test)]
use {crate::split_compositor::SplitCompositor, wgpu::CommandEncoder};

pub(crate) mod cost;
mod render;
mod snapshot;

#[cfg(all(test, feature = "gpu-renderer"))]
pub(crate) use cost::CAP_OVERRIDE;
pub use cost::SliceCost;
use cost::scratch_size;
#[cfg(any(feature = "gpu-renderer", test))]
pub use cost::{cap_grew, over_cap, split_memory_cap};
#[cfg(test)]
use cost::{scratch_step, split_bytes};
use render::render_slice;
#[cfg(feature = "gpu-renderer")]
pub(crate) use snapshot::LiveTextures;
pub(crate) use snapshot::SplitSnapshot;

/// What a painted frame changes in the window's split surfaces.
#[derive(Default)]
pub struct SplitChange {
    /// The surfaces whose kept slices this frame replaces (its damage met
    /// their regions, or the frame was full). Every kept slice when `all`.
    pub drop: Vec<usize>,
    pub all: bool,
    /// The slices this frame produced, in paint order.
    pub add: Vec<SurfaceSlice>,
}

/// A kept slice as the runtime oracle reads it: region, then own mask,
/// ancestors' mask, `above_in`, `above_out`.
#[cfg(test)]
pub(crate) type KeptSlice<'a> = ((u32, u32, u32, u32), [Option<&'a Texture>; 4]);

enum KeptCoverage {
    Rect([u32; 4]),
    Mask(Texture),
}

struct Kept {
    surface_id: usize,
    region: (u32, u32, u32, u32),
    device_from_image: [f64; 6],
    extents: (u32, u32),
    straight_alpha: bool,
    own: KeptCoverage,
    ancestors: KeptCoverage,
    above_in: Option<Texture>,
    above_out: Option<Texture>,
    /// A `GameViewport`'s base layer (#1866): its clear and backdrop.
    base: Option<(KeptCoverage, bool)>,
}

impl Kept {
    fn cost(&self) -> SliceCost {
        let mask = |c: &KeptCoverage| u32::from(matches!(c, KeptCoverage::Mask(_)));
        SliceCost {
            surface_id: self.surface_id,
            region: self.region,
            textures: mask(&self.own)
                + mask(&self.ancestors)
                + self.base.as_ref().map_or(0, |(c, _)| mask(c))
                + u32::from(self.above_in.is_some())
                + u32::from(self.above_out.is_some()),
            upload: 0,
        }
    }
}

/// A window's split surfaces, their slices rendered.
#[derive(Default)]
pub struct SplitFrame {
    /// Shared with the frames that show them ([`SplitSnapshot`]), so never
    /// changed: a slice painted again is a new one, with new textures.
    kept: Vec<Arc<Kept>>,
    /// Where slices are rendered before their region is kept.
    scratch: Option<Texture>,
    /// CPU frames uploaded for split viewports (video), by id: their
    /// textures, as a registered GPU frame's texture is for a surface. Shared
    /// with the frames that show them ([`SplitSnapshot`]).
    pixels: HashMap<usize, Arc<Texture>>,
    /// Textures of [`Self::pixels`] replaced while a frame on its way to the
    /// screen still showed them: written again once none does.
    resting: Vec<(usize, Arc<Texture>)>,
    /// The `GameViewport` GPU textures composited as base layers this frame
    /// (#1866), by id: the app's texture views, as the layer path read them.
    base_views: HashMap<usize, TextureView>,
}

impl SplitFrame {
    /// Whether anything is split.
    pub fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }

    /// The split surfaces, by id.
    pub fn surface_ids(&self) -> impl Iterator<Item = usize> + '_ {
        self.kept.iter().map(|k| k.surface_id)
    }

    /// Each kept slice's region and its rendered textures (own mask,
    /// ancestors' mask, `above_in`, `above_out`), for the runtime oracle.
    #[cfg(test)]
    pub(crate) fn slices(&self) -> Vec<KeptSlice<'_>> {
        fn mask(c: &KeptCoverage) -> Option<&Texture> {
            match c {
                KeptCoverage::Mask(t) => Some(t),
                KeptCoverage::Rect(_) => None,
            }
        }
        self.kept
            .iter()
            .map(|k| {
                (
                    k.region,
                    [
                        mask(&k.own),
                        mask(&k.ancestors),
                        k.above_in.as_ref(),
                        k.above_out.as_ref(),
                    ],
                )
            })
            .collect()
    }

    /// Upload the CPU frames of the videos this window keeps split, after
    /// the frame's change is applied (`pending`, from
    /// [`prepare_split_viewports`]), one texture per id, and say how many
    /// were uploaded. A video not split (hidden, culled, refused) uploads
    /// nothing and loses its texture. A frame is uploaded when it is new or
    /// its texture is missing or of another size: the old layer path's
    /// upload, once per frame.
    ///
    /// A new frame is written into the texture it had, unless a
    /// [`SplitSnapshot`] still has that one (a presenter thread's): then into
    /// one of the textures replaced before, or a new one.
    pub fn upload_split_frames(
        &mut self,
        device: &Device,
        queue: &Queue,
        pending: Vec<PendingFrame>,
    ) -> u64 {
        let mut uploads = 0;
        let mut now = HashMap::new();
        for (id, px, fresh) in pending {
            if !self.kept.iter().any(|k| k.surface_id == id) {
                continue;
            }
            let expected = (px.width as usize) * (px.height as usize) * 4;
            if px.width == 0 || px.height == 0 || px.data.len() < expected {
                continue;
            }
            let fits = |t: &Texture| t.width() == px.width && t.height() == px.height;
            let kept = self.pixels.remove(&id).filter(|t| fits(t));
            let upload = fresh || kept.is_none();
            let kept = match kept {
                Some(shown) if upload && Arc::strong_count(&shown) > 1 => {
                    self.resting.push((id, shown));
                    None
                }
                kept => kept,
            };
            let kept = kept.or_else(|| {
                let at = self
                    .resting
                    .iter()
                    .position(|(of, t)| *of == id && fits(t) && Arc::strong_count(t) == 1)?;
                Some(self.resting.swap_remove(at).1)
            });
            // `Arc` as in [`Self::apply`].
            #[allow(clippy::arc_with_non_send_sync)]
            let texture = kept.unwrap_or_else(|| {
                Arc::new(device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("split viewport frame"),
                    size: wgpu::Extent3d {
                        width: px.width,
                        height: px.height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: TextureFormat::Rgba8Unorm,
                    usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                    view_formats: &[],
                }))
            });
            if upload {
                uploads += 1;
                queue.write_texture(
                    texture.as_image_copy(),
                    &px.data[..expected],
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(px.width * 4),
                        rows_per_image: Some(px.height),
                    },
                    wgpu::Extent3d {
                        width: px.width,
                        height: px.height,
                        depth_or_array_layers: 1,
                    },
                );
            }
            now.insert(id, texture);
        }
        // What rests for a frame not shown any more, or of another size, goes.
        self.resting.retain(|(id, t)| {
            now.get(id)
                .is_some_and(|n| (n.width(), n.height()) == (t.width(), t.height()))
        });
        self.pixels = now;
        uploads
    }

    /// The GPU memory this window's split surfaces hold now (#1865 D6): the
    /// kept slices' textures, the uploaded frames and the scratch target, as
    /// allocated.
    #[cfg(test)]
    pub(crate) fn resident_bytes(&self) -> u64 {
        fn mask(c: &KeptCoverage) -> Option<&Texture> {
            match c {
                KeptCoverage::Mask(t) => Some(t),
                KeptCoverage::Rect(_) => None,
            }
        }
        let bytes = |t: &Texture| u64::from(t.width()) * u64::from(t.height()) * 4;
        let kept: u64 = self
            .kept
            .iter()
            .flat_map(|k| {
                [
                    mask(&k.own),
                    mask(&k.ancestors),
                    k.above_in.as_ref(),
                    k.above_out.as_ref(),
                ]
            })
            .flatten()
            .map(bytes)
            .sum();
        let resting = self.resting.iter().map(|(_, t)| t);
        kept + self
            .pixels
            .values()
            .chain(resting)
            .map(|t| bytes(t))
            .sum::<u64>()
            + self.scratch.as_ref().map_or(0, bytes)
    }

    /// The bytes of the uploaded video frames this window holds.
    #[cfg(test)]
    pub(crate) fn upload_bytes(&self) -> u64 {
        self.pixels
            .values()
            .map(|t| u64::from(t.width()) * u64::from(t.height()) * 4)
            .sum()
    }

    /// How many uploaded video frames this window holds.
    #[cfg(test)]
    pub(crate) fn pixel_textures(&self) -> usize {
        self.pixels.len()
    }

    /// Drop every kept slice, uploaded frame and the scratch target (the
    /// window stopped splitting).
    pub fn clear(&mut self) {
        self.kept.clear();
        self.pixels.clear();
        self.resting.clear();
        self.base_views.clear();
        self.scratch = None;
    }

    /// The `GameViewport` GPU textures to composite as base layers this frame
    /// (#1866), by id.
    pub fn set_base_views(&mut self, views: HashMap<usize, TextureView>) {
        self.base_views = views;
    }

    /// The frame size a kept slice was made for, by id.
    pub fn kept_extents(&self, id: usize) -> Option<(u32, u32)> {
        self.kept
            .iter()
            .find(|k| k.surface_id == id)
            .map(|k| k.extents)
    }

    /// The kept `RenderSurface`s whose texture is no longer the size the
    /// slice was made for (the image atlas's share moved, #1768): their
    /// `extents` and image transform are stale, so the runtime marks them
    /// damaged and the frame splits them again (#1899 review). A video's
    /// new frame of another size is caught where it arrives, in
    /// [`prepare_split_viewports`] (#1906 review).
    pub fn stale_ids(&self, textures: &HashMap<usize, Texture>) -> Vec<usize> {
        self.kept
            .iter()
            .filter(|k| {
                textures
                    .get(&k.surface_id)
                    .is_some_and(|t| (t.width(), t.height()) != k.extents)
            })
            .map(|k| k.surface_id)
            .collect()
    }

    /// Apply `change`: drop what it replaces, render what it adds.
    pub(crate) fn apply(
        &mut self,
        life: &crate::device_life::DeviceLife,
        device: &Device,
        queue: &Queue,
        renderer: &mut Renderer,
        change: SplitChange,
    ) -> Result<(), String> {
        if change.all {
            self.kept.clear();
        } else {
            self.kept.retain(|k| !change.drop.contains(&k.surface_id));
        }
        for s in change.add {
            let size = (s.region.2, s.region.3);
            if size.0 == 0 || size.1 == 0 {
                continue;
            }
            let mut coverage = |c: SliceCoverage| -> Result<KeptCoverage, String> {
                Ok(match c {
                    SliceCoverage::Rect(r) => KeptCoverage::Rect(r),
                    SliceCoverage::Mask(scene) => KeptCoverage::Mask(render_slice(
                        life,
                        device,
                        queue,
                        renderer,
                        &mut self.scratch,
                        &scene,
                        s.region,
                    )?),
                })
            };
            let own = coverage(s.own)?;
            let ancestors = coverage(s.ancestors)?;
            let mut above = |scene: Option<Scene>| {
                scene
                    .map(|scene| {
                        render_slice(
                            life,
                            device,
                            queue,
                            renderer,
                            &mut self.scratch,
                            &scene,
                            s.region,
                        )
                    })
                    .transpose()
            };
            let above_in = above(s.above_in)?;
            let above_out = above(s.above_out)?;
            let base = match s.base {
                Some(BaseSlice {
                    clear,
                    black_backdrop,
                }) => Some((
                    match clear {
                        SliceCoverage::Rect(r) => KeptCoverage::Rect(r),
                        SliceCoverage::Mask(scene) => KeptCoverage::Mask(render_slice(
                            life,
                            device,
                            queue,
                            renderer,
                            &mut self.scratch,
                            &scene,
                            s.region,
                        )?),
                    },
                    black_backdrop,
                )),
                None => None,
            };
            self.kept.retain(|k| k.surface_id != s.surface_id);
            // `Arc`, so that a frame can go to another thread on the desktop; on
            // the web wgpu's types are neither `Send` nor `Sync`.
            #[allow(clippy::arc_with_non_send_sync)]
            let kept = Arc::new(Kept {
                surface_id: s.surface_id,
                region: s.region,
                device_from_image: s.device_from_image,
                extents: s.extents,
                straight_alpha: s.straight_alpha,
                own,
                ancestors,
                above_in,
                above_out,
                base,
            });
            self.kept.push(kept);
        }
        // The scratch target is kept only at the size the kept slices need
        // (D6 counts that size): nothing split, or a larger target left by a
        // slice that has gone, and it goes.
        let (need_w, need_h) =
            scratch_size(&self.kept.iter().map(|k| k.cost()).collect::<Vec<_>>());
        if self
            .scratch
            .as_ref()
            .is_some_and(|t| t.width() > need_w || t.height() > need_h)
        {
            self.scratch = None;
        }
        Ok(())
    }

    /// What compositing this window's split surfaces reads, as it is now, for
    /// a frame on its way to the presenter (#3894). `textures`: the
    /// surfaces' registered textures (premultiplied), by id.
    pub(crate) fn snapshot(&self, textures: HashMap<usize, Texture>) -> SplitSnapshot {
        SplitSnapshot {
            kept: self.kept.clone(),
            textures,
            pixels: self.pixels.clone(),
            base_views: self.base_views.clone(),
        }
    }

    /// [`SplitSnapshot::composite`] of [`Self::snapshot`].
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub fn composite(
        &self,
        compositor: &SplitCompositor,
        device: &Device,
        encoder: &mut CommandEncoder,
        below: &TextureView,
        target: &TextureView,
        size: (u32, u32),
        textures: &HashMap<usize, Texture>,
    ) {
        self.snapshot(textures.clone()).composite(
            compositor,
            device,
            encoder,
            below,
            target,
            size,
            &snapshot::LiveTextures::default(),
        );
    }
}

/// A split-able video's frame this paint, uploaded after paint if the
/// window splits it ([`SplitFrame::upload_split_frames`]): its surface id,
/// its pixels (shared, not copied), and whether they are new since the last
/// paint.
pub type PendingFrame = (usize, rinch_dom::paint::SurfacePixelData, bool);

/// The video half of a frame on the split path (#1865 PR 4), shared by the
/// desktop runtime and its oracle, before paint. With splitting `enabled`,
/// the painter may split each video viewport out of the scene
/// (`set_viewport_split_ids`), and a new frame of one the window composites
/// split is not damage (taken out of `frames.fresh`) unless its size is not
/// the slice's: then its image transform is stale, and the frame splits it
/// again (#1906 review: adaptive streaming changes the size mid-stream).
/// Returns the frames to upload after paint, for the videos the frame keeps
/// split. Without `enabled`, no viewport splits and the uploads are dropped.
#[cfg(feature = "windowing")]
pub fn prepare_split_viewports(
    frames: &mut crate::render_surface::ViewportFrames,
    split: &mut SplitFrame,
    enabled: bool,
) -> Vec<PendingFrame> {
    if !enabled {
        rinch_dom::paint::set_viewport_split_ids(None);
        split.pixels.clear();
        split.resting.clear();
        return Vec::new();
    }
    rinch_dom::paint::set_viewport_split_ids(Some(frames.ids.clone()));
    let pending: Vec<PendingFrame> = frames
        .ids
        .iter()
        .filter_map(|(name, id)| {
            let px = frames.frames.get(name)?;
            Some((*id, px.clone(), frames.fresh.contains(name)))
        })
        .collect();
    frames.fresh.retain(|name| {
        let Some(id) = frames.ids.get(name) else {
            return true;
        };
        let Some(kept) = split.kept.iter().find(|k| k.surface_id == *id) else {
            return true;
        };
        frames
            .frames
            .get(name)
            .is_some_and(|px| (px.width, px.height) != kept.extents)
    });
    pending
}

#[cfg(test)]
mod tests;
