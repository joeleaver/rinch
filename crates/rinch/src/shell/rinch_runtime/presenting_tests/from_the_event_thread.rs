//! With an interface thread, the event thread alone tells a presenter the
//! window's size and whether it can be seen (#3893, #3894). The test's own
//! thread is the interface: it is stuck while it only looks at pictures.

use rinch_platform::PlatformRenderer;
use winit::dpi::PhysicalSize;
use winit::event::WindowEvent;

use super::*;
use crate::shell::event_host::ask_event_thread;
use crate::shell::event_host::test_host::TestHost;

/// The system tells the event thread `event` of the window.
fn os_says(host: &TestHost, win: &Win, event: WindowEvent) {
    let id = win.rt.main.window.as_ref().unwrap().window.id();
    host.queue
        .post_from_anywhere(move |side| side.tell_presenter(id, &event));
}

fn resized(width: u32, height: u32) -> WindowEvent {
    WindowEvent::SurfaceResized(PhysicalSize::new(width, height))
}

/// Pictures until one of this size.
fn until_size(win: &Win, size: (u32, u32)) {
    loop {
        let picture = win.shown.recv_timeout(LONG).expect("a picture that big");
        if (picture.width(), picture.height()) == size {
            return;
        }
    }
}

#[test]
fn a_resize_is_shown_while_the_interface_is_stuck() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let host = TestHost::start();
    let mut win = Win::new(&gpu);
    win.paint(20);
    until_size(&win, SIZE);

    os_says(&host, &win, resized(100, 70));
    until_size(&win, (100, 70));
    os_says(&host, &win, resized(120, 90));
    until_size(&win, (120, 90));

    // The interface comes to the first resize now: it is an old one.
    win.rt.main.renderer.as_mut().unwrap().resize(100, 70);
    win.paint(30);
    let next = win.shown.recv_timeout(LONG).expect("the painted frame");
    assert_eq!((next.width(), next.height()), (120, 90));
}

#[test]
fn what_the_interface_knows_of_an_occlusion_is_not_told_again() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let host = TestHost::start();
    let win = Win::new(&gpu);
    let thread = win.rt.main.renderer.as_ref().unwrap().thread.as_ref();
    let mailbox = thread.unwrap().mailbox().clone();

    os_says(&host, &win, WindowEvent::Occluded(true));
    until(|| !mailbox.is_visible());
    win.rt.main.tell_presenter_visible(true);
    assert!(
        !mailbox.is_visible(),
        "an old answer in place of a newer one"
    );
}

/// A presenter made for a window already out of sight, or resized since its
/// surface was made, hears of it; one that was stopped hears nothing.
#[test]
fn a_new_presenter_starts_from_what_the_event_thread_knows() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let host = TestHost::start();
    let mut win = Win::new(&gpu);
    let mailbox = |win: &Win| {
        let thread = win.rt.main.renderer.as_ref().unwrap().thread.as_ref();
        thread.unwrap().mailbox().clone()
    };
    let old = mailbox(&win);
    os_says(&host, &win, WindowEvent::Occluded(true));
    until(|| !old.is_visible());

    let stopping = win.rt.main.stop_presenting().unwrap();
    assert!(stopping.wait_ended(LONG));
    win.present_from_a_thread();
    let new = mailbox(&win);
    until(|| !new.is_visible());

    os_says(&host, &win, WindowEvent::Occluded(false));
    until(|| new.is_visible());
    assert!(!old.is_visible(), "a stopped presenter was told");
}

/// The end of a program whose interface is stuck: the presenters end without
/// it, though it goes on holding them.
#[test]
fn the_event_thread_stops_the_presenters_of_a_stuck_interface() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let _host = TestHost::start();
    let mut win = Win::new(&gpu);
    win.paint(20);
    until_size(&win, SIZE);
    let presenters = ask_event_thread(|side| side.stop_presenters()).unwrap();
    assert_eq!(presenters.len(), 1);
    assert!(presenters[0].wait_ended(LONG), "it did not stop");
    let again = ask_event_thread(|side| side.stop_presenters()).unwrap();
    assert!(again.is_empty(), "stopped twice");
}

/// The event thread may wait for no presenter: it would answer nobody.
#[test]
#[cfg(debug_assertions)]
fn the_event_thread_may_not_wait_for_a_presenter() {
    let _host = TestHost::start();
    let (stopping, end) = StoppingPresenter::led();
    end(None);
    assert!(stopping.wait_ended(LONG), "the interface may");
    let reports = stopping.reports().clone();
    let waited = ask_event_thread(move |_| {
        let wait = std::panic::AssertUnwindSafe(|| reports.wait_ended(LONG));
        std::panic::catch_unwind(wait).is_ok()
    });
    assert_eq!(waited, Ok(false));
}
