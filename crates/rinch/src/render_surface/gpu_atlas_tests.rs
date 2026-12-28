//! #1768: GPU render callback frames in the shared atlas: pacing, scrolling,
//! transforms, the device limit and the scene.

use super::compositor_routing_tests::*;
use super::*;

/// Review of #1861, item 2: the atlas share held only for the surfaces
/// drawing in a paint, so 14 stacked 4K on-demand surfaces mounted one by
/// one kept their full-size targets, together past the whole atlas, and
/// Vello silently dropped the last (topmost) one. A target of a new size
/// is a resize: every surface is redrawn at the share, the top one is
/// drawn, and a surface shrunk under pressure is drawn at full size again
/// once the others are gone.
#[cfg(feature = "gpu-renderer")]
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_render_callback_atlas_share_holds_for_idle_surfaces() {
    let _p = presenting_lock();
    test_gpu();
    crate::shell::renderer::set_gpu_presenting(true);
    let mut vello = vello_renderer();
    const N: usize = 14;
    const SHOWN: &str = "position: absolute; left: 0; top: 0; width: 3840px; height: 2160px;";
    const HIDDEN: &str =
        "display: none; position: absolute; left: 0; top: 0; width: 3840px; height: 2160px;";
    let surfaces: Vec<_> = (0..N).map(|_| create_render_surface()).collect();
    for (i, s) in surfaces.iter().enumerate() {
        s.set_continuous(false);
        let c = if i == N - 1 {
            [0, 0, 255, 255]
        } else {
            [255, 0, 0, 255]
        };
        s.set_gpu_render_callback(move |f| clear_to(f, c));
    }
    let mounted = surfaces.clone();
    let wraps: std::rc::Rc<RefCell<Vec<NodeHandle>>> = Default::default();
    let w2 = wraps.clone();
    let mut app = crate::app::RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        for (i, s) in mounted.iter().enumerate() {
            let w = scope.create_element("div");
            w.set_attribute("style", if i < 4 { SHOWN } else { HIDDEN });
            let node = RenderSurface {
                surface: Some(s.clone()),
                ..Default::default()
            }
            .render(scope, &[]);
            w.append_child(&node);
            root.append_child(&w);
            w2.borrow_mut().push(w);
        }
        root
    });
    app.mount_component(400.0, 300.0);
    app.resolve_and_repaint(400.0, 300.0);
    render_pixels(&mut app, &mut vello, &[(200, 150)]);
    let full = surfaces[0]
        .gpu_target
        .borrow()
        .as_ref()
        .map(|t| (t.texture.width(), t.texture.height()));
    let mut top = [0; 4];
    for i in 4..N {
        wraps.borrow()[i].set_attribute("style", SHOWN);
        top = render_pixels(&mut app, &mut vello, &[(200, 150)])[0];
    }
    let total: f64 = surfaces
        .iter()
        .filter_map(|s| {
            let t = s.gpu_target.borrow();
            t.as_ref()
                .map(|t| t.texture.width() as f64 * t.texture.height() as f64)
        })
        .sum();
    // The others go; the first surface has room again.
    for i in 4..N {
        wraps.borrow()[i].set_attribute("style", HIDDEN);
    }
    render_pixels(&mut app, &mut vello, &[(200, 150)]);
    let after = surfaces[0]
        .gpu_target
        .borrow()
        .as_ref()
        .map(|t| (t.texture.width(), t.texture.height()));
    crate::shell::renderer::set_gpu_presenting(false);
    for s in &surfaces {
        unregister_render_surface(s.id());
    }
    assert_eq!(
        full,
        Some((3840, 2160)),
        "control: 4 surfaces fit at full size"
    );
    assert_eq!(top, [0, 0, 255, 255], "the topmost of 14 is drawn");
    assert!(
        total <= GPU_FRAME_ATLAS_BUDGET,
        "every target, drawing or idle, within the share: {total}"
    );
    assert_eq!(after, full, "sharp again once there is room");
}

/// Review of #1861, item 5: a GPU surface whose pacing was never set ran
/// its callback on every paint and damaged its box each time, so a caret
/// blink re-rendered it. Unset, it is on demand: a quiet paint runs
/// nothing and leaves no fresh frame.
#[cfg(feature = "gpu-renderer")]
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_render_callback_unset_pacing_is_on_demand() {
    let _p = presenting_lock();
    test_gpu();
    crate::shell::renderer::set_gpu_presenting(true);
    let surface = create_render_surface();
    let mut app = surface_app(
        &surface,
        "position: absolute; left: 0; top: 0; width: 30px; height: 20px;",
    );
    let (draws, _) = record(&surface);
    let surfaces = paint_like_paint_gpu(&mut app, 1.0);
    let first = collect_gpu_surface_frames(&surfaces);
    paint_like_paint_gpu(&mut app, 1.0);
    let surfaces = paint_like_paint_gpu(&mut app, 1.0);
    let quiet = collect_gpu_surface_frames(&surfaces);
    surface.request_frame();
    paint_like_paint_gpu(&mut app, 1.0);
    let n = draws.borrow().len();
    crate::shell::renderer::set_gpu_presenting(false);
    unregister_render_surface(surface.id());
    assert!(first[0].2, "the first frame is fresh");
    assert!(!quiet[0].2, "quiet paints draw nothing new");
    assert_eq!(n, 2, "the first frame and the requested one");
}

/// Review of #1861, item 1: a window re-created by hide/show requested a
/// device of its own while `gpu_handle()` kept the first, so surfaces
/// drew on one device and were registered with a renderer on the other.
/// Once rinch has published its device, every later window presents with
/// it (and its instance and adapter).
#[cfg(feature = "gpu-renderer")]
#[test]
#[ignore = "needs a GPU adapter"]
fn a_later_window_presents_with_the_shared_device() {
    let gpu = test_gpu();
    let (_, adapter, device, queue, _) =
        crate::shell::desktop::shared_gpu_stack_for_tests().expect("a shared stack");
    assert!(Arc::ptr_eq(&device, &gpu.device), "the same device");
    assert!(Arc::ptr_eq(&queue, &gpu.queue), "the same queue");
    assert!(Arc::ptr_eq(&adapter, &gpu.adapter), "the same adapter");
}

/// Scrolling moves it and clips it: a 100×60 surface at the top of a
/// 100×40 scroller's 160px of content, scrolled down 30px, shows its
/// bottom 30 rows at the scroller's top and nothing above.
#[cfg(feature = "gpu-renderer")]
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_render_callback_frames_scroll_with_their_scroller() {
    let _p = presenting_lock();
    test_gpu();
    crate::shell::renderer::set_gpu_presenting(true);
    let mut vello = vello_renderer();
    let surface = create_render_surface();
    surface.set_gpu_render_callback(|f| clear_to(f, [255, 0, 0, 255]));
    let mounted = surface.clone();
    let scroller: std::rc::Rc<RefCell<Option<NodeHandle>>> = Default::default();
    let slot = scroller.clone();
    let mut app = crate::app::RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let sc = scope.create_element("div");
        sc.set_attribute(
            "style",
            "position: absolute; left: 50px; top: 50px; width: 100px; height: 40px; \
             overflow: auto; --rinch-scrollbar-width: none;",
        );
        let content = scope.create_element("div");
        content.set_attribute("style", "width: 100px; height: 160px;");
        let w = scope.create_element("div");
        w.set_attribute("style", "width: 100px; height: 60px;");
        let node = RenderSurface {
            surface: Some(mounted.clone()),
            ..Default::default()
        }
        .render(scope, &[]);
        w.append_child(&node);
        content.append_child(&w);
        sc.append_child(&content);
        root.append_child(&sc);
        *slot.borrow_mut() = Some(sc);
        root
    });
    app.mount_component(400.0, 300.0);
    app.resolve_and_repaint(400.0, 300.0);
    let at = [(100, 55), (100, 85), (100, 45)];
    let before = render_pixels(&mut app, &mut vello, &at);
    scroller.borrow().as_ref().unwrap().set_scroll_top(30.0);
    let after = render_pixels(&mut app, &mut vello, &at);
    crate::shell::renderer::set_gpu_presenting(false);
    unregister_render_surface(surface.id());
    let (red, white) = ([255, 0, 0, 255], [255, 255, 255, 255]);
    assert_eq!(
        before,
        vec![red, red, white],
        "unscrolled: fills the scroller"
    );
    assert_eq!(after[0], red, "scrolled: its last 30 rows at the top");
    assert_eq!(after[1], white, "below them, the empty content");
    assert_eq!(after[2], white, "nothing above the scroller");
}

/// Review of #1861, D1: under a transform the surface took two sizes a
/// paint while it was a layer. In the scene it is sized once, from its
/// painted (transformed) box, as a CPU surface always was: one frame, one
/// resize.
#[cfg(feature = "gpu-renderer")]
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_render_callback_under_a_transform_has_one_size() {
    let _p = presenting_lock();
    test_gpu();
    crate::shell::renderer::set_gpu_presenting(true);
    let surface = create_render_surface();
    surface.set_continuous(false);
    let mut app = surface_app(
        &surface,
        "position: absolute; left: 10px; top: 10px; width: 40px; height: 20px; \
         transform: scale(2); transform-origin: 0 0;",
    );
    let (draws, resizes) = record(&surface);
    for _ in 0..4 {
        paint_like_paint_gpu(&mut app, 1.0);
    }
    let (d, r) = (draws.borrow().clone(), resizes.borrow().clone());
    crate::shell::renderer::set_gpu_presenting(false);
    unregister_render_surface(surface.id());
    assert_eq!(d, vec![(80, 40)], "one frame, at the painted size");
    assert_eq!(r, vec![(80, 40)], "one resize");
}

/// Review of #1861, D2: a surface wider than the device's largest texture
/// (or Vello's 8192 px atlas) panicked in `create_texture`, or would be
/// silently dropped by the atlas. The target is clamped, aspect kept; the
/// scene scales it up into the surface's box.
#[cfg(feature = "gpu-renderer")]
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_render_callback_target_is_clamped_to_the_device_limit() {
    let _p = presenting_lock();
    let gpu = test_gpu();
    let max = gpu
        .device
        .limits()
        .max_texture_dimension_2d
        .min(VELLO_ATLAS_SIDE);
    crate::shell::renderer::set_gpu_presenting(true);
    let surface = create_render_surface();
    surface.set_continuous(false);
    let mut app = surface_app(
        &surface,
        "position: absolute; left: 0px; top: 0px; width: 4200px; height: 100px;",
    );
    let (draws, _) = record(&surface);
    paint_like_paint_gpu(&mut app, 2.0);
    let d = draws.borrow().clone();
    crate::shell::renderer::set_gpu_presenting(false);
    unregister_render_surface(surface.id());
    assert!(8400 > max, "control: past this device's limit ({max})");
    assert_eq!(surface.layout_size(), (8400, 200), "the surface's own size");
    let (w, h) = d[0];
    assert_eq!(w, max, "clamped to the limit");
    assert_eq!(
        h,
        (200.0 * max as f64 / 8400.0).floor() as u32,
        "aspect kept"
    );
}

/// Too many large GPU frames for Vello's image atlas (which would drop
/// what it cannot place, silently): all are drawn, smaller, together
/// within the atlas share, each keeping its aspect.
#[cfg(feature = "gpu-renderer")]
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_render_callback_frames_share_the_atlas() {
    let _p = presenting_lock();
    test_gpu();
    crate::shell::renderer::set_gpu_presenting(true);
    let surfaces: Vec<_> = (0..5).map(|_| create_render_surface()).collect();
    let records: Vec<_> = surfaces.iter().map(record).collect();
    let mounted = surfaces.clone();
    let mut app = crate::app::RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        for s in &mounted {
            let w = scope.create_element("div");
            w.set_attribute("style", "width: 3840px; height: 2160px;");
            let node = RenderSurface {
                surface: Some(s.clone()),
                ..Default::default()
            }
            .render(scope, &[]);
            w.append_child(&node);
            root.append_child(&w);
        }
        root
    });
    app.mount_component(400.0, 300.0);
    paint_like_paint_gpu(&mut app, 1.0);
    let sizes: Vec<(u32, u32)> = records.iter().map(|(d, _)| d.borrow()[0]).collect();
    crate::shell::renderer::set_gpu_presenting(false);
    for s in &surfaces {
        unregister_render_surface(s.id());
    }
    let total: f64 = sizes.iter().map(|&(w, h)| w as f64 * h as f64).sum();
    const { assert!(5.0 * 3840.0 * 2160.0 > GPU_FRAME_ATLAS_BUDGET) }; // control: past the share
    assert!(
        total <= GPU_FRAME_ATLAS_BUDGET,
        "together within the share: {sizes:?}"
    );
    assert!(sizes.iter().all(|&s| s == sizes[0]), "all alike: {sizes:?}");
    let (w, h) = sizes[0];
    assert!(
        (w as f64 / h as f64 - 16.0 / 9.0).abs() < 0.01,
        "aspect kept: {w}x{h}"
    );
    assert!(w < 3840, "smaller than asked");
}

/// Review of #1861, D3: an app texture registered with
/// `set_texture_source` after the GPU callback had drawn was taken for
/// rinch's own and drawn into. The GPU target is the surface's own now:
/// the frame's format is always its texture's.
#[cfg(feature = "gpu-renderer")]
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_render_callback_never_draws_into_an_app_texture() {
    let _p = presenting_lock();
    let gpu = test_gpu();
    crate::shell::renderer::set_gpu_presenting(true);
    let surface = create_render_surface();
    surface.set_continuous(false);
    let mut app = surface_app(
        &surface,
        "position: absolute; left: 0; top: 0; width: 30px; height: 20px;",
    );
    type Formats = std::rc::Rc<RefCell<Vec<(wgpu::TextureFormat, wgpu::TextureFormat)>>>;
    let seen: Formats = Default::default();
    let s = seen.clone();
    surface.set_gpu_render_callback(move |f: &GpuSurfaceFrame<'_>| {
        s.borrow_mut().push((f.format, f.texture.format()))
    });
    paint_like_paint_gpu(&mut app, 1.0);
    let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("app"),
        size: wgpu::Extent3d {
            width: 30,
            height: 20,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Bgra8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    surface.set_texture_source(tex, view, 30, 20);
    surface.request_frame();
    paint_like_paint_gpu(&mut app, 1.0);
    let seen = seen.borrow().clone();
    crate::shell::renderer::set_gpu_presenting(false);
    unregister_render_surface(surface.id());
    assert_eq!(seen.len(), 2);
    for (declared, actual) in seen {
        assert_eq!(declared, actual, "the frame's format is its texture's");
    }
}

/// The in-scene route end to end: a frame at the painted physical size,
/// collected as a GPU frame (fresh once), the element inline with no
/// `data-viewport`, on-demand pacing, a new target on resize, and the
/// CPU fallback once the renderer is software.
#[cfg(feature = "gpu-renderer")]
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_render_callback_frames_go_to_the_scene() {
    let _p = presenting_lock();
    test_gpu();
    crate::shell::renderer::set_gpu_presenting(true);
    let surface = create_render_surface();
    surface.set_continuous(false);
    let cpu_runs: std::rc::Rc<Cell<u32>> = Default::default();
    let c = cpu_runs.clone();
    surface.set_render_callback(move |_w, _x, _y| c.set(c.get() + 1));
    let mut app = surface_app(
        &surface,
        "position: absolute; left: 13px; top: 7px; width: 30px; height: 20px;",
    );
    let (draws, _) = record(&surface);
    paint_like_paint_gpu(&mut app, 2.0);
    assert_eq!(
        *draws.borrow(),
        vec![(60, 40)],
        "one frame at the physical size"
    );
    let frames = collect_gpu_surface_frames(&registered_surface_ids());
    assert_eq!(frames.len(), 1);
    assert_eq!((frames[0].0, frames[0].2), (surface.id(), true), "fresh");
    assert_eq!((frames[0].1.width(), frames[0].1.height()), (60, 40));
    assert!(
        !collect_gpu_surface_frames(&registered_surface_ids())[0].2,
        "fresh once"
    );
    assert!(is_inline_surface(&surface), "an inline element");
    assert_eq!(
        app.viewport_rect(surface.viewport_name()),
        None,
        "no data-viewport"
    );
    paint_like_paint_gpu(&mut app, 2.0);
    assert_eq!(draws.borrow().len(), 1, "a quiet paint draws nothing");
    paint_like_paint_gpu(&mut app, 3.0);
    assert_eq!(draws.borrow().last(), Some(&(90, 60)), "a new size draws");
    assert_eq!(cpu_runs.get(), 0, "the CPU callback did not run");
    crate::shell::renderer::set_gpu_presenting(false);
    surface.request_frame();
    paint_like_paint_gpu(&mut app, 3.0);
    assert_eq!(cpu_runs.get(), 1, "software: the CPU fallback runs");
    assert!(
        collect_gpu_surface_frames(&registered_surface_ids()).is_empty(),
        "and no GPU frame is drawn"
    );
    unregister_render_surface(surface.id());
}
