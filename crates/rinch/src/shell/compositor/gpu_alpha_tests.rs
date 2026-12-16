//! Real GPU fixtures for the present passes (#1523). They need an
//! adapter, so they are `#[ignore]`d: run them with
//! `cargo test -p rinch --features gpu --lib -- --ignored gpu_alpha`.
use super::*;
use vello::kurbo::{Affine, Rect};
use vello::peniko::{Color, Fill};
use wgpu::{Queue, Texture, TextureViewDescriptor};

const W: u32 = 8;
const H: u32 = 4;

fn device() -> (Device, Queue) {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::default(),
        compatible_surface: None,
        force_fallback_adapter: false,
        apply_limit_buckets: false,
    }))
    .expect("a GPU adapter (these fixtures are #[ignore]d for hosts without one)");
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
        .expect("a device")
}

fn texture(device: &Device, format: TextureFormat, usage: wgpu::TextureUsages) -> Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("gpu_alpha_tests"),
        size: wgpu::Extent3d {
            width: W,
            height: H,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

/// Vello's straight-alpha output for a frame whose left half is
/// `rgba(255, 255, 255, 0.5)` and right half unpainted, over a
/// transparent base: what a transparent window renders.
fn vello_frame(device: &Device, queue: &Queue) -> Texture {
    let target = texture(
        device,
        TextureFormat::Rgba8Unorm,
        wgpu::TextureUsages::STORAGE_BINDING
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
    );
    let mut renderer = renderer(device);
    let mut scene = vello::Scene::new();
    scene.fill(
        Fill::NonZero,
        Affine::IDENTITY,
        Color::new([1.0, 1.0, 1.0, 0.5]),
        None,
        &Rect::new(0.0, 0.0, (W / 2) as f64, H as f64),
    );
    render(device, queue, &mut renderer, &target, &scene);
    target
}

fn renderer(device: &Device) -> vello::Renderer {
    vello::Renderer::new(
        device,
        vello::RendererOptions {
            antialiasing_support: vello::AaSupport::area_only(),
            use_cpu: false,
            num_init_threads: None,
            pipeline_cache: None,
        },
    )
    .expect("vello")
}

fn render(
    device: &Device,
    queue: &Queue,
    renderer: &mut vello::Renderer,
    target: &Texture,
    scene: &vello::Scene,
) {
    render_over(device, queue, renderer, target, scene, Color::TRANSPARENT);
}

fn render_over(
    device: &Device,
    queue: &Queue,
    renderer: &mut vello::Renderer,
    target: &Texture,
    scene: &vello::Scene,
    base_color: Color,
) {
    let view = target.create_view(&TextureViewDescriptor::default());
    renderer
        .render_to_texture(
            device,
            queue,
            scene,
            &view,
            &vello::RenderParams {
                base_color,
                width: W,
                height: H,
                antialiasing_method: vello::AaConfig::Area,
            },
        )
        .expect("render");
}

/// Read `texture` back as RGBA8 rows (no padding: `W * 4` = 32 bytes,
/// padded to wgpu's 256-byte row alignment).
fn read(device: &Device, queue: &Queue, texture: &Texture) -> Vec<[u8; 4]> {
    let row = 256u32;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (row * H) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(H),
            },
        },
        wgpu::Extent3d {
            width: W,
            height: H,
            depth_or_array_layers: 1,
        },
    );
    queue.submit(Some(encoder.finish()));
    buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let data = buffer
        .slice(..)
        .get_mapped_range()
        .expect("the buffer is mapped");
    (0..H)
        .flat_map(|y| {
            let data = &data;
            (0..W).map(move |x| {
                let i = (y * row + x * 4) as usize;
                [data[i], data[i + 1], data[i + 2], data[i + 3]]
            })
        })
        .collect()
}

fn present(alpha: PresentAlpha) -> Vec<[u8; 4]> {
    let (device, queue) = device();
    let frame = vello_frame(&device, &queue);
    let compositor = LayerCompositor::new(&device, TextureFormat::Rgba8Unorm);
    let surface = texture(
        &device,
        TextureFormat::Rgba8Unorm,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
    );
    let view = surface.create_view(&TextureViewDescriptor::default());
    let mut encoder = device.create_command_encoder(&Default::default());
    compositor.present(&device, &mut encoder, &frame, &view, alpha);
    queue.submit(Some(encoder.finish()));
    read(&device, &queue, &surface)
}

fn near(a: [u8; 4], b: [u8; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 1)
}

/// 50% white over a transparent window reaches a `PreMultiplied`
/// surface as `(128, 128, 128, 128)`, what the software renderer and a
/// browser composite (over green: `(128, 228, 128)`). The straight copy
/// it replaces handed over `(255, 255, 255, 128)`, which KWin showed as
/// opaque white; the unpainted half stays `(0, 0, 0, 0)`.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_alpha_premultiply_on_present() {
    let px = present(PresentAlpha::Premultiply);
    assert!(near(px[0], [128, 128, 128, 128]), "painted: {:?}", px[0]);
    assert_eq!(px[W as usize - 1], [0, 0, 0, 0], "unpainted");
    let straight = present(PresentAlpha::Straight);
    assert!(
        near(straight[0], [255, 255, 255, 128]),
        "Vello's own output is straight: {:?}",
        straight[0]
    );
}

/// A UI pixel blended over an opaque green layer comes out as the
/// browser's `(128, 228, 128)`: `fs_ui` premultiplies Vello's straight
/// output before the `One, OneMinusSrcAlpha` blend (it added the
/// straight colour and saturated to `(255, 255, 255)`).
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_alpha_ui_over_a_layer() {
    let (device, queue) = device();
    let frame = vello_frame(&device, &queue);
    let compositor = LayerCompositor::new(&device, TextureFormat::Rgba8Unorm);
    let target = texture(
        &device,
        TextureFormat::Rgba8Unorm,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
    );
    let view = target.create_view(&TextureViewDescriptor::default());
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let _clear = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.0,
                        g: 200.0 / 255.0,
                        b: 0.0,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
    }
    compositor.overlay_ui(&device, &mut encoder, &frame, &view);
    queue.submit(Some(encoder.finish()));
    let px = read(&device, &queue, &target);
    assert!(near(px[0], [128, 228, 128, 255]), "over green: {:?}", px[0]);
    assert_eq!(px[W as usize - 1], [0, 200, 0, 255], "unpainted: the layer");

    // And the composited (premultiplied) pixels made straight again for
    // a `PostMultiplied` surface.
    let post = texture(
        &device,
        TextureFormat::Rgba8Unorm,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
    );
    let post_view = post.create_view(&TextureViewDescriptor::default());
    let premultiplied = present_into(
        &device,
        &queue,
        &compositor,
        &frame,
        PresentAlpha::Premultiply,
    );
    let mut encoder = device.create_command_encoder(&Default::default());
    compositor.present(
        &device,
        &mut encoder,
        &premultiplied,
        &post_view,
        PresentAlpha::Unpremultiply,
    );
    queue.submit(Some(encoder.finish()));
    let px = read(&device, &queue, &post);
    assert!(near(px[0], [255, 255, 255, 128]), "round trip: {:?}", px[0]);
    assert_eq!(px[W as usize - 1], [0, 0, 0, 0]);
}

/// #1774: a zero-copy GPU texture layer in an **opaque** window shows
/// through the UI's hole. The window's present path, step by step: Vello
/// renders the UI over the base colour `WgpuRenderer` picks
/// (`ui_base_color`, here with only a GPU layer), the layer is blitted into
/// the right half over the window's white base, and the UI is blended on
/// top. The UI paints blue in column 0 and nothing over the hole. The UI
/// was rendered over opaque white whenever no *CPU* layer was present, so
/// the hole came out white whatever the layer held.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_alpha_a_gpu_layer_shows_in_an_opaque_window_1774() {
    let (device, queue) = device();
    let window_base = Color::WHITE; // an opaque window's base
    let usage = wgpu::TextureUsages::STORAGE_BINDING
        | wgpu::TextureUsages::TEXTURE_BINDING
        | wgpu::TextureUsages::COPY_SRC;

    // The UI: an opaque blue column 0, nothing elsewhere.
    let ui = texture(&device, TextureFormat::Rgba8Unorm, usage);
    let mut scene = vello::Scene::new();
    scene.fill(
        Fill::NonZero,
        Affine::IDENTITY,
        Color::new([0.0, 0.0, 1.0, 1.0]),
        None,
        &Rect::new(0.0, 0.0, 1.0, H as f64),
    );
    let base = crate::shell::desktop::ui_base_color(window_base, false, true);
    render_over(&device, &queue, &mut renderer(&device), &ui, &scene, base);

    // The app's layer: all red.
    let layer = texture(
        &device,
        TextureFormat::Rgba8Unorm,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
    );
    let layer_view = layer.create_view(&TextureViewDescriptor::default());
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let _clear = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &layer_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::RED),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
    }

    let compositor = LayerCompositor::new(&device, TextureFormat::Rgba8Unorm);
    let target = texture(
        &device,
        TextureFormat::Rgba8Unorm,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
    );
    let view = target.create_view(&TextureViewDescriptor::default());
    compositor.blit_layer_view(
        &device,
        &queue,
        &mut encoder,
        &layer_view,
        &view,
        ((W / 2) as f32, 0.0, (W / 2) as f32, H as f32),
        (W, H),
        Some(wgpu::Color::WHITE),
        [0.0; 4],
        None,
    );
    compositor.overlay_ui(&device, &mut encoder, &ui, &view);
    queue.submit(Some(encoder.finish()));
    let px = read(&device, &queue, &target);
    for y in 0..H as usize {
        let row = &px[y * W as usize..(y + 1) * W as usize];
        assert_eq!(row[0], [0, 0, 255, 255], "row {y}: the UI's own paint");
        assert_eq!(row[2], [255, 255, 255, 255], "row {y}: the window base");
        for (x, p) in row.iter().enumerate().skip((W / 2) as usize) {
            assert_eq!(
                *p,
                [255, 0, 0, 255],
                "row {y} col {x}: the layer, through the hole"
            );
        }
    }
}

fn present_into(
    device: &Device,
    queue: &Queue,
    compositor: &LayerCompositor,
    source: &Texture,
    alpha: PresentAlpha,
) -> Texture {
    let out = texture(
        device,
        TextureFormat::Rgba8Unorm,
        wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::TEXTURE_BINDING,
    );
    let view = out.create_view(&TextureViewDescriptor::default());
    let mut encoder = device.create_command_encoder(&Default::default());
    compositor.present(device, &mut encoder, source, &view, alpha);
    queue.submit(Some(encoder.finish()));
    out
}

/// A 4x2 image of distinct opaque greys.
const TEXELS: [u8; 8] = [10, 200, 40, 250, 120, 0, 230, 70];

/// Render `TEXELS` through `VelloPainter::draw_image` at `transform`
/// and read the target back.
fn vello_image(transform: Affine) -> Vec<[u8; 4]> {
    use rinch_dom::paint::painter::{PaintImage, Painter};
    let (device, queue) = device();
    let target = texture(
        &device,
        TextureFormat::Rgba8Unorm,
        wgpu::TextureUsages::STORAGE_BINDING
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
    );
    let data: Vec<u8> = TEXELS.iter().flat_map(|&g| [g, g, g, 255]).collect();
    let mut painter = rinch_dom::paint::vello_painter::VelloPainter::new();
    painter.draw_image(
        &PaintImage {
            data: &data,
            width: 4,
            height: 2,
            decoded: None,
            frame: None,
            opaque: true,
            sampling: Default::default(),
        },
        transform,
    );
    let mut renderer = renderer(&device);
    render(&device, &queue, &mut renderer, &target, painter.scene());
    read(&device, &queue, &target)
}

/// #1955: stock Vello 0.11 replaced its image atlas on a render whose
/// scene had no image, gradient or glyph run (a solid-colour partial
/// frame), and every image still resident then drew transparent on every
/// later render. The forked `vello_encoding` rinch depends on keeps the atlas.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_alpha_vello_image_survives_a_solid_only_render() {
    use rinch_dom::paint::painter::{PaintImage, Painter};
    let (device, queue) = device();
    let target = texture(
        &device,
        TextureFormat::Rgba8Unorm,
        wgpu::TextureUsages::STORAGE_BINDING
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
    );
    let decoded = rinch_dom::image_cache::DecodedImage::new(
        (0..W * H).flat_map(|_| [255u8, 0, 0, 255]).collect(),
        W,
        H,
    );
    let mut with_image = rinch_dom::paint::vello_painter::VelloPainter::new();
    with_image.draw_image(
        &PaintImage {
            data: &decoded.data,
            width: W,
            height: H,
            decoded: Some(&decoded),
            frame: None,
            opaque: true,
            sampling: Default::default(),
        },
        Affine::IDENTITY,
    );
    let mut solid = rinch_dom::paint::vello_painter::VelloPainter::new();
    solid.fill_color(
        Fill::NonZero,
        Affine::IDENTITY,
        Color::from_rgba8(0, 255, 0, 255),
        &rinch_dom::paint::painter::PaintShape::Rect(Rect::new(0.0, 0.0, 1.0, 1.0)),
    );
    let mut renderer = renderer(&device);
    render(&device, &queue, &mut renderer, &target, with_image.scene());
    let before = read(&device, &queue, &target)[(W + 3) as usize];
    render(&device, &queue, &mut renderer, &target, solid.scene());
    render(&device, &queue, &mut renderer, &target, with_image.scene());
    let after = read(&device, &queue, &target)[(W + 3) as usize];
    assert_eq!(before, [255, 0, 0, 255], "control: the image is drawn");
    assert_eq!(after, before, "the image after a solid-only render");
}

/// #1955 (review of PR #1960): every repaint drew six 2000x2000 images
/// with blobs of their own, as a paint of pixels made per draw does, and
/// as `draw_image` did for every image before it kept one blob per image.
/// Stock Vello 0.11 keeps an image resident for two renders after its
/// last use and the 8192x8192 atlas cannot hold three repaints of these,
/// so two of the six went undrawn every third repaint. The patched
/// `vello_encoding` (the Vello fork rinch depends on) gives an image the current render does
/// not draw up to one that does not fit, and all six draw every time.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_alpha_vello_repaints_keep_every_large_image() {
    use rinch_dom::paint::painter::{PaintImage, Painter};
    const N: u32 = 6;
    const SIDE: u32 = 2000;
    let (device, queue) = device();
    let target = texture(
        &device,
        TextureFormat::Rgba8Unorm,
        wgpu::TextureUsages::STORAGE_BINDING
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
    );
    let data: Vec<u8> = (0..SIDE * SIDE).flat_map(|_| [255u8, 0, 0, 255]).collect();
    let mut renderer = renderer(&device);
    let mut frames = Vec::new();
    for _ in 0..6 {
        let mut painter = rinch_dom::paint::vello_painter::VelloPainter::new();
        for i in 0..N {
            painter.draw_image(
                &PaintImage {
                    data: &data,
                    width: SIDE,
                    height: SIDE,
                    decoded: None,
                    frame: None,
                    opaque: true,
                    sampling: Default::default(),
                },
                Affine::translate((i as f64, 0.0))
                    * Affine::scale_non_uniform(1.0 / SIDE as f64, H as f64 / SIDE as f64),
            );
        }
        render(&device, &queue, &mut renderer, &target, painter.scene());
        let px = read(&device, &queue, &target);
        frames.push(
            (0..N)
                .map(|i| px[(W + i) as usize] == [255, 0, 0, 255])
                .collect::<Vec<_>>(),
        );
    }
    assert!(
        frames.iter().all(|f| f.iter().all(|&drawn| drawn)),
        "an image went undrawn on a repaint (per repaint, per image): {frames:?}"
    );
}

/// #1027: an image at a whole-pixel origin, scale 1, reproduces its
/// texels as tiny-skia does. Vello 0.7 sampled bilinearly from the
/// pixel's corner, so each pixel read half its left/top neighbour
/// (texel 200 came out 105) until the painter moved the sample to the
/// pixel's centre; Vello 0.9+ samples at the centre itself (#1955).
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_alpha_vello_draw_image_at_a_whole_pixel_origin_is_exact() {
    let px = vello_image(Affine::translate((2.0, 1.0)));
    for iy in 0..2u32 {
        for ix in 0..4u32 {
            let got = px[((1 + iy) * W + 2 + ix) as usize];
            let g = TEXELS[(iy * 4 + ix) as usize];
            assert!(
                near(got, [g, g, g, 255]),
                "texel ({ix}, {iy}): {got:?}, want {g}"
            );
        }
    }
}

/// #1027 off the fixed point: at scale 2 each pixel is the bilinear
/// sample at its centre (pixel `x` reads image `(x + 0.5) / 2 - 0.5`).
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_alpha_vello_draw_image_scaled_samples_pixel_centres() {
    let px = vello_image(Affine::scale(2.0));
    let texel = |u: f64, v: f64| {
        let (u, v) = (u.clamp(0.0, 3.0) as usize, v.clamp(0.0, 1.0) as usize);
        TEXELS[v * 4 + u] as f64
    };
    for y in 0..H {
        for x in 0..W {
            let (u, v) = ((x as f64 + 0.5) / 2.0 - 0.5, (y as f64 + 0.5) / 2.0 - 0.5);
            let (u0, v0) = (u.floor(), v.floor());
            let (fu, fv) = (u - u0, v - v0);
            let top = texel(u0, v0) * (1.0 - fu) + texel(u0 + 1.0, v0) * fu;
            let bottom = texel(u0, v0 + 1.0) * (1.0 - fu) + texel(u0 + 1.0, v0 + 1.0) * fu;
            let want = top * (1.0 - fv) + bottom * fv;
            let got = px[(y * W + x) as usize][0] as f64;
            assert!(
                (got - want).abs() <= 1.5,
                "pixel ({x}, {y}): {got}, centre sample {want}"
            );
        }
    }
}
