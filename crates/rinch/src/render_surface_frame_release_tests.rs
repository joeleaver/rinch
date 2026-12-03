//! What keeps a drawn image's pixels alive on the GPU path, on a real device.
//!
//! Vello's image atlas used to keep every image it had drawn (the `ImageData`,
//! and so the pixel buffer, in its resident map, and the last uploads in its
//! upload and pending lists) for as long as the image stayed resident: a
//! `RenderSurface` frame or a picture rinch had let go of stayed in memory
//! until the atlas needed the space or the renderer was dropped. The fork's
//! atlas keeps only the blob id and its place (`docs/internals/app-and-windows.md`,
//! "Vello Fork"). These pin that with the renderer alive.
use super::compositor_routing_tests::{
    paint_like_paint_gpu, presenting_lock, surface_app, test_gpu, vello_renderer,
};
use super::*;
use vello::peniko::{Blob, ImageAlphaType, ImageBrush, ImageData, ImageFormat};

const SIZE: (u32, u32) = (400, 300);

/// Renders `scene` with `vello` into a fresh target, as a window's frame does.
fn render_scene(vello: &mut vello::Renderer, scene: &vello::Scene) {
    let gpu = test_gpu();
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: SIZE.0,
            height: SIZE.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    vello
        .render_to_texture(
            &gpu.device,
            &gpu.queue,
            scene,
            &view,
            &vello::RenderParams {
                base_color: vello::peniko::Color::WHITE,
                width: SIZE.0,
                height: SIZE.1,
                antialiasing_method: crate::gpu_antialiasing::scene_aa(),
            },
        )
        .expect("render");
}

/// How many images `scene` draws.
fn images_in(scene: &vello::Scene) -> usize {
    scene
        .encoding()
        .resources
        .patches
        .iter()
        .filter(|patch| matches!(patch, vello::low_level::vello_encoding::Patch::Image { .. }))
        .count()
}

/// Paints `app` as the GPU window does (its surfaces' frames handed to the
/// paint) and renders the scene; returns how many images it drew.
fn render_app(app: &mut crate::app::RinchApp, vello: &mut vello::Renderer) -> usize {
    let surfaces = paint_like_paint_gpu(app, 1.0);
    let pixels = collect_surface_pixels_by_id(&surfaces);
    if !pixels.is_empty() {
        rinch_dom::paint::set_surface_pixels(Some(pixels));
    }
    app.request_repaint();
    let scene = app.build_scene(1.0, SIZE).clone();
    rinch_dom::paint::set_surface_pixels(None);
    render_scene(vello, &scene);
    images_in(&scene)
}

/// A `RenderSurface`'s frame, drawn on the GPU path, is held after unmount
/// by its handle alone: the renderer that drew it, still alive and drawing,
/// keeps none of it (it kept three references: its resident map, its upload
/// list and its pending list).
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_an_unmounted_surface_frame_is_held_by_its_handle_alone() {
    let _presenting = presenting_lock();
    crate::shell::renderer::set_gpu_presenting(true);
    let mut vello = vello_renderer();
    let surface = create_render_surface();
    surface.set_render_callback(|writer, w, h| {
        writer.submit_frame(&[255, 0, 0, 255].repeat((w * h) as usize), w, h)
    });
    let mut app = surface_app(
        &surface,
        "position: absolute; left: 50px; top: 50px; width: 100px; height: 60px;",
    );
    assert_eq!(
        render_app(&mut app, &mut vello),
        1,
        "the frame was not drawn"
    );
    let frame = Arc::downgrade(&surface.buffer.lock().unwrap().pixels);

    unregister_render_surface(surface.id());
    drop(app);
    let mut other =
        crate::app::RinchApp::new(|scope: &mut RenderScope| scope.create_element("div"));
    other.mount_component(SIZE.0 as f32, SIZE.1 as f32);
    render_app(&mut other, &mut vello);

    assert_eq!(
        frame.strong_count(),
        1,
        "something besides the surface's handle holds its frame"
    );
    drop(surface);
    assert_eq!(frame.strong_count(), 0);
    drop(vello);
    crate::shell::renderer::set_gpu_presenting(false);
}

/// Any image Vello draws (a picture's blob as much as a frame's): once the
/// scene that drew it is gone, the renderer holds none of its pixels, after
/// its first upload and after a draw that found it resident.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_vello_keeps_no_image_it_drew() {
    let mut vello = vello_renderer();
    let pixels = Arc::new([0_u8, 0, 255, 255].repeat(64 * 64));
    let image = ImageData {
        data: Blob::new(pixels.clone()),
        format: ImageFormat::Rgba8,
        alpha_type: ImageAlphaType::Alpha,
        width: 64,
        height: 64,
    };
    for _ in 0..2 {
        let mut scene = vello::Scene::new();
        scene.draw_image(
            &ImageBrush::new(image.clone()),
            vello::kurbo::Affine::IDENTITY,
        );
        assert_eq!(images_in(&scene), 1);
        render_scene(&mut vello, &scene);
        drop(scene);
        assert_eq!(Arc::strong_count(&pixels), 2, "the renderer kept the image");
    }
    drop(image);
    assert_eq!(Arc::strong_count(&pixels), 1);
}
