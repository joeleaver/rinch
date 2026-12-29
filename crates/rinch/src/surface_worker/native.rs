//! The desktop's surface worker: a thread that takes its steps from a queue
//! and publishes its frames ([`GpuTextureRegistrar::publish`]).
//!
//! **Pace.** It draws a frame only once the last one was read by the window's
//! presenter thread or paint, so it draws at the window's rate, and none for a
//! surface nothing shows. Everything it waits for wakes one condition variable:
//! steps, a texture that came free or was read, a mount, a new device.

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::AtomicBool;
use std::sync::{Condvar, Mutex, Weak as SyncWeak};
use std::time::{Duration, Instant};

use rinch_core::HostThread;

use super::pool::Pool;
use super::steps::{self, RunSteps, Step};
use super::*;
use crate::render_surface::{DESKTOP_GPU_FRAME_FORMAT, GpuTextureRegistrar, scale_to_fit};
use crate::shell::desktop::{GpuHandle, gpu_generation, gpu_handle};
use crate::shell::renderer::gpu_presenting;

/// The largest side the window's presenter thread shows as it is.
const MAX_SIDE: u32 = 8192;

/// How long an app that ends waits for its workers' steps to return.
const EXIT_WAIT: Duration = Duration::from_secs(1);

#[derive(Default)]
struct Mail {
    steps: VecDeque<Step>,
    /// A frame was asked for.
    requested: bool,
    /// Something a frame waits for may have changed.
    woken: bool,
    stop: bool,
}

/// What the interface, the event thread and the presenter share with the
/// worker's thread. Its lock is held for a swap, never while app code runs.
#[derive(Default)]
struct Shared {
    mail: Mutex<Mail>,
    wake: Condvar,
    started: AtomicBool,
}

impl Shared {
    fn tell(&self, f: impl FnOnce(&mut Mail)) {
        let mut mail = self.mail.lock().unwrap();
        if !mail.stop {
            f(&mut mail);
            self.wake.notify_one();
        }
    }

    fn push(&self, step: Step) {
        self.tell(|mail| mail.steps.push_back(step));
    }

    fn stop(&self) {
        let mut mail = self.mail.lock().unwrap();
        mail.stop = true;
        let dropped = std::mem::take(&mut mail.steps);
        self.wake.notify_one();
        drop(mail);
        drop(dropped);
    }

    fn is_stopped(&self) -> bool {
        self.mail.lock().unwrap().stop
    }

    /// What there is to do: the steps, and whether a frame was asked for.
    /// `None`: stop.
    fn take(&self) -> Option<(VecDeque<Step>, bool)> {
        let mut mail = self.mail.lock().unwrap();
        mail.woken = false;
        let steps = std::mem::take(&mut mail.steps);
        let requested = std::mem::take(&mut mail.requested);
        (!mail.stop).then_some((steps, requested))
    }

    /// Wait until [`take`](Self::take) has something, or for `limit`.
    fn wait(&self, limit: Option<Duration>) {
        let quiet = |mail: &mut Mail| {
            !(mail.stop || mail.woken || mail.requested || !mail.steps.is_empty())
        };
        let mail = self.mail.lock().unwrap();
        match limit {
            Some(limit) => drop(self.wake.wait_timeout_while(mail, limit, quiet).unwrap()),
            None => drop(self.wake.wait_while(mail, quiet).unwrap()),
        }
    }
}

struct ThreadLink {
    id: u64,
    home: HostThread,
    shared: Arc<Shared>,
    control: RawInputControl,
}

impl Link for ThreadLink {
    fn say(&self, said: FromWorker) {
        if !self.shared.is_stopped() {
            let id = self.id;
            self.home.run(move || deliver(id, said));
        }
    }

    fn request_frame(&self) {
        self.shared.tell(|mail| mail.requested = true);
    }

    fn lock(&self, on: bool) {
        if self.shared.is_stopped() {
            return;
        }
        if on {
            self.control.request_lock();
        } else {
            self.control.release_lock();
        }
    }
}

/// The interface's side of a worker's thread.
pub(super) struct Driver {
    shared: Arc<Shared>,
}

impl Driver {
    pub(super) fn send(&self, message: Vec<u8>) {
        self.shared.push(Step::Message(message));
    }

    pub(super) fn request_frame(&self) {
        self.shared.tell(|mail| mail.requested = true);
    }

    pub(super) fn end(self) {
        self.shared.stop();
    }

    pub(super) fn status(&self) -> SurfaceWorkerStatus {
        if self.shared.started.load(Ordering::Acquire) {
            SurfaceWorkerStatus::OwnThread
        } else {
            SurfaceWorkerStatus::Starting
        }
    }
}

pub(super) fn spawn<W: SurfaceWorker>(
    id: u64,
    init: Vec<u8>,
    surface: &RenderSurfaceHandle,
    options: SurfaceWorkerOptions,
) -> (Driver, RawInputControl) {
    let shared = Arc::new(Shared::default());
    let to_worker = shared.clone();
    let control = surface.set_raw_input_handler(options.input, move |input| {
        to_worker.push(Step::Input(input.clone()));
    });
    let registrar = surface.gpu_registrar();
    let watch = shared.clone();
    registrar
        .slot()
        .watch(Some(Arc::new(move || watch.tell(|mail| mail.woken = true))));
    let home = HostThread::current();
    let link = Arc::new(ThreadLink {
        id,
        home,
        shared: shared.clone(),
        control: control.clone(),
    });
    let alive = Alive::new(&shared);
    let spawned = std::thread::Builder::new()
        .name(format!("rinch-surface-worker-{id}"))
        .spawn(move || {
            // As a `rinch::worker` it may start no worker; unlike there, no loop
            // runs rinch tasks or timers here.
            crate::worker::enter_worker_thread();
            let ran = catch_unwind(AssertUnwindSafe(|| {
                run(steps::start::<W>, init, &link, &registrar)
            }));
            registrar.slot().watch(None);
            let failed = match ran {
                Ok(Ok(())) => None,
                Ok(Err(why)) => Some(why),
                Err(panic) => Some(format!(
                    "the surface worker panicked: {}",
                    crate::worker::panic_message(&*panic)
                )),
            };
            if let Some(why) = failed {
                link.say(FromWorker::Failed(why));
            }
            link.shared.stop();
            // The exit waits for `alive`: what may hold textures goes first.
            drop((registrar, link));
            drop(alive);
        });
    if let Err(e) = spawned {
        shared.stop();
        let why = format!("the surface worker's thread could not start: {e}");
        home.run(move || deliver(id, FromWorker::Failed(why)));
    }
    (Driver { shared }, control)
}

/// Tests: as before the process's first device, which another test published.
#[cfg(test)]
pub(super) static NO_DEVICE_YET: AtomicBool = AtomicBool::new(false);

/// What a frame would be drawn with now.
enum Ground {
    Ready(Box<GpuHandle>, (u32, u32)),
    /// Something is missing whose arrival wakes the thread.
    Wait,
    /// The surface has a size and there has been no device, or rinch gave the
    /// GPU up after a loss: is the window drawn without one?
    NoGpu,
}

fn ground(surface: &GpuTextureRegistrar) -> Ground {
    let size = surface.layout_size();
    if !surface.is_mounted() || size.0 == 0 || size.1 == 0 {
        return Ground::Wait;
    }
    #[cfg(test)]
    if NO_DEVICE_YET.load(Ordering::SeqCst) {
        return Ground::NoGpu;
    }
    let Some(gpu) = gpu_handle() else {
        // Not while one is being replaced: the windows are the GPU's until
        // rinch gives it up.
        return if gpu_generation() == 0 || !gpu_presenting() {
            Ground::NoGpu
        } else {
            Ground::Wait
        };
    };
    if surface.slot().awaits_reader() {
        return Ground::Wait;
    }
    let max = gpu.device.limits().max_texture_dimension_2d.min(MAX_SIDE);
    Ground::Ready(Box::new(gpu), scale_to_fit(size, max))
}

/// The thread's life: `Ok` when it was stopped.
fn run(
    start: steps::Start,
    init: Vec<u8>,
    link: &Arc<ThreadLink>,
    surface: &GpuTextureRegistrar,
) -> Result<(), String> {
    let shared = &link.shared;
    if shared.is_stopped() {
        return Ok(());
    }
    let mut worker = start(init, link.clone())?;
    shared.started.store(true, Ordering::Release);
    let mut pool = Pool::default();
    let mut due = true;
    // The size and device of the last frame.
    let mut drawn = None;
    let mut told_no_gpu = false;
    loop {
        let Some((steps, requested)) = shared.take() else {
            return Ok(());
        };
        due |= requested || !steps.is_empty();
        for step in steps {
            if shared.is_stopped() {
                return Ok(());
            }
            worker.take(step);
        }
        let mut limit = None;
        match ground(surface) {
            Ground::Ready(gpu, size) => {
                let now = Some((size, gpu.generation()));
                if (due || drawn != now)
                    && let Some(texture) = pool.target(surface, &gpu, size)
                {
                    if std::mem::take(&mut told_no_gpu) {
                        link.say(FromWorker::CanDraw);
                    }
                    due = draw(&mut *worker, &gpu, &texture);
                    drawn = now;
                    if surface.publish(texture).is_err() {
                        // The device was replaced meanwhile, which `drawn` tells.
                        pool.lost_one();
                    }
                    continue;
                }
            }
            Ground::NoGpu if !told_no_gpu => {
                // Not before the window is shown: one that is prepared hidden
                // has its device later.
                if surface.is_visible() {
                    told_no_gpu = true;
                    link.say(FromWorker::NoGpu(
                        "the window has no GPU renderer: the surface worker draws no frames".into(),
                    ));
                } else {
                    limit = Some(Duration::from_millis(100));
                }
            }
            Ground::NoGpu | Ground::Wait => {}
        }
        shared.wait(limit);
    }
}

fn draw(
    worker: &mut dyn RunSteps,
    gpu: &GpuHandle,
    texture: &crate::render_surface::SurfaceTexture,
) -> bool {
    worker.draw(&GpuSurfaceFrame {
        device: &gpu.device,
        queue: &gpu.queue,
        texture: &texture.texture,
        target: &texture.view,
        format: DESKTOP_GPU_FRAME_FORMAT,
        size: texture.size,
        generation: gpu.generation(),
    })
}

/// The threads that run, for the end of the app.
static RUNNING: Mutex<Vec<(SyncWeak<Shared>, u64)>> = Mutex::new(Vec::new());
static ENDED: Condvar = Condvar::new();

/// A thread's entry in [`RUNNING`], from before it starts until its last use of
/// the GPU.
struct Alive(u64);

impl Alive {
    fn new(shared: &Arc<Shared>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let key = NEXT.fetch_add(1, Ordering::Relaxed);
        RUNNING.lock().unwrap().push((Arc::downgrade(shared), key));
        Self(key)
    }
}

impl Drop for Alive {
    fn drop(&mut self) {
        RUNNING.lock().unwrap().retain(|(_, key)| *key != self.0);
        ENDED.notify_all();
    }
}

/// Dropped when the app has ended: stops the workers that are left and waits
/// until none is in a step, since the process's exit would take the graphics
/// driver from under one that draws. Not for one that is stuck.
pub(crate) struct FinishAtExit;

impl Drop for FinishAtExit {
    fn drop(&mut self) {
        if !finish(EXIT_WAIT) {
            tracing::warn!("rinch: the app ends while a surface worker is still in a step");
        }
    }
}

/// Stop every worker's thread and wait for them, at most `limit`. Whether all
/// have ended.
pub(super) fn finish(limit: Duration) -> bool {
    let until = Instant::now() + limit;
    let mut running = RUNNING.lock().unwrap();
    let left: Vec<_> = running.iter().filter_map(|(s, _)| s.upgrade()).collect();
    for shared in left {
        shared.stop();
    }
    while !running.is_empty() {
        let now = Instant::now();
        if now >= until {
            return false;
        }
        running = ENDED.wait_timeout(running, until - now).unwrap().0;
    }
    true
}
