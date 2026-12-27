//! Copies of the composited frames for the app's `on_frame_composited`
//! handlers, which run on the interface thread, after the present.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use wgpu::{CommandEncoder, Device, Texture, TextureUsages};

use super::mailbox::Reports;
use super::picture::{Lease, Picture};
use crate::composited_frame::FrameAlpha;

/// How many frames can be on their way to the handlers, the one they have
/// now included.
const COPIES: usize = 3;

/// Copies each composited frame while a handler is registered.
pub(crate) struct FrameCopier {
    /// Some handler is registered: `composited_frame`'s own flag.
    wanted: Arc<AtomicBool>,
    reports: Arc<Reports>,
    textures: Vec<Arc<Texture>>,
}

impl FrameCopier {
    pub(super) fn new(wanted: Arc<AtomicBool>, reports: Arc<Reports>) -> Self {
        Self {
            wanted,
            reports,
            textures: Vec::new(),
        }
    }

    /// Record a copy of `picture` in `encoder`; `None` while no handler wants
    /// one. Takes back the oldest frame the interface has not taken when
    /// every texture is in use: the presenter never waits for it.
    pub(super) fn copy(
        &mut self,
        device: &Device,
        encoder: &mut CommandEncoder,
        picture: &Texture,
        alpha: FrameAlpha,
    ) -> Option<Picture> {
        if !self.wanted.load(Ordering::Acquire) {
            self.textures.clear();
            return None;
        }
        self.textures
            .retain(|t| t.size() == picture.size() && t.format() == picture.format());
        let unused = |t: &Arc<Texture>| Arc::strong_count(t) == 1;
        while self.textures.len() == COPIES
            && !self.textures.iter().any(unused)
            && self.reports.drop_oldest_copy()
        {}
        let texture = match self.textures.iter().find(|t| unused(t)) {
            Some(texture) => texture.clone(),
            None if self.textures.len() < COPIES => {
                let texture = Arc::new(copy_texture(device, picture));
                self.textures.push(texture.clone());
                texture
            }
            // The interface has taken one, and the others were queued.
            None => return None,
        };
        encoder.copy_texture_to_texture(
            picture.as_image_copy(),
            texture.as_image_copy(),
            picture.size(),
        );
        Some(Picture {
            texture: (*texture).clone(),
            alpha,
            _lease: Lease::Copy(texture),
        })
    }

    /// `copy`'s commands are submitted.
    pub(super) fn hand_over(&self, copy: Picture) {
        self.reports.add_copy(copy);
    }
}

fn copy_texture(device: &Device, picture: &Texture) -> Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("rinch composited frame copy"),
        size: picture.size(),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: picture.format(),
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_SRC | TextureUsages::COPY_DST,
        view_formats: &[],
    })
}
