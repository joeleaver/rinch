use super::{BindingKey, Report, deliver};
use std::cell::RefCell;

thread_local! {
    static QUEUE: RefCell<Option<Vec<(BindingKey, Report)>>> = const { RefCell::new(None) };
}

/// Reports made on this thread queue here, not on the main queue.
pub(crate) fn install() {
    QUEUE.with(|q| *q.borrow_mut() = Some(Vec::new()));
}

/// The report back if no queue is installed on this thread.
pub(super) fn capture(key: BindingKey, r: Report) -> Option<Report> {
    QUEUE.with(|q| match q.borrow_mut().as_mut() {
        Some(v) => {
            v.push((key, r));
            None
        }
        None => Some(r),
    })
}

/// Deliver what this thread queued, in order, as the main loop would.
pub(crate) fn drain() {
    let items = QUEUE.with(|q| {
        q.borrow_mut()
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    });
    for (k, r) in items {
        deliver(k, r);
    }
}
