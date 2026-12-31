//! Client-size signals (issue #4021): an element's `(clientWidth,
//! clientHeight)` as a reactive `Signal<(f32, f32)>`, refreshed with the
//! bounds signals (after each layout pass on desktop, in the browser's bounds
//! refresh on the web).
//!
//! A [`bounds signal`](super::register_bounds_signal) carries the border box,
//! so it does not wake when the room inside changes and the box does not: a
//! border that gets thicker under `box-sizing: border-box`, or a browser's
//! classic scrollbar that appears or goes. What an element shows of its
//! content changes then, which is what [`virtual_list`](crate::virtual_list())
//! counts its rows by.
//!
//! The registry is [`super::node_signals`]'s, as the scroll-size one is.

use super::Signal;
use super::doc_nodes::DocNodes;
use super::node_signals::{self, Registry};

crate::doc_keyed! {
    static CLIENT_SIZE_REGISTRY: DocNodes<node_signals::Entry<(f32, f32)>> = DocNodes::new();
}

fn registry() -> &'static Registry<(f32, f32)> {
    &CLIENT_SIZE_REGISTRY
}

/// A signal carrying the client size `(clientWidth, clientHeight)` of node
/// `node_id` of the document `doc_key`, in logical pixels.
///
/// Calls for the same node from the same owner return the same signal;
/// another owner gets one of its own, freed with it. A new signal starts at
/// `initial`, and changes only when a refresh publishes a different size.
///
/// Most code should call
/// [`NodeHandle::client_size_signal`](crate::dom::NodeHandle::client_size_signal),
/// which reads the initial size and asks the backend to refresh it.
pub fn register_client_size_signal(
    doc_key: u64,
    node_id: u64,
    initial: (f32, f32),
) -> Signal<(f32, f32)> {
    node_signals::register(registry(), doc_key, node_id, initial)
}

/// The node ids of `doc_key` with a live client-size signal: what a runtime
/// measures under its document borrow before publishing with
/// [`update_client_size_signals`]. Costs one range lookup when there is none.
pub fn registered_client_size_nodes(doc_key: u64) -> Vec<u64> {
    node_signals::registered_nodes(registry(), doc_key)
}

/// Refresh the client-size signals of the document `doc_key` from `size`,
/// which answers a node's `(clientWidth, clientHeight)` (`None` for a node
/// that is gone: its signals keep their value). Subscribers wake only when
/// the size changed.
///
/// The rules of [`update_scroll_size_signals`](super::update_scroll_size_signals):
/// no document borrow held by the caller, only `doc_key`'s entries walked.
pub fn update_client_size_signals<F>(doc_key: u64, size: F)
where
    F: FnMut(u64) -> Option<(f32, f32)>,
{
    node_signals::update(registry(), doc_key, size);
}
