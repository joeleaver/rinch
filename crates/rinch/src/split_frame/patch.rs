//! Repainting part of a kept slice (the embed overlay, #3933).

use vello::{Renderer, Scene};
use wgpu::{Device, Queue, Texture};

use super::render::{region_texture, render_scratch};
use crate::device_life::DeviceLife;

/// What drawing needs.
pub(super) struct Gpu<'a> {
    pub life: &'a DeviceLife,
    pub device: &'a Device,
    pub queue: &'a Queue,
}

/// Replace `kept`'s pixels under `rects` (window coordinates) with `scene`'s.
/// `kept` is `region` of the window, and `None` where nothing was painted
/// over the surface; a `scene` of `None` has nothing there now.
pub(super) fn patch_above(
    gpu: &Gpu<'_>,
    renderer: &mut Renderer,
    scratch: &mut Option<Texture>,
    kept: &mut Option<Texture>,
    scene: Option<Scene>,
    region: (u32, u32, u32, u32),
    rects: &[(u32, u32, u32, u32)],
) -> Result<(), String> {
    if kept.is_none() && scene.is_none() {
        return Ok(());
    }
    let (rx, ry, rw, rh) = region;
    let rects: Vec<_> = rects
        .iter()
        .filter_map(|&(x, y, w, h)| {
            let (x0, y0) = (x.max(rx), y.max(ry));
            let (x1, y1) = ((x + w).min(rx + rw), (y + h).min(ry + rh));
            (x0 < x1 && y0 < y1).then(|| (x0, y0, x1 - x0, y1 - y0))
        })
        .collect();
    let (Some(far_x), Some(far_y)) = (
        rects.iter().map(|r| r.0 + r.2).max(),
        rects.iter().map(|r| r.1 + r.3).max(),
    ) else {
        return Ok(());
    };
    let Gpu {
        life,
        device,
        queue,
    } = gpu;
    render_scratch(
        life,
        device,
        queue,
        renderer,
        scratch,
        &scene.unwrap_or_default(),
        (far_x, far_y),
    )?;
    let source = scratch.as_ref().expect("rendered above");
    // A new texture reads as zeros (transparent) where nothing is copied.
    let kept = kept.get_or_insert_with(|| region_texture(device, rw, rh));
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("split slice patch"),
    });
    for (x, y, w, h) in rects {
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: source,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyTextureInfo {
                texture: kept,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: x - rx,
                    y: y - ry,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
    }
    crate::gpu_submit::submit(queue, Some(encoder.finish()));
    Ok(())
}
