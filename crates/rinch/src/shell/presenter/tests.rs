//! #3894, stage P1: what is painted and what is presented are apart.

use std::path::Path;
use std::sync::Arc;

use peniko::kurbo::{Affine, Rect};
use rinch_dom::paint::slicing::{SliceCoverage, SurfaceSlice};
use vello::Scene;
use wgpu::{Texture, TextureFormat, TextureUsages};

use crate::app::GpuFrame;
use crate::shell::desktop::WgpuRenderer;
use crate::shell::split_frame::SplitChange;

/// A desktop window's surface is configured, acquired from and presented in
/// this module alone (the event thread makes it: `event_host::platform`).
/// Android and the web have loops of their own, and `gpu_submit` is the gate
/// every configure goes through (#3891; its own test looks for a configure
/// past it).
#[test]
fn only_the_presenter_touches_a_windows_surface() {
    const CALLS: [&str; 5] = [
        ".get_capabilities(",
        ".get_current_texture(",
        "gpu_submit::configure(",
        "queue.present(",
        "queue().present(",
    ];
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    crate::device_life::sources(&src, &mut files);
    let (mut strays, mut here) = (Vec::new(), [0; CALLS.len()]);
    for file in files {
        let path = file.strip_prefix(&src).unwrap();
        let others = ["shell/android_runtime", "web_gpu.rs", "gpu_submit.rs"];
        if others.iter().any(|o| path.starts_with(o)) {
            continue;
        }
        let code: String = std::fs::read_to_string(&file)
            .unwrap()
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .flat_map(str::split_whitespace)
            .collect();
        for (n, call) in CALLS.iter().enumerate() {
            let found = code.matches(call).count();
            if path.starts_with("shell/presenter") {
                here[n] += found;
            } else if found > 0 {
                strays.push(format!("{}: {call}", path.display()));
            }
        }
    }
    assert!(strays.is_empty(), "outside the presenter: {strays:#?}");
    // The spellings looked for are the ones in use.
    assert_eq!(here, [1, 1, 1, 1, 0], "{CALLS:?}");
}

const SIZE: u32 = 64;
const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

fn filled(rect: Rect, [r, g, b, _]: [u8; 4]) -> Scene {
    let mut scene = Scene::new();
    let color = peniko::Color::from_rgb8(r, g, b);
    scene.fill(peniko::Fill::NonZero, Affine::IDENTITY, color, None, &rect);
    scene
}

/// Surface 1 split at the window's top left, 8 x 8, with `above` over it.
fn split(above: Option<Scene>) -> SplitChange {
    let rect = || SliceCoverage::Rect([0, 0, 8, 8]);
    SplitChange {
        drop: vec![1],
        all: false,
        add: vec![SurfaceSlice {
            surface_id: 1,
            region: (0, 0, 8, 8),
            above_in: above,
            above_out: None,
            own: rect(),
            ancestors: rect(),
            device_from_image: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            extents: (8, 8),
            straight_alpha: false,
            tainted: false,
            ink: Rect::new(0.0, 0.0, 8.0, 8.0),
            base: None,
        }],
    }
}

/// The renderer's frames reach the presenter whole, a split surface and its
/// slices included, and a frame already made keeps showing its own slices
/// when the window has replaced them.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_a_frame_keeps_the_slices_it_was_made_with_3894() {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    let (device, queue) = (Arc::new(device), Arc::new(queue));
    let format = TextureFormat::Rgba8Unorm;
    let texture = |size: u32, usage| {
        device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
    };
    let mut r = WgpuRenderer::offscreen(device.clone(), queue.clone(), SIZE, SIZE, format);
    r.presenter.stand_in = Some(Vec::new());
    r.presenter.pacing.gate.by_callbacks = true;
    let life = r.life.clone();
    let pixel = |t: &Texture, x: usize, y: usize| -> [u8; 4] {
        let rgba = crate::shell::screenshot::capture_live_texture_rgba(
            &life, &device, &queue, t, SIZE, SIZE, format,
        )
        .unwrap();
        let at = (y * SIZE as usize + x) * 4;
        rgba[at..at + 4].try_into().unwrap()
    };

    let surface = texture(
        8,
        TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST | TextureUsages::COPY_SRC,
    );
    queue.write_texture(
        surface.as_image_copy(),
        &GREEN.repeat(64),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(32),
            rows_per_image: None,
        },
        surface.size(),
    );
    r.sync_surface_images([(1, surface)].into_iter());
    r.apply_split(split(None)).unwrap();
    let ui = filled(Rect::new(0.0, 0.0, 64.0, 64.0), RED);
    r.paint_frame(GpuFrame::Full(&ui), false).unwrap();
    assert!(r.presented && !r.held);
    let shown = r.presenter.stand_in.as_ref().unwrap()[0].clone();
    assert_eq!(pixel(&shown, 4, 4), GREEN, "the split surface");
    assert_eq!(pixel(&shown, 40, 40), RED, "the UI");

    // The presenter's answer comes back: held, then presented.
    r.paint_frame(GpuFrame::Unchanged, false).unwrap();
    assert!(r.held && !r.presented);
    r.presenter.pacing.gate.callback_arrived();

    let earlier = r.ui_frame(peniko::Color::WHITE);
    let blue = filled(Rect::new(0.0, 0.0, 8.0, 8.0), BLUE);
    r.apply_split(split(Some(blue))).unwrap();
    r.paint_frame(GpuFrame::Unchanged, false).unwrap();
    assert!(r.presented && !r.held);
    let shown = r.presenter.stand_in.as_ref().unwrap()[1].clone();
    assert_eq!(pixel(&shown, 4, 4), BLUE, "the new slice");

    let target = texture(
        SIZE,
        TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_DST | TextureUsages::COPY_SRC,
    );
    let encoder = device.create_command_encoder(&Default::default());
    let _ = r.presenter.compose_into(encoder, &target, &earlier);
    assert_eq!(pixel(&target, 4, 4), GREEN, "the slice it was made with");
}

/// A video frame's texture is written again only once no frame on its way to
/// the screen shows it (#3894).
#[test]
fn a_video_texture_a_frame_shows_is_not_written() {
    let gpu = crate::render_surface::free_answers_3894_tests::noop_gpu();
    let format = TextureFormat::Rgba8Unorm;
    let mut r = WgpuRenderer::offscreen(gpu.device.clone(), gpu.queue.clone(), SIZE, SIZE, format);
    r.apply_split(split(None)).unwrap();
    let pixels = Arc::new(vec![0; 8 * 8 * 4]);
    let mut upload = |fresh| {
        let frame = crate::shell::base_fallback::pending_base_frame(1, &pixels, (8, 8), fresh);
        r.split
            .upload_split_frames(&gpu.device, &gpu.queue, vec![frame]);
        r.split.snapshot(Default::default())
    };
    let first = upload(true);
    let same = upload(false);
    assert!(first.pixels_of(1).is_some());
    assert!(first.pixels_of(1) == same.pixels_of(1), "nothing new");
    let second = upload(true);
    assert!(second.pixels_of(1) != first.pixels_of(1), "it is shown");
    let shown = first.pixels_of(1).cloned();
    drop((first, same));
    let third = upload(true);
    assert!(third.pixels_of(1) == shown.as_ref(), "free again");
    drop((second, third));
    let texture = upload(true).pixels_of(1).cloned();
    assert!(texture == upload(true).pixels_of(1).cloned(), "in place");
}
