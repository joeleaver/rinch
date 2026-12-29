//! A WebGPU device that is lost again right after every request (#3886, the
//! `web-gpu` feature): rinch requests a few more after growing waits, then the
//! surface draws with its render callback. Before, the requests never ended.
//!
//! The WebGPU of this module's page is a stand-in whose devices are lost from
//! the start, so the test needs no adapter and runs in headless CI. The rule
//! itself is the desktop's (`device_recovery.rs`), and is tested there.

use std::cell::Cell;
use std::rc::Rc;

use crate::page_frame::page_test;
use rinch::render_surface::{RenderSurface, RenderSurfaceHandle, create_render_surface};
use rinch_core::Component;
use rinch_core::dom::RenderScope;
use rinch_core::element::ThemeProviderProps;

const WEBGPU_THAT_KEEPS_LOSING_DEVICES: &str = "
    window.__requestedAt = [];
    const limits = new Proxy({}, { get: () => 8192 });
    const adapter = {
        features: new Set(),
        limits,
        info: { description: 'stand-in', isFallbackAdapter: false,
                subgroupMinSize: 4, subgroupMaxSize: 4 },
        requestDevice: async () => {
            window.__requestedAt.push(performance.now());
            return { features: new Set(), limits, queue: {}, destroy() {},
                     lost: Promise.resolve({ reason: 'unknown', message: 'driver fault' }) };
        },
    };
    Object.defineProperty(navigator, 'gpu', {
        configurable: true,
        value: { requestAdapter: async () => adapter, wgslLanguageFeatures: new Set(),
                 getPreferredCanvasFormat: () => 'bgra8unorm' },
    });
";

/// When each device was requested, in milliseconds.
fn requested_at() -> Vec<f64> {
    js_sys::Array::from(&js_sys::eval("window.__requestedAt").unwrap())
        .iter()
        .map(|t| t.as_f64().unwrap())
        .collect()
}

async fn sleep(ms: i32) {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        web_sys::window()
            .unwrap()
            .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms)
            .unwrap();
    });
    wasm_bindgen_futures::JsFuture::from(promise).await.unwrap();
}

/// Wait until `done`, 10 seconds at most.
async fn wait_until(done: impl Fn() -> bool) {
    for _ in 0..1000 {
        if done() {
            return;
        }
        sleep(10).await;
    }
}

fn mount(host: &web_sys::Element, surface: &RenderSurfaceHandle) -> rinch_web::RootHandle {
    let surface = surface.clone();
    rinch_web::mount_into(
        host,
        ThemeProviderProps::default(),
        move |scope: &mut RenderScope| {
            RenderSurface {
                surface: Some(surface.clone()),
                ..Default::default()
            }
            .render(scope, &[])
        },
    )
}

#[page_test]
async fn a_device_that_keeps_getting_lost_is_given_up_on() {
    js_sys::eval(WEBGPU_THAT_KEEPS_LOSING_DEVICES).unwrap();
    let surface = create_render_surface();
    surface.set_gpu_render_callback(|_| {});
    let cpu_frames: Rc<Cell<u32>> = Rc::default();
    let drawn = cpu_frames.clone();
    surface.set_render_callback(move |_, _, _| drawn.set(drawn.get() + 1));
    let document = web_sys::window().unwrap().document().unwrap();
    let host = document.create_element("div").unwrap();
    host.set_attribute("style", "position: fixed; width: 120px; height: 80px;")
        .unwrap();
    document.body().unwrap().append_child(&host).unwrap();

    // Unmounted in the wait after the second loss: nothing is requested.
    let root = mount(&host, &surface);
    wait_until(|| requested_at().len() == 2).await;
    sleep(100).await;
    root.unmount();
    sleep(700).await;
    assert_eq!(requested_at().len(), 2, "no surface, no request");

    // Mounted again, it goes on, to the limit.
    let root = mount(&host, &surface);
    wait_until(|| cpu_frames.get() > 0).await;
    assert!(cpu_frames.get() > 0, "the render callback draws at the end");
    assert!(!surface.gpu_frames_available());
    let at = requested_at();
    assert_eq!(at.len(), 5, "five devices were requested: {at:?}");
    let waits: Vec<f64> = at.windows(2).map(|w| w[1] - w[0]).collect();
    assert!(
        waits[0] < 400.0,
        "the first loss waits for nothing: {waits:?}"
    );
    assert!(waits[2] >= 1000.0 && waits[3] >= 2000.0, "{waits:?}");
    sleep(300).await;
    assert_eq!(requested_at().len(), 5, "and no more");

    root.unmount();
    host.remove();
}
