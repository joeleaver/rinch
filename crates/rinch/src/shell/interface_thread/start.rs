//! The event thread before it has an event loop: `build` is making the app,
//! whose options choose the loop. What it sends here meanwhile (its menu bar,
//! a tray icon, a hotkey) runs at once, as on Windows and macOS it must on
//! this thread and no other.

use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};

use winit::event_loop::EventLoopProxy;

use super::StartLoop;
use super::ending::{Ending, Outcome};
use crate::shell::event_host::{EventHost, EventSide, Queue};

pub(super) enum FromInterface {
    Start(StartLoop),
    /// The queue has something, or the interface's thread is over.
    Look,
}

/// Wakes the event thread, whatever it waits in.
pub(super) struct Waker(Mutex<Waits>);

enum Waits {
    ForInterface(Sender<FromInterface>),
    InLoop(EventLoopProxy),
}

impl Waker {
    pub(super) fn new(main: Sender<FromInterface>) -> Arc<Self> {
        Arc::new(Self(Mutex::new(Waits::ForInterface(main))))
    }

    pub(super) fn wake(&self) {
        match &*self.0.lock().unwrap_or_else(PoisonError::into_inner) {
            // Nobody listens once the start is over.
            Waits::ForInterface(main) => drop(main.send(FromInterface::Look)),
            Waits::InLoop(proxy) => proxy.wake_up(),
        }
    }

    /// The loop is about to run: what was sent before this is looked for at
    /// its first wake.
    pub(super) fn wakes_loop(&self, proxy: EventLoopProxy) {
        proxy.wake_up();
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Waits::InLoop(proxy);
    }
}

/// What ended the wait.
pub(super) enum Asked {
    Start(StartLoop),
    /// The interface's thread is over, and nothing it sent is left.
    Over(Outcome),
}

/// Answer the interface until it asks for its loop or ends.
pub(super) fn wait(
    asked: &Receiver<FromInterface>,
    queue: &Queue,
    host: &mut EventHost,
    ending: &Ending,
) -> Asked {
    loop {
        // The caller holds a waker, so the channel stays open.
        let from = asked.recv().expect("the waker keeps a sender");
        let over = ending.is_over();
        // In order: what was sent before the question comes before the loop.
        let all = queue.run(&mut EventSide::new(host, None));
        match from {
            FromInterface::Start(request) => return Asked::Start(request),
            FromInterface::Look if over && all => {
                queue.close();
                return Asked::Over(ending.take_outcome().expect("the thread was joined"));
            }
            FromInterface::Look => {}
        }
    }
}
