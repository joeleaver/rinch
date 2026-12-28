//! The page's side on the web: a [`Worker`] that is asked first whether it can
//! draw. If so it gets the worker's init, what came meanwhile, and the canvas;
//! if not the steps run here, in turn (`in_turn.rs`). It is asked before it has
//! anything, since a canvas handed over cannot be taken back, and a worker that
//! had started would have to be started twice.

use std::collections::VecDeque;

use wasm_bindgen::prelude::*;

use super::in_turn::InTurn;
use super::steps::{Start, Step};
use super::wire::ToWorker;
use super::*;
use crate::render_surface::CanvasTaker;
use crate::worker::Worker;

type PageWorker = Worker<ToWorker, FromWorker>;

enum Phase {
    /// Not known yet whether the worker can draw: what is sent is kept.
    Asking {
        init: Vec<u8>,
        steps: VecDeque<Step>,
    },
    /// The worker has it all.
    Own,
    InTurn(Rc<InTurn>),
    Ended,
}

struct Page {
    id: u64,
    surface: RenderSurfaceHandle,
    start: Start,
    phase: RefCell<Phase>,
    worker: RefCell<Option<PageWorker>>,
    /// The surface's canvas in the page, while mounted.
    canvas: RefCell<Option<web_sys::HtmlCanvasElement>>,
    /// The page may not size or draw into `canvas` any more, also once the worker
    /// has ended: it went to the worker, and setting its size would throw.
    transferred: Cell<bool>,
    size: Cell<(u32, u32)>,
    control: RefCell<Option<RawInputControl>>,
}

thread_local! {
    /// The raw input handler is `Send`, so holds no more than the id.
    static PAGES: RefCell<HashMap<u64, Weak<Page>>> = RefCell::new(HashMap::new());
}

pub(super) struct Driver {
    page: Rc<Page>,
}

impl Driver {
    pub(super) fn send(&self, message: Vec<u8>) {
        self.page.push(Step::Message(message));
    }

    /// One that comes before the start asks for nothing: the first is drawn
    /// anyway.
    pub(super) fn request_frame(&self) {
        let own = matches!(&*self.page.phase.borrow(), Phase::Own);
        if own {
            self.page.tell(ToWorker::Frame);
        } else {
            self.page.surface.request_frame();
        }
    }

    pub(super) fn end(self) {
        self.page.end();
    }

    pub(super) fn status(&self) -> SurfaceWorkerStatus {
        match &*self.page.phase.borrow() {
            Phase::Asking { .. } => SurfaceWorkerStatus::Starting,
            Phase::Own => SurfaceWorkerStatus::OwnThread,
            Phase::InTurn(here) if here.has_started() => SurfaceWorkerStatus::InterfaceThread,
            Phase::InTurn(_) => SurfaceWorkerStatus::Starting,
            Phase::Ended => SurfaceWorkerStatus::Ended,
        }
    }
}

pub(super) fn spawn<W: SurfaceWorker>(
    id: u64,
    init: Vec<u8>,
    surface: &RenderSurfaceHandle,
    options: SurfaceWorkerOptions,
) -> (Driver, RawInputControl) {
    let page = Rc::new(Page {
        id,
        surface: surface.clone(),
        start: super::steps::start::<W>,
        phase: RefCell::new(Phase::Asking {
            init,
            steps: VecDeque::new(),
        }),
        worker: RefCell::new(None),
        canvas: RefCell::new(None),
        transferred: Cell::new(false),
        size: Cell::new((0, 0)),
        control: RefCell::new(None),
    });
    PAGES.with(|p| p.borrow_mut().insert(id, Rc::downgrade(&page)));
    let control = surface.set_raw_input_handler(options.input, move |input| {
        let page = PAGES.with(|p| p.borrow().get(&id).and_then(Weak::upgrade));
        if let Some(page) = page {
            page.push(Step::Input(input.clone()));
        }
    });
    *page.control.borrow_mut() = Some(control.clone());
    if options.in_turn || !can_hand_over_a_canvas() {
        page.run_in_turn();
    } else {
        *surface.canvas_taker.borrow_mut() = Some(page.clone());
        let worker = PageWorker::spawn(super::instance::on_message::<W>);
        let weak = Rc::downgrade(&page);
        worker.on_event(move |event| {
            if let Some(page) = weak.upgrade() {
                page.hear(event);
            }
        });
        worker.send(ToWorker::Probe);
        *page.worker.borrow_mut() = Some(worker);
    }
    (Driver { page }, control)
}

fn can_hand_over_a_canvas() -> bool {
    let has = |object: &JsValue, name: &str| {
        js_sys::Reflect::has(object, &JsValue::from_str(name)).unwrap_or(false)
    };
    js_sys::Reflect::get(&js_sys::global(), &"HTMLCanvasElement".into())
        .and_then(|class| js_sys::Reflect::get(&class, &"prototype".into()))
        .is_ok_and(|canvas| canvas.is_object() && has(&canvas, "transferControlToOffscreen"))
}

impl Page {
    fn push(&self, step: Step) {
        let here = match &mut *self.phase.borrow_mut() {
            Phase::Asking { steps, .. } => {
                steps.push_back(step);
                return;
            }
            Phase::Own => None,
            Phase::InTurn(here) => Some(here.clone()),
            Phase::Ended => return,
        };
        match here {
            Some(here) => here.push(step),
            None => self.tell(ToWorker::Step(step)),
        }
    }

    fn tell(&self, message: ToWorker) {
        if let Some(worker) = self.worker.borrow().as_ref() {
            worker.send(message);
        }
    }

    fn hear(&self, event: WorkerEvent<FromWorker>) {
        let asking = matches!(&*self.phase.borrow(), Phase::Asking { .. });
        match event {
            WorkerEvent::Message(FromWorker::CanDraw) if asking => self.hand_over(),
            WorkerEvent::Message(FromWorker::NoGpu(why)) if asking => {
                tracing::debug!("rinch: a surface worker runs on the page's thread: {why}");
                self.run_in_turn();
            }
            WorkerEvent::Message(FromWorker::Lock(on)) => {
                if let Some(control) = self.control.borrow().as_ref() {
                    if on {
                        control.request_lock();
                    } else {
                        control.release_lock();
                    }
                }
            }
            WorkerEvent::Message(said) => deliver(self.id, said),
            // It could not even answer: no worker to be had here.
            WorkerEvent::Error(why) if asking => {
                tracing::warn!("rinch: a surface worker runs on the page's thread: {why}");
                self.run_in_turn();
            }
            WorkerEvent::Error(why) => {
                let ended = self.worker.borrow().as_ref().is_none_or(|w| w.is_ended());
                deliver(
                    self.id,
                    if ended {
                        FromWorker::Failed(why)
                    } else {
                        FromWorker::Error(why)
                    },
                );
            }
        }
    }

    /// The worker can draw: it gets everything.
    fn hand_over(&self) {
        let Phase::Asking { init, steps } = self.phase.replace(Phase::Own) else {
            return;
        };
        self.tell(ToWorker::Start(init));
        for step in steps {
            self.tell(ToWorker::Step(step));
        }
        self.hand_over_canvas();
    }

    fn hand_over_canvas(&self) {
        let canvas = self.canvas.borrow().clone();
        let Some(canvas) = canvas else { return };
        match canvas.transfer_control_to_offscreen() {
            Ok(offscreen) => {
                self.transferred.set(true);
                if let Some(worker) = self.worker.borrow().as_ref() {
                    worker.give_object(&offscreen);
                    let (w, h) = self.size.get();
                    worker.send(ToWorker::Canvas(w, h));
                }
            }
            Err(_) => deliver(
                self.id,
                FromWorker::Error(
                    "the surface's canvas could not be handed to its worker: the app has made a \
                     context on it (canvas_element())"
                        .into(),
                ),
            ),
        }
    }

    /// The worker cannot draw: its steps run here.
    fn run_in_turn(&self) {
        let phase = self.phase.replace(Phase::Ended);
        let Phase::Asking { init, steps } = phase else {
            self.phase.replace(phase);
            return;
        };
        self.surface.canvas_taker.borrow_mut().take();
        // Not `take` under the borrow: this runs inside the worker's own event.
        let worker = self.worker.borrow_mut().take();
        if let Some(worker) = worker {
            worker.terminate();
        }
        let here = InTurn::new(self.id, self.surface.clone(), self.start, init, steps);
        self.phase.replace(Phase::InTurn(here));
    }

    fn end(&self) {
        PAGES.with(|p| p.borrow_mut().remove(&self.id));
        let phase = self.phase.replace(Phase::Ended);
        if let Phase::InTurn(here) = phase {
            here.end();
        }
        let worker = self.worker.borrow_mut().take();
        drop(worker);
        if !self.transferred.get() {
            self.let_go();
        }
    }

    /// The surface forgets this page, which holds the surface: else neither
    /// would ever be freed.
    fn let_go(&self) {
        let taker = self.surface.canvas_taker.borrow_mut().take();
        drop(taker);
    }
}

impl CanvasTaker for Page {
    fn mounted(&self, canvas: &web_sys::HtmlCanvasElement, size: (u32, u32)) {
        *self.canvas.borrow_mut() = Some(canvas.clone());
        self.transferred.set(false);
        self.size.set(size);
        if matches!(&*self.phase.borrow(), Phase::Own) {
            self.hand_over_canvas();
        }
    }

    fn resized(&self, size: (u32, u32)) {
        self.size.set(size);
        if matches!(&*self.phase.borrow(), Phase::Own) {
            self.tell(ToWorker::Size(size.0, size.1));
        }
    }

    fn unmounted(&self) {
        self.canvas.borrow_mut().take();
        self.transferred.set(false);
        let (own, ended) = match &*self.phase.borrow() {
            Phase::Own => (true, false),
            Phase::Ended => (false, true),
            _ => (false, false),
        };
        if own {
            self.tell(ToWorker::NoCanvas);
        } else if ended {
            self.let_go();
        }
    }

    fn has_taken(&self) -> bool {
        self.transferred.get()
    }
}
