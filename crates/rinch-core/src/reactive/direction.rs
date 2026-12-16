//! Computed-direction signals (issue #3735): whether an element's computed
//! `direction` is `rtl`, as a reactive `Signal<bool>`, refreshed with the
//! bounds signals (after each layout pass on desktop, in the browser's bounds
//! refresh on the web).
//!
//! A [`bounds signal`](super::register_bounds_signal) wakes only when a box
//! moves, and a change of direction need not move one: a `dir` flipped on a
//! zero-width track, or a media query that flips `direction` on a box whose
//! contents are drawn by transforms (the `Slider`'s thumb and bar). This one
//! wakes when the direction itself changes.
//!
//! The registry is [`super::node_signals`]'s, as the scroll-size one is: an
//! entry leaves with its owner or its document ([`crate::forget_doc`]).

use super::Signal;
use super::doc_nodes::DocNodes;
use super::node_signals::{self, Registry};

crate::doc_keyed! {
    static DIRECTION_REGISTRY: DocNodes<node_signals::Entry<bool>> = DocNodes::new();
}

fn registry() -> &'static Registry<bool> {
    &DIRECTION_REGISTRY
}

/// A signal carrying whether node `node_id` of the document `doc_key` is
/// laid out right to left (its computed `direction` is `rtl`).
///
/// Calls for the same node from the same owner return the same signal;
/// another owner gets one of its own, freed with it. A new signal starts at
/// `initial`, and changes only when a refresh publishes the other direction.
///
/// Most code should call
/// [`NodeHandle::computed_rtl_signal`](crate::dom::NodeHandle::computed_rtl_signal),
/// which reads the initial direction and asks the backend to refresh it.
pub fn register_direction_signal(doc_key: u64, node_id: u64, initial: bool) -> Signal<bool> {
    node_signals::register(registry(), doc_key, node_id, initial)
}

/// The node ids of `doc_key` with a live direction signal: what a runtime
/// reads under its document borrow before publishing with
/// [`update_direction_signals`]. Costs one range lookup when there is none.
pub fn registered_direction_nodes(doc_key: u64) -> Vec<u64> {
    node_signals::registered_nodes(registry(), doc_key)
}

/// Refresh the direction signals of the document `doc_key` from `rtl`, which
/// answers a node's computed direction (`None` where it is not known, as for
/// a node that is gone or not styled yet: its signals keep their value).
/// Subscribers wake only when the direction changed.
///
/// The rules of [`update_scroll_size_signals`](super::update_scroll_size_signals):
/// no document borrow held by the caller, only `doc_key`'s entries walked.
pub fn update_direction_signals<F>(doc_key: u64, rtl: F)
where
    F: FnMut(u64) -> Option<bool>,
{
    node_signals::update(registry(), doc_key, rtl);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reactive::{Effect, Scope};
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn subscribers_wake_only_when_their_nodes_direction_flips() {
        let s = register_direction_signal(9_001, 4, false);
        let runs = Rc::new(Cell::new(0));
        let r = runs.clone();
        let _e = Effect::new(move || {
            let _ = s.get();
            r.set(r.get() + 1);
        });
        update_direction_signals(9_001, |n| (n == 4).then_some(false));
        assert_eq!(runs.get(), 1, "the same direction wakes nothing");
        update_direction_signals(9_001, |n| (n == 4).then_some(true));
        assert_eq!(runs.get(), 2, "a flip wakes it");
        assert!(s.get());
        update_direction_signals(9_001, |_| None);
        assert!(s.get(), "an unknown direction keeps the last one");
        update_direction_signals(9_002, |_| Some(false));
        assert_eq!(runs.get(), 2, "another document's node is not this one");
    }

    #[test]
    fn one_owner_shares_a_signal_and_a_dropped_owner_frees_its_own() {
        let a = register_direction_signal(9_003, 1, true);
        let b = register_direction_signal(9_003, 1, false);
        assert!(b.get(), "the same owner gets the same signal");
        assert_eq!(a.get(), b.get());

        let scope = Scope::new();
        let inner = scope.run(|| register_direction_signal(9_004, 7, false));
        assert_eq!(registered_direction_nodes(9_004), vec![7]);
        drop(scope);
        assert!(!inner.is_alive());
        assert!(
            !node_signals::has_entry(registry(), 9_004, 7),
            "it leaves with its owner, with no refresh"
        );
    }

    #[test]
    fn an_entry_goes_with_its_document() {
        let kept = register_direction_signal(9_005, 1, false);
        register_direction_signal(9_006, 1, false);
        crate::forget_doc(9_005);
        assert!(!node_signals::has_entry(registry(), 9_005, 1), "swept");
        assert!(
            node_signals::has_entry(registry(), 9_006, 1),
            "another's stays"
        );
        assert!(kept.is_alive(), "the signal is its caller's");
        crate::forget_doc(9_006);
    }
}
