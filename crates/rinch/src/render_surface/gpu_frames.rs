//! GPU frames: texture readback, texture sources, and drawing the GPU render
//! callback's frames into the shared atlas.

use super::*;

/// Read back GPU textures to CPU pixel buffers for inline-paint surfaces.
///
/// For each RenderSurface component with a GPU texture source, copies the
/// texture to a staging buffer, maps it, and stores the pixels in the
/// surface's CPU buffer. After this, `collect_surface_pixels_by_id(&registered_surface_ids())` will
/// include these surfaces.
///
/// Non-inline surfaces (video, GameViewport) are skipped — they use the
/// compositor path which reads the texture directly.
///
/// Only the surfaces in `ids`, the painting window's
/// (`RinchApp::window_surface_ids`,
/// #2416): another window's are left, flags and frames, for its own paint.
///
/// Nothing is read from a lost device (#1788), nor waited for on one lost by
/// a copy made here.
#[cfg(feature = "gpu-renderer")]
pub fn readback_gpu_textures(ids: &[usize]) {
    let Some(gpu) = crate::shell::desktop::gpu_handle() else {
        return;
    };
    readback_on(&gpu, ids);
}

/// [`readback_gpu_textures`] on the published device, `gpu`.
#[cfg(feature = "gpu-renderer")]
pub(super) fn readback_on(gpu: &crate::shell::desktop::GpuHandle, ids: &[usize]) {
    // Only inline surfaces (RenderSurface components). Collected first: letting
    // go of a texture calls the app, which may use the registry.
    let surfaces: Vec<RenderSurfaceHandle> = SURFACE_REGISTRY.with(|reg| {
        reg.borrow()
            .iter()
            .filter(|s| ids.contains(&s.id) && is_inline_surface(s) && s.texture_slot.has_texture())
            .cloned()
            .collect()
    });
    for surface in surfaces {
        if gpu.life.is_lost() {
            return;
        }
        // Held, not locked: a producer publishes meanwhile without waiting.
        let Some(ts) = surface.texture_slot.hold() else {
            continue;
        };

        let width = ts.width;
        let height = ts.height;
        if width == 0 || height == 0 {
            continue;
        }

        // Compute row alignment: wgpu requires bytes_per_row aligned to 256
        let bytes_per_pixel = 4u32;
        let unpadded_row = width * bytes_per_pixel;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_row = unpadded_row.div_ceil(align) * align;

        let buffer_size = (padded_row * height) as u64;
        let staging = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("rinch_surface_readback"),
            size: buffer_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("rinch_surface_readback"),
            });

        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &ts.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );

        #[cfg(test)]
        read_probe::at(read_probe::Point::Held);
        crate::gpu_submit::submit(&gpu.queue, Some(encoder.finish()));
        // The read is submitted: the texture may come free, before the wait.
        drop(ts);
        #[cfg(test)]
        read_probe::at(read_probe::Point::Submitted);

        // Map the buffer synchronously
        let buffer_slice = staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        buffer_slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        // On a device lost by now the answer may never come: `recv` below
        // would block for good.
        let wait = wgpu::PollType::wait_indefinitely();
        let Some(Ok(_)) = gpu.life.poll(&gpu.device, wait) else {
            continue;
        };

        if rx.recv().ok().and_then(|r| r.ok()).is_some() {
            let data = buffer_slice
                .get_mapped_range()
                .expect("the buffer is mapped");

            // Copy to the surface's CPU buffer, stripping row padding
            let mut pixels = Vec::with_capacity((width * height * bytes_per_pixel) as usize);
            for row in 0..height {
                let start = (row * padded_row) as usize;
                let end = start + unpadded_row as usize;
                pixels.extend_from_slice(&data[start..end]);
            }
            drop(data);
            staging.unmap();

            // Store in the CPU buffer
            let mut buf = surface.buffer.lock().unwrap();
            buf.pixels = Arc::new(pixels);
            buf.width = width;
            buf.height = height;
            buf.serial += 1;
            buf.opaque = false; // a texture's alpha is not inspected
            // Mark as needing redraw so collect_surface_pixels_by_id picks it up
            surface.needs_redraw.store(true, Ordering::Release);
        }
    }
}

/// Collect GPU texture sources with surface ID, viewport name, and inline flag.
///
/// Returns `(id, viewport_name, is_inline, texture_source_arc)` for each surface
/// with a texture source set. The compositor reads the `TextureView` directly:
/// no pixel upload needed. Each source is the surface's newest texture as of this
/// call and holds it: keep it until the submission that reads it has been made.
/// Clears dirty flags as a side effect.
///
/// Only the surfaces in `ids`, the painting window's
/// (`RinchApp::window_surface_ids`,
/// #2416): another window's are left, flags and frames, for its own paint.
#[cfg(feature = "gpu-renderer")]
#[allow(clippy::type_complexity)]
pub fn collect_texture_sources(
    ids: &[usize],
) -> Vec<(usize, String, bool, Arc<Mutex<Option<TextureSource>>>)> {
    SURFACE_REGISTRY.with(|reg| {
        let reg = reg.borrow();
        let mut sources = Vec::new();
        for surface in reg.iter() {
            if !ids.contains(&surface.id) {
                continue;
            }
            if let Some(source) = surface.texture_slot.hold() {
                surface.needs_redraw.store(false, Ordering::Release);
                sources.push((
                    surface.id,
                    surface.viewport_name.clone(),
                    is_inline_surface(surface),
                    Arc::new(Mutex::new(Some(source))),
                ));
            }
        }
        sources
    })
}

/// The newest textures of the inline surfaces among `ids` that a window with a
/// presenter thread draws as they are ([`draws_as_image`], #3894), each with
/// whether it is new since the last collection. Keep them until what reads
/// them is submitted.
#[cfg(feature = "gpu-renderer")]
pub(crate) fn collect_registered_images(ids: &[usize]) -> Vec<(usize, TextureSource, bool)> {
    SURFACE_REGISTRY.with(|reg| {
        reg.borrow()
            .iter()
            .filter(|s| ids.contains(&s.id) && is_inline_surface(s))
            .filter(|s| matches!(surface_route(s, true), SurfaceRoute::Pixels))
            .filter_map(|s| {
                // Before the hold: a texture that comes in between is new
                // again at the next paint.
                let fresh = s.needs_redraw.swap(false, Ordering::AcqRel);
                let held = s.texture_slot.hold();
                let draws = held.filter(|t| draws_as_image(&t.texture));
                if draws.is_none() && fresh {
                    s.needs_redraw.store(true, Ordering::Release);
                }
                Some((s.id, draws?, fresh))
            })
            .collect()
    })
}

/// Why surface `id` takes a paint for each frame wherever it is: what draws
/// it, or what its newest frame is. `max_side`: the largest a texture can be.
#[cfg(feature = "gpu-renderer")]
pub(crate) fn needs_paint(id: usize, max_side: u32) -> Option<InSceneReason> {
    SURFACE_REGISTRY.with(|reg| {
        let reg = reg.borrow();
        let surface = reg.iter().find(|s| s.id == id)?;
        if surface.gpu_render_callback.borrow().is_some()
            || surface.render_callback.borrow().is_some()
        {
            return Some(InSceneReason::RenderCallback);
        }
        let inline = is_inline_surface(surface);
        let suits = match surface
            .texture_slot
            .newest_is(|texture| !inline || draws_as_image(texture))
        {
            Some(suits) => suits,
            None => {
                let buf = surface.buffer.lock().unwrap();
                if buf.pixels.is_empty() {
                    return Some(InSceneReason::NoFrame);
                }
                let side = 1..=max_side;
                side.contains(&buf.width) && side.contains(&buf.height)
            }
        };
        (!suits).then_some(InSceneReason::UnsuitableFrame)
    })
}

/// The texture slot of surface `id`, for the frames that place it (#3894).
#[cfg(feature = "gpu-renderer")]
pub(crate) fn texture_slot_of(id: usize) -> Option<Arc<super::TextureSlot>> {
    SURFACE_REGISTRY.with(|reg| {
        let reg = reg.borrow();
        let surface = reg.iter().find(|s| s.id == id)?;
        Some(surface.texture_slot.shared())
    })
}

/// The side of Vello's image atlas: one square texture that holds every image
/// a scene draws (`vello_encoding`'s `MAX_ATLAS_SIZE`). An image it cannot
/// place is silently not drawn.
#[cfg(feature = "gpu-renderer")]
pub const VELLO_ATLAS_SIDE: u32 = 8192;

/// The share of the atlas the GPU frames of one paint may take together: half
/// of it, leaving the rest for the page's own images and for packing slack.
#[cfg(feature = "gpu-renderer")]
pub(super) const GPU_FRAME_ATLAS_BUDGET: f64 =
    (VELLO_ATLAS_SIDE as f64) * (VELLO_ATLAS_SIDE as f64) / 2.0;

/// A surface's GPU target size before the atlas share: its layout size,
/// scaled down (aspect kept) so neither side passes the device's
/// `max_texture_dimension_2d` or the atlas side. The compositor of the scene
/// scales a smaller frame up into the surface's box.
#[cfg(feature = "gpu-renderer")]
pub(super) fn gpu_target_size((w, h): (u32, u32), device_max: u32) -> (u32, u32) {
    scale_to_fit((w, h), device_max.min(VELLO_ATLAS_SIDE))
}

/// The one scale every GPU frame of a paint is drawn at so that together they
/// fit [`GPU_FRAME_ATLAS_BUDGET`]: 1 while they fit, else the square root of
/// budget over total (each frame keeps its aspect, all shrink alike).
#[cfg(feature = "gpu-renderer")]
pub(super) fn gpu_atlas_scale(sizes: impl Iterator<Item = (u32, u32)>) -> f64 {
    let total: f64 = sizes.map(|(w, h)| w as f64 * h as f64).sum();
    if total <= GPU_FRAME_ATLAS_BUDGET {
        return 1.0;
    }
    warn_once(
        &GPU_FRAME_ATLAS_WARNED,
        format_args!(
            "RenderSurface GPU frames of {total:.0} px together are past the image atlas's \
             share ({GPU_FRAME_ATLAS_BUDGET:.0} px); they are drawn smaller, scaled up"
        ),
    );
    (GPU_FRAME_ATLAS_BUDGET / total).sqrt()
}

#[cfg(feature = "gpu-renderer")]
static GPU_FRAME_ATLAS_WARNED: AtomicBool = AtomicBool::new(false);

/// Run a surface's GPU render callback into its target, allocating the
/// target on `gpu`'s device at `w`×`h` when it has none of that size. The
/// target is the surface's own (`gpu_target`), never the app's
/// `texture_slot`.
#[cfg(feature = "gpu-renderer")]
pub(super) fn draw_gpu_frame(
    surface: &RenderSurfaceHandle,
    gpu: &crate::shell::desktop::GpuHandle,
    w: u32,
    h: u32,
) {
    let fits = surface.gpu_target.borrow().as_ref().is_some_and(|t| {
        (t.texture.width(), t.texture.height()) == (w, h) && t.generation == gpu.generation()
    });
    if !fits {
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rinch render surface"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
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
        *surface.gpu_target.borrow_mut() = Some(GpuTarget {
            texture,
            view,
            generation: gpu.generation(),
        });
    }
    // Clones of the texture and view (reference-counted handles), so the
    // callback runs with no borrow of the target held.
    let (texture, view) = {
        let t = surface.gpu_target.borrow();
        let t = t.as_ref().expect("allocated above");
        (t.texture.clone(), t.view.clone())
    };
    let frame = GpuSurfaceFrame {
        device: &gpu.device,
        queue: &gpu.queue,
        texture: &texture,
        target: &view,
        format: DESKTOP_GPU_FRAME_FORMAT,
        size: (w, h),
        generation: gpu.generation(),
    };
    if let Some(callback) = surface.gpu_render_callback.borrow_mut().as_mut() {
        // What it submits, no surface is configured under (#3891).
        let _guard = crate::gpu_submit_guard();
        callback(&frame);
    }
    surface.gpu_frame_fresh.set(true);
}

/// What a GPU frame's texture can be used for. `COPY_SRC`: Vello copies the
/// frame into its image atlas.
#[cfg(feature = "gpu-renderer")]
pub(crate) const GPU_FRAME_USAGES: wgpu::TextureUsages = wgpu::TextureUsages::RENDER_ATTACHMENT
    .union(wgpu::TextureUsages::TEXTURE_BINDING)
    .union(wgpu::TextureUsages::COPY_SRC)
    .union(wgpu::TextureUsages::COPY_DST);

/// A surface's GPU target: the texture its GPU render callback draws into.
#[cfg(feature = "gpu-renderer")]
pub(crate) struct GpuTarget {
    pub(crate) texture: wgpu::Texture,
    view: wgpu::TextureView,
    /// The generation of the device it was made on (#1788).
    pub(crate) generation: u64,
}

/// The GPU frames to draw in this paint's scene (#1768): every registered
/// surface whose route is a GPU image and that has drawn a frame, with its
/// target texture, and whether it drew since the last collection (those are
/// the paint's damage). Only the desktop GPU window draws them.
///
/// Only the surfaces in `ids`, the painting window's
/// (`RinchApp::window_surface_ids`,
/// #2416): another window's are left, flags and frames, for its own paint.
#[cfg(feature = "gpu-renderer")]
pub fn collect_gpu_surface_frames(ids: &[usize]) -> Vec<(usize, wgpu::Texture, bool)> {
    SURFACE_REGISTRY.with(|reg| {
        reg.borrow()
            .iter()
            .filter(|s| ids.contains(&s.id))
            .filter(|s| matches!(surface_route(s, true), SurfaceRoute::GpuImage(_)))
            .filter_map(|s| {
                let target = s.gpu_target.borrow();
                // Not one of a replaced device (#1788): it is drawn again first.
                let target = target
                    .as_ref()
                    .filter(|t| made_on_current_device(t.generation))?;
                Some((
                    s.id,
                    target.texture.clone(),
                    s.gpu_frame_fresh.replace(false),
                ))
            })
            .collect()
    })
}

/// Drop every surface's GPU resources, made on a device that is being
/// replaced (#1788): each GPU render callback's target (a surface with a GPU
/// callback is handed a new one on the new device, and a frame, at its next
/// paint: a missing target is a resize) and each texture registered through
/// [`GpuTextureRegistrar::set_texture_source`] (the app registers one made on
/// the new device; until then the surface shows no texture). Drawing either on
/// the new device would be a validation error. The textures leave every
/// surface's slot, mounted or not, and the published ones come back from
/// `take_free`. The targets are only the mounted surfaces'; an unmounted one's,
/// and a texture a render thread registers after this, carry the generation
/// they were made on and are dropped where they would be used
/// ([`made_on_current_device`]).
#[cfg(feature = "gpu-renderer")]
pub(crate) fn forget_gpu_device() {
    SURFACE_REGISTRY.with(|reg| {
        for surface in reg.borrow().iter() {
            *surface.gpu_target.borrow_mut() = None;
            surface.gpu_frame_fresh.set(false);
        }
    });
    drop_lost_textures();
}
