//! Popups presented by threads of their own (#3894), through the runtime with
//! fake OS windows and wgpu's no-op backend. A presenter shows its picture to
//! the test, which holds it up by not looking.

use std::sync::mpsc::{Receiver, sync_channel};
use std::sync::{Mutex, Weak};
use std::time::{Duration, Instant};

use winit::window::WindowType;

use super::super::closing::{self, OldPopups};
use super::super::fake_os_window::{FakeOsWindow, FakePlace};
use super::*;
use crate::render_surface::compositor_routing_tests::presenting_lock;
use crate::render_surface::free_answers_3894_tests::noop_gpu;
use crate::shell::desktop::GpuHandle;
use crate::shell::presenter::PRESENTER_LIMIT;
use crate::shell::presenter_choice::set_presenter_threads;

const SIZE: (u32, u32) = (200, 40);

/// A window as the shell shows it, and what tells the test about it.
struct Shown {
    pictures: Receiver<wgpu::Texture>,
    os_window: OsWindow,
}

struct OsWindow(Weak<Mutex<FakePlace>>);

impl OsWindow {
    fn is_there(&self) -> bool {
        // Over two threads the window goes on the other, when it gets to it.
        let _ = crate::shell::event_host::ask_event_thread(|_| ());
        self.0.strong_count() > 0
    }
}

impl Shown {
    fn new(w: &mut ShellWindow, gpu: &GpuHandle) -> Self {
        Self::of_type(WindowType::Window, w, gpu)
    }

    fn popup(w: &mut ShellWindow, gpu: &GpuHandle) -> Self {
        Self::of_type(WindowType::Popup, w, gpu)
    }

    /// Give `w` an OS window and a GPU renderer, whose presenter thread, if it
    /// is given one, is left holding its first picture.
    fn of_type(window_type: WindowType, w: &mut ShellWindow, gpu: &GpuHandle) -> Self {
        let os_window = FakeOsWindow::new(1.0, SIZE);
        os_window.place.lock().unwrap().window_type = window_type;
        let place = std::sync::Arc::downgrade(&os_window.place);
        w.window = Some(os_window.into_window());
        let mut r = WgpuRenderer::offscreen(
            gpu.device.clone(),
            gpu.queue.clone(),
            SIZE.0,
            SIZE.1,
            wgpu::TextureFormat::Rgba8Unorm,
        );
        let (to, pictures) = sync_channel(0);
        r.presenter.stand_in = Some(Vec::new());
        r.presenter.shown_to = Some(to);
        w.renderer = Some(r);
        set_presenter_threads(true);
        w.start_presenting();
        set_presenter_threads(false);
        if w.is_presented_by_a_thread() {
            w.app.resolve_and_repaint(SIZE.0 as f32, SIZE.1 as f32);
            w.paint_gpu_at(1.0, SIZE).unwrap();
            let thread = w.renderer.as_ref().unwrap().thread.as_ref().unwrap();
            let reports = thread.reports().clone();
            until(|| reports.taken() == 1);
        }
        Self {
            pictures,
            os_window: OsWindow(place),
        }
    }
}

fn until(mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(Instant::now() < end, "it never came");
        std::thread::yield_now();
    }
}

fn no_events() {
    let _ = NATIVE_EVENT_QUEUE.lock().unwrap().drain();
}

/// How often `id` was asked to open since [`no_events`].
fn asked_to_open(id: u64) -> usize {
    let queued = NATIVE_EVENT_QUEUE.lock().unwrap().drain();
    let opens = |e: &RinchNativeEvent| matches!(e, RinchNativeEvent::OpenWindow(w) if *w == id);
    queued.iter().filter(|(_, e)| opens(e)).count()
}

/// A menu on the bar that says why it closed.
fn another_menu(bar: u64, log: &Log) -> WindowHandle {
    let log = log.clone();
    let props = PopupProps {
        kind: PopupKind::Menu,
        anchor: PopupAnchor::Rect {
            window: Some(WindowHandle::from_id(bar)),
            x: 50.0,
            y: 0.0,
            width: 20.0,
            height: 20.0,
        },
        on_dismissed: Some(Rc::new(move |why| {
            log.borrow_mut().push(("another", why));
        })),
        ..PopupProps::default()
    };
    rinch_core::reactive::unowned(|| open_popup(props, with_row)).unwrap()
}

/// A closed popup's OS window stays until its presenter has let go of the
/// surface, a submenu's before its menu's, and the next menu is made a turn
/// after that, not before.
#[test]
fn the_next_popup_waits_until_the_old_ones_are_gone() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let (mut runtime, bar, menu, sub, log) = bar_menu_sub();
    let bar_shown = Shown::new(runtime.w(WindowRole::Other(bar)), &gpu);
    let menu_shown = Shown::popup(runtime.w(WindowRole::Other(menu)), &gpu);
    let sub_shown = Shown::popup(runtime.w(WindowRole::Other(sub)), &gpu);
    for id in [bar, menu, sub] {
        assert!(runtime.w(WindowRole::Other(id)).is_presented_by_a_thread());
    }
    let next = another_menu(bar, &log);
    let id = next.id();
    let event_loop = RecordingLoop::default();
    runtime.open_pending_popup(id, &event_loop);
    assert_eq!(log.borrow().len(), 2, "the menus in its way are closed");
    log.borrow_mut().clear();
    no_events();
    // The menu's thread ends first.
    drop(menu_shown.pictures);
    for _ in 0..2 {
        runtime.settle_presenters();
        runtime.popups_end_of_turn(&event_loop);
        assert_eq!(asked_to_open(id), 0, "nothing to spin on");
        runtime.open_pending_popup(id, &event_loop);
        assert!(log.borrow().is_empty() && next.is_open(), "it waits");
    }
    assert!(sub_shown.os_window.is_there());
    assert!(menu_shown.os_window.is_there(), "after its submenu");

    drop(sub_shown.pictures);
    until(|| {
        runtime.settle_presenters();
        closing::old_popups() == OldPopups::Gone
    });
    assert!(!sub_shown.os_window.is_there());
    assert!(!menu_shown.os_window.is_there());
    // Still in the iteration they went in.
    runtime.open_pending_popup(id, &event_loop);
    assert!(log.borrow().is_empty() && next.is_open());
    runtime.popups_end_of_turn(&event_loop);
    assert_eq!(asked_to_open(id), 1);
    // Made now: the fake event loop has no window for it.
    runtime.open_pending_popup(id, &event_loop);
    assert!(matches!(
        &log.borrow()[..],
        [("another", Dismissal::Failed(_))]
    ));
    assert!(bar_shown.os_window.is_there());
    drop(bar_shown.pictures);
    drop(runtime);
    crate::popup::set_supported(false);
}

/// A popup whose presenter is stuck in the driver: later ones are refused,
/// and open again once it has ended after all.
#[test]
fn popups_are_refused_while_one_is_stuck() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let (mut runtime, bar, menu, sub, log) = bar_menu_sub();
    let bar_shown = Shown::new(runtime.w(WindowRole::Other(bar)), &gpu);
    let sub_shown = Shown::popup(runtime.w(WindowRole::Other(sub)), &gpu);
    runtime.close_other(menu);
    runtime.popups_end_of_turn(&RecordingLoop::default());
    log.borrow_mut().clear();
    closing::settle(Instant::now() + PRESENTER_LIMIT);
    assert!(closing::deadline().is_none(), "no wake for it any more");
    assert!(sub_shown.os_window.is_there());
    let event_loop = RecordingLoop::default();
    let mut why = || {
        let next = another_menu(bar, &log);
        runtime.open_pending_popup(next.id(), &event_loop);
        assert!(!next.is_open());
        match log.borrow_mut().pop() {
            Some(("another", Dismissal::Failed(why))) => why,
            other => panic!("{other:?}"),
        }
    };
    let stuck = why();
    assert!(stuck.contains("driver"), "{stuck}");
    drop(sub_shown.pictures);
    until(|| {
        closing::settle(Instant::now());
        closing::old_popups() == OldPopups::Gone
    });
    assert!(!sub_shown.os_window.is_there());
    let made = why();
    assert!(!made.contains("driver"), "{made}");
    drop(bar_shown.pictures);
    drop(runtime);
    crate::popup::set_supported(false);
}

/// A window presented in line, as a layer window is, has its OS window until
/// its popups have gone, and at the app's end too.
#[test]
fn a_window_in_line_goes_after_its_popups() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    for ending in [false, true] {
        let (mut runtime, bar, menu, _sub, _log) = bar_menu_sub();
        let w = runtime.w(WindowRole::Other(bar));
        w.layer = Some(LayerState::app_placed());
        let bar_shown = Shown::new(w, &gpu);
        assert!(!w.is_presented_by_a_thread(), "winit commits its surface");
        let menu_shown = Shown::popup(runtime.w(WindowRole::Other(menu)), &gpu);
        runtime.close_other(bar);
        runtime.settle_presenters();
        assert!(bar_shown.os_window.is_there() && menu_shown.os_window.is_there());
        drop(menu_shown.pictures);
        if ending {
            drop(runtime);
        } else {
            until(|| {
                runtime.settle_presenters();
                closing::deadline().is_none()
            });
        }
        assert!(!menu_shown.os_window.is_there());
        assert!(!bar_shown.os_window.is_there(), "ending: {ending}");
        crate::popup::set_supported(false);
    }
}

/// An overlay that is no layer window is a window like any other, and gets a
/// presenter thread.
#[test]
fn an_overlay_that_is_no_layer_window_gets_a_presenter_thread() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let mut runtime = runtime(crate::ExitWhen::MainWindowCloses);
    let (_, id) = open(&mut runtime, with_row);
    let w = runtime.w(WindowRole::Other(id));
    let props = w.app.window_props.get_or_insert_with(Default::default);
    props.non_activating = true;
    props.always_on_top = true;
    props.wayland_layer_shell = Some(false);
    let shown = Shown::new(w, &gpu);
    assert!(w.is_presented_by_a_thread());
    drop(shown.pictures);
}

/// After a device loss a popup whose old presenter does not end closes: only
/// other windows are made again.
#[test]
fn a_popup_stuck_after_a_device_loss_closes() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let (mut runtime, _bar, menu, sub, log) = bar_menu_sub();
    let shown = Shown::popup(runtime.w(WindowRole::Other(sub)), &gpu);
    let w = runtime.w(WindowRole::Other(sub));
    let long_ago = Instant::now().checked_sub(PRESENTER_LIMIT);
    let long_ago = long_ago.expect("this machine has been up for a minute");
    w.presenter_lost_its_device(long_ago);
    w.renderer = None;
    assert!(runtime.rebuild_window(WindowRole::Other(sub), false));
    assert!(matches!(&log.borrow()[..], [("sub", Dismissal::Failed(_))]));
    assert!(!runtime.others.iter().any(|w| w.handle == sub));
    assert!(runtime.others.iter().any(|w| w.handle == menu));
    assert!(shown.os_window.is_there(), "its surface is in use");
    drop(shown.pictures);
    until(|| {
        runtime.settle_presenters();
        closing::old_popups() == OldPopups::Gone
    });
    assert!(!shown.os_window.is_there());
    drop(runtime);
    crate::popup::set_supported(false);
}

/// A window that closes at the very end of a turn has the loop wake when its
/// presenter is to be given up on, with nothing else going on.
#[test]
fn a_close_at_the_end_of_a_turn_arms_its_wake() {
    use winit::application::ApplicationHandler;
    use winit::event_loop::ControlFlow;
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let (mut runtime, _bar, _menu, sub, _log) = bar_menu_sub();
    let sub_shown = Shown::popup(runtime.w(WindowRole::Other(sub)), &gpu);
    let event_loop = RecordingLoop::default();
    runtime.close_soon(WindowRole::Other(sub));
    runtime.about_to_wait(&event_loop);
    assert_eq!(closing::old_popups(), OldPopups::Going, "closed, and stuck");
    let give_up = closing::deadline().unwrap();
    assert_eq!(
        event_loop.control_flow.get(),
        ControlFlow::WaitUntil(give_up)
    );
    drop(sub_shown.pictures);
    drop(runtime);
    crate::popup::set_supported(false);
}

// The same with an interface thread (#3893): what it holds are stand-ins, and
// the windows are the event thread's.
crate::shell::event_host::test_host::over_host_window!(
    the_next_popup_waits_until_the_old_ones_are_gone,
    popups_are_refused_while_one_is_stuck,
    a_window_in_line_goes_after_its_popups,
    a_popup_stuck_after_a_device_loss_closes,
    a_close_at_the_end_of_a_turn_arms_its_wake,
);
