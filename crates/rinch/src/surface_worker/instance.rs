//! The worker's side on the web: one [`SurfaceWorker`] in a Web Worker's own
//! instance of the module, drawing into the canvas the page handed over.
//!
//! Frames run in the worker's `requestAnimationFrame`, which the browser fires
//! whatever the page's thread is doing. The device is `rinch::web_gpu`'s, of
//! this instance: the app's start function runs here too, so what it set with
//! `set_gpu_config` before mounting counts here as well, and a lost device is
//! requested again.

use std::cell::{Cell, RefCell};

use wasm_bindgen::prelude::*;

use super::steps::{RunSteps, Start};
use super::wire::ToWorker;
use super::*;
use crate::render_surface::scale_to_fit;
use crate::web_gpu::{CanvasGpu, DeviceFor, FrameCanvas};
use crate::worker::Replies;

type AnimationFrame = Closure<dyn FnMut()>;

thread_local! {
    /// The worker, taken out while its code runs.
    static WORKER: RefCell<Option<Box<dyn RunSteps>>> = const { RefCell::new(None) };
    static REPLIES: RefCell<Option<Replies<FromWorker>>> = const { RefCell::new(None) };
    static CANVAS: RefCell<Option<FrameCanvas>> = const { RefCell::new(None) };
    static CANVAS_GPU: RefCell<Option<CanvasGpu>> = const { RefCell::new(None) };
    static SIZE: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
    /// The page was told whether this instance can draw.
    static ANSWERED: Cell<bool> = const { Cell::new(false) };
    /// The device was lost for good, as far as was known.
    static TOLD_NO_GPU: Cell<bool> = const { Cell::new(false) };
    /// A frame is due.
    static DUE: Cell<bool> = const { Cell::new(false) };
    /// An animation frame is on its way.
    static COMING: Cell<bool> = const { Cell::new(false) };
    static ON_FRAME: RefCell<Option<AnimationFrame>> = const { RefCell::new(None) };
}

struct InstanceLink;

impl Link for InstanceLink {
    fn say(&self, said: FromWorker) {
        say(said);
    }
    fn request_frame(&self) {
        frame_due();
    }
    fn lock(&self, on: bool) {
        say(FromWorker::Lock(on));
    }
}

fn say(said: FromWorker) {
    REPLIES.with(|r| {
        if let Some(replies) = r.borrow().as_ref() {
            replies.send(said);
        }
    });
}

/// The [`Worker`](crate::worker::Worker)'s handler: one message of the page's.
pub(super) fn on_message<W: SurfaceWorker>(message: ToWorker, replies: &Replies<FromWorker>) {
    handle(message, replies, super::steps::start::<W>);
}

fn handle(message: ToWorker, replies: &Replies<FromWorker>, start: Start) {
    match message {
        ToWorker::Probe => {
            REPLIES.with(|r| *r.borrow_mut() = Some(replies.clone()));
            crate::web_gpu::set_worker_hooks(device_settled, wants_device);
            answer_probe();
        }
        ToWorker::Start(init) => match start(init, Arc::new(InstanceLink)) {
            Ok(worker) => {
                WORKER.with(|w| *w.borrow_mut() = Some(worker));
                frame_due();
            }
            Err(why) => say(FromWorker::Failed(why)),
        },
        ToWorker::Step(step) => {
            with_worker(|worker| worker.take(step));
            frame_due();
        }
        ToWorker::Canvas(w, h) => {
            let canvas = crate::worker::take_object()
                .and_then(|o| o.dyn_into::<web_sys::OffscreenCanvas>().ok())
                .map(FrameCanvas::Offscreen);
            // The old canvas's wgpu surface goes with it.
            CANVAS_GPU.with(|g| g.borrow_mut().take());
            CANVAS.with(|c| *c.borrow_mut() = canvas);
            SIZE.set((w, h));
            if has_canvas() {
                // Ask again: a loss or a wait may have passed without one.
                crate::web_gpu::device_for_frame();
            } else {
                crate::web_gpu::surfaces_gone();
            }
            frame_due();
        }
        ToWorker::NoCanvas => {
            CANVAS_GPU.with(|g| g.borrow_mut().take());
            CANVAS.with(|c| c.borrow_mut().take());
            crate::web_gpu::surfaces_gone();
        }
        ToWorker::Frame => frame_due(),
        ToWorker::Size(w, h) => {
            if SIZE.replace((w, h)) != (w, h) {
                frame_due();
            }
        }
    }
}

/// Run `f` on the worker, which is out of its place meanwhile: its code may
/// call back here.
fn with_worker<R>(f: impl FnOnce(&mut dyn RunSteps) -> R) -> Option<R> {
    let mut worker = WORKER.with(|w| w.borrow_mut().take())?;
    let answer = f(&mut *worker);
    WORKER.with(|w| *w.borrow_mut() = Some(worker));
    Some(answer)
}

fn answer_probe() {
    let answer = match crate::web_gpu::device_for_frame() {
        DeviceFor::Pending => return,
        DeviceFor::Ready(..) => FromWorker::CanDraw,
        DeviceFor::Unavailable => FromWorker::NoGpu(NO_WEBGPU.into()),
    };
    if !ANSWERED.replace(true) {
        say(answer);
    }
}

const NO_WEBGPU: &str = "there is no WebGPU device: the surface worker draws no frames";

fn has_canvas() -> bool {
    CANVAS.with(|c| c.borrow().is_some())
}

/// Whether a device is to be requested unasked: for the page's probe, or to
/// draw into a canvas.
fn wants_device() -> bool {
    !ANSWERED.get() || has_canvas()
}

/// The device arrived, was replaced, or will not come.
fn device_settled() {
    if !ANSWERED.get() {
        return answer_probe();
    }
    // Asking sets a wait's timer and requests after it: not without a canvas.
    let unavailable = if has_canvas() {
        matches!(crate::web_gpu::device_for_frame(), DeviceFor::Unavailable)
    } else {
        crate::web_gpu::device_unavailable()
    };
    if unavailable {
        TOLD_NO_GPU.set(true);
        say(FromWorker::NoGpu(NO_WEBGPU.into()));
    } else {
        if TOLD_NO_GPU.replace(false) {
            say(FromWorker::CanDraw);
        }
        frame_due();
    }
}

/// Draw at the next animation frame, once there is something to draw into.
fn frame_due() {
    DUE.set(true);
    schedule();
}

fn schedule() {
    let (w, h) = SIZE.get();
    let ready = DUE.get() && w > 0 && h > 0 && has_canvas() && crate::web_gpu::device_ready();
    if !ready || COMING.replace(true) {
        return;
    }
    ON_FRAME.with(|f| {
        let mut f = f.borrow_mut();
        let closure = f.get_or_insert_with(|| Closure::new(animate));
        let scope: web_sys::DedicatedWorkerGlobalScope = js_sys::global().unchecked_into();
        let callback = closure.as_ref().unchecked_ref();
        if scope.request_animation_frame(callback).is_err() {
            // An engine without animation frames in workers: about the same pace.
            let _ = scope.set_timeout_with_callback_and_timeout_and_arguments_0(callback, 16);
        }
    });
}

fn animate() {
    COMING.set(false);
    let (w, h) = SIZE.get();
    let Some(canvas) = CANVAS.with(|c| c.borrow().clone()) else {
        return;
    };
    let DeviceFor::Ready(gpu, generation) = crate::web_gpu::device_for_frame() else {
        return; // `device_settled` goes on
    };
    if w == 0 || h == 0 {
        return;
    }
    let target = scale_to_fit((w, h), gpu.device.limits().max_texture_dimension_2d);
    with_worker(|worker| {
        CANVAS_GPU.with(|state| {
            crate::web_gpu::draw_on_canvas(
                &canvas,
                state,
                &gpu,
                generation,
                target,
                &mut |frame| {
                    // Before the frame: what it asks for itself stays asked.
                    DUE.set(false);
                    if worker.draw(frame) {
                        DUE.set(true);
                    }
                },
            );
            if matches!(&*state.borrow(), Some(CanvasGpu::Refused)) {
                // Not again at every animation frame: until another canvas.
                CANVAS.with(|c| c.borrow_mut().take());
                say(FromWorker::Error(
                    "the surface's canvas takes no WebGPU context: the surface worker draws no \
                     frames"
                        .into(),
                ));
            }
        });
    });
    schedule();
}
