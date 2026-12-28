use super::*;

/// `renderer::GPU_PRESENTING` is process-global, and two tests below flip
/// it on a `gpu-renderer` build while the other one asks it: each holds this for its
/// whole body, or one reads the other's `true` halfway through.
static PRESENTING: Mutex<()> = Mutex::new(());

pub(crate) fn presenting_lock() -> std::sync::MutexGuard<'static, ()> {
    PRESENTING.lock().unwrap_or_else(|e| e.into_inner())
}

/// #1768: under the software renderer (no GPU compositor) a surface's GPU
/// render callback is not run; its ordinary render callback runs instead,
/// it stays an inline surface, and its element carries no `data-viewport`.
#[cfg(feature = "gpu-renderer")]
#[test]
fn without_a_gpu_compositor_the_gpu_callback_falls_back_to_the_render_callback() {
    let _p = presenting_lock();
    crate::shell::renderer::set_gpu_presenting(false);
    let surface = create_render_surface();
    let (gpu_runs, cpu_runs): (std::rc::Rc<Cell<u32>>, std::rc::Rc<Cell<u32>>) = Default::default();
    {
        let g = gpu_runs.clone();
        surface.set_gpu_render_callback(move |_f| g.set(g.get() + 1));
        let c = cpu_runs.clone();
        surface.set_render_callback(move |_w, _x, _y| c.set(c.get() + 1));
    }
    assert!(!surface.gpu_frames_available());
    mount_render_surface(&surface);
    update_layout_rect_by_id(surface.id(), 0.0, 0.0, 16, 8);
    invoke_render_callbacks_for(&[surface.id()]);
    assert_eq!((gpu_runs.get(), cpu_runs.get()), (0, 1), "the fallback ran");
    assert!(is_inline_surface(&surface), "still painted inline");
    unregister_render_surface(surface.id());
}

/// The desktop GPU paint's surface steps, in `paint_gpu`'s order: size
/// the surfaces (component surfaces from their painted boxes, then named
/// viewports), run the window's callbacks.
///
/// Returns the window's surfaces, the ids `paint_gpu` hands its
/// collectors, so a test with two apps collects only its own (#2416).
#[cfg(feature = "gpu-renderer")]
pub(super) fn paint_like_paint_gpu(app: &mut crate::app::RinchApp, s: f32) -> Vec<usize> {
    app.resolve_and_repaint(400.0, 300.0);
    let ids = app.window_surface_ids(s);
    for name in registered_viewport_names() {
        if let Some(v) = app.viewport_rect(&name) {
            update_layout_size(&name, (v.2 * s) as u32, (v.3 * s) as u32);
            update_layout_position(&name, v.0, v.1);
        }
    }
    invoke_window_render_callbacks(&ids);
    ids
}

#[cfg(feature = "gpu-renderer")]
pub(crate) fn test_gpu() -> &'static crate::shell::desktop::GpuHandle {
    static TEST_GPU: std::sync::OnceLock<crate::shell::desktop::GpuHandle> =
        std::sync::OnceLock::new();
    TEST_GPU.get_or_init(|| {
        crate::shell::desktop::gpu_handle_for_tests(|| {
            let instance = wgpu::Instance::new(
                wgpu::InstanceDescriptor::new_without_display_handle_from_env(),
            );
            let adapter = pollster::block_on(
                instance.request_adapter(&wgpu::RequestAdapterOptions::default()),
            )
            .expect("a GPU adapter");
            let (device, queue) =
                pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                    // For the tests of `paint_gpu_time`.
                    required_features: adapter.features() & wgpu::Features::TIMESTAMP_QUERY,
                    ..Default::default()
                }))
                .expect("a device");
            let handle = crate::shell::desktop::GpuHandle::new(
                Arc::new(device),
                Arc::new(queue),
                Arc::new(adapter),
            );
            (instance, handle)
        })
    })
}

/// An app with one `RenderSurface` in a wrapper of `style`, 400×300.
#[cfg(feature = "gpu-renderer")]
pub(super) fn surface_app(
    surface: &RenderSurfaceHandle,
    style: &'static str,
) -> crate::app::RinchApp {
    let mounted = surface.clone();
    let mut app = crate::app::RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let wrap = scope.create_element("div");
        wrap.set_attribute("style", style);
        let node = RenderSurface {
            surface: Some(mounted.clone()),
            ..Default::default()
        }
        .render(scope, &[]);
        wrap.append_child(&node);
        root.append_child(&wrap);
        root
    });
    app.mount_component(400.0, 300.0);
    app.resolve_and_repaint(400.0, 300.0);
    app
}

#[cfg(feature = "gpu-renderer")]
type Sizes = std::rc::Rc<RefCell<Vec<(u32, u32)>>>;

/// Frame sizes and resize-callback sizes of `surface`.
#[cfg(feature = "gpu-renderer")]
pub(super) fn record(surface: &RenderSurfaceHandle) -> (Sizes, Sizes) {
    let (draws, resizes): (Sizes, Sizes) = Default::default();
    let d = draws.clone();
    surface.set_gpu_render_callback(move |f: &GpuSurfaceFrame<'_>| d.borrow_mut().push(f.size));
    let r = resizes.clone();
    surface.set_resize_callback(move |w, h| r.borrow_mut().push((w, h)));
    (draws, resizes)
}

/// Clear `f`'s target to `rgba` (0–255, premultiplied).
#[cfg(feature = "gpu-renderer")]
pub(crate) fn clear_to(f: &GpuSurfaceFrame<'_>, [r, g, b, a]: [u8; 4]) {
    let mut encoder = f.device.create_command_encoder(&Default::default());
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: None,
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: f.target,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color {
                    r: r as f64 / 255.0,
                    g: g as f64 / 255.0,
                    b: b as f64 / 255.0,
                    a: a as f64 / 255.0,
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
    f.queue.submit(Some(encoder.finish()));
}

/// Paint `app` (400×300 at scale 1) the way the desktop GPU window does —
/// the surface steps, the GPU frames registered with a Vello renderer and
/// handed to paint, the document's scene rendered by that renderer — and
/// read back the pixels at `at`.
#[cfg(feature = "gpu-renderer")]
pub(super) fn render_pixels(
    app: &mut crate::app::RinchApp,
    vello: &mut vello::Renderer,
    at: &[(u32, u32)],
) -> Vec<[u8; 4]> {
    let gpu = test_gpu();
    let surfaces = paint_like_paint_gpu(app, 1.0);
    // The window's own registration (`WgpuRenderer::sync_surface_images`).
    let mut registry = crate::shell::desktop::SurfaceImages::default();
    let images = registry.sync(
        vello,
        collect_gpu_surface_frames(&surfaces)
            .into_iter()
            .map(|(id, texture, _)| (id, texture)),
    );
    rinch_dom::paint::set_surface_gpu_images(Some(images));
    // Video frames, inline as the GPU window installs them (#1768).
    app.install_gpu_viewport_frames(
        collect_viewport_frames_by_name(&surfaces),
        Some(Default::default()),
    );
    app.request_repaint();
    let scene = app.build_scene(1.0, (400, 300)).clone();
    crate::app::RinchApp::clear_viewport_frames();
    rinch_dom::paint::set_surface_gpu_images(None);
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: 400,
            height: 300,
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
            &scene,
            &view,
            &vello::RenderParams {
                base_color: vello::peniko::Color::WHITE,
                width: 400,
                height: 300,
                antialiasing_method: crate::gpu_antialiasing::scene_aa(),
            },
        )
        .expect("render");
    registry.sync(vello, std::iter::empty());
    let row = 1792u32; // 400 * 4 rounded up to 256
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (row * 300) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(300),
            },
        },
        wgpu::Extent3d {
            width: 400,
            height: 300,
            depth_or_array_layers: 1,
        },
    );
    gpu.queue.submit(Some(encoder.finish()));
    buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
    let data = buffer
        .slice(..)
        .get_mapped_range()
        .expect("the buffer is mapped");
    at.iter()
        .map(|&(x, y)| {
            let i = (y * row + x * 4) as usize;
            [data[i], data[i + 1], data[i + 2], data[i + 3]]
        })
        .collect()
}

#[cfg(feature = "gpu-renderer")]
pub(super) fn vello_renderer() -> vello::Renderer {
    vello::Renderer::new(
        &test_gpu().device,
        vello::RendererOptions {
            antialiasing_support: vello::AaSupport::all(),
            use_cpu: false,
            num_init_threads: None,
            pipeline_cache: None,
        },
    )
    .expect("vello")
}

/// A page around a 100×60 red GPU surface at (50, 50), in `outer` (the
/// surface's grandparent's style) and with `sibling` (an extra element
/// after the surface's wrapper, if any).
#[cfg(feature = "gpu-renderer")]
pub(super) fn element_page(
    surface: &RenderSurfaceHandle,
    outer: &'static str,
    wrap: &'static str,
    sibling: Option<&'static str>,
) -> crate::app::RinchApp {
    surface.set_gpu_render_callback(|f| clear_to(f, [255, 0, 0, 255]));
    let mounted = surface.clone();
    let mut app = crate::app::RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute("style", outer);
        let w = scope.create_element("div");
        w.set_attribute("style", wrap);
        let node = RenderSurface {
            surface: Some(mounted.clone()),
            ..Default::default()
        }
        .render(scope, &[]);
        w.append_child(&node);
        root.append_child(&w);
        if let Some(style) = sibling {
            let s = scope.create_element("div");
            s.set_attribute("style", style);
            root.append_child(&s);
        }
        root
    });
    app.mount_component(400.0, 300.0);
    app.resolve_and_repaint(400.0, 300.0);
    app
}

/// The whole table from `surface_takes_compositor_path`'s doc comment,
/// pinned in both columns regardless of which backend this build is.
///
/// The asymmetry is the point: on software the frame would otherwise be
/// written over the finished pixel buffer, on top of any overlay above it;
/// on GPU the layers go down *first* and the UI blends over them, so video
/// genuinely belongs on the compositor there. Video does not since #1768:
/// in the scene it is an element.
#[test]
fn the_backend_routing_table() {
    const SOFTWARE: bool = false;
    const GPU: bool = true;
    // (is a `RenderSurface` component, is video)
    const RENDER_SURFACE: (bool, bool) = (true, false);
    const VIDEO: (bool, bool) = (false, true);
    const GAME_VIEWPORT: (bool, bool) = (false, false);

    for (label, (inline, video), gpu, expected) in [
        ("RenderSurface / software", RENDER_SURFACE, SOFTWARE, false),
        ("RenderSurface / gpu", RENDER_SURFACE, GPU, false),
        ("video / software", VIDEO, SOFTWARE, false),
        ("video / gpu", VIDEO, GPU, false),
        ("GameViewport / software", GAME_VIEWPORT, SOFTWARE, false),
        ("GameViewport / gpu", GAME_VIEWPORT, GPU, true),
    ] {
        assert_eq!(
            surface_takes_compositor_path(inline, video, gpu),
            expected,
            "{label} takes the compositor path? expected {expected}"
        );
    }
}

/// A video surface's frame is collected by name for inline painting, and —
/// on software — is *not* also handed to the blit that would write it over
/// the finished UI. That double delivery is #358.
#[test]
fn a_video_frame_goes_to_the_inline_map_and_off_the_software_blit() {
    let _presenting = presenting_lock();
    let video = create_video_surface("test-video");
    video.writer().submit_frame(&[10, 20, 30, 255], 1, 1);

    let by_name = collect_viewport_frames_by_name(&registered_surface_ids());
    assert!(
        !by_name.holes.contains("test-video"),
        "video punches no hole: it paints its own black letterbox (#354)"
    );
    let frame = by_name
        .frames
        .get("test-video")
        .expect("the video frame is collected by viewport name");
    assert_eq!((frame.width, frame.height), (1, 1));
    assert_eq!(*frame.data, vec![10, 20, 30, 255]);

    let blitted = collect_surface_frames();
    assert!(
        !blitted.iter().any(|(name, ..)| name == "test-video"),
        "video never reaches the compositor path: inline on software (#358) \
         and, since #1768, in the scene on GPU"
    );

    // On a `gpu-renderer` build presenting on the GPU too: collected by name for
    // the scene, not blitted (#1768; it was a compositor layer).
    #[cfg(feature = "gpu-renderer")]
    {
        crate::shell::renderer::set_gpu_presenting(true);
        video.writer().submit_frame(&[10, 20, 30, 255], 1, 1);
        let blitted = collect_surface_frames();
        let by_name = collect_viewport_frames_by_name(&registered_surface_ids());
        crate::shell::renderer::set_gpu_presenting(false);
        assert!(
            !blitted.iter().any(|(name, ..)| name == "test-video"),
            "a gpu build presenting on the GPU draws video in the scene"
        );
        assert!(by_name.frames.contains_key("test-video"));
    }

    unregister_render_surface(video.id());
}

/// #361: a `GameViewport` follows video. On software its frame is
/// collected by name for inline painting and never reaches the post-paint
/// blit, which wrote it over every HUD, modal and dropdown above it; on GPU
/// it keeps the compositor layer it has always had.
#[test]
fn a_game_viewport_frame_paints_inline_on_software() {
    let _presenting = presenting_lock();
    let game = create_render_surface_with_name("game");
    game.writer().submit_frame(&[1, 2, 3, 255], 1, 1);

    let software = !has_gpu_compositor();
    let inline = collect_viewport_frames_by_name(&registered_surface_ids());
    assert_eq!(
        inline.frames.contains_key("game"),
        software,
        "a GameViewport's frame is painted inline on software only"
    );
    assert_eq!(
        inline.holes.contains("game"),
        software,
        "and, painted inline, it still punches its hole"
    );
    game.writer().submit_frame(&[1, 2, 3, 255], 1, 1);
    assert_eq!(
        collect_surface_frames()
            .iter()
            .any(|(name, ..)| name == "game"),
        !software,
        "a GameViewport reaches the compositor path on GPU only"
    );

    // A `gpu-renderer` build decides at run time: once the GPU renderer presents,
    // the same surface is a compositor layer again and nothing is inline.
    #[cfg(feature = "gpu-renderer")]
    {
        crate::shell::renderer::set_gpu_presenting(true);
        game.writer().submit_frame(&[1, 2, 3, 255], 1, 1);
        let inline = collect_viewport_frames_by_name(&registered_surface_ids());
        game.writer().submit_frame(&[1, 2, 3, 255], 1, 1);
        let layers = collect_surface_frames();
        crate::shell::renderer::set_gpu_presenting(false);
        assert!(inline.frames.is_empty() && inline.holes.is_empty());
        assert!(layers.iter().any(|(name, ..)| name == "game"));
    }

    unregister_render_surface(game.id());
}

/// And a `RenderSurface` component keeps its own inline path, by id.
#[test]
fn a_render_surface_component_is_still_collected_by_id() {
    let _presenting = presenting_lock();
    let surface = create_render_surface();
    mount_render_surface(&surface);
    surface.writer().submit_frame(&[9, 9, 9, 255], 1, 1);

    assert!(collect_surface_pixels_by_id(&registered_surface_ids()).contains_key(&surface.id()));
    assert!(
        collect_viewport_frames_by_name(&registered_surface_ids())
            .frames
            .is_empty()
    );
    assert!(collect_surface_frames().is_empty());

    unregister_render_surface(surface.id());
}

/// #349: a registered surface that unregisters asks for a redraw — the
/// paint that takes its frame off the screen — and an id that names no
/// registered surface asks for none.
///
/// The callback is process-global and other tests' surfaces reach it from
/// their own threads, so it records *who* called.
#[test]
fn unregistering_a_registered_surface_asks_for_a_redraw() {
    use std::sync::{Arc, Mutex};
    use std::thread::ThreadId;
    let _redraw = REDRAW_CALLBACK_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let callers: Arc<Mutex<Vec<ThreadId>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = callers.clone();
    set_redraw_callback(
        None,
        Arc::new(move || {
            sink.lock().unwrap().push(std::thread::current().id());
        }),
    );
    let me = std::thread::current().id();
    let mine = || callers.lock().unwrap().iter().filter(|t| **t == me).count();

    // No frame submitted: the only thing that can ask is the unregister.
    let game = create_render_surface_with_name("game-349-redraw");
    assert_eq!(mine(), 0, "positive control: registering asks for nothing");
    unregister_render_surface(game.id());
    assert_eq!(mine(), 1, "the surface that went asked once");
    unregister_render_surface(game.id());
    assert_eq!(mine(), 1, "an id that is not registered asks for nothing");

    clear_redraw_callback(None);
}
