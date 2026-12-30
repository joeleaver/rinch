//! #3927 on a real adapter (CI's `test-gpu (lavapipe)`): a GPU surface under a
//! clipping box fills its box to the edge while its window draws it as a layer
//! under the UI (a base split refused, #1866), and not only in the 16px tiles
//! the clip covers whole.
//!
//! Each case is driven as an app drives it: the surface split, something drawn
//! over it that no split can hold (a `grayscale` toolbar), then a new texture
//! before each partial repaint of a box elsewhere. The window's own picture is
//! read, in line and from a presenter thread.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::mpsc::sync_channel;
use std::time::Duration;

use super::*;
use crate::render_surface::compositor_routing_tests::{presenting_lock, test_gpu};
use crate::render_surface::{
    GpuTextureRegistrar, REDRAW_CALLBACK_TEST_LOCK, SurfaceTexture, TEST_WINDOW,
    clear_redraw_callback, create_render_surface_with_name, forget_window_surfaces, set_presenter,
    set_redraw_callback, unregister_render_surface,
};
use crate::shell::desktop::gpu_generation;
use rinch_dom::perf::Counter;

const NAME: &str = "edges-3927";
const LONG: Duration = Duration::from_secs(20);
/// The page, the clipping box's own background, and the toolbar's.
const PAGE: [u8; 4] = [0, 128, 0, 255];
const BOX: [u8; 4] = [21, 23, 29, 255];
const BAR: [u8; 4] = [200, 200, 200, 255];

thread_local! {
    static HTML: RefCell<String> = const { RefCell::new(String::new()) };
    static ROOT: RefCell<Option<NodeHandle>> = const { RefCell::new(None) };
}

fn component(scope: &mut RenderScope) -> NodeHandle {
    let root = scope.create_element("div");
    root.set_inner_html(&HTML.with(|h| h.borrow().clone()));
    ROOT.with(|r| *r.borrow_mut() = Some(root.clone()));
    root
}

/// `(x, y, width, height)`.
type Area = (f64, f64, f64, f64);

struct Case {
    label: &'static str,
    /// The window, in logical pixels.
    window: (u32, u32),
    scale: f64,
    /// The clipping boxes round the surface, in the page's coordinates,
    /// outermost first; the surface fills the innermost.
    clips: Vec<Area>,
    /// The innermost box's `border-radius`.
    radius: f64,
    /// The box a `grayscale` toolbar covers, over the surface.
    bar: Area,
    /// A box beside the surface, repainted for each partial frame.
    beside: Area,
    /// A `translate` on the outermost box, which no snapping undoes.
    shift: f64,
}

impl Case {
    fn new(label: &'static str, scale: f64, clips: Vec<Area>, bar: Area) -> Self {
        Self {
            label,
            window: (400, 300),
            scale,
            clips,
            radius: 0.0,
            bar,
            beside: (4.0, 270.0, 20.0, 20.0),
            shift: 0.0,
        }
    }

    fn size(&self) -> (u32, u32) {
        let of = |v: u32| (v as f64 * self.scale).round() as u32;
        (of(self.window.0), of(self.window.1))
    }

    fn html(&self) -> String {
        let (w, h) = self.window;
        let area = |(x, y, w, h): Area| {
            format!("position: absolute; left: {x}px; top: {y}px; width: {w}px; height: {h}px")
        };
        let mut html = format!(
            "<div style=\"position: absolute; left: 0; top: 0; width: {w}px; height: {h}px; \
             background: rgb(0,128,0)\">"
        );
        let mut at = (0.0, 0.0);
        for (i, &(x, y, w, h)) in self.clips.iter().enumerate() {
            let mut style = format!(
                "{}; overflow: hidden; background: rgb(21,23,29)",
                area((x - at.0, y - at.1, w, h))
            );
            if i + 1 == self.clips.len() && self.radius > 0.0 {
                style += &format!("; border-radius: {}px", self.radius);
            }
            if i == 0 && self.shift != 0.0 {
                style += &format!("; transform: translate({0}px, {0}px)", self.shift);
            }
            html += &format!("<div style=\"{style}\">");
            at = (x, y);
        }
        // What overflows keeps the clips: one that cuts nothing is not made.
        html += &format!(
            "<div data-viewport=\"{NAME}\" style=\"width: 100%; height: 100%\"></div>\
             <div style=\"width: 3000px; height: 1px\"></div>{}\
             <div id=\"bar\" style=\"{}; background: rgb(200,200,200)\"></div>\
             <div id=\"beside\" style=\"{}; background: rgb(0,0,0)\"></div></div>",
            "</div>".repeat(self.clips.len()),
            area(self.bar),
            area(self.beside),
        );
        html
    }

    /// Device pixels wholly inside `area`, `(x0, y0, x1, y1)`.
    fn inside(&self, (x, y, w, h): Area, shift: f64) -> (u32, u32, u32, u32) {
        // A box's edges are snapped to whole device pixels (#2368), before a
        // transform.
        let edge = |v: f64| (v * self.scale).round() + shift * self.scale;
        (
            edge(x).ceil() as u32,
            edge(y).ceil() as u32,
            edge(x + w).floor() as u32,
            edge(y + h).floor() as u32,
        )
    }

    /// The pixels of `picture` that are not as they must be: the surface
    /// `color` in every pixel wholly inside the innermost box but the
    /// toolbar's, the toolbar over it, the page round it.
    fn wrong(&self, picture: &[[u8; 4]], color: [u8; 4]) -> Vec<String> {
        let (w, h) = self.size();
        let (x0, y0, x1, y1) = self.inside(*self.clips.last().unwrap(), self.shift);
        let bar = self.inside(self.bar, 0.0);
        let r = self.radius * self.scale;
        let within = |(x0, y0, x1, y1): (u32, u32, u32, u32), x, y| {
            (x0..x1).contains(&x) && (y0..y1).contains(&y)
        };
        let mut wrong = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let want = if within(bar, x, y) {
                    BAR
                } else if within((x0, y0, x1, y1), x, y) {
                    let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
                    let cx = px.clamp(x0 as f64 + r, x1 as f64 - r);
                    let cy = py.clamp(y0 as f64 + r, y1 as f64 - r);
                    if r > 0.0 && (px - cx).hypot(py - cy) > r - 1.5 {
                        continue;
                    }
                    color
                } else {
                    continue;
                };
                let got = picture[(y * w + x) as usize];
                if !near(got, want) {
                    wrong.push(format!("({x}, {y}): {got:?}, not {want:?}"));
                }
            }
        }
        // Round it: a pixel past each edge, in the middle.
        let around = [
            (x0.wrapping_sub(2), (y0 + y1) / 2),
            (x1 + 1, (y0 + y1) / 2),
            ((x0 + x1) / 2, y0.wrapping_sub(2)),
            ((x0 + x1) / 2, y1 + 1),
        ];
        for (x, y) in around.into_iter().filter(|&(x, y)| x < w && y < h) {
            let got = picture[(y * w + x) as usize];
            if !within(bar, x, y) && !near(got, PAGE) && !near(got, BOX) {
                wrong.push(format!("({x}, {y}): {got:?}, not the page"));
            }
        }
        wrong
    }
}

pub(super) fn near(a: [u8; 4], b: [u8; 4]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 2)
}

/// Publish an 8x8 texture of `color`, which the window stretches.
pub(super) fn publish(registrar: &GpuTextureRegistrar, color: [u8; 4]) {
    let gpu = test_gpu();
    let size = (8, 8);
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    gpu.queue.write_texture(
        texture.as_image_copy(),
        &color.repeat((size.0 * size.1) as usize),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.0 * 4),
            rows_per_image: None,
        },
        texture.size(),
    );
    crate::gpu_submit::submit(&gpu.queue, None);
    let frame = SurfaceTexture {
        view: texture.create_view(&Default::default()),
        texture,
        size,
        generation: gpu_generation(),
        token: 0,
    };
    assert!(registrar.publish(frame).is_ok());
    let _ = registrar.take_free();
}

pub(super) fn read(texture: &wgpu::Texture, (w, h): (u32, u32)) -> Vec<[u8; 4]> {
    let gpu = test_gpu();
    crate::shell::screenshot::capture_live_texture_rgba(
        &crate::device_life::DeviceLife::default(),
        &gpu.device,
        &gpu.queue,
        texture,
        w,
        h,
        wgpu::TextureFormat::Rgba8Unorm,
    )
    .unwrap()
    .as_chunks::<4>()
    .0
    .to_vec()
}

/// Append `style` to the element `id`.
fn restyle(id: &str, style: &str) {
    let el = ROOT.with(|r| r.borrow().as_ref().unwrap().query_selector(id).unwrap());
    let old = el.get_attribute("style").unwrap_or_default();
    el.set_attribute("style", &format!("{old}; {style}"));
}

/// Drive `case` as the module says, and collect what is wrong in each
/// picture its window shows, with a presenter thread or in line.
fn drive(case: &Case, threaded: bool) -> Vec<String> {
    let _p = presenting_lock();
    let _redraw = REDRAW_CALLBACK_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    crate::shell::renderer::set_gpu_presenting(true);
    let gpu = test_gpu();
    HTML.with(|h| *h.borrow_mut() = case.html());
    let surface = create_render_surface_with_name(NAME);
    let mut rt = RinchRuntime::new("t", case.window.0, case.window.1, component, &[]);
    rt.main.facts_key = TEST_WINDOW;
    let (w, h) = (case.window.0 as f32, case.window.1 as f32);
    rt.main.app.mount_component(w, h);
    rt.main.app.resolve_and_repaint(w, h);
    set_redraw_callback(TEST_WINDOW, Arc::new(|| {}));
    let registrar = surface.gpu_registrar();
    let device_size = case.size();
    let mut r = WgpuRenderer::offscreen(
        gpu.device.clone(),
        gpu.queue.clone(),
        device_size.0,
        device_size.1,
        wgpu::TextureFormat::Rgba8Unorm,
    );
    r.presenter.stand_in = Some(Vec::new());
    let shown = threaded.then(|| {
        let (to, shown) = sync_channel(0);
        r.presenter.shown_to = Some(to);
        r.start_presenter(None, None, Box::new(|| {}));
        let mailbox = r.thread.as_ref().unwrap().mailbox().clone();
        set_presenter(TEST_WINDOW, Some(mailbox));
        shown
    });
    rt.main.renderer = Some(r);

    let mut failures = Vec::new();
    let beside = case.inside(case.beside, 0.0);
    let steps = [
        ("split", [220, 0, 0, 255], [0, 0, 0, 255]),
        ("falls back", [0, 0, 220, 255], [250, 0, 250, 255]),
        ("layered, partial", [220, 0, 220, 255], [250, 250, 0, 255]),
        (
            "layered, partial again",
            [0, 220, 220, 255],
            [0, 0, 250, 255],
        ),
    ];
    for (i, (step, color, other)) in steps.into_iter().enumerate() {
        publish(&registrar, color);
        if i == 1 {
            restyle("#bar", "filter: grayscale(1)");
        }
        if i > 0 {
            let [r, g, b, _] = other;
            restyle("#beside", &format!("background: rgb({r},{g},{b})"));
        }
        rt.main.app.resolve_and_repaint(w, h);
        rt.main.app.request_repaint();
        let _ = rt.main.app.end_perf_frame();
        rt.main.paint_gpu_at(case.scale, case.window).unwrap();
        let stats = rt.main.app.end_perf_frame().expect("mounted");
        // Positive controls: how this window drew the frame.
        let renderer = rt.main.renderer.as_ref().unwrap();
        assert_eq!(
            renderer.has_composite_layers(),
            i > 0,
            "{}: {step}: the surface is a layer",
            case.label
        );
        // (The frame that falls back is painted twice: its split was refused.)
        if i > 1 {
            assert_eq!(
                stats.get(Counter::RepaintPartial),
                1,
                "{}: {step}: a partial frame",
                case.label
            );
        }
        let picture = match &shown {
            // What it shows may still be the frame before, or this one with
            // the texture before. One that never comes right is judged as it is.
            Some(shown) => {
                let mut last = None;
                loop {
                    let Ok(texture) = shown.recv_timeout(LONG) else {
                        break last.expect("a picture");
                    };
                    let p = read(&texture, device_size);
                    let at = |x: u32, y: u32| p[(y * device_size.0 + x) as usize];
                    if near(at(beside.0 + 2, beside.1 + 2), other)
                        && p.iter().any(|&c| near(c, color))
                    {
                        break p;
                    }
                    last = Some(p);
                }
            }
            None => {
                let stand_in = renderer.presenter.stand_in.as_ref().unwrap();
                read(stand_in.last().unwrap(), device_size)
            }
        };
        let wrong = case.wrong(&picture, color);
        if let Some(first) = wrong.first() {
            failures.push(format!(
                "{} (presenter thread: {threaded}), {step}: {} px, first {first}",
                case.label,
                wrong.len()
            ));
        }
    }

    drop(shown);
    if threaded {
        rt.main.stop_presenting();
    }
    clear_redraw_callback(TEST_WINDOW);
    forget_window_surfaces(TEST_WINDOW);
    ROOT.with(|r| r.borrow_mut().take());
    unregister_render_surface(surface.id());
    crate::shell::renderer::set_gpu_presenting(false);
    failures
}

/// The surface no multiple of 16 bounds, with a toolbar in the strip along its
/// top: at the issue's place in its window, all four edges inside a window, at
/// fractional scales, in nested and rounded clips, smaller than a tile, and
/// moved half a pixel by a transform.
fn cases() -> Vec<Case> {
    let four = (37.0, 21.0, 301.0, 231.0);
    let bar = (90.0, 21.0, 60.0, 9.0);
    vec![
        Case {
            window: (1440, 900),
            ..Case::new(
                "a large window",
                1.0,
                vec![(265.0, 126.0, 1175.0, 445.0)],
                (300.0, 126.0, 200.0, 30.0),
            )
        },
        Case::new("four edges", 1.0, vec![four], bar),
        Case::new("scale 1.25", 1.25, vec![four], bar),
        Case::new("scale 1.5", 1.5, vec![four], bar),
        Case::new(
            "nested clips",
            1.0,
            vec![(30.0, 14.0, 330.0, 250.0), (35.0, 18.0, 310.0, 240.0), four],
            bar,
        ),
        Case {
            radius: 24.0,
            ..Case::new("rounded", 1.0, vec![four], bar)
        },
        Case::new(
            "inside one tile",
            1.0,
            vec![(35.0, 36.0, 9.0, 7.0)],
            (36.0, 37.0, 3.0, 3.0),
        ),
        Case::new(
            "across a tile's border",
            1.0,
            vec![(43.0, 43.0, 10.0, 10.0)],
            (46.0, 46.0, 4.0, 4.0),
        ),
        Case {
            shift: 0.5,
            ..Case::new("moved half a pixel", 1.0, vec![four], bar)
        },
    ]
}

#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_a_layered_surface_fills_its_clipping_box_3927() {
    let failures: Vec<_> = cases().iter().flat_map(|c| drive(c, false)).collect();
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_a_layered_surface_fills_its_clipping_box_on_a_presenter_thread_3927() {
    let failures: Vec<_> = cases().iter().flat_map(|c| drive(c, true)).collect();
    assert!(failures.is_empty(), "{failures:#?}");
}
