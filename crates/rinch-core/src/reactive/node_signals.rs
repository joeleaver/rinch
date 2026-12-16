//! One registry shape for the per-node signals a runtime refreshes after a
//! layout (desktop) or in the browser's bounds refresh (web): the scroll-size
//! signals (#3675, [`super::scroll_size`]) and the computed-direction signals
//! (#3735, [`super::direction`]). Each kind keeps its own thread-local
//! [`Registry`] and calls the functions here with it.
//!
//! The registry is keyed by document and node, one signal per owner. An owned
//! entry leaves the registry when its owner is disposed (a cleanup on the
//! owner), so a refresh walks and reaps only its own document's entries: no
//! other document's are touched, and none is stranded when its document stops
//! refreshing (#3696). An app-lifetime one (no owner) stays until its signal
//! is freed and its document's next refresh.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::thread::LocalKey;

use super::{Owner, Signal, current_owner, on_cleanup};

/// One registration: its signal and the owner it was made under (`None`:
/// app lifetime), as [`super::bounds`] keeps them.
pub(super) struct Entry<T: 'static> {
    signal: Signal<T>,
    owner: Option<Owner>,
}

/// Keyed by `(doc_key, node_id)`, ordered so one document's entries are a
/// contiguous range (the bounds registry's layout).
pub(super) type Registry<T> = BTreeMap<(u64, u64), Vec<Entry<T>>>;

/// The thread-local a signal kind keeps its registry in.
pub(super) type RegistryKey<T> = &'static LocalKey<RefCell<Registry<T>>>;

fn doc_range(doc_key: u64) -> std::ops::RangeInclusive<(u64, u64)> {
    (doc_key, 0)..=(doc_key, u64::MAX)
}

/// The signal of node `node_id` of document `doc_key` for the current owner,
/// made at `initial` if that owner has none yet.
pub(super) fn register<T: 'static>(
    key: RegistryKey<T>,
    doc_key: u64,
    node_id: u64,
    initial: T,
) -> Signal<T> {
    let owner = current_owner();
    let (signal, made) = key.with(|reg| {
        let mut reg = reg.borrow_mut();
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
        });
        (signal, true)
    });
    if made && owner.is_some() {
        // The entry goes with its owner (cleanups run before the owner's
        // signals are freed), whether or not its document refreshes again.
        // An owner that cannot take a cleanup leaves it to that refresh.
        on_cleanup(move || forget(key, doc_key, node_id, signal));
    }
    signal
}

/// Drop the entry of `signal` for node `node_id` of `doc_key`.
fn forget<T: 'static>(key: RegistryKey<T>, doc_key: u64, node_id: u64, signal: Signal<T>) {
    // `try_with`: an owner disposed as the thread exits may outlive the registry.
    let _ = key.try_with(|reg| {
        let mut reg = reg.borrow_mut();
        if let Some(entries) = reg.get_mut(&(doc_key, node_id)) {
            entries.retain(|e| e.signal.identity() != signal.identity());
            if entries.is_empty() {
                reg.remove(&(doc_key, node_id));
            }
        }
    });
}

/// The node ids of `doc_key` with a live signal in `key`'s registry. Costs
/// one range lookup when there is none.
pub(super) fn registered_nodes<T: 'static>(key: RegistryKey<T>, doc_key: u64) -> Vec<u64> {
    key.with(|reg| {
        reg.borrow()
            .range(doc_range(doc_key))
            .filter(|(_, es)| es.iter().any(|e| e.signal.is_alive()))
            .map(|(&(_, node_id), _)| node_id)
            .collect()
    })
}

/// Refresh `doc_key`'s signals in `key`'s registry from `value` (`None`: the
/// value is not known, and the signals keep theirs). Subscribers wake only
/// when the value changed.
///
/// The lookup and the writes run with no registry borrow held, and the writes
/// flush effects synchronously, so a caller must hold no document borrow (the
/// rule of [`update_bounds_signals`](super::update_bounds_signals)). Only
/// `doc_key`'s entries are walked: those whose signal is gone are reaped here,
/// and other documents' are left alone.
pub(super) fn update<T, F>(key: RegistryKey<T>, doc_key: u64, mut value: F)
where
    T: PartialEq + Clone + 'static,
    F: FnMut(u64) -> Option<T>,
{
    let entries: Vec<(u64, Vec<Signal<T>>)> = key.with(|reg| {
        reg.borrow()
            .range(doc_range(doc_key))
            .map(|(&(_, node_id), es)| (node_id, es.iter().map(|e| e.signal).collect()))
            .collect()
    });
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
    key.with(|reg| {
        let mut reg = reg.borrow_mut();
        let mut emptied = Vec::new();
        for (&k, es) in reg.range_mut(doc_range(doc_key)) {
            es.retain(|e| e.signal.is_alive());
            if es.is_empty() {
                emptied.push(k);
            }
        }
        for k in emptied {
            reg.remove(&k);
        }
    });
}

/// Whether `key`'s registry has an entry for node `node_id` of `doc_key`
/// (the tests' view of reaping).
#[cfg(test)]
pub(super) fn has_entry<T: 'static>(key: RegistryKey<T>, doc_key: u64, node_id: u64) -> bool {
    key.with(|reg| reg.borrow().contains_key(&(doc_key, node_id)))
}
