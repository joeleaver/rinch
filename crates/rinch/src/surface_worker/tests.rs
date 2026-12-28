//! A surface worker's thread on wgpu's no-op backend, which needs no adapter.
//! The test plays the window: it reads the newest texture as a presenter does.
//! With real frames in a window:
//! `shell/rinch_runtime/paint/surface_worker_3894_tests.rs`.

#[path = "../../tests/support/surface_worker_script.rs"]
pub(crate) mod script;
mod wire;

use std::sync::MutexGuard;
use std::sync::atomic::AtomicUsize;
use std::time::{Duration, Instant};

use rinch_core::reactive::{Scope, drain_main_callbacks};

use self::script::Script;
use super::*;
use crate::render_surface::compositor_routing_tests::presenting_lock;
use crate::render_surface::free_answers_3894_tests::noop_gpu;
use crate::render_surface::{
    clear_redraw_callback, forget_gpu_device, forget_window_surfaces, mount_render_surface,
    note_window_surfaces, set_redraw_callback, unregister_render_surface, update_layout_size_by_id,
};
use crate::shell::desktop::gpu_generation;
use crate::shell::gpu_device::GPU;
use crate::shell::renderer::set_gpu_presenting;

const LONG: Duration = Duration::from_secs(20);

/// The window these tests show surfaces in: no other test's.
const WINDOW: Option<u64> = Some(38_941);

fn instance() -> wgpu::Instance {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = wgpu::Backends::NOOP;
    descriptor.backend_options.noop.enable = true;
    wgpu::Instance::new(descriptor)
}

/// A device in [`GPU`]'s place, and the one that was there again at the end.
struct Device(Option<(wgpu::Instance, crate::shell::desktop::GpuHandle)>);

impl Device {
    fn publish() -> Self {
        let before = GPU.stack();
        GPU.retire();
        GPU.publish(instance(), noop_gpu()).expect("published");
        Self(before)
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        GPU.retire();
        forget_gpu_device();
        if let Some((instance, handle)) = self.0.take() {
            GPU.publish(instance, handle);
        }
    }
}

/// A worker that follows the script, and its replies.
pub(crate) struct Desk {
    pub(crate) worker: SurfaceWorkerHandle<Script>,
    got: Rc<RefCell<Vec<WorkerEvent<String>>>>,
    _device: Device,
    _lock: MutexGuard<'static, ()>,
}

impl Desk {
    pub(crate) fn new() -> Self {
        let lock = presenting_lock();
        rinch_core::mark_host_thread();
        let device = Device::publish();
        let worker = SurfaceWorkerHandle::<Script>::new("here".into());
        let got: Rc<RefCell<Vec<_>>> = Rc::default();
        let g = got.clone();
        worker.on_event(move |e| g.borrow_mut().push(e));
        Self {
            worker,
            got,
            _device: device,
            _lock: lock,
        }
    }

    /// Its surface in a page, at `size`.
    fn mounted(size: (u32, u32)) -> Self {
        let desk = Self::new();
        mount_render_surface(&desk.worker.surface());
        desk.show_window();
        desk.size(size);
        desk
    }

    /// Its surface is in a window that is shown.
    fn show_window(&self) {
        set_redraw_callback(WINDOW, Arc::new(|| {}));
        note_window_surfaces(WINDOW, &[self.worker.surface().id()]);
    }

    fn size(&self, (w, h): (u32, u32)) {
        update_layout_size_by_id(self.worker.surface().id(), w, h);
    }

    fn replies(&self) -> Vec<String> {
        let got = self.got.borrow();
        got.iter()
            .filter_map(|e| match e {
                WorkerEvent::Message(m) => Some(m.clone()),
                WorkerEvent::Error(_) => None,
            })
            .collect()
    }

    fn errors(&self) -> Vec<String> {
        let got = self.got.borrow();
        got.iter()
            .filter_map(|e| match e {
                WorkerEvent::Error(m) => Some(m.clone()),
                WorkerEvent::Message(_) => None,
            })
            .collect()
    }

    fn frames(&self) -> Vec<String> {
        let mut all = self.replies();
        all.retain(|r| r.starts_with("frame"));
        all
    }

    /// The replies but the frames.
    pub(crate) fn heard(&self) -> Vec<String> {
        let mut all = self.replies();
        all.retain(|r| !r.starts_with("frame"));
        all
    }

    pub(crate) fn has(&self, reply: &str) -> bool {
        self.replies().iter().any(|r| r == reply)
    }

    #[track_caller]
    pub(crate) fn wait(&self, what: &str, done: impl Fn(&Self) -> bool) {
        let until = Instant::now() + LONG;
        loop {
            drain_main_callbacks();
            if done(self) {
                return;
            }
            assert!(
                Instant::now() < until,
                "timed out: {what}; got {:?}",
                self.got.borrow()
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// What there is after a moment in which nothing is to happen: the worker
    /// has answered a message sent now, and had time for a frame.
    fn settle(&self) {
        let marks = |d: &Self| d.heard().iter().filter(|r| r.ends_with(" mark")).count();
        let before = marks(self);
        self.worker.send("mark".into());
        self.wait("a mark", |d| marks(d) > before);
        std::thread::sleep(Duration::from_millis(30));
        drain_main_callbacks();
    }

    /// The window shows the newest texture; its size.
    fn show(&self) -> Option<(u32, u32)> {
        let registrar = self.worker.surface().gpu_registrar();
        let held = registrar.slot().hold()?;
        Some((held.width, held.height))
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        self.worker.stop();
        unregister_render_surface(self.worker.surface().id());
        clear_redraw_callback(WINDOW);
        forget_window_surfaces(WINDOW);
        assert!(native::finish(LONG), "its thread ends");
        set_gpu_presenting(false);
    }
}

/// An animating worker draws a frame for each the window shows and no more,
/// in three textures at most.
#[test]
fn frames_go_at_the_windows_pace() {
    let desk = Desk::mounted((64, 48));
    desk.worker.send("animate".into());
    desk.wait("a frame", |d| !d.frames().is_empty());
    // Not shown yet: it waits, whatever else happens.
    desk.settle();
    assert_eq!(desk.frames().len(), 1);
    for shown in 1..=40 {
        assert_eq!(desk.show(), Some((64, 48)));
        desk.wait("the next frame", |d| d.frames().len() == shown + 1);
    }
    desk.settle();
    assert_eq!(desk.frames().len(), 41, "none that nothing shows");
    assert_eq!(desk.worker.status(), SurfaceWorkerStatus::OwnThread);
}

/// Three textures at most, and room again once one of another size or an old
/// device is given up.
#[test]
fn the_pool_has_three_textures() {
    let desk = Desk::new();
    mount_render_surface(&desk.worker.surface());
    desk.show_window();
    let registrar = desk.worker.surface().gpu_registrar();
    let mut pool = pool::Pool::default();
    let gpu = || crate::shell::desktop::gpu_handle().expect("published");
    let small = (8, 8);
    let mut taken: Vec<_> = (0..3)
        .map(|_| pool.target(&registrar, &gpu(), small).expect("room"))
        .collect();
    assert!(pool.target(&registrar, &gpu(), small).is_none());
    assert!(registrar.publish(taken.remove(0)).is_ok());
    assert!(registrar.publish(taken.remove(0)).is_ok());
    let again = pool
        .target(&registrar, &gpu(), small)
        .expect("the replaced one");
    assert!(pool.target(&registrar, &gpu(), small).is_none());
    assert!(registrar.publish(again).is_ok());
    // The one replaced now is of the wrong size: it makes room for another.
    let large = pool.target(&registrar, &gpu(), (9, 9)).expect("room");
    assert_eq!(large.size, (9, 9));
    assert!(pool.target(&registrar, &gpu(), (9, 9)).is_none());
}

/// A spare that was made on a device since replaced is not drawn into.
#[test]
fn a_spare_of_an_old_device_is_given_up() {
    let desk = Desk::new();
    mount_render_surface(&desk.worker.surface());
    desk.show_window();
    let registrar = desk.worker.surface().gpu_registrar();
    let mut pool = pool::Pool::default();
    let gpu = || crate::shell::desktop::gpu_handle().expect("published");
    let taken: Vec<_> = (0..3)
        .map(|_| pool.target(&registrar, &gpu(), (8, 8)).expect("room"))
        .collect();
    for texture in taken {
        assert!(registrar.publish(texture).is_ok());
    }
    // Two were replaced: this is one, and the pool has the other.
    let _drawn = pool.target(&registrar, &gpu(), (8, 8)).expect("free");
    replace_device();
    let next = pool.target(&registrar, &gpu(), (8, 8)).expect("room");
    assert_eq!(next.generation, gpu_generation());
}

/// The process's device again, under the next generation: what was made before
/// is an old device's.
fn replace_device() {
    let (instance, handle) = GPU.stack().expect("published");
    GPU.retire();
    forget_gpu_device();
    GPU.publish(instance, handle).expect("published again");
}

/// Without [`Next::Frame`] it draws only for a reason.
#[test]
fn a_frame_is_drawn_for_what_happens_and_no_other() {
    let desk = Desk::mounted((64, 48));
    desk.wait("the first frame", |d| d.frames().len() == 1);
    for _ in 0..5 {
        desk.show();
    }
    std::thread::sleep(Duration::from_millis(30));
    drain_main_callbacks();
    assert_eq!(desk.frames().len(), 1);
    desk.worker.request_frame();
    desk.wait("the asked frame", |d| d.frames().len() == 2);
    desk.show();
    // Several messages before the next frame are drawn in one.
    desk.size((0, 0));
    for _ in 0..3 {
        desk.worker.send("now".into());
    }
    desk.wait("the messages", |d| d.has("message 3 now"));
    assert_eq!(desk.frames().len(), 2);
    desk.size((64, 48));
    desk.wait("one for all", |d| d.frames().len() == 3);
    desk.show();
    std::thread::sleep(Duration::from_millis(30));
    drain_main_callbacks();
    assert_eq!(desk.frames().len(), 3);
}

#[test]
fn a_new_size_is_drawn_and_none_draws_nothing() {
    let desk = Desk::mounted((0, 0));
    desk.settle();
    assert!(desk.frames().is_empty(), "no size, no frame");
    desk.size((64, 48));
    desk.wait("the first size", |d| d.frames().len() == 1);
    desk.show();
    desk.size((100, 30));
    desk.wait("the second", |d| d.frames().len() == 2);
    assert_eq!(desk.show(), Some((100, 30)));
    // Wider than the presenter shows as it is: drawn smaller, in proportion.
    desk.size((16_384, 4_096));
    desk.wait("the third", |d| d.frames().len() == 3);
    assert_eq!(desk.show(), Some((8_192, 2_048)));
}

/// Away, the worker keeps its state and hears its messages; back, it draws
/// what came of them once.
#[test]
fn an_unmounted_surface_draws_when_it_is_back() {
    let desk = Desk::mounted((64, 48));
    desk.wait("the first frame", |d| d.frames().len() == 1);
    desk.show();
    let id = desk.worker.surface().id();
    unregister_render_surface(id);
    desk.worker.send("animate".into());
    desk.settle();
    assert_eq!(desk.heard()[1..], ["message 1 animate", "message 2 mark"]);
    assert_eq!(desk.frames().len(), 1);
    mount_render_surface(&desk.worker.surface());
    desk.size((64, 48));
    desk.wait("it is back", |d| d.frames().len() == 2);
}

/// The desktop's part of the `NoGpu` answer, and that it is given once, not
/// before the window is shown, and that a device that comes is drawn with.
#[test]
fn a_window_without_a_gpu_is_told_once() {
    let desk = Desk::new();
    native::NO_DEVICE_YET.store(true, Ordering::SeqCst);
    let surface = desk.worker.surface();
    mount_render_surface(&surface);
    desk.size((64, 48));
    desk.settle();
    assert_eq!(desk.errors(), [""; 0], "the window is not shown");
    desk.show_window();
    desk.wait("the news", |d| !d.errors().is_empty());
    assert_eq!(desk.worker.status(), SurfaceWorkerStatus::NoGpu);
    std::thread::sleep(Duration::from_millis(250));
    desk.settle();
    assert_eq!(desk.errors().len(), 1, "{:?}", desk.errors());
    assert!(desk.frames().is_empty());
    native::NO_DEVICE_YET.store(false, Ordering::SeqCst);
    crate::render_surface::device_changed();
    desk.wait("a frame after all", |d| d.frames().len() == 1);
    assert_eq!(desk.worker.status(), SurfaceWorkerStatus::OwnThread);
}

/// A replaced device: the next frame is on the new one, though the last was
/// never shown and nothing else asked for it.
#[test]
fn a_replaced_device_is_drawn_with() {
    let desk = Desk::mounted((64, 48));
    desk.worker.send("animate".into());
    for shown in 1..=5 {
        desk.wait("frames", |d| d.frames().len() == shown);
        desk.show();
    }
    desk.wait("one not shown", |d| d.frames().len() == 6);
    desk.worker.send("still".into());
    desk.settle();
    let first = gpu_generation();
    for _ in 0..4 {
        let before = desk.frames().len();
        replace_device();
        desk.wait("a frame on the new one", |d| d.frames().len() > before);
        let now = format!("device {}", gpu_generation());
        assert!(desk.frames().last().unwrap().ends_with(&now));
        assert_eq!(desk.show(), Some((64, 48)));
    }
    assert!(gpu_generation() > first);
}

/// A lost device is no news while the windows wait for another; once rinch
/// has given the GPU up it is, once.
#[test]
fn a_gpu_given_up_is_told_once() {
    let desk = Desk::mounted((64, 48));
    desk.wait("a frame", |d| d.frames().len() == 1);
    desk.show();
    set_gpu_presenting(true);
    let (instance, handle) = GPU.stack().expect("published");
    GPU.retire();
    forget_gpu_device();
    crate::render_surface::device_changed();
    desk.settle();
    assert_eq!(desk.errors(), [""; 0], "it is being replaced");
    // Long after the loss was announced: this alone tells it.
    set_gpu_presenting(false);
    desk.wait("the news", |d| !d.errors().is_empty());
    desk.settle();
    assert_eq!(desk.errors().len(), 1, "{:?}", desk.errors());
    assert_eq!(desk.worker.status(), SurfaceWorkerStatus::NoGpu);
    GPU.publish(instance, handle).expect("published again");
    desk.wait("a frame after all", |d| d.frames().len() > 1);
    assert_eq!(desk.worker.status(), SurfaceWorkerStatus::OwnThread);
}

#[test]
fn a_panic_ends_the_worker_and_leaves_its_last_frame() {
    let desk = Desk::mounted((64, 48));
    desk.wait("a frame", |d| d.frames().len() == 1);
    let other = SurfaceWorkerHandle::<Script>::new("other".into());
    let heard: Rc<Cell<u32>> = Rc::default();
    let h = heard.clone();
    other.on_event(move |_| h.set(h.get() + 1));
    desk.worker.send("panic".into());
    desk.worker.send("after".into());
    desk.wait("the error", |d| !d.errors().is_empty());
    assert_eq!(
        desk.errors(),
        ["the surface worker panicked: as the script says"]
    );
    assert_eq!(desk.worker.status(), SurfaceWorkerStatus::Ended);
    // Its value is dropped as its thread unwinds.
    assert_eq!(desk.heard(), ["start here", "message 1 panic", "dropped"]);
    assert_eq!(desk.show(), Some((64, 48)), "it stays");
    desk.worker.send("late".into());
    desk.worker.request_frame();
    // Another worker goes on.
    other.send("still here".into());
    desk.wait("the other", |_| heard.get() == 2);
    assert_eq!(desk.heard().len(), 3);
}

static LIVE: AtomicUsize = AtomicUsize::new(0);

/// Counts its lives, refuses some inits, and can hang.
struct Counted;

/// Zero is refused by the decoder.
#[derive(Debug)]
struct NonZero(u8);

impl WorkerMessage for NonZero {
    fn into_bytes(self) -> Vec<u8> {
        vec![self.0]
    }
    fn from_bytes(bytes: Vec<u8>) -> Option<Self> {
        bytes.first().filter(|b| **b != 0).map(|b| Self(*b))
    }
}

impl SurfaceWorker for Counted {
    type Init = NonZero;
    type Message = NonZero;
    type Reply = NonZero;
    fn start(_: NonZero, _: &SurfaceWorkerContext<NonZero>) -> Self {
        LIVE.fetch_add(1, Ordering::SeqCst);
        Self
    }
    fn message(&mut self, message: NonZero) {
        std::thread::sleep(Duration::from_millis(u64::from(message.0) * 10));
    }
    fn frame(&mut self, _: &GpuSurfaceFrame<'_>) -> Next {
        Next::Wait
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        LIVE.fetch_sub(1, Ordering::SeqCst);
    }
}

fn live(want: usize) {
    let until = Instant::now() + LONG;
    while LIVE.load(Ordering::SeqCst) != want {
        assert!(Instant::now() < until, "timed out: {want} live");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The component owns it; without one the handle does.
#[test]
fn it_lives_as_long_as_its_component_or_its_handle() {
    let desk = Desk::new();
    let scope = Scope::new();
    scope.run(|| {
        // Dropped at once: the component's all the same.
        drop(SurfaceWorkerHandle::<Counted>::new(NonZero(1)));
    });
    live(1);
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(LIVE.load(Ordering::SeqCst), 1);
    scope.dispose();
    live(0);

    let handle = SurfaceWorkerHandle::<Counted>::new(NonZero(1));
    let clone = handle.clone();
    live(1);
    drop(handle);
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(LIVE.load(Ordering::SeqCst), 1);
    drop(clone);
    live(0);

    let handle = SurfaceWorkerHandle::<Counted>::new(NonZero(1));
    live(1);
    handle.stop();
    assert_eq!(handle.status(), SurfaceWorkerStatus::Ended);
    live(0);
    drop(desk);
}

#[test]
fn what_does_not_decode_is_an_error() {
    let desk = Desk::new();
    let errors: Rc<RefCell<Vec<String>>> = Rc::default();
    let hear = |handle: &SurfaceWorkerHandle<Counted>| {
        let e = errors.clone();
        handle.on_event(move |event| match event {
            WorkerEvent::Error(why) => e.borrow_mut().push(why),
            WorkerEvent::Message(_) => panic!("it says nothing"),
        });
    };
    let bad = SurfaceWorkerHandle::<Counted>::new(NonZero(0));
    hear(&bad);
    desk.wait("the init's", |_| errors.borrow().len() == 1);
    assert_eq!(bad.status(), SurfaceWorkerStatus::Ended);
    let good = SurfaceWorkerHandle::<Counted>::new(NonZero(1));
    hear(&good);
    good.send(NonZero(0));
    desk.wait("the message's", |_| errors.borrow().len() == 2);
    assert_eq!(good.status(), SurfaceWorkerStatus::OwnThread, "it goes on");
    assert_eq!(
        *errors.borrow(),
        [
            "the surface worker's init could not be decoded",
            "a message could not be decoded"
        ]
    );
    drop(good);
    live(0);
}

/// The app's end waits for a step, but not for one that hangs.
#[test]
fn the_end_of_the_app_waits_for_a_step_but_not_for_good() {
    let desk = Desk::new();
    let handle = SurfaceWorkerHandle::<Counted>::new(NonZero(1));
    live(1);
    handle.send(NonZero(30));
    handle.send(NonZero(30));
    std::thread::sleep(Duration::from_millis(50));
    assert!(!native::finish(Duration::from_millis(20)), "in its step");
    let from = Instant::now();
    assert!(native::finish(LONG));
    assert!(
        from.elapsed() < Duration::from_millis(500),
        "the second message is not taken: {:?}",
        from.elapsed()
    );
    assert_eq!(LIVE.load(Ordering::SeqCst), 0);
    drop(desk);
}
