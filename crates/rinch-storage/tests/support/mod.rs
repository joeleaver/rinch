//! A plain blocking executor, for the unit tests and the test programs.

use std::sync::Arc;
use std::task::{Context, Poll, Wake};

/// Drive `future` to its end on this thread, sleeping until it is woken: no
/// event loop, and no polling on a timer, so a wake that never comes hangs.
pub fn block_on<F: Future>(future: F) -> F::Output {
    struct Unpark(std::thread::Thread);
    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Arc::new(Unpark(std::thread::current())).into();
    let mut cx = Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut cx) {
            return output;
        }
        std::thread::park();
    }
}
