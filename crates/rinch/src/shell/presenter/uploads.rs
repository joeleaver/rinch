//! The CPU frames of the surfaces a presenter thread places (#3894), in
//! textures of its own.

use std::collections::HashMap;

use wgpu::{Device, Queue, Texture, TextureFormat, TextureUsages, TextureView};

use super::UiFrame;
use crate::render_surface::{NewestPixels, PlaceSource};

struct Uploaded {
    texture: Texture,
    view: TextureView,
    /// The frame of the surface's that is in it.
    serial: u64,
}

/// One texture for each surface the last frame places by its pixels. Only
/// this presenter reads them, in the order it submits, so the next frame is
/// written into the same one.
#[derive(Default)]
pub(super) struct Uploads {
    of: HashMap<usize, Uploaded>,
    #[cfg(test)]
    pub(super) made: u64,
}

impl Uploads {
    /// Upload what is new of the surfaces `frame` places, and forget those it
    /// does not.
    pub(super) fn update(&mut self, device: &Device, queue: &Queue, frame: &UiFrame) {
        self.of.retain(|id, _| {
            let placed =
                |p: &super::SurfacePlace| p.id == *id && matches!(p.source, PlaceSource::Pixels(_));
            frame.surfaces.iter().any(placed)
        });
        for place in &frame.surfaces {
            let PlaceSource::Pixels(pixels) = &place.source else {
                continue;
            };
            let shown = self.of.get(&place.id).map(|u| u.serial);
            // The buffer's lock is free again before the upload.
            if let Some(newest) = pixels.newest(shown).1 {
                self.upload(device, queue, place.id, &newest);
            }
        }
    }

    fn upload(&mut self, device: &Device, queue: &Queue, id: usize, newest: &NewestPixels) {
        let (width, height) = newest.size;
        if width == 0 || height == 0 {
            self.of.remove(&id);
            return;
        }
        let bytes = width as usize * height as usize * 4;
        let side = device.limits().max_texture_dimension_2d;
        if width.max(height) > side || newest.pixels.len() < bytes {
            // The one before stays until the interface has painted for this.
            return;
        }
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let kept = self.of.remove(&id).filter(|u| u.texture.size() == size);
        let (texture, view) = kept.map(|u| (u.texture, u.view)).unwrap_or_else(|| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("presented surface frame"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: TextureFormat::Rgba8Unorm,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            (texture, view)
        });
        queue.write_texture(
            texture.as_image_copy(),
            &newest.pixels[..bytes],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            size,
        );
        #[cfg(test)]
        {
            self.made += 1;
        }
        self.of.insert(
            id,
            Uploaded {
                texture,
                view,
                serial: newest.serial,
            },
        );
    }

    /// The texture of surface `id`, with its size.
    pub(super) fn get(&self, id: usize) -> Option<(TextureView, (u32, u32))> {
        let u = self.of.get(&id)?;
        Some((u.view.clone(), (u.texture.width(), u.texture.height())))
    }
}
