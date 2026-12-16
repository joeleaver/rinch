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
//! one signal per owner, an entry leaving with its owner (#3696) or its
//! document (#3744), and a refresh walking only its own document's entries.

use super::Signal;
use super::doc_nodes::DocNodes;
use super::node_signals::{self, Registry};

crate::doc_keyed! {
    static SCROLL_SIZE_REGISTRY: DocNodes<node_signals::Entry<(f32, f32)>> = DocNodes::new();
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
    node_signals::register(registry(), doc_key, node_id, initial)
}

fn registry() -> &'static Registry<(f32, f32)> {
    &SCROLL_SIZE_REGISTRY
}

/// The node ids of `doc_key` with a live scroll-size signal: what a runtime
/// measures under its document borrow before publishing with
/// [`update_scroll_size_signals`]. Costs one range lookup when there is none.
pub fn registered_scroll_size_nodes(doc_key: u64) -> Vec<u64> {
    node_signals::registered_nodes(registry(), doc_key)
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
/// already left with its owner, and the rest go with their document).
pub fn update_scroll_size_signals<F>(doc_key: u64, size: F)
where
    F: FnMut(u64) -> Option<(f32, f32)>,
{
    node_signals::update(registry(), doc_key, size);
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
        node_signals::has_entry(registry(), doc_key, node_id)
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

    /// **Fails before #3744:** an entry with no owner left only with its
    /// document's next refresh, so a document that never refreshed again (a
    /// closed window) kept it. It goes with its document.
    #[test]
    fn an_entry_with_no_owner_goes_with_its_document() {
        let kept = register_scroll_size_signal(8_007, 1, (1.0, 1.0));
        let other = register_scroll_size_signal(8_008, 1, (1.0, 1.0));
        assert!(
            has_key(8_007, 1) && has_key(8_008, 1),
            "premise: registered"
        );
        assert_eq!(
            crate::doc_entries(8_007).iter().map(|e| e.1).sum::<usize>(),
            1
        );
        crate::forget_doc(8_007);
        assert!(!has_key(8_007, 1), "swept with its document");
        assert!(has_key(8_008, 1), "another document's stays");
        assert!(
            kept.is_alive(),
            "the signal is its caller's, not the registry's"
        );
        crate::forget_doc(8_008);
        assert!(other.is_alive());
    }

    /// **Fails before #3744:** each entry left a cleanup on its owner for
    /// the owner's life, though the entry left first. Swept with its
    /// document, or reaped once its signal is gone, it takes the cleanup
    /// back; and the owner's disposal still takes out one that stays.
    #[test]
    fn an_entry_that_leaves_before_its_owner_takes_its_cleanup_back() {
        let scope = Scope::new();
        let before = scope.cleanup_count();
        let (swept, reaped, stays) = scope.run(|| {
            (
                register_scroll_size_signal(8_009, 1, (1.0, 1.0)),
                register_scroll_size_signal(8_010, 1, (1.0, 1.0)),
                register_scroll_size_signal(8_010, 2, (1.0, 1.0)),
            )
        });
        assert_eq!(scope.cleanup_count(), before + 3, "premise: one each");
        crate::forget_doc(8_009);
        assert!(!has_key(8_009, 1));
        assert_eq!(scope.cleanup_count(), before + 2, "swept: taken back");
        reaped.free_for_tests();
        update_scroll_size_signals(8_010, |_| Some((2.0, 2.0)));
        assert!(!has_key(8_010, 1));
        assert_eq!(scope.cleanup_count(), before + 1, "reaped: taken back");
        assert_eq!(stays.get(), (2.0, 2.0));
        assert!(swept.is_alive(), "premise: the owner is alive");
        scope.dispose();
        assert!(
            !has_key(8_010, 2),
            "the owner's disposal takes the rest out"
        );
    }
}
