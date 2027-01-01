//! One answer from another thread, or from a UIKit delegate, to a future.

use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Poll, Waker};

struct State<T> {
    answer: Option<T>,
    /// The [`Reply`] is gone, with or without an answer.
    closed: bool,
    waker: Option<Waker>,
}

/// Where the answer goes: [`send`](Self::send) takes it, so there is one at
/// most. Dropped unsent, the future resolves to `None`.
pub(super) struct Reply<T>(Arc<Mutex<State<T>>>);

fn lock<T>(state: &Mutex<State<T>>) -> MutexGuard<'_, State<T>> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A reply and the future of its answer.
pub(super) fn channel<T>() -> (Reply<T>, impl Future<Output = Option<T>>) {
    let state = Arc::new(Mutex::new(State {
        answer: None,
        closed: false,
        waker: None,
    }));
    let waiting = state.clone();
    let future = std::future::poll_fn(move |cx| {
        let mut state = lock(&waiting);
        if state.closed {
            return Poll::Ready(state.answer.take());
        }
        state.waker = Some(cx.waker().clone());
        Poll::Pending
    });
    (Reply(state), future)
}

impl<T> Reply<T> {
    /// Answer. The future's task is woken as this returns.
    pub(super) fn send(self, answer: T) {
        lock(&self.0).answer = Some(answer);
    }
}

impl<T> Drop for Reply<T> {
    fn drop(&mut self) {
        let waker = {
            let mut state = lock(&self.0);
            state.closed = true;
            state.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::{Context, Wake};

    #[derive(Default)]
    struct Wakes(AtomicUsize);
    impl Wake for Wakes {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// Poll, `then`, poll again: the second answer and how often it was woken.
    fn after<T>(then: impl FnOnce(Reply<T>)) -> (Poll<Option<T>>, usize) {
        let wakes = Arc::new(Wakes::default());
        let waker = wakes.clone().into();
        let mut cx = Context::from_waker(&waker);
        let (reply, future) = channel();
        let mut future = std::pin::pin!(future);
        assert!(future.as_mut().poll(&mut cx).is_pending());
        then(reply);
        let answer = future.as_mut().poll(&mut cx);
        (answer, wakes.0.load(Ordering::SeqCst))
    }

    #[test]
    fn an_answer_wakes_its_future_once() {
        assert_eq!(after(|reply| reply.send(7)), (Poll::Ready(Some(7)), 1));
    }

    #[test]
    fn a_reply_dropped_unsent_still_answers() {
        assert_eq!(after::<u8>(drop), (Poll::Ready(None), 1));
    }

    #[test]
    fn an_answer_nobody_waits_for_is_dropped() {
        let answer = Arc::new(());
        let (reply, future) = channel();
        drop(future);
        reply.send(answer.clone());
        assert_eq!(Arc::strong_count(&answer), 1);
    }
}
