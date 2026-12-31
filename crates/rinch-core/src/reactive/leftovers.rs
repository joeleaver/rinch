//! The reactive runtime's part of [`crate::leftovers`]: what a panic on the web
//! leaves held in it.

use super::scope::{DisposeCtx, take_cut_disposal};
use super::{MEMO_STORE, RUNTIME, SIGNAL_STORE, batching, effect};
use crate::leftovers::StackEmpty;

/// No batch, no effect run and no owner is current any more. Returns what a cut
/// disposal had still to free, for the caller to drop: the desktop drops it when it
/// unwinds.
pub(crate) fn reset_leftovers(empty: &StackEmpty) -> Option<DisposeCtx> {
    batching::reset_leftovers();
    RUNTIME.with(|rt| {
        if let Ok(mut rt) = rt.try_borrow_mut() {
            rt.observer = None;
            rt.suspensions.reset();
            rt.owner_stack.clear();
        }
    });
    effect::reset_leftovers(empty);
    SIGNAL_STORE.with(|store| {
        if let Ok(store) = store.try_borrow() {
            store.reset_leftovers(empty);
        }
    });
    MEMO_STORE.with(|store| {
        if let Ok(store) = store.try_borrow() {
            store.reset_leftovers(empty);
        }
    });
    take_cut_disposal()
}
