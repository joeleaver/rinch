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
//! The registry is keyed by document and node, one signal per owner, as the
//! bounds one is. A refresh walks and reaps only its own document's entries,
//! so how an entry leaves matters:
//!
//! - an owned one leaves when its owner is disposed (a cleanup on the owner,
//!   #3696), whether or not its document refreshes again;
//! - any left when its document dies, an app-lifetime one (no owner) above
//!   all, goes with the document ([`crate::forget_doc`], #3744);
//! - one whose signal is gone otherwise is reaped by its document's next
//!   refresh.
//!
//! An entry that leaves before its owner takes its cleanup back
//! ([`on_cleanup_removable`]), so an owner that outlives its entries keeps
//! nothing of them (#3744).

use super::doc_nodes::{DocNodes, doc_range};
use super::{CleanupHandle, Owner, Signal, current_owner, on_cleanup_removable};

/// One registration: its signal, the owner it was made under (`None`: app
/// lifetime), as [`super::bounds`] keeps them, and the cleanup on that owner
/// that takes it out.
struct ScrollSizeEntry {
    signal: Signal<(f32, f32)>,
    owner: Option<Owner>,
    cleanup: Option<CleanupHandle>,
}

impl Drop for ScrollSizeEntry {
    /// An entry that leaves before its owner (reaped, or swept with its
    /// document) takes its cleanup back. Dropped outside the registry's
    /// borrow ([`take_dead`], the sweep).
    fn drop(&mut self) {
        if let Some(cleanup) = self.cleanup.take() {
            cleanup.remove();
        }
    }
}

crate::doc_keyed! {
    /// Keyed by `(doc_key, node_id)`, ordered so one document's entries are a
    /// contiguous range (the bounds registry's layout).
    static SCROLL_SIZE_REGISTRY: DocNodes<ScrollSizeEntry> = DocNodes::new();
}

/// A refresh's snapshot: each node's signals.
type Snapshot = Vec<(u64, Vec<Signal<(f32, f32)>>)>;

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
    let owner = current_owner();
    let (signal, made) = SCROLL_SIZE_REGISTRY.with_mut(|reg| {
        let entries = reg.entry((doc_key, node_id)).or_default();
        if let Some(e) = entries
            .iter()
            .find(|e| e.owner == owner && e.signal.is_alive())
        {
            return (e.signal, false);
        }
        // `Signal::new` runs no app code, so allocating under the borrow is safe.
        let signal = Signal::new(initial);
        entries.push(ScrollSizeEntry {
            signal,
            owner: owner.clone(),
            cleanup: None,
        });
        (signal, true)
    });
    if made && owner.is_some() {
        // The entry goes with its owner (cleanups run before the owner's
        // signals are freed), whether or not its document refreshes again.
        // An owner that cannot take a cleanup leaves it to that refresh, or
        // to its document's end.
        if let Some(cleanup) = on_cleanup_removable(move || forget(doc_key, node_id, signal)) {
            SCROLL_SIZE_REGISTRY.with_mut(|reg| {
                if let Some(e) = reg.get_mut(&(doc_key, node_id)).and_then(|es| {
                    es.iter_mut()
                        .find(|e| e.signal.identity() == signal.identity())
                }) {
                    e.cleanup = Some(cleanup);
                }
            });
        }
    }
    signal
}

/// Drop the entry of `signal` for node `node_id` of `doc_key`: its owner's
/// cleanup, which is running, so the entry has no cleanup left to take back.
fn forget(doc_key: u64, node_id: u64, signal: Signal<(f32, f32)>) {
    // `try_with_mut`: an owner disposed as the thread exits may outlive the
    // registry.
    let gone = SCROLL_SIZE_REGISTRY.try_with_mut(|reg| {
        let entries = reg.get_mut(&(doc_key, node_id))?;
        let at = entries
            .iter()
            .position(|e| e.signal.identity() == signal.identity())?;
        let mut gone = entries.remove(at);
        // Running now: there is nothing to take back.
        drop(gone.cleanup.take());
        if entries.is_empty() {
            reg.remove(&(doc_key, node_id));
        }
        Some(gone)
    });
    drop(gone);
}

/// The node ids of `doc_key` with a live scroll-size signal: what a runtime
/// measures under its document borrow before publishing with
/// [`update_scroll_size_signals`]. Costs one range lookup when there is none.
pub fn registered_scroll_size_nodes(doc_key: u64) -> Vec<u64> {
    SCROLL_SIZE_REGISTRY.with(|reg| {
        reg.range(doc_range(doc_key))
            .filter(|(_, es)| es.iter().any(|e| e.signal.is_alive()))
            .map(|(&(_, node_id), _)| node_id)
            .collect()
    })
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
pub fn update_scroll_size_signals<F>(doc_key: u64, mut size: F)
where
    F: FnMut(u64) -> Option<(f32, f32)>,
{
    let entries: Snapshot = SCROLL_SIZE_REGISTRY.with(|reg| {
        reg.range(doc_range(doc_key))
            .map(|(&(_, node_id), es)| (node_id, es.iter().map(|e| e.signal).collect()))
            .collect()
    });
    if entries.is_empty() {
        return;
    }
    for (node_id, signals) in entries {
        if !signals.iter().any(|s| s.is_alive()) {
            continue;
        }
        if let Some(s) = size(node_id) {
            for signal in signals {
                if signal.is_alive() {
                    signal.set_if_changed(s);
                }
            }
        }
    }
    // Dropped here, with the borrow let go: each takes its cleanup back.
    drop(take_dead(doc_key));
}

/// Take `doc_key`'s entries whose signal is gone out of the registry.
fn take_dead(doc_key: u64) -> Vec<ScrollSizeEntry> {
    SCROLL_SIZE_REGISTRY.with_mut(|reg| {
        let mut dead = Vec::new();
        let mut emptied = Vec::new();
        for (&key, es) in reg.range_mut(doc_range(doc_key)) {
            let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(es)
                .into_iter()
                .partition(|e| !e.signal.is_alive());
            *es = kept;
            dead.extend(gone);
            if es.is_empty() {
                emptied.push(key);
            }
        }
        for key in emptied {
            reg.remove(&key);
        }
        dead
    })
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
        SCROLL_SIZE_REGISTRY.with(|reg| reg.contains_key(&(doc_key, node_id)))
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
