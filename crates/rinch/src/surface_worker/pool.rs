//! The three textures a desktop surface worker draws into in turn: one the
//! window shows, one it may still be reading, and one to draw.

use crate::render_surface::{
    DESKTOP_GPU_FRAME_FORMAT, GPU_FRAME_USAGES, GpuTextureRegistrar, SurfaceTexture,
};
use crate::shell::desktop::GpuHandle;

const TEXTURES: usize = 3;

#[derive(Default)]
pub(super) struct Pool {
    free: Vec<SurfaceTexture>,
    /// Textures that exist: the free ones, and those the surface has.
    alive: usize,
}

impl Pool {
    /// A texture of `size` on `gpu` to draw into, unless all are in use.
    pub(super) fn target(
        &mut self,
        surface: &GpuTextureRegistrar,
        gpu: &GpuHandle,
        size: (u32, u32),
    ) -> Option<SurfaceTexture> {
        self.free.extend(surface.take_free());
        let had = self.free.len();
        self.free
            .retain(|t| t.size == size && t.generation == gpu.generation());
        self.alive = self.alive.saturating_sub(had - self.free.len());
        if let Some(texture) = self.free.pop() {
            return Some(texture);
        }
        if self.alive >= TEXTURES {
            return None;
        }
        self.alive += 1;
        Some(make(gpu, size))
    }

    /// A texture taken with [`target`](Self::target) was dropped.
    pub(super) fn lost_one(&mut self) {
        self.alive = self.alive.saturating_sub(1);
    }
}

fn make(gpu: &GpuHandle, size: (u32, u32)) -> SurfaceTexture {
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("rinch surface worker"),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: DESKTOP_GPU_FRAME_FORMAT,
        usage: GPU_FRAME_USAGES,
        view_formats: &[wgpu::TextureFormat::Rgba8UnormSrgb],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    SurfaceTexture {
        texture,
        view,
        size,
        generation: gpu.generation(),
        token: 0,
    }
}
