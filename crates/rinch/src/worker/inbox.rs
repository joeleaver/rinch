//! What a worker said, on the interface's side: handed to the app's callback,
//! or kept for its `next`. Shared by [`Worker`](super::Worker) and the surface
//! worker.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::task::{Poll, Waker};

use rinch_core::CallbackFrame;
use rinch_core::reactive::{Owner, current_owner, unowned};

use super::WorkerEvent;

struct Slot<Out> {
    owner: Option<Owner>,
    frame: CallbackFrame,
    f: Rc<dyn Fn(WorkerEvent<Out>)>,
}

pub(crate) struct Inbox<Out> {
    events: RefCell<VecDeque<WorkerEvent<Out>>>,
    wakers: RefCell<Vec<Waker>>,
    callback: RefCell<Option<Slot<Out>>>,
    /// The callback's component is gone: what comes is dropped.
    discarding: Cell<bool>,
    ended: Cell<bool>,
}

impl<Out> Inbox<Out> {
    pub(crate) fn new() -> Self {
        Self {
            events: RefCell::new(VecDeque::new()),
            wakers: RefCell::new(Vec::new()),
            callback: RefCell::new(None),
            discarding: Cell::new(false),
            ended: Cell::new(false),
        }
    }

    /// Give `event` to the callback, or keep it for `next`.
    pub(crate) fn push(&self, event: WorkerEvent<Out>) {
        if self.discarding.get() {
            return;
        }
        let callback = self
            .callback
            .borrow()
            .as_ref()
            .map(|s| (s.owner.clone(), s.frame, s.f.clone()));
        match callback {
            Some((owner, frame, f)) => {
                if owner.as_ref().is_some_and(|o| !o.is_alive()) {
                    // The receiver is gone with its component: drop this event
                    // and the ones after it rather than piling them up for a
                    // `next` nobody may call.
                    self.callback.borrow_mut().take();
                    self.discarding.set(true);
                    return;
                }
                let _frame = frame.enter();
                match owner {
                    Some(owner) => rinch_core::batch(|| owner.run(|| f(event))),
                    None => rinch_core::batch(|| unowned(|| f(event))),
                }
            }
            None => {
                self.events.borrow_mut().push_back(event);
                self.wake();
            }
        }
    }

    /// The worker has ended: `next` answers `None` once it has given what is
    /// here.
    pub(crate) fn end(&self) {
        self.ended.set(true);
        self.wake();
    }

    pub(crate) fn is_ended(&self) -> bool {
        self.ended.get()
    }

    pub(crate) fn on_event(&self, f: Rc<dyn Fn(WorkerEvent<Out>)>) {
        self.discarding.set(false);
        *self.callback.borrow_mut() = Some(Slot {
            owner: current_owner(),
            frame: CallbackFrame::current(),
            f,
        });
    }

    pub(crate) async fn next(&self) -> Option<WorkerEvent<Out>> {
        std::future::poll_fn(|cx| {
            if let Some(event) = self.events.borrow_mut().pop_front() {
                return Poll::Ready(Some(event));
            }
            if self.ended.get() {
                return Poll::Ready(None);
            }
            let mut wakers = self.wakers.borrow_mut();
            if !wakers.iter().any(|w| w.will_wake(cx.waker())) {
                wakers.push(cx.waker().clone());
            }
            Poll::Pending
        })
        .await
    }

    fn wake(&self) {
        let wakers = std::mem::take(&mut *self.wakers.borrow_mut());
        for waker in wakers {
            waker.wake();
        }
    }
}
