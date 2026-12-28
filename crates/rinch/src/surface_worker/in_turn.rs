//! A surface worker's steps in turn on the page's thread, where a worker cannot
//! draw: input and messages in a microtask of their own, frames in the
//! surface's GPU render callback.

use std::collections::VecDeque;

use wasm_bindgen::prelude::*;

use super::steps::{RunSteps, Start, Step};
use super::*;

pub(super) struct InTurn {
    id: u64,
    surface: RenderSurfaceHandle,
    /// The worker, taken out while its code runs.
    worker: RefCell<Option<Box<dyn RunSteps>>>,
    steps: RefCell<VecDeque<Step>>,
    /// What starts it, until it has.
    init: RefCell<Option<(Start, Vec<u8>)>>,
    /// A microtask is on its way.
    coming: Cell<bool>,
    ended: Cell<bool>,
    told_no_gpu: Cell<bool>,
}

thread_local! {
    /// By worker id: a [`Link`] is `Send`, so holds no more than the id.
    static HERE: RefCell<HashMap<u64, Weak<InTurn>>> = RefCell::new(HashMap::new());
}

struct PageLink(u64);

impl PageLink {
    fn with(&self, f: impl FnOnce(&Rc<InTurn>)) {
        if let Some(here) = HERE.with(|h| h.borrow().get(&self.0).and_then(Weak::upgrade)) {
            f(&here);
        }
    }
}

impl Link for PageLink {
    fn say(&self, said: FromWorker) {
        // Later, as everywhere: the worker's code is running.
        let id = self.0;
        microtask(move || deliver(id, said));
    }
    fn request_frame(&self) {
        self.with(|here| here.surface.request_frame());
    }
    fn lock(&self, on: bool) {
        self.with(|here| {
            if !on {
                if here.surface.has_pointer_lock() {
                    crate::window::exit_pointer_lock();
                }
            } else if let Err(why) = here.surface.request_pointer_lock() {
                tracing::warn!("a surface worker's pointer lock: {why}");
            }
        });
    }
}

fn microtask(f: impl FnOnce() + 'static) {
    if let Some(window) = web_sys::window() {
        window.queue_microtask(Closure::once_into_js(f).unchecked_ref());
    }
}

impl InTurn {
    pub(super) fn new(
        id: u64,
        surface: RenderSurfaceHandle,
        start: Start,
        init: Vec<u8>,
        steps: VecDeque<Step>,
    ) -> Rc<Self> {
        let here = Rc::new(Self {
            id,
            surface: surface.clone(),
            worker: RefCell::new(None),
            steps: RefCell::new(steps),
            init: RefCell::new(Some((start, init))),
            coming: Cell::new(false),
            ended: Cell::new(false),
            told_no_gpu: Cell::new(false),
        });
        HERE.with(|h| h.borrow_mut().insert(id, Rc::downgrade(&here)));
        let weak = Rc::downgrade(&here);
        // Without a WebGPU device the surface runs this one: the page has none
        // either.
        surface.set_continuous(false);
        let told = weak.clone();
        surface.set_render_callback(move |_, _, _| {
            if let Some(here) = told.upgrade()
                && !here.told_no_gpu.replace(true)
            {
                PageLink(id).say(FromWorker::NoGpu(
                    "there is no WebGPU device: the surface worker draws no frames".into(),
                ));
            }
        });
        surface.set_gpu_render_callback(move |frame| {
            if let Some(here) = weak.upgrade() {
                here.draw(frame);
            }
        });
        here.schedule();
        here
    }

    pub(super) fn push(self: &Rc<Self>, step: Step) {
        self.steps.borrow_mut().push_back(step);
        self.schedule();
    }

    fn schedule(self: &Rc<Self>) {
        if !self.coming.replace(true) {
            let here = self.clone();
            microtask(move || {
                here.coming.set(false);
                if here.take_steps() {
                    here.surface.request_frame();
                }
            });
        }
    }

    /// Start the worker if it has not been, and give it the steps there are.
    /// Whether there was anything.
    fn take_steps(&self) -> bool {
        if self.ended.get() {
            return false;
        }
        let mut any = false;
        let init = self.init.borrow_mut().take();
        if let Some((start, init)) = init {
            match start(init, Arc::new(PageLink(self.id))) {
                Ok(worker) => *self.worker.borrow_mut() = Some(worker),
                Err(why) => PageLink(self.id).say(FromWorker::Failed(why)),
            }
            any = true;
        }
        let Some(mut worker) = self.worker.borrow_mut().take() else {
            return any;
        };
        while !self.ended.get() {
            let Some(step) = self.steps.borrow_mut().pop_front() else {
                break;
            };
            worker.take(step);
            any = true;
        }
        self.put_back(worker);
        any
    }

    fn draw(&self, frame: &GpuSurfaceFrame<'_>) {
        if self.told_no_gpu.replace(false) {
            PageLink(self.id).say(FromWorker::CanDraw);
        }
        self.take_steps();
        let Some(mut worker) = self.worker.borrow_mut().take() else {
            return;
        };
        if worker.draw(frame) {
            self.surface.request_frame();
        }
        self.put_back(worker);
    }

    fn put_back(&self, worker: Box<dyn RunSteps>) {
        if !self.ended.get() {
            *self.worker.borrow_mut() = Some(worker);
        }
    }

    pub(super) fn has_started(&self) -> bool {
        self.init.borrow().is_none()
    }

    pub(super) fn end(&self) {
        self.ended.set(true);
        HERE.with(|h| h.borrow_mut().remove(&self.id));
        self.steps.borrow_mut().clear();
        let worker = self.worker.borrow_mut().take();
        drop(worker);
    }
}
