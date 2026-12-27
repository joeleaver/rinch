//! How a window's `wgpu::Surface` is configured.

use wgpu::{Adapter, PresentMode, Surface, SurfaceConfiguration, TextureFormat, TextureUsages};

use crate::shell::desktop::{choose_present_mode, surface_alpha_mode};

/// How a window's `surface` is configured on `adapter`'s device: its format
/// (`Rgba8Unorm` where offered, else `Bgra8Unorm`, else the first), the
/// alpha mode for a `transparent` window, and vsync as the app asked
/// (#2095); with the present modes the surface offers.
pub(crate) fn surface_configuration(
    surface: &Surface<'static>,
    adapter: &Adapter,
    width: u32,
    height: u32,
    transparent: bool,
) -> Result<(SurfaceConfiguration, Vec<PresentMode>), String> {
    let caps = surface.get_capabilities(adapter);
    let alpha_mode = surface_alpha_mode(transparent, &caps.alpha_modes);
    let format = if caps.formats.contains(&TextureFormat::Rgba8Unorm) {
        TextureFormat::Rgba8Unorm
    } else if caps.formats.contains(&TextureFormat::Bgra8Unorm) {
        TextureFormat::Bgra8Unorm
    } else {
        *caps.formats.first().ok_or_else(|| {
            format!(
                "the adapter {:?} offers no format for this window's surface",
                adapter.get_info().name
            )
        })?
    };
    let config = SurfaceConfiguration {
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_DST,
        format,
        width,
        height,
        // Vsync on unless the app turned it off (#2095).
        present_mode: choose_present_mode(crate::window::vsync_requested(), &caps.present_modes),
        desired_maximum_frame_latency: 2,
        alpha_mode,
        view_formats: vec![],
        color_space: wgpu::SurfaceColorSpace::Auto,
    };
    Ok((config, caps.present_modes))
}

/// The configuration a presenter with no surface keeps: `format` and the
/// size its UI texture is rendered at, opaque, `Fifo`. Replaced by the
/// window's own when [`WindowPresenter::attach`](super::WindowPresenter::attach) gives it a surface.
pub(crate) fn detached_configuration(
    format: TextureFormat,
    width: u32,
    height: u32,
) -> SurfaceConfiguration {
    SurfaceConfiguration {
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_DST,
        format,
        width,
        height,
        present_mode: PresentMode::Fifo,
        desired_maximum_frame_latency: 2,
        alpha_mode: wgpu::CompositeAlphaMode::Opaque,
        view_formats: vec![],
        color_space: wgpu::SurfaceColorSpace::Auto,
    }
}
