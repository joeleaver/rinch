//! A surface worker in the browser (#3894, stage W1; the `surface-worker`
//! feature): in a Web Worker with an `OffscreenCanvas` where WebGPU works in
//! workers, else its steps in turn on the page's thread.
//!
//! Which of the two runs depends on the browser, and each test states both
//! answers. Headless Chrome and Firefox (CI) have no WebGPU adapter: the steps
//! run in turn, input and messages are heard, and the app is told that no
//! frame will come. A browser with one gives the steps a thread of their own.
//! This package's `webdriver.json` turns no software adapter on, since the
//! other tests pin what a browser without one does. To see that half, point
//! `WASM_BINDGEN_TEST_WEBDRIVER_JSON` at a file with
//!
//! ```text
//! { "goog:chromeOptions": { "args": ["--enable-unsafe-webgpu",
//!   "--ignore-gpu-blocklist", "--use-angle=gl-egl",
//!   "--enable-features=Vulkan,VulkanFromANGLE", "--disable-vulkan-surface"] },
//!   "moz:firefoxOptions": { "prefs": { "dom.webgpu.enabled": true,
//!   "dom.webgpu.workers.enabled": true, "gfx.webgpu.ignore-blocklist": true } } }
//! ```
//!
//! and set `LIBGL_ALWAYS_SOFTWARE=1` and `VK_DRIVER_FILES` to lavapipe's file, so
//! that no real GPU is used. Then Chrome 159 has SwiftShader's WebGPU over a
//! software GL, and Firefox 160 has lavapipe: every test passes in both, on a
//! thread of its own. (With `--use-webgpu-adapter=swiftshader` alone Chrome takes
//! the device away after one frame, from plain JavaScript too.)
//!
//! The desktop twin of the script is `crates/rinch/src/shell/rinch_runtime/
//! raw_events_tests/surface_worker_3894.rs`.

#[path = "../../../rinch/tests/support/surface_worker_script.rs"]
mod script;

use std::cell::RefCell;
use std::rc::Rc;

use crate::page_frame::page_test;
use rinch::render_surface::{RenderSurface, RenderSurfaceHandle};
use rinch::surface_worker::{SurfaceWorkerHandle, SurfaceWorkerOptions, SurfaceWorkerStatus};
use rinch::worker::WorkerEvent;
use rinch_core::Component;
use rinch_core::Signal;
use rinch_core::dom::RenderScope;
use rinch_core::element::ThemeProviderProps;
use rinch_web::RootHandle;
use script::{Does, HEARD, SCRIPT, Script};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

async fn pause(ms: i32) {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        web_sys::window()
            .unwrap()
            .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms)
            .unwrap();
    });
    wasm_bindgen_futures::JsFuture::from(promise).await.unwrap();
}

/// Whether a dedicated worker of this browser gets a WebGPU adapter and can
/// draw to an `OffscreenCanvas`: asked of the browser itself, not of rinch.
async fn a_worker_has_webgpu() -> bool {
    const ASK: &str = "(async () => {
        let has = false;
        try {
            has = !!(await navigator.gpu.requestAdapter())
                && !!new OffscreenCanvas(1, 1).getContext('webgpu');
        } catch (e) {}
        postMessage(has);
    })();";
    let parts = js_sys::Array::of1(&ASK.into());
    let bag = web_sys::BlobPropertyBag::new();
    bag.set_type("text/javascript");
    let blob = web_sys::Blob::new_with_str_sequence_and_options(&parts, &bag).unwrap();
    let url = web_sys::Url::create_object_url_with_blob(&blob).unwrap();
    let worker = web_sys::Worker::new(&url).unwrap();
    let asked = worker.clone();
    let answer = js_sys::Promise::new(&mut |resolve, _| {
        let f = Closure::once_into_js(move |e: web_sys::MessageEvent| {
            let _ = resolve.call1(&JsValue::NULL, &e.data());
        });
        asked.set_onmessage(Some(f.unchecked_ref()));
    });
    let has = wasm_bindgen_futures::JsFuture::from(answer).await.unwrap();
    worker.terminate();
    web_sys::Url::revoke_object_url(&url).unwrap();
    has.is_truthy()
}

/// Where the steps run in this browser.
async fn expected() -> SurfaceWorkerStatus {
    let status = if a_worker_has_webgpu().await {
        SurfaceWorkerStatus::OwnThread
    } else {
        SurfaceWorkerStatus::NoGpu
    };
    web_sys::console::log_1(&format!("surface_worker_3894: {status:?}").into());
    status
}

type Got = Rc<RefCell<Vec<WorkerEvent<String>>>>;
/// A worker and what it told.
type Made = (SurfaceWorkerHandle<Script>, Got);

/// A worker and its surface, 200×100 at (50, 50).
struct Page {
    worker: SurfaceWorkerHandle<Script>,
    got: Got,
    shown: Signal<bool>,
    host: web_sys::HtmlElement,
    root: Option<RootHandle>,
}

fn collect(worker: &SurfaceWorkerHandle<Script>) -> Got {
    let got: Got = Rc::default();
    let g = got.clone();
    worker.on_event(move |e| g.borrow_mut().push(e));
    got
}

fn page() -> Page {
    page_with(SurfaceWorkerOptions::default())
}

fn page_with(options: SurfaceWorkerOptions) -> Page {
    // The tests share a page, whose pointer the last one left where this
    // surface will be: it would be entered as it mounts.
    let away = pointer("pointermove", 500.0, 400.0, -1, 0);
    document().body().unwrap().dispatch_event(&away).unwrap();
    let host: web_sys::HtmlElement = document().create_element("div").unwrap().unchecked_into();
    host.set_attribute(
        "style",
        "position: fixed; left: 50px; top: 50px; width: 200px; height: 100px;",
    )
    .unwrap();
    document().body().unwrap().append_child(&host).unwrap();
    let shown = Signal::new(true);
    let made: Rc<RefCell<Option<Made>>> = Rc::default();
    let m = made.clone();
    let root = rinch_web::mount_into(
        &host,
        ThemeProviderProps::default(),
        move |scope: &mut RenderScope| {
            let worker = SurfaceWorkerHandle::with_options("here".into(), options.clone());
            let surface = worker.surface();
            let got = collect(&worker);
            *m.borrow_mut() = Some((worker, got));
            let root = scope.create_element("div");
            root.set_attribute("style", "width: 100%; height: 100%");
            rinch_core::show_dom(
                scope,
                &root,
                move || shown.get(),
                move |scope| {
                    RenderSurface {
                        surface: Some(surface.clone()),
                        ..Default::default()
                    }
                    .render(scope, &[])
                },
                None::<fn(&mut RenderScope) -> rinch_core::dom::NodeHandle>,
            );
            root
        },
    );
    let (worker, got) = made.borrow_mut().take().expect("mounted");
    Page {
        worker,
        got,
        shown,
        host,
        root: Some(root),
    }
}

impl Page {
    fn replies(&self) -> Vec<String> {
        let got = self.got.borrow();
        got.iter()
            .filter_map(|e| match e {
                WorkerEvent::Message(m) => Some(m.clone()),
                _ => None,
            })
            .collect()
    }

    fn errors(&self) -> Vec<String> {
        let got = self.got.borrow();
        got.iter()
            .filter_map(|e| match e {
                WorkerEvent::Error(m) => Some(m.clone()),
                _ => None,
            })
            .collect()
    }

    fn frames(&self) -> Vec<String> {
        let mut all = self.replies();
        all.retain(|r| r.starts_with("frame"));
        all
    }

    fn heard(&self) -> Vec<String> {
        let mut all = self.replies();
        all.retain(|r| !r.starts_with("frame"));
        all
    }

    /// Wait up to twenty seconds: a worker instantiates the module first.
    async fn wait(&self, what: &str, done: impl Fn(&Self) -> bool) {
        for _ in 0..2000 {
            if done(self) {
                return;
            }
            pause(10).await;
        }
        panic!("timed out: {what}; got {:?}", self.got.borrow());
    }

    async fn until_heard(&self, reply: &str) {
        self.wait(reply, |p| p.replies().iter().any(|r| r == reply))
            .await;
    }

    fn canvas(&self) -> web_sys::HtmlCanvasElement {
        let id = format!("rinch-surface-{}", self.worker.surface().id());
        document()
            .get_element_by_id(&id)
            .expect("the surface's canvas")
            .unchecked_into()
    }

    /// The last frame's size, as it told it.
    fn last_size(&self) -> Option<String> {
        let frames = self.frames();
        Some(frames.last()?.split(' ').nth(2)?.to_string())
    }

    fn unmount(&mut self) {
        if let Some(root) = self.root.take() {
            root.unmount();
        }
        self.host.remove();
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.unmount();
    }
}

fn physical(w: f64, h: f64) -> String {
    let ratio = web_sys::window().unwrap().device_pixel_ratio();
    format!("{}x{}", (w * ratio).round(), (h * ratio).round())
}

fn pointer(name: &str, x: f32, y: f32, button: i16, buttons: u16) -> web_sys::PointerEvent {
    let init = web_sys::PointerEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_pointer_type("mouse");
    init.set_pointer_id(1);
    init.set_is_primary(true);
    init.set_client_x(x as i32 + 50);
    init.set_client_y(y as i32 + 50);
    init.set_button(button);
    init.set_buttons(buttons);
    web_sys::PointerEvent::new_with_event_init_dict(name, &init).unwrap()
}

fn key(name: &str) {
    let init = web_sys::KeyboardEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_code("KeyW");
    init.set_key("w");
    let event = web_sys::KeyboardEvent::new_with_keyboard_event_init_dict(name, &init).unwrap();
    let target = document()
        .active_element()
        .unwrap_or_else(|| document().body().unwrap().into());
    target.dispatch_event(&event).unwrap();
}

/// Do all of the script, in one go.
fn play(page: &Page) {
    let canvas = page.canvas();
    let send = |event: &web_sys::Event| {
        canvas.dispatch_event(event).unwrap();
    };
    // The buttons that are down, which a browser says with every move.
    let mut held = 0;
    for does in SCRIPT {
        match *does {
            Does::Send(message) => page.worker.send(message.into()),
            Does::Move(x, y) => send(&pointer("pointermove", x, y, -1, held)),
            Does::Press(x, y) => {
                held = 1;
                send(&pointer("pointerdown", x, y, 0, held));
            }
            Does::Release(x, y) => {
                held = 0;
                send(&pointer("pointerup", x, y, 0, held));
            }
            Does::Wheel(x, y) => {
                let init = web_sys::WheelEventInit::new();
                init.set_bubbles(true);
                init.set_cancelable(true);
                init.set_client_x(x as i32 + 50);
                init.set_client_y(y as i32 + 50);
                init.set_delta_y(40.0);
                send(&web_sys::WheelEvent::new_with_event_init_dict("wheel", &init).unwrap());
            }
            Does::KeyDown => key("keydown"),
            Does::KeyUp => key("keyup"),
        }
    }
}

/// All of it before the worker can have started: kept for it, in order. The
/// same answers as on the desktop.
#[page_test]
async fn input_and_messages_are_heard_in_the_one_order() {
    let status = expected().await;
    let p = page();
    pause(0).await; // the canvas's own microtask
    assert_eq!(p.worker.status(), SurfaceWorkerStatus::Starting);
    play(&p);
    p.until_heard("message 4 four").await;
    assert_eq!(p.heard(), HEARD);
    if status == SurfaceWorkerStatus::NoGpu {
        p.wait("the news", |p| !p.errors().is_empty()).await;
        assert!(p.errors()[0].contains("no WebGPU"), "{:?}", p.errors());
        assert_eq!(p.errors().len(), 1);
    } else {
        p.wait("a frame", |p| !p.frames().is_empty()).await;
        assert!(p.errors().is_empty(), "{:?}", p.errors());
    }
    assert_eq!(p.worker.status(), status);
}

/// The same with the steps in turn on the page's thread, whatever a worker
/// could do here.
#[page_test]
async fn in_turn_the_answers_are_the_same() {
    let webgpu = expected().await == SurfaceWorkerStatus::OwnThread;
    let p = page_with(SurfaceWorkerOptions::new().__in_turn());
    pause(0).await;
    play(&p);
    p.until_heard("message 4 four").await;
    assert_eq!(p.heard(), HEARD);
    if webgpu {
        p.wait("a frame", |p| !p.frames().is_empty()).await;
        assert_eq!(p.worker.status(), SurfaceWorkerStatus::InterfaceThread);
        assert_eq!(p.last_size(), Some(physical(200.0, 100.0)));
        // On demand, at the page's pace.
        pause(200).await;
        let still = p.frames().len();
        pause(200).await;
        assert_eq!(p.frames().len(), still);
        p.worker.send("animate".into());
        p.wait("more", |p| p.frames().len() > still + 10).await;
    } else {
        p.wait("the news", |p| !p.errors().is_empty()).await;
        assert_eq!(p.worker.status(), SurfaceWorkerStatus::NoGpu);
    }
}

/// Keep the page's thread for `ms`.
fn hold_the_page(ms: f64) {
    let now = || web_sys::window().unwrap().performance().unwrap().now();
    let until = now() + ms;
    while now() < until {}
}

/// While the page's thread is kept, its own frames stop. A worker's go on; in
/// turn there are none.
#[page_test]
async fn frames_go_on_while_the_page_is_busy() {
    let own = expected().await == SurfaceWorkerStatus::OwnThread;
    let p = page();
    p.worker.send("animate".into());
    p.until_heard("message 1 animate").await;
    if own {
        p.wait("frames", |p| p.frames().len() > 5).await;
    }
    let before = p.frames().len();
    hold_the_page(600.0);
    assert_eq!(p.frames().len(), before, "nothing ran on the page");
    // The replies that came meanwhile are heard now; well under the time the
    // same number of frames would take from here.
    pause(20).await;
    let meanwhile = p.frames().len() - before;
    if own {
        assert!(meanwhile >= 15, "{meanwhile} frames in 600 ms");
    } else {
        assert_eq!(meanwhile, 0);
    }
}

/// A new size is drawn at; none draws nothing; a surface taken from the page
/// and put back has a new canvas, and the worker that was there all the time.
#[page_test]
async fn sizes_and_remounts() {
    let own = expected().await == SurfaceWorkerStatus::OwnThread;
    let p = page();
    p.worker.send("one".into());
    p.until_heard("message 1 one").await;
    let size = |w: f64, h: f64| {
        let want = physical(w, h);
        move |p: &Page| p.last_size().as_ref() == Some(&want)
    };
    if own {
        p.wait("the first size", size(200.0, 100.0)).await;
        // On demand: nothing happens, so nothing is drawn.
        pause(200).await;
        let still = p.frames().len();
        pause(200).await;
        assert_eq!(p.frames().len(), still);
        p.host.style().set_property("width", "150px").unwrap();
        p.wait("the second", size(150.0, 100.0)).await;
        p.host.style().set_property("display", "none").unwrap();
        pause(100).await;
    }
    let drawn = p.frames().len();
    p.worker.send("hidden".into());
    p.until_heard("message 2 hidden").await;
    pause(100).await;
    assert_eq!(p.frames().len(), drawn, "nothing to draw on");
    p.host.style().remove_property("display").unwrap();
    if own {
        p.wait("shown again", |p| p.frames().len() > drawn).await;
    }

    let old = p.canvas();
    p.shown.set(false);
    pause(50).await;
    let drawn = p.frames().len();
    p.worker.send("away".into());
    p.until_heard("message 3 away").await;
    pause(100).await;
    assert_eq!(p.frames().len(), drawn, "it is away");
    p.shown.set(true);
    pause(50).await;
    assert!(!old.is_same_node(Some(&p.canvas())), "a new canvas");
    if own {
        p.wait("back", |p| p.frames().len() > drawn).await;
        assert!(p.errors().is_empty(), "{:?}", p.errors());
    }
    assert_eq!(p.heard()[0], "start here");
    assert_eq!(
        p.heard().iter().filter(|r| r.starts_with("start")).count(),
        1
    );
}

/// What the canvas shows is what the worker drew.
#[page_test]
async fn the_canvas_shows_the_workers_frame() {
    if expected().await != SurfaceWorkerStatus::OwnThread {
        return; // no frame to look at: the tests above pin the rest
    }
    let p = page();
    p.wait("a frame", |p| !p.frames().is_empty()).await;
    for (message, want) in [("green", [0, 255, 0, 255]), ("blue", [0, 0, 255, 255])] {
        p.worker.send(message.into());
        let mut got = Vec::new();
        for _ in 0..300 {
            got = middle(&p.canvas());
            if got == want {
                break;
            }
            pause(10).await;
        }
        assert_eq!(got, want, "{message}");
    }
}

fn middle(canvas: &web_sys::HtmlCanvasElement) -> Vec<u8> {
    let copy: web_sys::HtmlCanvasElement = document()
        .create_element("canvas")
        .unwrap()
        .unchecked_into();
    copy.set_width(1);
    copy.set_height(1);
    let context: web_sys::CanvasRenderingContext2d =
        copy.get_context("2d").unwrap().unwrap().unchecked_into();
    context
        .draw_image_with_html_canvas_element_and_dw_and_dh(canvas, 0.0, 0.0, 1.0, 1.0)
        .unwrap();
    let data = context.get_image_data(0.0, 0.0, 1.0, 1.0).unwrap();
    data.data().to_vec()
}

/// A worker whose device is gone for good draws no more and says so once; it
/// goes on hearing. (One the browser takes is asked for again: `web_gpu`.)
#[page_test]
async fn a_worker_without_its_device_still_hears() {
    if expected().await != SurfaceWorkerStatus::OwnThread {
        return; // no device to lose
    }
    let p = page();
    p.wait("a frame", |p| !p.frames().is_empty()).await;
    p.worker.send("animate".into());
    p.wait("frames", |p| p.frames().len() > 5).await;
    p.worker.send("destroy".into());
    p.wait("the news", |p| !p.errors().is_empty()).await;
    assert_eq!(p.worker.status(), SurfaceWorkerStatus::NoGpu);
    let drawn = p.frames().len();
    p.worker.send("after".into());
    p.until_heard("message 3 after").await;
    pause(100).await;
    assert_eq!(p.frames().len(), drawn);
    assert_eq!(p.errors().len(), 1, "{:?}", p.errors());
}

/// Two at once, one of which panics. On its own thread that ends it and no
/// other. (In turn a panic would end this page's instance, as any does.)
#[page_test]
async fn workers_are_apart() {
    let own = expected().await == SurfaceWorkerStatus::OwnThread;
    let (a, b) = (page(), page());
    a.worker.send("for a".into());
    b.worker.send("for b".into());
    a.until_heard("message 1 for a").await;
    b.until_heard("message 1 for b").await;
    if own {
        a.wait("a's frame", |p| !p.frames().is_empty()).await;
        a.worker.send("panic".into());
        a.wait("the error", |p| !p.errors().is_empty()).await;
        // What it said is in the console: the page hears of the trap, as from
        // a `rinch::worker` ("unreachable", in Firefox "unreachable executed").
        let errors = a.errors();
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].starts_with("the worker failed: "), "{errors:?}");
        assert_eq!(a.worker.status(), SurfaceWorkerStatus::Ended);
        a.worker.send("late".into());
        pause(50).await;
        assert_eq!(a.heard().last().unwrap(), "message 2 panic");
        assert!(a.canvas().is_connected(), "its last frame stays");
    }
    a.worker.stop();
    assert_eq!(a.worker.status(), SurfaceWorkerStatus::Ended);
    b.worker.send("again".into());
    b.until_heard("message 2 again").await;
    assert_eq!(a.heard().iter().filter(|r| r.contains("again")).count(), 0);
}

/// A worker that ended while its surface stays: the canvas went to it, and a
/// canvas that did throws when the page sizes it. The surface goes on being
/// laid out, and its next canvas is the page's again.
#[page_test]
async fn a_surface_outlives_its_worker() {
    let own = expected().await == SurfaceWorkerStatus::OwnThread;
    let p = page();
    p.worker.send("one".into());
    p.until_heard("message 1 one").await;
    if own {
        p.wait("a frame", |p| !p.frames().is_empty()).await;
    }
    p.worker.stop();
    let laid_out = |p: &Page| {
        let (w, h) = p.worker.surface().layout_size();
        format!("{w}x{h}")
    };
    p.host.style().set_property("width", "150px").unwrap();
    p.wait("the new size", |p| laid_out(p) == physical(150.0, 100.0))
        .await;
    p.shown.set(false);
    pause(50).await;
    p.shown.set(true);
    p.host.style().set_property("width", "120px").unwrap();
    p.wait("another canvas", |p| {
        let c = document().get_element_by_id(&format!("rinch-surface-{}", p.worker.surface().id()));
        c.is_some_and(|c| {
            let c: web_sys::HtmlCanvasElement = c.unchecked_into();
            format!("{}x{}", c.width(), c.height()) == physical(120.0, 100.0)
        })
    })
    .await;
}

/// The component's end is the worker's, though the app keeps the handle, also
/// before the worker has answered at all.
#[page_test]
async fn it_ends_with_its_component() {
    let mut early = page();
    early.unmount();
    assert_eq!(early.worker.status(), SurfaceWorkerStatus::Ended);
    let mut p = page();
    p.worker.send("one".into());
    p.until_heard("message 1 one").await;
    p.unmount();
    assert_eq!(p.worker.status(), SurfaceWorkerStatus::Ended);
    let heard = p.got.borrow().len();
    p.worker.send("two".into());
    p.worker.request_frame();
    pause(200).await;
    assert_eq!(p.got.borrow().len(), heard);
    assert_eq!(early.heard(), [""; 0]);
    let surface: RenderSurfaceHandle = p.worker.surface();
    assert_ne!(surface.id(), early.worker.surface().id());
}
