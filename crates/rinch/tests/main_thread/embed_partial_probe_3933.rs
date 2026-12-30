//! #3933's cost, by hand: one small counter ticking over a busy interface,
//! drawn whole each frame (`repaint_all`, what every render did before) and
//! drawn as a host draws it. Seconds on lavapipe:
//!     VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.json cargo test --release -p rinch \
//!       --features gpu --test main_thread -- embed_partial_probe_3933:: --ignored --nocapture

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use crate::ui_thread::on_ui_thread;
use rinch::embed::{RinchContext, RinchContextConfig, RinchOverlayRenderer};
use rinch::prelude::*;
use rinch_dom::perf::Counter;

const W: u32 = 1280;
const H: u32 = 800;
const FRAMES: u32 = 60;

/// 120 cards with a shadow and a line of text, over a full-window viewport
/// or over nothing, and the counter.
fn page(viewport: bool) -> (RinchContext, NodeHandle) {
    let made: Rc<RefCell<Option<NodeHandle>>> = Rc::default();
    let counter = made.clone();
    let mut ctx = RinchContext::new(
        RinchContextConfig {
            width: W,
            height: H,
            scale_factor: 1.0,
            theme: None,
            fonts: Vec::new(),
        },
        move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_attribute(
                "style",
                "position: absolute; inset: 0; font: 13px sans-serif",
            );
            if viewport {
                let v = scope.create_element("div");
                v.set_attribute("data-viewport", "game");
                v.set_attribute("style", "position: absolute; inset: 0");
                root.append_child(&v);
            }
            for i in 0..120 {
                let card = scope.create_element("div");
                card.set_attribute(
                    "style",
                    &format!(
                        "position: absolute; left: {}px; top: {}px; width: 110px; height: 52px; \
                         border-radius: 8px; background: rgba(20, 30, 60, 0.8); color: white; \
                         box-shadow: 0 2px 8px rgba(0, 0, 0, 0.5)",
                        8 + i % 10 * 126,
                        60 + i / 10 * 60
                    ),
                );
                card.set_text(&format!("Card number {i}"));
                root.append_child(&card);
            }
            let c = scope.create_element("div");
            c.set_attribute(
                "style",
                "position: absolute; left: 10px; top: 10px; width: 120px; height: 24px; color: red",
            );
            root.append_child(&c);
            *counter.borrow_mut() = Some(c);
            root
        },
    );
    ctx.update(&[]);
    let counter = made.borrow_mut().take().expect("mounted");
    (ctx, counter)
}

#[test]
#[ignore = "a measurement, by hand"]
fn probe_a_counter_over_a_busy_overlay_3933() {
    on_ui_thread(|| {
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
                .expect("a GPU adapter");
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap();
        eprintln!("#3933 on {}, {W}x{H}", adapter.get_info().name);
        for viewport in [false, true] {
            for (what, ticks, whole, read_only) in [
                ("counter, whole", true, true, true),
                ("counter", true, false, false),
                ("counter, read only", true, false, true),
                ("unchanged, whole", false, true, true),
                ("unchanged", false, false, false),
                ("unchanged, read only", false, false, true),
            ] {
                let (mut ctx, counter) = page(viewport);
                let mut overlay =
                    RinchOverlayRenderer::new(&device, W, H, wgpu::TextureFormat::Rgba8Unorm);
                overlay.set_texture_read_only(read_only);
                let mut frame = |n: u32| {
                    if ticks {
                        counter.set_text(&format!("Score {n}"));
                    }
                    ctx.update(&[]);
                    if whole {
                        overlay.repaint_all();
                    }
                    let start = Instant::now();
                    let _ = overlay.render(&device, &queue, &mut ctx);
                    let cpu = start.elapsed();
                    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                    (
                        cpu.as_secs_f64() * 1e3,
                        start.elapsed().as_secs_f64() * 1e3,
                        ctx.perf_total().get(Counter::RepaintedPx),
                    )
                };
                // Pipelines, glyphs and buffers settle first.
                for n in 0..10 {
                    frame(n);
                }
                let px_before = frame(10).2;
                let mut took: Vec<_> = (0..FRAMES).map(|n| frame(11 + n)).collect();
                let px = (took[took.len() - 1].2 - px_before) / u64::from(FRAMES);
                let mut median = |of: fn(&(f64, f64, u64)) -> f64| {
                    took.sort_by(|a, b| of(a).total_cmp(&of(b)));
                    of(&took[took.len() / 2])
                };
                eprintln!(
                    "viewport {viewport:5}, {what:24}: render() {:7.2} ms, finished {:7.2} ms, {px} px a frame",
                    median(|t| t.0),
                    median(|t| t.1),
                );
            }
        }
    });
}
