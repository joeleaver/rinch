//! The interface's side of a window's presenter thread, driven through the
//! runtime with a fake OS window and wgpu's no-op backend. The presenter
//! shows its pictures to the test, which holds it up by not looking.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::Duration;

use rinch_core::element::InputRegion;

use super::super::fake_os_window::FakeOsWindow;
use super::super::input_region::GIVEN;
use super::*;
use crate::render_surface::compositor_routing_tests::presenting_lock;
use crate::render_surface::free_answers_3894_tests::noop_gpu;
use crate::shell::desktop::GpuHandle;
use crate::shell::presenter::NO_THREADS;
use crate::shell::presenter_choice::set_presenter_threads;

#[path = "presenting_tests/from_the_event_thread.rs"]
mod from_the_event_thread;

const SIZE: (u32, u32) = (80, 60);
const LONG: Duration = Duration::from_secs(60);

thread_local! {
    static ROOT: RefCell<Option<NodeHandle>> = const { RefCell::new(None) };
}

fn component(scope: &mut RenderScope) -> NodeHandle {
    let root = scope.create_element("div");
    root.set_attribute("style", &style(10));
    ROOT.with(|r| *r.borrow_mut() = Some(root.clone()));
    root
}

fn style(width: u32) -> String {
    format!("width: {width}px; height: 20px; background: red")
}

/// The main window, shown, with a presenter thread. `shown` goes first: the
/// presenter waits for nobody then, and `rt` ends at once.
struct Win {
    shown: Receiver<wgpu::Texture>,
    rt: RinchRuntime,
}

impl Win {
    fn new(gpu: &GpuHandle) -> Self {
        let mut win = Self::without_presenter(gpu);
        win.present_from_a_thread();
        assert!(win.rt.main.is_presented_by_a_thread());
        GIVEN.with(|g| g.borrow_mut().clear());
        win
    }

    fn without_presenter(gpu: &GpuHandle) -> Self {
        let mut rt = RinchRuntime::new("t", SIZE.0, SIZE.1, component, &[]);
        rt.main.app.mount_component(SIZE.0 as f32, SIZE.1 as f32);
        rt.main.window = Some(FakeOsWindow::new(1.0, SIZE).into_window());
        let r = WgpuRenderer::offscreen(
            gpu.device.clone(),
            gpu.queue.clone(),
            SIZE.0,
            SIZE.1,
            wgpu::TextureFormat::Rgba8Unorm,
        );
        rt.main.renderer = Some(r);
        let (_, shown) = sync_channel(0);
        Self { shown, rt }
    }

    /// Start a presenter thread for the renderer there is.
    fn present_from_a_thread(&mut self) {
        let main = &mut self.rt.main;
        let (to, shown) = sync_channel(0);
        let r = main.renderer.as_mut().unwrap();
        r.presenter.stand_in = Some(Vec::new());
        r.presenter.shown_to = Some(to);
        self.shown = shown;
        set_presenter_threads(true);
        main.start_presenting();
        set_presenter_threads(false);
    }

    /// Paint with the root this wide.
    fn paint(&mut self, width: u32) {
        ROOT.with(|r| {
            let root = r.borrow();
            root.as_ref().unwrap().set_attribute("style", &style(width));
        });
        self.rt
            .main
            .app
            .resolve_and_repaint(SIZE.0 as f32, SIZE.1 as f32);
        self.rt.main.paint_gpu_at(1.0, SIZE).unwrap();
    }

    /// Take the picture the presenter holds out.
    fn look(&self) {
        self.shown.recv_timeout(LONG).expect("a picture");
    }

    fn until_taken(&self, serial: u64) {
        let thread = self.rt.main.renderer.as_ref().unwrap();
        let reports = thread.thread.as_ref().unwrap().reports().clone();
        until(|| reports.taken() >= serial);
    }
}

fn until(mut done: impl FnMut() -> bool) {
    let end = Instant::now() + LONG;
    while !done() {
        assert!(Instant::now() < end, "it never came");
        std::thread::yield_now();
    }
}

/// The interface paints no frame while the presenter has one to take, and is
/// asked for the one it owes when that is gone.
#[test]
fn a_paint_waits_until_the_last_frame_is_taken() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let mut win = Win::new(&gpu);
    assert!(!win.rt.main.defers_paint());
    win.paint(11);
    // The presenter shows it, and is not looked at.
    win.until_taken(1);
    assert!(!win.rt.main.defers_paint(), "taken: another may be painted");
    win.paint(12);
    assert!(win.rt.main.defers_paint());
    win.rt.settle_presenters();
    assert!(win.rt.main.presenting.paint_owed, "still not taken");
    win.look();
    win.until_taken(2);
    win.rt.settle_presenters();
    assert!(!win.rt.main.presenting.paint_owed, "asked for");
    assert!(!win.rt.main.defers_paint());
}

/// A window's input region goes to the surface once the frame it was
/// computed from has been taken, and is never committed by the window: only
/// the presenter commits, and is told to.
#[test]
fn a_region_goes_with_its_frame_and_the_window_commits_nothing() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let given = || GIVEN.with(|g| g.borrow().clone());
    let mut win = Win::new(&gpu);
    win.rt.main.input_region = InputRegion::Painted;
    let mailbox = {
        let r = win.rt.main.renderer.as_ref().unwrap();
        r.thread.as_ref().unwrap().mailbox().clone()
    };
    win.paint(11);
    // From here to each look the presenter is held up, and takes no message.
    win.until_taken(1);
    assert!(given().is_empty(), "not before the interface hears of it");
    win.rt.settle_presenters();
    assert_eq!(given(), [false]);
    assert!(mailbox.commit_waits());
    win.paint(30);
    win.rt.settle_presenters();
    assert_eq!(given(), [false], "frame 2 is not taken");
    win.look();
    win.until_taken(2);
    assert!(!mailbox.commit_waits());
    win.rt.settle_presenters();
    assert_eq!(given(), [false, false]);
    assert!(mailbox.commit_waits());
    // A mode with no layout to wait for goes at once.
    win.paint(40);
    win.look();
    win.until_taken(3);
    assert!(!mailbox.commit_waits());
    win.rt.main.input_region = InputRegion::None;
    win.rt.main.note_input_region_change();
    assert_eq!(given(), [false, false, false]);
    assert!(mailbox.commit_waits());
    win.rt.settle_presenters();
    assert_eq!(given().len(), 3, "not the older mode's of frame 3");
}

/// A hidden window's OS window goes when its presenter has let go of the
/// surface; showing it does not wait for that.
#[test]
fn a_hidden_window_goes_when_its_presenter_has_ended() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let mut win = Win::new(&gpu);
    let handle = win.rt.main.handle;
    win.paint(11);
    win.until_taken(1);
    win.rt.hide_window();
    assert!(win.rt.main.window.is_none());
    assert!(win.rt.main.parked_renderer.is_some(), "kept for the show");
    assert!(closing::deadline().is_some());
    assert!(win.rt.settle_presenters().is_empty());
    assert!(closing::has_window_of(handle), "its surface is in use");
    assert!(!win.rt.main.waits_for_old_window(), "a show may go on");
    win.look();
    until(|| {
        win.rt.settle_presenters();
        !closing::has_window_of(handle)
    });
    assert!(closing::deadline().is_none());
}

/// A window that becomes a layer surface is made again only after its old
/// one is gone: two windows of one app would be seen. A hide in between
/// cancels that.
#[test]
fn a_window_made_again_waits_for_its_old_one() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    for hidden in [false, true] {
        let mut win = Win::new(&gpu);
        win.paint(11);
        win.until_taken(1);
        win.rt.hide_window();
        win.rt.main.show_when_closed();
        assert!(win.rt.main.waits_for_old_window());
        assert!(win.rt.settle_presenters().is_empty(), "not yet");
        if hidden {
            win.rt.hide_window();
        }
        win.look();
        let made = Cell::new(Vec::new());
        until(|| {
            let roles = win.rt.settle_presenters();
            if !roles.is_empty() {
                made.set(roles);
            }
            !closing::has_window_of(win.rt.main.handle)
        });
        let want = if hidden { 0 } else { 1 };
        assert_eq!(made.take().len(), want, "hidden: {hidden}");
        assert!(win.rt.settle_presenters().is_empty(), "once");
    }
}

/// After a device loss the window's next surface waits for the old
/// presenter, which has the only one a window can have; not for ever.
#[test]
fn a_new_surface_waits_for_the_lost_devices_presenter() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let mut win = Win::new(&gpu);
    win.paint(11);
    win.until_taken(1);
    let now = Instant::now();
    win.rt.main.presenter_lost_its_device(now);
    assert!(!win.rt.main.is_presented_by_a_thread());
    assert_eq!(win.rt.main.surface_is_free(now), SurfaceIs::Held);
    // Asked again, it is the same wait.
    let later = now + PRESENTER_LIMIT;
    win.rt.main.presenter_lost_its_device(later);
    assert_eq!(win.rt.main.surface_is_free(later), SurfaceIs::Stuck);
    win.look();
    until(|| {
        let replaced = win.rt.main.presenting.replaced.as_ref();
        replaced.is_none_or(|(old, _)| old.has_ended())
    });
    assert_eq!(win.rt.main.surface_is_free(later), SurfaceIs::Free);
}

/// The app's `on_frame_composited` handlers run on the interface thread,
/// after the present, for each frame; what is queued when the window is
/// hidden still comes.
#[test]
fn handlers_get_the_frames_a_presenter_composited() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let mut win = Win::new(&gpu);
    let seen = Rc::new(Cell::new(0));
    // Registered after the presenter started.
    let handler = crate::composited_frame::on_frame_composited({
        let seen = seen.clone();
        move |_| seen.set(seen.get() + 1)
    });
    // A run slow enough for the handler misses none.
    for n in 1..=10 {
        win.paint(10 + n);
        win.look();
        until(|| {
            win.rt.settle_presenters();
            seen.get() == n
        });
    }
    win.paint(30);
    win.look();
    win.rt.hide_window();
    until(|| {
        win.rt.settle_presenters();
        !closing::has_window_of(win.rt.main.handle)
    });
    assert_eq!(seen.get(), 11, "the last one, handed over at the end");
    // Shown again, with a presenter of its own, it is still wanted.
    win.rt.main.renderer = win.rt.main.parked_renderer.take();
    win.rt.main.window = Some(FakeOsWindow::new(1.0, SIZE).into_window());
    win.rt.main.app.set_withdrawn(false);
    win.present_from_a_thread();
    win.paint(31);
    win.look();
    until(|| {
        win.rt.settle_presenters();
        seen.get() == 12
    });
    drop(handler);
}

/// A window hidden and shown again hands its frames over in their order,
/// also when the old presenter is the slower one.
#[test]
fn the_frames_before_a_hide_are_handed_over_first() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let mut win = Win::new(&gpu);
    let seen = Rc::new(Cell::new(0));
    let handler = crate::composited_frame::on_frame_composited({
        let seen = seen.clone();
        move |_| seen.set(seen.get() + 1)
    });
    win.paint(11);
    win.until_taken(1);
    win.rt.hide_window();
    // The old presenter is held up until its picture is looked at.
    let (_, none) = sync_channel(0);
    let old = std::mem::replace(&mut win.shown, none);
    win.rt.main.renderer = win.rt.main.parked_renderer.take();
    win.rt.main.window = Some(FakeOsWindow::new(1.0, SIZE).into_window());
    win.rt.main.app.set_withdrawn(false);
    win.present_from_a_thread();
    win.paint(12);
    // A frame's copy is queued before its picture is shown.
    win.look();
    win.rt.settle_presenters();
    assert_eq!(seen.get(), 0, "the old window's frame is still to come");
    old.recv_timeout(LONG).expect("a picture");
    until(|| {
        win.rt.settle_presenters();
        seen.get() == 2
    });
    drop(handler);
}

/// A handler of the presenter's own thread gets every picture before it is
/// shown, also while the interface does nothing, and goes on after a hide and
/// show. Its panic ends the app on the interface thread.
#[test]
fn a_handler_on_the_presenter_gets_each_frame_before_it_is_shown() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let mut win = Win::new(&gpu);
    let count = Arc::new(AtomicU32::new(0));
    let interface = std::thread::current().id();
    let handler = rinch_core::unowned(|| {
        let count = count.clone();
        crate::window::on_frame_composited_on_presenter(move |_| {
            assert_ne!(std::thread::current().id(), interface);
            if count.fetch_add(1, Ordering::Relaxed) == 3 {
                std::panic::panic_any("the fourth");
            }
        })
    });
    for n in 1..=2 {
        win.paint(10 + n);
        // Nothing of the interface runs: only its picture is looked at.
        win.look();
        assert_eq!(count.load(Ordering::Relaxed), n);
    }
    win.rt.hide_window();
    until(|| {
        win.rt.settle_presenters();
        !closing::has_window_of(win.rt.main.handle)
    });
    win.rt.main.renderer = win.rt.main.parked_renderer.take();
    win.rt.main.window = Some(FakeOsWindow::new(1.0, SIZE).into_window());
    win.rt.main.app.set_withdrawn(false);
    win.present_from_a_thread();
    win.paint(20);
    win.look();
    assert_eq!(count.load(Ordering::Relaxed), 3);
    win.until_taken(1);
    win.paint(21);
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        until(|| {
            win.rt.settle_presenters();
            false
        });
    }));
    assert_eq!(
        *panic.unwrap_err().downcast::<&str>().expect("its payload"),
        "the fourth"
    );
    drop(handler);
}

/// A window whose presenter thread cannot be made goes on in line as if it had
/// never been asked for one: a handler runs once a frame, on this thread, and
/// no frame is copied.
#[test]
fn a_window_that_gets_no_thread_is_presented_in_line() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let mut win = Win::without_presenter(&gpu);
    win.rt
        .main
        .renderer
        .as_mut()
        .unwrap()
        .presenter
        .hands_over_frames = true;
    NO_THREADS.set(true);
    win.present_from_a_thread();
    NO_THREADS.set(false);
    assert!(!win.rt.main.is_presented_by_a_thread());
    let presenter = &mut win.rt.main.renderer.as_mut().unwrap().presenter;
    assert!(presenter.handlers.is_none() && presenter.copier.is_none());
    presenter.shown_to = None;
    let count = Arc::new(AtomicU32::new(0));
    let interface = std::thread::current().id();
    let handler = rinch_core::unowned(|| {
        let count = count.clone();
        crate::window::on_frame_composited_on_presenter(move |_| {
            assert_eq!(std::thread::current().id(), interface);
            count.fetch_add(1, Ordering::Relaxed);
        })
    });
    for n in 1..=2 {
        win.paint(10 + n);
        assert_eq!(count.load(Ordering::Relaxed), n);
    }
    drop(handler);
}
