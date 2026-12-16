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
//! The registry works as the bounds one does: keyed by document and node, one
//! signal per owner, freed with the owner, and an entry whose signal is gone
//! is dropped at the next refresh.

use std::cell::RefCell;
use std::collections::BTreeMap;

use super::{Owner, Signal, current_owner};

/// One registration: its signal and the owner it was made under (`None`:
/// app lifetime), as [`super::bounds`] keeps them.
#[derive(Clone)]
struct ScrollSizeEntry {
    signal: Signal<(f32, f32)>,
    owner: Option<Owner>,
}

/// Keyed by `(doc_key, node_id)`, ordered so one document's entries are a
/// contiguous range (the bounds registry's layout).
type Registry = BTreeMap<(u64, u64), Vec<ScrollSizeEntry>>;

thread_local! {
    static SCROLL_SIZE_REGISTRY: RefCell<Registry> = const { RefCell::new(BTreeMap::new()) };
}

/// A refresh's snapshot: each node's signals.
type Snapshot = Vec<(u64, Vec<Signal<(f32, f32)>>)>;

fn doc_range(doc_key: u64) -> std::ops::RangeInclusive<(u64, u64)> {
    (doc_key, 0)..=(doc_key, u64::MAX)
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
    let owner = current_owner();
    SCROLL_SIZE_REGISTRY.with(|reg| {
        let mut reg = reg.borrow_mut();
        let entries = reg.entry((doc_key, node_id)).or_default();
        if let Some(e) = entries
            .iter()
            .find(|e| e.owner == owner && e.signal.is_alive())
        {
            return e.signal;
        }
        // `Signal::new` runs no app code, so allocating under the borrow is safe.
        let signal = Signal::new(initial);
        entries.push(ScrollSizeEntry { signal, owner });
        signal
    })
}

/// The node ids of `doc_key` with a live scroll-size signal: what a runtime
/// measures under its document borrow before publishing with
/// [`update_scroll_size_signals`]. Costs one range lookup when there is none.
pub fn registered_scroll_size_nodes(doc_key: u64) -> Vec<u64> {
    SCROLL_SIZE_REGISTRY.with(|reg| {
        reg.borrow()
            .range(doc_range(doc_key))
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
/// Entries whose signal is gone are reaped, on any document's refresh.
pub fn update_scroll_size_signals<F>(doc_key: u64, mut size: F)
where
    F: FnMut(u64) -> Option<(f32, f32)>,
{
    let entries: Snapshot = SCROLL_SIZE_REGISTRY.with(|reg| {
        reg.borrow()
            .range(doc_range(doc_key))
            .map(|(&(_, node_id), es)| (node_id, es.iter().map(|e| e.signal).collect()))
            .collect()
    });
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
    SCROLL_SIZE_REGISTRY.with(|reg| {
        reg.borrow_mut().retain(|_, es| {
            es.retain(|e| e.signal.is_alive());
            !es.is_empty()
        })
    });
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
        assert!(
            registered_scroll_size_nodes(8_004).is_empty(),
            "freed with its owner"
        );
        update_scroll_size_signals(8_004, |_| Some((4.0, 4.0)));
        SCROLL_SIZE_REGISTRY.with(|reg| {
            assert!(!reg.borrow().contains_key(&(8_004, 9)), "and reaped");
        });
    }
}
