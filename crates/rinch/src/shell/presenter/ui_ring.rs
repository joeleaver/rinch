//! The interface's painted pictures, on their way to a presenter thread.
//!
//! The painter updates one texture in place, partial frames included. A
//! presenter on another thread reads a picture while the next one is painted,
//! so each is copied into one of three textures that nobody writes while a
//! frame has it. A texture takes only the rectangles painted since it was last
//! written.

use std::sync::Arc;

use wgpu::{CommandEncoder, Device, Extent3d, Origin3d, TexelCopyTextureInfo, Texture};

/// A rectangle of the picture, in its pixels: x, y, width, height.
pub(crate) type PixelRect = (u32, u32, u32, u32);

/// What a paint changed in the picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Painted {
    All,
    /// These rectangles, nothing at all when there are none.
    Rects(Vec<PixelRect>),
}

/// One of the ring's textures, as the frame that shows it has it: it is
/// written again once the last clone is gone.
#[derive(Clone)]
pub(crate) struct UiSlot(Arc<Texture>);

impl UiSlot {
    pub(crate) fn texture(&self) -> &Texture {
        &self.0
    }
}

/// How many textures: the frame on the screen, the one waiting for the
/// presenter, and the one being written.
const SLOTS: usize = 3;

/// Past this many rectangles a slot is copied whole: it was away for long.
const MAX_RECTS: usize = 32;

struct Slot {
    texture: Arc<Texture>,
    /// What was painted since this texture was written.
    lacks: Painted,
}

/// The textures, all of the picture's size.
#[derive(Default)]
pub(crate) struct UiRing {
    slots: Vec<Slot>,
}

impl UiRing {
    /// `painted` changed in the picture, which no slot has yet.
    pub(crate) fn note_painted(&mut self, painted: &Painted) {
        for slot in &mut self.slots {
            slot.lacks = match (&mut slot.lacks, painted) {
                (Painted::Rects(old), Painted::Rects(new))
                    if old.len() + new.len() <= MAX_RECTS =>
                {
                    old.extend(new);
                    continue;
                }
                (Painted::Rects(old), Painted::Rects(new)) if new.is_empty() => {
                    Painted::Rects(std::mem::take(old))
                }
                _ => Painted::All,
            };
        }
    }

    /// Whether [`Self::copy`] has a texture to write.
    pub(crate) fn has_free(&self) -> bool {
        self.slots.len() < SLOTS
            || self
                .slots
                .iter()
                .any(|s| Arc::strong_count(&s.texture) == 1)
    }

    /// Copy `picture` into a texture no frame has, recorded in `encoder`:
    /// what that texture lacks. Answers it with the number of pixels copied.
    /// It never waits: with every texture in a frame, one is left to its
    /// frame and another made.
    pub(crate) fn copy(
        &mut self,
        device: &Device,
        encoder: &mut CommandEncoder,
        picture: &Texture,
    ) -> (UiSlot, u64) {
        // Textures of an old size stay with the frames that have them.
        self.slots.retain(|s| s.texture.size() == picture.size());
        let free = self
            .slots
            .iter()
            .position(|s| Arc::strong_count(&s.texture) == 1);
        let at = free.unwrap_or_else(|| {
            if self.slots.len() == SLOTS {
                self.slots.remove(0);
            }
            self.slots.push(Slot {
                texture: Arc::new(ring_texture(device, picture)),
                lacks: Painted::All,
            });
            self.slots.len() - 1
        });
        let slot = &mut self.slots[at];
        let rects = match std::mem::replace(&mut slot.lacks, Painted::Rects(Vec::new())) {
            Painted::All => vec![(0, 0, picture.width(), picture.height())],
            Painted::Rects(rects) => rects,
        };
        let mut pixels = 0;
        for (x, y, w, h) in rects {
            // Damage may reach past the picture's edge.
            let w = w.min(picture.width().saturating_sub(x));
            let h = h.min(picture.height().saturating_sub(y));
            if w == 0 || h == 0 {
                continue;
            }
            let part = |texture| TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            };
            encoder.copy_texture_to_texture(
                part(picture),
                part(&slot.texture),
                Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
            pixels += u64::from(w) * u64::from(h);
        }
        (UiSlot(slot.texture.clone()), pixels)
    }
}

fn ring_texture(device: &Device, picture: &Texture) -> Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("rinch interface frame"),
        size: picture.size(),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: picture.format(),
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}
