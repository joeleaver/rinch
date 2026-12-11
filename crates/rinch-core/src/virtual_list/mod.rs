//! Virtual list rendering for large datasets.
//!
//! Renders only the visible items in a scrollable container, keeping DOM node
//! count constant regardless of list size. This enables smooth scrolling
//! through 10k–100k+ items without creating a DOM node per item.
//!
//! # DOM Structure
//!
//! ```text
//! <div class="rinch-vlist" style="overflow-y:auto; height:100%; position:relative">
//!   <div class="rinch-vlist__spacer" style="height:{total_height}px">
//!   </div>
//!   <div class="rinch-vlist__window" style="position:absolute; top:0; left:0; right:0;
//!        transform:translateY({offset}px)">
//!     <!-- only visible items rendered here -->
//!   </div>
//! </div>
//! ```
//!
//! # Example
//!
//! ```ignore
//! use rinch::prelude::*;
//!
//! let items = Signal::new((0..100_000).map(|i| format!("Item {i}")).collect::<Vec<_>>());
//!
//! rsx! {
//!     div {
//!         style: "height: 400px;",
//!         {virtual_list(
//!             __scope,
//!             36.0,
//!             items,
//!             |item: &String| item.clone(),
//!             5,
//!             |item: String, __scope: &mut RenderScope| rsx! {
//!                 div { {item} }
//!             },
//!         )}
//!     }
//! }
//! ```
//!
//! # A steady update allocates nothing (issue #3309)
//!
//! An app that refreshes a list on a timer with the same visible rows (a
//! process table, a log tail) re-runs the windowing pass every tick. The pass
//! keeps its buffers (the visible keys, their slots, the by-key index, the
//! style strings) in the list's state and clears them instead of building new
//! ones, and when the visible keys, their slots, the range's start and the
//! total are what the last pass drew it touches no node at all: the rows'
//! own reactive bindings carry the update. Two things are the caller's to
//! choose: pass the items as a `Signal<Vec<T>>` (read through a borrow), not
//! as `move || items.get()` (a clone of the whole list a pass), and use a key
//! that is cheap to clone (`u64`, an id), since a `String` key is a fresh
//! allocation per visible row per pass. `tests/virtual_list_allocs_3309.rs`
//! pins it.

mod pass;

use std::cell::RefCell;
use std::hash::Hash;

use crate::dom::{NodeHandle, RenderScope};
use crate::reactive::{Effect, Signal};

use pass::{Nodes, Windowing};

/// Where a [`virtual_list`] reads its items from.
///
/// Implemented for a closure returning the items (`move || items.get()`,
/// which clones the whole list on every pass) and for a `Signal<Vec<T>>`,
/// which the list reads through a borrow, so a pass copies only the rows it
/// renders for the first time.
///
/// The list's `key` closure, and `T::clone` for a row rendered for the first
/// time, run while the items are borrowed, so with a signal neither may read
/// or write that same signal (the borrow panics).
pub trait ListItems<T>: 'static {
    /// Run `f` on the current items, subscribing the calling effect to them.
    fn with_items<R>(&self, f: impl FnOnce(&[T]) -> R) -> R;
}

impl<T, F> ListItems<T> for F
where
    F: Fn() -> Vec<T> + 'static,
{
    fn with_items<R>(&self, f: impl FnOnce(&[T]) -> R) -> R {
        let items = self();
        let result = f(&items);
        // Dropping the collection drops the user's data, and a `Drop` impl
        // that reads a signal must not subscribe the windowing effect to it:
        // an unrelated write would then re-run the whole windowing pass
        // (matching `for_each_dom`'s reconcile tail).
        crate::reactive::untracked(move || drop(items));
        result
    }
}

impl<T: 'static> ListItems<T> for Signal<Vec<T>> {
    fn with_items<R>(&self, f: impl FnOnce(&[T]) -> R) -> R {
        self.with(|items| f(items))
    }
}

/// Render a virtualized list that only creates DOM nodes for visible items.
///
/// Returns a `NodeHandle` for the scroll container. The caller should set a
/// fixed height on the container (or its parent) so the list knows how many
/// items to render.
///
/// # Arguments
///
/// * `scope` - The render scope for creating DOM nodes
/// * `item_height` - Fixed height in pixels for each item
/// * `items` - The items: a `Signal<Vec<T>>` (read by borrow) or a reactive
///   closure returning them (see [`ListItems`])
/// * `key` - Function to extract a unique key from each item. Keys must be
///   unique: within one visible range a repeat is dropped, keeping the first,
///   with a warning (issue #185). The dropped row's slot is held open by a
///   spacer, so the surviving rows stay at the y the scrollbar promises
/// * `overscan` - Number of extra items to render above/below the viewport
/// * `view` - Function to render a single item to a `NodeHandle`
///
/// # Type Parameters
///
/// * `T` - Item type (must be `Clone + PartialEq + 'static`)
/// * `C` - Where the items come from ([`ListItems`])
/// * `K` - Key extractor closure type
/// * `KV` - Key value type: hashed and compared as it is, never turned into a
///   string, so an integer key costs no allocation (issue #3309)
/// * `V` - View closure type
pub fn virtual_list<T, C, K, KV, V>(
    scope: &mut RenderScope,
    item_height: f64,
    items: C,
    key: K,
    overscan: usize,
    view: V,
) -> NodeHandle
where
    T: Clone + PartialEq + 'static,
    C: ListItems<T>,
    K: Fn(&T) -> KV + 'static,
    KV: Hash + Eq + Clone + std::fmt::Debug + 'static,
    V: Fn(T, &mut RenderScope) -> NodeHandle + 'static,
{
    // Build the 3-layer DOM structure
    let container = scope.create_element("div");
    container.set_attribute("class", "rinch-vlist");
    container.set_attribute("style", "overflow-y:auto;height:100%;position:relative");

    let spacer = scope.create_element("div");
    spacer.set_attribute("class", "rinch-vlist__spacer");
    spacer.set_attribute("style", "height:0px");
    container.append_child(&spacer);

    let window = scope.create_element("div");
    window.set_attribute("class", "rinch-vlist__window");
    window.set_attribute(
        "style",
        "position:absolute;top:0;left:0;right:0;transform:translateY(0px)",
    );
    container.append_child(&window);

    // Signal for scroll position — updated by the scroll handler
    let scroll_top = Signal::new(0.0_f64);

    // Register scroll handler on the container
    let scroll_signal = scroll_top;
    let handler_id = scope.register_scroll_handler(move |ev: crate::events::ScrollEvent| {
        // Vertical windowing only: the row range is a function of `scroll_top`.
        scroll_signal.set(ev.scroll_top);
    });
    container.set_attribute("data-onscroll", &handler_id.0.to_string());

    // Rows and spacers are built by scopes of their own, from the windowing
    // effect; they are this call's content, so they name the scope it was
    // called from (issue #732), or a branch holding the list leaks them.
    let nodes = Nodes {
        doc: scope.doc_weak(),
        creator_scope: scope.id(),
        container: container.clone(),
        spacer,
        window,
        item_height,
        overscan,
    };
    let state: RefCell<Windowing<KV, T>> = RefCell::new(Windowing::new());

    let effect = Effect::new(move || {
        // Read both scroll position and items — tracks both signals
        let scroll_top = scroll_top.get();
        let viewport_h = nodes.container.client_height();
        let pending = items.with_items(|all| {
            state
                .borrow_mut()
                .plan(&nodes, all, scroll_top, viewport_h, &key)
        });
        // The plan holds no borrow of the items: the rows are rendered, and
        // the departing ones released, with nothing of the list's borrowed
        // but its own state, as before.
        let doomed = state.borrow_mut().apply(&nodes, pending, &view);
        Windowing::<KV, T>::release(&state, doomed);
    });

    scope.create_effect_from(effect);

    container
}

#[cfg(test)]
mod tests;
