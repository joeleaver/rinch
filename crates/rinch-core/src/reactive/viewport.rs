//! Viewport-size signals (issue #3662): a document's viewport as a reactive
//! `Signal<(f32, f32)>`, refreshed by the runtime after each layout pass on
//! desktop and on each window resize in the browser.
//!
//! A [`bounds signal`](super::register_bounds_signal) wakes only when its
//! element's box changes, so it cannot see a resize that moves nothing: a
//! dropdown under a trigger at the top left keeps its box while the window
//! shrinks under it. This is the signal for that. It is what an anchored
//! dropdown (`rinch-components`' `floating`) reads to place itself again
//! when the window changes size.
//!
//! The registry works as the bounds one does: one signal per document and
//! owner, freed with the owner, and an entry whose signal is gone is dropped
//! at the next refresh. What is left when the document dies goes with it
//! ([`crate::forget_doc`], #3744).

use super::{Owner, Signal, current_owner};
use crate::doc_keyed::DocMap;

/// One registration: its signal and the owner it was made under (`None`:
/// app lifetime), as [`super::bounds`] keeps them.
#[derive(Clone)]
struct ViewportEntry {
    signal: Signal<(f32, f32)>,
    owner: Option<Owner>,
}

crate::doc_keyed! {
    /// Each document's entries, forgotten with the document
    /// ([`crate::forget_doc`], #3744): one with no owner would otherwise
    /// stay after its window closed, as nothing refreshes it again.
    static VIEWPORT_REGISTRY: DocMap<Vec<ViewportEntry>> = DocMap::new();
}

/// A signal carrying the viewport size of the document `doc_key`, in logical
/// pixels: the frame [`NodeHandle::viewport_size`] answers in.
///
/// Calls from the same owner return the same signal; another owner gets one
/// of its own, freed with it. A new signal starts at `initial`, the size the
/// caller read from the document (`(0, 0)` when it has none yet), and
/// changes only when a refresh publishes a different size.
///
/// Most code should call
/// [`NodeHandle::viewport_signal`](crate::dom::NodeHandle::viewport_signal),
/// which reads the initial size and asks the backend to refresh it.
///
/// [`NodeHandle::viewport_size`]: crate::dom::NodeHandle::viewport_size
pub fn register_viewport_signal(doc_key: u64, initial: (f32, f32)) -> Signal<(f32, f32)> {
    let owner = current_owner();
    VIEWPORT_REGISTRY.with_mut(|reg| {
        let entries = reg.get_or_insert_with(doc_key, Vec::new);
        if let Some(e) = entries
            .iter()
            .find(|e| e.owner == owner && e.signal.is_alive())
        {
            return e.signal;
        }
        // `Signal::new` runs no app code, so allocating under the borrow is safe.
        let signal = Signal::new(initial);
        entries.push(ViewportEntry { signal, owner });
        signal
    })
}

/// Publish `size` as the viewport of the document `doc_key`. Called by the
/// runtime after each of that document's layouts (desktop) and on a window
/// resize (the browser). Subscribers wake only when the size changed.
///
/// The writes run with no registry borrow held and flush effects
/// synchronously, so a caller must hold no document borrow (the same rule as
/// [`update_bounds_signals`](super::update_bounds_signals)). Costs one map
/// lookup when the document has no viewport signal.
pub fn update_viewport_signals(doc_key: u64, size: (f32, f32)) {
    if VIEWPORT_REGISTRY.with(|reg| !reg.contains(doc_key)) {
        return;
    }
    let signals: Vec<Signal<(f32, f32)>> = VIEWPORT_REGISTRY.with_mut(|reg| {
        let Some(entries) = reg.get_mut(doc_key) else {
            return Vec::new();
        };
        entries.retain(|e| e.signal.is_alive());
        let signals = entries.iter().map(|e| e.signal).collect::<Vec<_>>();
        if entries.is_empty() {
            reg.remove(doc_key);
        }
        signals
    });
    for signal in signals {
        if signal.is_alive() {
            signal.set_if_changed(size);
        }
    }
}

/// Whether the document `doc_key` has a live viewport signal (a browser
/// backend keeps its resize listener only while one does).
pub fn has_viewport_signals(doc_key: u64) -> bool {
    VIEWPORT_REGISTRY.with(|reg| {
        reg.get(doc_key)
            .is_some_and(|es| es.iter().any(|e| e.signal.is_alive()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reactive::{Effect, Scope};
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn a_new_signal_starts_at_the_size_given() {
        let s = register_viewport_signal(7_001, (800.0, 600.0));
        assert_eq!(s.get(), (800.0, 600.0));
    }

    #[test]
    fn subscribers_wake_only_on_a_new_size() {
        let s = register_viewport_signal(7_002, (800.0, 600.0));
        let runs = Rc::new(Cell::new(0));
        let r = runs.clone();
        let _e = Effect::new(move || {
            let _ = s.get();
            r.set(r.get() + 1);
        });
        assert_eq!(runs.get(), 1);
        update_viewport_signals(7_002, (800.0, 600.0));
        assert_eq!(runs.get(), 1, "the same size wakes nothing");
        update_viewport_signals(7_002, (640.0, 600.0));
        assert_eq!(runs.get(), 2, "a new width wakes it");
        update_viewport_signals(7_002, (640.0, 480.0));
        assert_eq!(runs.get(), 3, "a new height wakes it");
        assert_eq!(s.get(), (640.0, 480.0));
        update_viewport_signals(7_003, (1.0, 1.0));
        assert_eq!(runs.get(), 3, "another document's size is not this one's");
    }

    #[test]
    fn one_owner_shares_a_signal_and_a_dropped_owner_frees_its_own() {
        let a = register_viewport_signal(7_004, (1.0, 1.0));
        let b = register_viewport_signal(7_004, (2.0, 2.0));
        assert_eq!(b.get(), (1.0, 1.0), "the same owner gets the same signal");
        update_viewport_signals(7_004, (5.0, 5.0));
        assert_eq!(a.get(), (5.0, 5.0));

        let scope = Scope::new();
        let inner = scope.run(|| register_viewport_signal(7_005, (3.0, 3.0)));
        assert!(has_viewport_signals(7_005));
        drop(scope);
        assert!(!inner.is_alive());
        assert!(!has_viewport_signals(7_005), "freed with its owner");
        update_viewport_signals(7_005, (4.0, 4.0));
        VIEWPORT_REGISTRY.with(|reg| {
            assert!(!reg.contains(7_005), "and reaped");
        });
    }
}
