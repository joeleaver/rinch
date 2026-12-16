//! One registry shape for the per-node signals a runtime refreshes after a
//! layout (desktop) or in the browser's bounds refresh (web): the scroll-size
//! signals (#3675, [`super::scroll_size`]) and the computed-direction signals
//! (#3735, [`super::direction`]). Each kind declares its own registry with
//! [`doc_keyed!`](crate::doc_keyed!) and calls the functions here with it.
//!
//! The registry is keyed by document and node, one signal per owner. A
//! refresh walks and reaps only its own document's entries, so how an entry
//! leaves matters:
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
use crate::doc_keyed::DocKeyed;

/// One registration: its signal, the owner it was made under (`None`: app
/// lifetime), as [`super::bounds`] keeps them, and the cleanup on that owner
/// that takes it out.
pub(super) struct Entry<T: 'static> {
    signal: Signal<T>,
    owner: Option<Owner>,
    cleanup: Option<CleanupHandle>,
}

impl<T: 'static> Drop for Entry<T> {
    /// An entry that leaves before its owner (reaped, or swept with its
    /// document) takes its cleanup back. Dropped outside the registry's
    /// borrow ([`take_dead`], the sweep).
    fn drop(&mut self) {
        if let Some(cleanup) = self.cleanup.take() {
            cleanup.remove();
        }
    }
}

/// A signal kind's registry, as its [`doc_keyed!`](crate::doc_keyed!)
/// declaration makes it: keyed by `(doc_key, node_id)`, ordered so one
/// document's entries are a contiguous range (the bounds registry's layout).
pub(super) type Registry<T> = DocKeyed<DocNodes<Entry<T>>>;

/// The signal of node `node_id` of document `doc_key` in `reg` for the
/// current owner, made at `initial` if that owner has none yet.
pub(super) fn register<T: 'static>(
    reg: &'static Registry<T>,
    doc_key: u64,
    node_id: u64,
    initial: T,
) -> Signal<T> {
    let owner = current_owner();
    let (signal, made) = reg.with_mut(|reg| {
        let entries = reg.entry((doc_key, node_id)).or_default();
        if let Some(e) = entries
            .iter()
            .find(|e| e.owner == owner && e.signal.is_alive())
        {
            return (e.signal, false);
        }
        // `Signal::new` runs no app code, so allocating under the borrow is safe.
        let signal = Signal::new(initial);
        entries.push(Entry {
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
        if let Some(cleanup) = on_cleanup_removable(move || forget(reg, doc_key, node_id, signal)) {
            reg.with_mut(|reg| {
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
fn forget<T: 'static>(reg: &'static Registry<T>, doc_key: u64, node_id: u64, signal: Signal<T>) {
    // `try_with_mut`: an owner disposed as the thread exits may outlive the
    // registry.
    let gone = reg.try_with_mut(|reg| {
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

/// The node ids of `doc_key` with a live signal in `reg`. Costs one range
/// lookup when there is none.
pub(super) fn registered_nodes<T: 'static>(reg: &'static Registry<T>, doc_key: u64) -> Vec<u64> {
    reg.with(|reg| {
        reg.range(doc_range(doc_key))
            .filter(|(_, es)| es.iter().any(|e| e.signal.is_alive()))
            .map(|(&(_, node_id), _)| node_id)
            .collect()
    })
}

/// Refresh `doc_key`'s signals in `reg` from `value` (`None`: the value is
/// not known, and the signals keep theirs). Subscribers wake only when the
/// value changed.
///
/// The lookup and the writes run with no registry borrow held, and the writes
/// flush effects synchronously, so a caller must hold no document borrow (the
/// rule of [`update_bounds_signals`](super::update_bounds_signals)). Only
/// `doc_key`'s entries are walked: those whose signal is gone are reaped here,
/// and other documents' are left alone (an owned entry has already left with
/// its owner, and the rest go with their document).
pub(super) fn update<T, F>(reg: &'static Registry<T>, doc_key: u64, mut value: F)
where
    T: PartialEq + Clone + 'static,
    F: FnMut(u64) -> Option<T>,
{
    let entries: Vec<(u64, Vec<Signal<T>>)> = reg.with(|reg| {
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
        if let Some(v) = value(node_id) {
            for signal in signals {
                if signal.is_alive() {
                    signal.set_if_changed(v.clone());
                }
            }
        }
    }
    // Dropped here, with the borrow let go: each takes its cleanup back.
    drop(take_dead(reg, doc_key));
}

/// Take `doc_key`'s entries whose signal is gone out of `reg`.
fn take_dead<T: 'static>(reg: &'static Registry<T>, doc_key: u64) -> Vec<Entry<T>> {
    reg.with_mut(|reg| {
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

/// Whether `reg` has an entry for node `node_id` of `doc_key` (the tests'
/// view of reaping).
#[cfg(test)]
pub(super) fn has_entry<T: 'static>(reg: &'static Registry<T>, doc_key: u64, node_id: u64) -> bool {
    reg.with(|reg| reg.contains_key(&(doc_key, node_id)))
}
