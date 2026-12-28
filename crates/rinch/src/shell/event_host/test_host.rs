//! An event thread for the tests: the calling thread becomes the interface
//! thread of a program with two, as `run_on_interface_thread` makes it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;

use winit::dpi::PhysicalSize;
use winit::event_loop::ActiveEventLoop;
use winit::window::Window;

use super::facts::{Redraws, SharedMonitors, WindowFacts};
use super::window::Parts;
use super::{EventHost, EventSide, HostWindow, Queue, Role, role, set_role};

/// Makes a test's event loop on the event thread, where it stays.
type MakeLoop = Box<dyn FnOnce() -> Box<dyn ActiveEventLoop> + Send>;

/// The running event thread. Dropping it ends its loop, as a program's end
/// does, and makes the calling thread its own event thread again.
pub(crate) struct TestHost {
    pub(crate) queue: &'static Queue,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl TestHost {
    /// An event thread with windows only.
    pub(crate) fn start() -> Self {
        Self::spawn(None)
    }

    /// One whose event loop is what `make` makes.
    pub(super) fn with_loop<L: ActiveEventLoop + 'static>(
        make: impl FnOnce() -> L + Send + 'static,
    ) -> Self {
        Self::spawn(Some(Box::new(move || Box::new(make()))))
    }

    fn spawn(make_loop: Option<MakeLoop>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let (made, queue) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            set_role(Role::Event);
            let (wake, woken) = mpsc::channel();
            let queue = Queue::new(move || {
                let _ = wake.send(());
            });
            let event_loop = make_loop.map(|make| make());
            let mut host = EventHost::default();
            made.send(queue).expect("the test waits for it");
            while woken.recv().is_ok() {
                queue.run(&mut EventSide::new(&mut host, event_loop.as_deref()));
                if stopped.load(Ordering::SeqCst) {
                    break;
                }
            }
            queue.close();
        });
        let queue = queue.recv().expect("the event thread starts");
        set_role(Role::Interface(queue));
        Self {
            queue,
            stop,
            thread: Some(thread),
        }
    }

    /// End the event loop now; the calling thread stays an interface thread
    /// whose event thread is over.
    pub(crate) fn end(&mut self) {
        if let Some(thread) = self.thread.take() {
            self.stop.store(true, Ordering::SeqCst);
            self.queue.post(|_| {});
            let ended = thread.join();
            if !std::thread::panicking() {
                ended.expect("the event thread did not panic");
            }
        }
    }
}

impl Drop for TestHost {
    fn drop(&mut self) {
        self.end();
        set_role(Role::OneThread);
    }
}

/// `window` as the shell holds it on this thread: itself, or a stand-in for
/// it while a [`TestHost`] runs.
pub(crate) fn os_window(window: Box<dyn Window>) -> Box<dyn Window> {
    let Role::Interface(queue) = role() else {
        return window;
    };
    let parts = queue
        .ask(move |side| {
            let parts = Parts::read(&*window);
            side.host.windows.insert(window.id(), window);
            parts
        })
        .expect("the event thread runs");
    Box::new(HostWindow::new(
        queue,
        parts,
        SharedMonitors::default(),
        Redraws::default(),
    ))
}

/// What the event thread owes the interface for the stand-in `window` now: the
/// sizes granted to a posted request, and the facts that go with an event.
pub(crate) fn mail_of(window: &dyn Window) -> (Vec<PhysicalSize<u32>>, WindowFacts) {
    let id = window.id();
    let mail = super::ask_event_thread(move |side| {
        let sizes = side.host.take_resized().into_iter().map(|(_, size)| size);
        Some((sizes.collect(), side.host.facts(id)?))
    });
    mail.expect("the event thread runs").expect("a window")
}

/// The OS changed the window behind `window`: send its facts, as the event
/// thread does with the event that says so. Nothing for a real window.
#[cfg(feature = "a11y")]
pub(crate) fn os_changed(window: &dyn Window) {
    if let Some(stand_in) = window.cast_ref::<HostWindow>() {
        stand_in.update(mail_of(window).1);
    }
}

/// Run each of these tests of the enclosing module once more with its fake
/// OS windows on an event thread of their own, a [`HostWindow`] standing in.
macro_rules! over_host_window {
    ($($test:ident),+ $(,)?) => {
        mod over_host_window {
            $(
                #[test]
                fn $test() {
                    let _host = $crate::shell::event_host::test_host::TestHost::start();
                    super::$test();
                }
            )+
        }
    };
}
pub(crate) use over_host_window;

/// What the event thread owns, with `window`, for a test that is that thread.
pub(crate) fn host_with(window: Box<dyn Window>) -> EventHost {
    let mut host = EventHost::default();
    host.windows.insert(window.id(), window);
    host
}
