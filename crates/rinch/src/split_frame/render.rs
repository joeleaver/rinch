//! Rendering a slice's scene into a kept texture, and viewing kept coverage.

use vello::peniko::Color;
use vello::{RenderParams, Renderer, Scene};
use wgpu::{
    Device, Queue, Texture, TextureFormat, TextureUsages, TextureView, TextureViewDescriptor,
};

use super::KeptCoverage;
use super::cost::scratch_step;
use crate::device_life::DeviceLife;
use crate::split_compositor::Coverage;

/// Render `scene` (encoded in window coordinates) where the window draws it,
/// into `scratch` (grown to reach `region`'s far corner), over transparent,
/// with the window's antialiasing ([`crate::gpu_antialiasing()`]), and keep
/// `region` of it as a new region-sized texture. Rendering it moved to R's
/// origin instead would not give the same pixels: under MSAA a sample on a
/// curve's edge flips under a translation, and under either mode the tiles a
/// path is binned into move.
pub(super) fn render_slice(
    life: &DeviceLife,
    device: &Device,
    queue: &Queue,
    renderer: &mut Renderer,
    scratch: &mut Option<Texture>,
    scene: &Scene,
    (x, y, w, h): (u32, u32, u32, u32),
) -> Result<Texture, String> {
    render_scratch(
        life,
        device,
        queue,
        renderer,
        scratch,
        scene,
        (x + w, y + h),
    )?;
    let target = scratch.as_ref().expect("rendered above");
    let texture = region_texture(device, w, h);
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("split slice copy"),
    });
    encoder.copy_texture_to_texture(
        wgpu::TexelCopyTextureInfo {
            texture: target,
            mip_level: 0,
            origin: wgpu::Origin3d { x, y, z: 0 },
            aspect: wgpu::TextureAspect::All,
        },
        texture.as_image_copy(),
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    crate::gpu_submit::submit(queue, Some(encoder.finish()));
    Ok(texture)
}

/// The texture a slice's `w` x `h` region is kept in.
pub(super) fn region_texture(device: &Device, w: u32, h: u32) -> Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("split slice"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: TextureFormat::Rgba8Unorm,
        // COPY_SRC: the runtime oracle reads the slices back for its classes.
        usage: TextureUsages::COPY_DST | TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

/// Render `scene` into `scratch`, grown to reach `far`.
pub(super) fn render_scratch(
    life: &DeviceLife,
    device: &Device,
    queue: &Queue,
    renderer: &mut Renderer,
    scratch: &mut Option<Texture>,
    scene: &Scene,
    far: (u32, u32),
) -> Result<(), String> {
    let (want_w, want_h) = (scratch_step(far.0), scratch_step(far.1));
    let (have_w, have_h) = scratch.as_ref().map_or((0, 0), |t| (t.width(), t.height()));
    if have_w < want_w || have_h < want_h {
        *scratch = Some(device.create_texture(&wgpu::TextureDescriptor {
            label: Some("split slice scratch"),
            size: wgpu::Extent3d {
                width: want_w.max(have_w),
                height: want_h.max(have_h),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: TextureFormat::Rgba8Unorm,
            usage: TextureUsages::STORAGE_BINDING | TextureUsages::COPY_SRC,
            view_formats: &[],
        }));
    }
    let target = scratch.as_ref().expect("created above");
    life.render(
        renderer,
        device,
        queue,
        scene,
        &target.create_view(&TextureViewDescriptor::default()),
        &RenderParams {
            base_color: Color::TRANSPARENT,
            width: want_w,
            height: want_h,
            antialiasing_method: crate::gpu_antialiasing::scene_aa(),
        },
    )
    .map_err(|e| format!("split slice render: {e}"))?;
    Ok(())
}

/// A kept coverage as the compositor takes it; a mask not viewed is empty.
pub(super) fn coverage<'a>(c: &KeptCoverage, m: Option<&'a TextureView>) -> Coverage<'a> {
    match (c, m) {
        (KeptCoverage::Rect(r), _) => Coverage::Rect(*r),
        (KeptCoverage::Mask(_), Some(m)) => Coverage::Mask(m),
        (KeptCoverage::Mask(_), None) => Coverage::Rect([0; 4]),
    }
}
