//! The reactive runtime's part of [`crate::leftovers`]: what a panic on the web
//! leaves held in it.

use super::{MEMO_STORE, RUNTIME, SIGNAL_STORE, batching};
use crate::leftovers::StackEmpty;

pub(crate) use super::effect::reset_leftovers as reset_effects;
pub(crate) use super::scope::take_cut_disposal;

/// No batch, no effect run and no owner is current any more.
pub(crate) fn reset_marks() {
    batching::reset_leftovers();
    RUNTIME.with(|rt| {
        if let Ok(mut rt) = rt.try_borrow_mut() {
            rt.observer = None;
            rt.suspensions.reset();
            rt.owner_stack.clear();
        }
    });
}

pub(crate) fn reset_signals(empty: &StackEmpty) {
    SIGNAL_STORE.with(|store| {
        if let Ok(store) = store.try_borrow() {
            store.reset_leftovers(empty);
        }
    });
}

pub(crate) fn reset_memos(empty: &StackEmpty) {
    MEMO_STORE.with(|store| {
        if let Ok(store) = store.try_borrow() {
            store.reset_leftovers(empty);
        }
    });
}
