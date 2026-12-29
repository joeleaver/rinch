//! A change to a box with content past it repaints that content too, on both
//! desktop paths: the text of a box shorter than its lines, the `opacity` or
//! `filter` of a box with overflowing children (#1395), and a change at the
//! edge of a surface that is no whole number of logical pixels.
//!
//! The same document painted partially and whole, pixel for pixel. The
//! software half runs anywhere; the GPU half is `#[ignore]`d, since it needs
//! an adapter: `cargo test -p rinch --features gpu --lib gpu_a_partial_frame
//! -- --ignored`. The exhaustive search is rinch-dom's
//! `partial_repaint_fuzz_tests`.

use super::*;
use rinch_dom::perf::Counter;

/// A surface whose last column and row a document at 1.75 covers in part:
/// 1000 / 1.75 is 571.4 logical pixels, laid out as 571, which reach 999.25.
const SURFACE: (u32, u32) = (1000, 700);
const SCALE: f64 = 1.75;

/// What changes, and the logical point its overflow is looked for at.
#[derive(Clone, Copy, Debug)]
enum Change {
    /// Lines past a box of a definite height.
    Text,
    /// A box made translucent, its child past it.
    Opacity,
    /// A colour filter's value, which moves no pixel.
    Filter,
    /// The background of a fixed box wider than the window, which no clip
    /// of the page's cuts at the last logical column.
    Edge,
}

const CHANGES: [Change; 4] = [Change::Text, Change::Opacity, Change::Filter, Change::Edge];

fn logical() -> (u32, u32) {
    rinch_platform::to_logical(SURFACE, SCALE)
}

/// The app, and its changing box.
fn mounted(change: Change) -> (RinchApp, NodeHandle) {
    let slot: Rc<RefCell<Option<NodeHandle>>> = Rc::new(RefCell::new(None));
    let slot_in = slot.clone();
    let mut app = super::perf_expect::new_app(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute("style", "width: 100%; height: 400px");
        let p = scope.create_element("div");
        let own = match change {
            Change::Text => "margin: 20px; width: 60px; height: 10px; font: 14px/18px sans-serif",
            Change::Opacity => "margin: 20px; width: 60px; height: 20px; opacity: 0.9",
            Change::Filter => "margin: 20px; width: 60px; height: 20px; filter: brightness(1.1)",
            Change::Edge => {
                "position: fixed; left: 0; top: 0; width: 600px; height: 100px; \
                 background: rgb(200, 40, 40)"
            }
        };
        p.set_attribute("style", own);
        match change {
            Change::Text => p.append_child(&scope.create_text("one two three four five six")),
            Change::Opacity | Change::Filter => {
                let child = scope.create_element("div");
                child.set_attribute(
                    "style",
                    "width: 200px; height: 90px; background: rgb(200, 40, 40)",
                );
                p.append_child(&child);
            }
            Change::Edge => {}
        }
        root.append_child(&p);
        *slot_in.borrow_mut() = Some(p);
        root
    });
    app.set_device_pixel_ratio(SCALE);
    app.set_surface_size(SURFACE);
    let (w, h) = logical();
    app.mount_component(w as f32, h as f32);
    app.resolve_and_repaint(w as f32, h as f32);
    let p = slot.borrow().clone().expect("mounted");
    (app, p)
}

fn make(app: &mut RinchApp, p: &NodeHandle, change: Change) {
    match change {
        Change::Text => p.set_text("seven eight nine ten eleven"),
        Change::Opacity => p.set_style("opacity", "0.3"),
        Change::Filter => p.set_style("filter", "brightness(0.4)"),
        Change::Edge => p.set_style("background", "rgb(40, 40, 200)"),
    }
    let (w, h) = logical();
    app.resolve_and_repaint(w as f32, h as f32);
}

/// How many pixels of two RGBA8 frames differ by more than a rounding step.
fn differing(a: &[u8], b: &[u8]) -> usize {
    assert_eq!(a.len(), b.len());
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0)
        .filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 2))
        .count()
}

#[test]
fn a_partial_software_frame_repaints_what_overflows_the_changed_box() {
    let mut stale = Vec::new();
    for change in CHANGES {
        let (mut app, p) = mounted(change);
        let whole = |app: &mut RinchApp| {
            app.scene_dirty = true;
            app.has_previous_frame = false;
            let px = app.build_pixels(SCALE, logical(), false).0.to_vec();
            let _ = app.end_perf_frame();
            px
        };
        let before = whole(&mut app);
        make(&mut app, &p, change);
        let partial = app.build_pixels(SCALE, logical(), false).0.to_vec();
        let stats = app.end_perf_frame().expect("mounted");
        let after = whole(&mut app);
        assert!(differing(&before, &after) > 100, "{change:?} shows");
        if !matches!(change, Change::Edge) {
            assert_eq!(stats.get(Counter::RepaintPartial), 1, "{change:?}");
        }
        let n = differing(&partial, &after);
        if n > 0 {
            stale.push((change, n));
        }
    }
    assert!(stale.is_empty(), "stale pixels: {stale:?}");
}

/// The damage of a GPU frame reaches the surface's last column, which the
/// document covers in part ([`SURFACE`]).
#[cfg(feature = "gpu-renderer")]
#[test]
fn a_gpu_frame_damages_the_surface_s_last_column() {
    let (mut app, p) = mounted(Change::Edge);
    let _ = app.build_gpu_frame(
        SCALE,
        logical(),
        Some(rinch_dom::perf::FullRepaintReason::FirstFrame),
    );
    make(&mut app, &p, Change::Edge);
    match app.build_gpu_frame(SCALE, logical(), None) {
        GpuFrame::Partial { rects, .. } => assert!(
            rects.iter().any(|&(x, _, w, _)| x + w == SURFACE.0),
            "{rects:?}"
        ),
        GpuFrame::Full(_) => panic!("a quarter of the rows changed: a partial frame"),
        GpuFrame::Unchanged => panic!("the background changed"),
    }
}

#[cfg(feature = "gpu-renderer")]
#[test]
#[ignore]
fn gpu_a_partial_frame_repaints_what_overflows_the_changed_box() {
    use super::gpu_partial_frame_1718_tests::readback;
    use crate::shell::desktop::{PartialFrame, render_partial};
    let (w, h) = SURFACE;
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter =
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .unwrap();
    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap();
    let mut renderer = vello::Renderer::new(
        &device,
        vello::RendererOptions {
            antialiasing_support: vello::AaSupport::all(),
            use_cpu: false,
            num_init_threads: None,
            pipeline_cache: None,
        },
    )
    .unwrap();
    let texture = || {
        device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
    };
    let base = vello::peniko::Color::WHITE;
    let whole = |renderer: &mut vello::Renderer, scene: &vello::Scene, to: &wgpu::Texture| {
        renderer
            .render_to_texture(
                &device,
                &queue,
                scene,
                &to.create_view(&Default::default()),
                &vello::RenderParams {
                    base_color: base,
                    width: w,
                    height: h,
                    antialiasing_method: crate::gpu_antialiasing::scene_aa(),
                },
            )
            .unwrap();
    };
    let mut stale = Vec::new();
    for change in CHANGES {
        let (ui, reference) = (texture(), texture());
        let mut target = None;
        let (mut app, p) = mounted(change);
        let first = Some(rinch_dom::perf::FullRepaintReason::FirstFrame);
        let GpuFrame::Full(scene) = app.build_gpu_frame(SCALE, logical(), first) else {
            panic!("the first frame is full")
        };
        whole(&mut renderer, scene, &ui);
        let before = readback(&device, &queue, &ui, w, h);
        make(&mut app, &p, change);
        let GpuFrame::Partial { scene, size, rects } = app.build_gpu_frame(SCALE, logical(), None)
        else {
            panic!("{change:?} is a partial frame")
        };
        render_partial(
            &device,
            &queue,
            &mut renderer,
            &ui,
            &mut target,
            PartialFrame {
                scene,
                size,
                rects: &rects,
                base,
            },
        )
        .unwrap();
        let scene = app.build_scene(SCALE, logical()).clone();
        whole(&mut renderer, &scene, &reference);
        let partial = readback(&device, &queue, &ui, w, h);
        let after = readback(&device, &queue, &reference, w, h);
        assert!(differing(&before, &after) > 100, "{change:?} shows");
        let n = differing(&partial, &after);
        if n > 0 {
            stale.push((change, n));
        }
    }
    assert!(stale.is_empty(), "stale pixels: {stale:?}");
}
