//! A surface worker (#3894, stage W1) in a window on a real adapter (CI's
//! `test-gpu (lavapipe)`). Its rules, without one: `surface_worker/tests.rs`.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, channel, sync_channel};
use std::time::{Duration, Instant};

use super::*;
use crate::render_surface::compositor_routing_tests::{presenting_lock, test_gpu};
use crate::render_surface::{
    GpuSurfaceFrame, REDRAW_CALLBACK_TEST_LOCK, RenderSurface, RenderSurfaceHandle, SurfaceStatus,
    TEST_WINDOW, clear_redraw_callback, forget_gpu_device, forget_window_surfaces, set_presenter,
    set_redraw_callback, unregister_render_surface,
};
use crate::shell::desktop::gpu_generation;
use crate::shell::gpu_device::GPU;
use crate::surface_worker::tests::script::{Script, clear};
use crate::surface_worker::{Next, SurfaceWorker, SurfaceWorkerContext, SurfaceWorkerHandle};
use crate::worker::WorkerEvent;
use rinch_core::Component;

const SIZE: (u32, u32) = (120, 80);
const LONG: Duration = Duration::from_secs(60);

/// A window all of whose content is `surface`, presenting to a stand-in
/// swapchain.
fn window(surface: RenderSurfaceHandle) -> RinchRuntime {
    let component = move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute("style", "position: fixed; inset: 0");
        let surface = RenderSurface {
            surface: Some(surface.clone()),
            ..Default::default()
        };
        root.append_child(&surface.render(scope, &[]));
        root
    };
    let mut rt = RinchRuntime::new("t", SIZE.0, SIZE.1, component, &[]);
    rt.main.facts_key = TEST_WINDOW;
    let (w, h) = (SIZE.0 as f32, SIZE.1 as f32);
    rt.main.app.mount_component(w, h);
    rt.main.app.resolve_and_repaint(w, h);
    let gpu = test_gpu();
    let mut r = WgpuRenderer::offscreen(
        gpu.device.clone(),
        gpu.queue.clone(),
        SIZE.0,
        SIZE.1,
        wgpu::TextureFormat::Rgba8Unorm,
    );
    r.presenter.stand_in = Some(Vec::new());
    rt.main.renderer = Some(r);
    set_redraw_callback(TEST_WINDOW, Arc::new(|| {}));
    rt
}

fn close(surface: &RenderSurfaceHandle) {
    set_presenter(TEST_WINDOW, None);
    clear_redraw_callback(TEST_WINDOW);
    forget_window_surfaces(TEST_WINDOW);
    unregister_render_surface(surface.id());
}

/// The middle pixel.
fn middle(picture: &wgpu::Texture) -> [u8; 4] {
    let gpu = test_gpu();
    let (width, height) = (picture.width(), picture.height());
    let rgba = crate::shell::screenshot::capture_live_texture_rgba(
        &crate::device_life::DeviceLife::default(),
        &gpu.device,
        &gpu.queue,
        picture,
        width,
        height,
        wgpu::TextureFormat::Rgba8Unorm,
    )
    .unwrap();
    let at = (height as usize / 2 * width as usize + width as usize / 2) * 4;
    rgba[at..at + 4].try_into().unwrap()
}

/// Paint until the window shows `want`.
fn paint_until(rt: &mut RinchRuntime, want: [u8; 4]) {
    let until = Instant::now() + LONG;
    let mut got = [0; 4];
    while got != want {
        assert!(Instant::now() < until, "{got:?}, not {want:?}");
        rinch_core::reactive::drain_main_callbacks();
        rt.main.paint_gpu_at(1.0, SIZE).unwrap();
        let shown = &rt.main.renderer.as_ref().unwrap().presenter.stand_in;
        if let Some(picture) = shown.as_ref().unwrap().last() {
            got = middle(picture);
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// A worker's frames are the window's picture: the first, one a message asks
/// for, and one after the device was replaced.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_a_surface_workers_frames_are_shown_3894() {
    let _p = presenting_lock();
    let _redraw = REDRAW_CALLBACK_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    crate::shell::renderer::set_gpu_presenting(true);
    test_gpu();
    rinch_core::mark_host_thread();
    let worker = SurfaceWorkerHandle::<Script>::new("here".into());
    let mut rt = window(worker.surface());
    paint_until(&mut rt, GREEN);
    worker.send("blue".into());
    paint_until(&mut rt, BLUE);

    let before = gpu_generation();
    let (instance, handle) = GPU.stack().expect("published");
    GPU.retire();
    forget_gpu_device();
    GPU.publish(instance, handle).expect("published again");
    let device = std::rc::Rc::new(std::cell::Cell::new(0));
    let seen = device.clone();
    worker.on_event(move |event| {
        if let WorkerEvent::Message(m) = event
            && let Some((_, generation)) = m.split_once("device ")
        {
            seen.set(generation.parse::<u64>().unwrap());
        }
    });
    let until = Instant::now() + LONG;
    while device.get() <= before {
        assert!(Instant::now() < until, "no frame on the new device");
        rinch_core::reactive::drain_main_callbacks();
        std::thread::sleep(Duration::from_millis(1));
    }
    paint_until(&mut rt, BLUE);
    close(&worker.surface());
    worker.stop();
    crate::shell::renderer::set_gpu_presenting(false);
}

/// Numbers its frames in their colour.
struct Numbered(u32);

impl SurfaceWorker for Numbered {
    type Init = ();
    type Message = ();
    type Reply = ();
    fn start(_: (), _: &SurfaceWorkerContext<()>) -> Self {
        Self(0)
    }
    fn frame(&mut self, frame: &GpuSurfaceFrame<'_>) -> Next {
        self.0 += 1;
        let [low, high, ..] = self.0.to_le_bytes();
        let of = |byte: u8| f64::from(byte) / 255.0;
        clear(
            frame,
            wgpu::Color {
                r: of(low),
                g: of(high),
                b: of(200),
                a: 1.0,
            },
        );
        Next::Frame
    }
}

/// The interface's thread: shows the worker, says when its frames are the
/// presenter thread's, and hangs until told. It does not call
/// `mark_host_thread`, which would make it an interface thread beside the main
/// one: a window, and so its presenter, has the main one's surfaces only.
fn interface(shown_to: SyncSender<wgpu::Texture>, stuck: SyncSender<()>, go: Receiver<()>) {
    let worker = SurfaceWorkerHandle::<Numbered>::new(());
    let surface = worker.surface();
    let mut rt = window(surface.clone());
    let r = rt.main.renderer.as_mut().unwrap();
    r.presenter.shown_to = Some(shown_to);
    r.start_presenter(None, None, Box::new(|| {}));
    let mailbox = r.thread.as_ref().expect("a thread").mailbox().clone();
    set_presenter(TEST_WINDOW, Some(mailbox));
    let until = Instant::now() + LONG;
    while surface.status() != SurfaceStatus::Presented {
        assert!(Instant::now() < until, "{:?}", surface.status());
        rt.main.paint_gpu_at(1.0, SIZE).unwrap();
        std::thread::sleep(Duration::from_millis(5));
    }
    stuck.send(()).unwrap();
    let _ = go.recv();
    close(&surface);
}

/// The worker's frames go on, in order, while the interface does nothing.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_a_surface_worker_goes_on_while_the_interface_is_stuck_3894() {
    let _p = presenting_lock();
    let _redraw = REDRAW_CALLBACK_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    crate::shell::renderer::set_gpu_presenting(true);
    test_gpu();
    let (shown_to, shown) = sync_channel(0);
    let (stuck_to, stuck) = sync_channel(1);
    let (go, wait) = channel::<()>();
    let window = std::thread::spawn(move || interface(shown_to, stuck_to, wait));
    let until = Instant::now() + LONG;
    let (mut newest, mut frames) = (0, None);
    while frames != Some(60) {
        if stuck.try_recv().is_ok() {
            frames = Some(0);
        }
        let left = until.saturating_duration_since(Instant::now());
        let picture = shown.recv_timeout(left).expect("another picture");
        let [low, high, blue, _] = middle(&picture);
        if blue != 200 {
            continue; // before its first frame
        }
        let number = u32::from_le_bytes([low, high, 0, 0]);
        assert!(number >= newest, "an older frame came back");
        if number > newest
            && let Some(frames) = &mut frames
        {
            *frames += 1;
        }
        newest = number;
    }
    drop(shown);
    drop(go);
    window.join().unwrap();
    crate::shell::renderer::set_gpu_presenting(false);
}
