//! Scroll-size signals (issue #3675): an element's `(scrollWidth,
//! scrollHeight)` as a reactive `Signal<(f32, f32)>`, refreshed with the
//! bounds signals (after each layout pass on desktop, in the browser's
//! bounds refresh on the web).
//!
//! A [`bounds signal`](super::register_bounds_signal) wakes only when its
//! element's box changes, so it cannot see content that grows inside a box
//! whose size is fixed: a dropdown with a pinned width whose `nowrap` text
//! gets longer keeps its box, and its content overflows it. The scroll size
//! is what changes then. It is what an anchored dropdown (`rinch-components`'
//! `floating`) reads to be measured again when its content wants more width.
//!
//! The registry is [`super::node_signals`]'s: keyed by document and node,
//! one signal per owner, an owned entry leaving with its owner (#3696), and a
//! refresh walking only its own document's entries.

use std::cell::RefCell;

use super::Signal;
use super::node_signals::{self, Registry};

thread_local! {
    static SCROLL_SIZE_REGISTRY: RefCell<Registry<(f32, f32)>> =
        const { RefCell::new(std::collections::BTreeMap::new()) };
}

/// A signal carrying the scroll size `(scrollWidth, scrollHeight)` of node
/// `node_id` of the document `doc_key`, in logical pixels.
///
/// Calls for the same node from the same owner return the same signal;
/// another owner gets one of its own, freed with it. A new signal starts at
/// `initial`, the size the caller read from the document, and changes only
/// when a refresh publishes a different size.
///
/// Most code should call
/// [`NodeHandle::scroll_size_signal`](crate::dom::NodeHandle::scroll_size_signal),
/// which reads the initial size and asks the backend to refresh it.
pub fn register_scroll_size_signal(
    doc_key: u64,
    node_id: u64,
    initial: (f32, f32),
) -> Signal<(f32, f32)> {
    node_signals::register(&SCROLL_SIZE_REGISTRY, doc_key, node_id, initial)
}

/// The node ids of `doc_key` with a live scroll-size signal: what a runtime
/// measures under its document borrow before publishing with
/// [`update_scroll_size_signals`]. Costs one range lookup when there is none.
pub fn registered_scroll_size_nodes(doc_key: u64) -> Vec<u64> {
    node_signals::registered_nodes(&SCROLL_SIZE_REGISTRY, doc_key)
}

/// Refresh the scroll-size signals of the document `doc_key` from `size`,
/// which answers a node's `(scrollWidth, scrollHeight)` (`None` for a node
/// that is gone: its signals keep their value). Subscribers wake only when
/// the size changed.
///
/// The lookup and the writes run with no registry borrow held, and the
/// writes flush effects synchronously, so a caller must hold no document
/// borrow (the rule of [`update_bounds_signals`](super::update_bounds_signals)).
/// Only `doc_key`'s entries are walked: those whose signal is gone are
/// reaped here, and other documents' are left alone (an owned entry has
/// already left with its owner).
pub fn update_scroll_size_signals<F>(doc_key: u64, size: F)
where
    F: FnMut(u64) -> Option<(f32, f32)>,
{
    node_signals::update(&SCROLL_SIZE_REGISTRY, doc_key, size);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reactive::{Effect, Scope};
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn subscribers_wake_only_on_a_new_size_of_their_node() {
        let s = register_scroll_size_signal(8_001, 3, (100.0, 50.0));
        assert_eq!(s.get(), (100.0, 50.0), "starts at the size given");
        let runs = Rc::new(Cell::new(0));
        let r = runs.clone();
        let _e = Effect::new(move || {
            let _ = s.get();
            r.set(r.get() + 1);
        });
        let answer = |w: f32| move |n: u64| (n == 3).then_some((w, 50.0));
        update_scroll_size_signals(8_001, answer(100.0));
        assert_eq!(runs.get(), 1, "the same size wakes nothing");
        update_scroll_size_signals(8_001, answer(240.0));
        assert_eq!(runs.get(), 2, "a wider content wakes it");
        assert_eq!(s.get(), (240.0, 50.0));
        update_scroll_size_signals(8_001, |_| None);
        assert_eq!(
            s.get(),
            (240.0, 50.0),
            "a node that is gone keeps its value"
        );
        update_scroll_size_signals(8_002, |_| Some((1.0, 1.0)));
        assert_eq!(runs.get(), 2, "another document's node is not this one");
    }

    #[test]
    fn one_owner_shares_a_signal_and_a_dropped_owner_frees_its_own() {
        let a = register_scroll_size_signal(8_003, 1, (1.0, 1.0));
        let b = register_scroll_size_signal(8_003, 1, (2.0, 2.0));
        assert_eq!(b.get(), (1.0, 1.0), "the same owner gets the same signal");
        assert_eq!(a.get(), b.get());

        let scope = Scope::new();
        let inner = scope.run(|| register_scroll_size_signal(8_004, 9, (3.0, 3.0)));
        assert_eq!(registered_scroll_size_nodes(8_004), vec![9]);
        drop(scope);
        assert!(!inner.is_alive());
        // **Fails before #3696:** the entry waited for a refresh to reap it,
        // and with refreshes scoped to their document, one whose document
        // never refreshes again would stay.
        assert!(
            !has_key(8_004, 9),
            "it leaves with its owner, with no refresh"
        );
    }

    fn has_key(doc_key: u64, node_id: u64) -> bool {
        node_signals::has_entry(&SCROLL_SIZE_REGISTRY, doc_key, node_id)
    }

    /// **Fails before #3696:** each refresh swept every document's entries.
    /// A refresh walks only its own document's.
    #[test]
    fn a_refresh_reaps_only_its_own_documents_entries() {
        // App lifetime (no owner): freed by hand, so only a refresh reaps it.
        let other = register_scroll_size_signal(8_005, 1, (1.0, 1.0));
        let mine = register_scroll_size_signal(8_006, 1, (1.0, 1.0));
        let gone = register_scroll_size_signal(8_006, 2, (1.0, 1.0));
        other.free_for_tests();
        gone.free_for_tests();
        update_scroll_size_signals(8_006, |_| Some((2.0, 2.0)));
        assert!(!has_key(8_006, 2), "its own dead entry is reaped");
        assert!(has_key(8_006, 1), "its own live one is kept");
        assert_eq!(mine.get(), (2.0, 2.0));
        assert!(has_key(8_005, 1), "another document's is not touched");
        update_scroll_size_signals(8_005, |_| None);
        assert!(!has_key(8_005, 1), "until that document's own refresh");
    }
}
