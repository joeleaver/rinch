//! For component for efficient list rendering.
//!
//! The For component enables fine-grained list rendering with keyed reconciliation.
//! When the list changes, only affected items are added, removed, or moved -
//! unchanged items keep their DOM nodes and internal state.
//!
//! # Marker-Based Rendering
//!
//! For uses a comment marker node (`<!-- for -->`) instead of a wrapper
//! `<span>` element. List items are inserted as siblings after the marker in the
//! parent. This avoids polluting the DOM tree with extra elements that would
//! break CSS flex/grid layouts.
//!
//! # How It Works
//!
//! 1. On initial render, For renders each item with its own scope
//! 2. An Effect is created that watches the `each` closure
//! 3. When the list changes:
//!    - Keys are compared to identify what changed
//!    - Removed items have their scopes disposed and *then* their nodes
//!      released, so a row's cleanups still see the row (issue #356)
//!    - New items are rendered with fresh scopes
//!    - Moved items are repositioned in the DOM
//!    - Unchanged items are left alone
//!
//! # Keyed Reconciliation
//!
//! Keys are essential for efficient updates. Without keys, the entire list
//! would need to be re-rendered on any change. With keys, For can:
//!
//! - Identify which items are new, removed, or moved
//! - Preserve DOM nodes and component state for unchanged items
//! - Minimize DOM operations via LIS-based diffing
//!
//! **Keys must be unique within one list.** The whole reconcile rests on one
//! key naming one `ItemState` and one mounted sibling, with `keys_order` in step
//! with both. What a repeat *means*, though, depends on who chose the key — see
//! [`KeySource`] (issue #185):
//!
//! - **[`KeySource::Explicit`]** (a `key:` prop, or a `key_fn` handed to
//!   [`for_each_dom_typed`]): a repeat is a user error. The repeat is **not
//!   rendered** and a warning is logged — first occurrence wins, as in React.
//! - **[`KeySource::Fallback`]** (no `key:`, so rsx fabricates
//!   `format!("{:?}", item)`): a repeated *value* is not an error —
//!   `for tag in ["rust", "rust", "gui"]` is an ordinary list. The fabricated
//!   key is made unique by its occurrence ordinal instead, so every row renders.
//!
//! Either way `for_each_dom` never hands the reconcile a duplicate key.
//!
//! # Example
//!
//! ```ignore
//! let items = Signal::new(vec![
//!     Item { id: "1", name: "Alice" },
//!     Item { id: "2", name: "Bob" },
//! ]);
//!
//! rsx! {
//!     For {
//!         each: {|| items.get().into_iter().map(|item| {
//!             ForItem::new(item.id.clone(), item)
//!         }).collect()},
//!         |item| {
//!             let item = item.downcast::<Item>().unwrap();
//!             rsx! {
//!                 div {
//!                     {|| item.name.clone()}
//!                 }
//!             }
//!         }
//!     }
//! }
//! ```

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::dom::{NodeHandle, RenderScope};
use crate::element::ForItem;
use crate::reactive::Effect;
use crate::reconcile::diff_keyed;

mod keys;
mod rows;

use keys::prepare_keys;
use rows::{ItemState, reclaim_displaced, shown_in};
pub(crate) use rows::{ParkedRow, release_parked};

/// Create ForItem instances from an iterator with a key function.
///
/// # Example
///
/// ```ignore
/// let items: Vec<ForItem> = to_for_items(
///     my_items.into_iter(),
///     |item| item.id.clone(),
/// );
/// ```
pub fn to_for_items<T, I, K>(iter: I, key_fn: impl Fn(&T) -> K) -> Vec<ForItem>
where
    T: 'static,
    I: Iterator<Item = T>,
    K: ToString,
{
    iter.map(|item| {
        let key = key_fn(&item).to_string();
        ForItem::new(key, item)
    })
    .collect()
}

/// Where a list's keys came from, which decides what a repeated key means.
///
/// The reconcile needs unique keys either way — one key names one `ItemState`
/// and one mounted sibling, with `keys_order` in step with both — but the two
/// provenances earn very different repairs (issue #185).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KeySource {
    /// The caller chose the key: a `key:` prop in rsx, or the `key_fn` handed to
    /// [`for_each_dom_typed`]. A repeat is a **user error**, so the repeat is
    /// dropped and the first occurrence wins — the rule React applies to
    /// duplicate `key` props ("only the first child will be used").
    #[default]
    Explicit,
    /// The framework fabricated the key because the list has no `key:` — rsx
    /// falls back to `format!("{:?}", item)`
    /// (`rinch-macros/src/dom_codegen/control_flow.rs`). A repeated *value* is
    /// not a user error: `for tag in ["rust", "rust", "gui"]` is an ordinary
    /// list. Dropping a row there would be a worse bug than the one the dedup
    /// exists to fix, so the fabricated key is made unique by its occurrence
    /// ordinal instead and every row renders.
    Fallback,
}

/// Fine-grained list rendering that surgically updates the DOM.
///
/// Uses a comment marker node instead of a wrapper element. List items are
/// inserted as siblings after the marker in the parent, avoiding any
/// interference with CSS flex/grid layouts.
///
/// # Arguments
///
/// * `scope` - The render scope for creating DOM nodes
/// * `parent` - The parent node to insert the marker and items into
/// * `each` - A closure that returns the current list of ForItems
/// * `view` - A closure that renders a single item to a NodeHandle
/// * `eq_fn` - Optional equality function to compare ForItem data.
///   When provided, surviving items whose data changed are re-rendered.
///   When None, surviving items are never re-rendered (old behavior).
///
/// # Duplicate keys
///
/// Keys must be unique. A caller who builds `ForItem`s by hand chose their
/// keys, so this entry point treats a repeat as a user error and drops it —
/// [`KeySource::Explicit`], first occurrence wins, warning logged (issue #185).
/// [`for_each_dom_with_key_source`] is the same function with that policy
/// spelled out; the rsx macro uses it to say a `key:`-less list's fabricated
/// key must be uniquified rather than dropped.
///
/// # Returns
///
/// The comment marker NodeHandle. The caller should NOT append this to
/// the parent — it is already inserted.
#[allow(clippy::type_complexity)]
pub fn for_each_dom<E, V>(
    scope: &mut RenderScope,
    parent: &NodeHandle,
    each: E,
    view: V,
    eq_fn: Option<Rc<dyn Fn(&ForItem, &ForItem) -> bool>>,
) -> NodeHandle
where
    E: Fn() -> Vec<ForItem> + 'static,
    V: Fn(&ForItem, &mut RenderScope) -> NodeHandle + 'static,
{
    for_each_dom_with_key_source(scope, parent, each, view, eq_fn, KeySource::Explicit)
}

/// [`for_each_dom`] with the duplicate-key policy stated explicitly.
///
/// See [`KeySource`]. Everything else is identical; `for_each_dom` is this
/// function with [`KeySource::Explicit`], which is the right default for a
/// caller who passed keys of their own choosing.
#[allow(clippy::type_complexity)]
pub fn for_each_dom_with_key_source<E, V>(
    scope: &mut RenderScope,
    parent: &NodeHandle,
    each: E,
    view: V,
    eq_fn: Option<Rc<dyn Fn(&ForItem, &ForItem) -> bool>>,
    key_source: KeySource,
) -> NodeHandle
where
    E: Fn() -> Vec<ForItem> + 'static,
    V: Fn(&ForItem, &mut RenderScope) -> NodeHandle + 'static,
{
    use crate::reconcile::ListOp;

    // Create comment marker and insert into parent
    let marker = scope.create_comment("for");
    parent.append_child(&marker);

    let parent_id = parent.node_id();

    // Every row scope — initial, inserted later, or re-rendered for changed
    // data — names the scope this call was made from as its parent (issue
    // #732) — see the matching note in `show_dom`.
    let creator_scope_id = scope.id();

    // Get weak doc reference for creating new scopes in Effect
    let doc_weak = scope.doc_weak();

    // Store render function as Rc for sharing with Effect
    let view = Rc::new(view);

    // Track items by key: key -> ItemState
    let items_state: Rc<RefCell<HashMap<String, ItemState>>> =
        Rc::new(RefCell::new(HashMap::new()));
    // Track order of keys
    let keys_order: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));

    let marker_clone = marker.clone();

    // One key, one item (issue #185). Wrapping `each` here — rather than
    // patching the two `state.insert` sites — is what makes the guarantee
    // total: `new_keys`, `new_items_map`, the data-comparison pass and the
    // `*keys = new_keys` assignment at the end of the reconcile all read the
    // item list, so every one of them would otherwise reintroduce a duplicate
    // that the insert sites had just rejected. It is also the only place a
    // *rewritten* key (the `Fallback` ordinal) can be applied once and be seen
    // by all of them.
    //
    // This must stay at the `each()` call and never move below the
    // `items_state`/`keys_order` borrows: dropping a rejected `ForItem` drops
    // its `Rc<dyn Any>` payload, which runs the user type's `Drop` — user code,
    // under a `RefMut` this closure re-enters (issue #141).
    let each = {
        let warned = RefCell::new(std::collections::HashSet::new());
        move || prepare_keys(each(), key_source, &warned)
    };

    // Initial render - insert items as siblings after the marker
    {
        let initial_items = each();
        let mut state = items_state.borrow_mut();
        let mut keys = keys_order.borrow_mut();

        // Track inserted nodes to chain insert_after calls
        let mut initial_nodes: Vec<NodeHandle> = Vec::new();
        // Rows displaced by a duplicate key, torn down after `state` is
        // released — see the note on `state.insert` below.
        let mut displaced: Vec<ParkedRow> = Vec::new();

        for item in initial_items {
            if let Some(doc) = doc_weak.upgrade() {
                let mut child_scope =
                    RenderScope::with_parent(doc, parent_id, Some(creator_scope_id));
                // Each item owns what its view creates (issue #141). The guard
                // ends before `state.insert` below, which can displace — and so
                // dispose — a live item scope on a duplicate key.
                let node = {
                    let _owner = child_scope.push_owner();
                    view(&item, &mut child_scope)
                };

                if initial_nodes.is_empty() {
                    marker.insert_after(&node);
                } else {
                    initial_nodes.last().unwrap().insert_after(&node);
                }

                keys.push(item.key.clone());
                initial_nodes.push(node.clone());
                // `each` yields unique keys (issue #185), so nothing can be
                // displaced here — the `debug_assert!` says so loudly in dev.
                // The release path is not a no-op: it disposes and unmounts the
                // displaced row, because leaving it half-torn-down is precisely
                // the #185 bug. The row is parked rather than torn down inline,
                // since disposal runs user code under `state`'s `RefMut` (#141).
                let clobbered = state.insert(
                    item.key.clone(),
                    ItemState {
                        node,
                        item,
                        scope: Some(child_scope),
                    },
                );
                debug_assert!(
                    clobbered.is_none(),
                    "for_each_dom: `prepare_keys` guarantees one `ItemState` per key"
                );
                if let Some(clobbered) = clobbered {
                    displaced.push(reclaim_displaced(clobbered));
                }
            }
        }

        drop(state);
        drop(keys);
        release_parked(displaced, || shown_in(&items_state));
    }

    // Create Effect that reconciles list when it changes
    let items_state_clone = items_state.clone();
    let keys_order_clone = keys_order.clone();
    let doc_weak_clone = doc_weak.clone();
    let view_clone = view.clone();
    let eq_fn_clone = eq_fn;
    let marker_effect = marker_clone;

    let effect = Effect::new(move || {
        let new_items = each();

        // Extract current and new keys
        let old_keys: Vec<String> = keys_order_clone.borrow().clone();
        let new_keys: Vec<String> = new_items.iter().map(|i| i.key.clone()).collect();

        // Build a map of new items by key for quick lookup
        let new_items_map: HashMap<String, &ForItem> =
            new_items.iter().map(|i| (i.key.clone(), i)).collect();

        // Always use diff_keyed to compute minimal operations
        let ops = diff_keyed(&old_keys, &new_keys);

        // Rows displaced by this reconcile — node and scope together — torn
        // down at the very end of the closure once `state` and `keys` are no
        // longer borrowed: each scope disposed, *then* its node released, so a
        // row's cleanups still see a live row (issue #356).
        //
        // Disposal runs user code — cleanups, handler-closure drops, signal
        // value drops (issue #141) — and any of it that writes a signal flushes
        // effects synchronously, re-entering this very closure. Disposing under
        // the `RefMut`s below would make that a `BorrowMutError` rather than a
        // reconcile. The cost is that a removed item's effects stay live for the
        // remainder of this pass; they have no signal to wake them in that
        // window, since nothing re-enters the flush before the drop. The other
        // cost is that a removed row's node stays in the DOM for the rest of
        // the pass. Nothing here reads DOM order: every insert and move is
        // anchored on a live row's node or the marker, so a parked node between
        // two of them changes none of their placements.
        let mut doomed: Vec<ParkedRow> = Vec::new();

        // Apply operations
        let mut state = items_state_clone.borrow_mut();
        let mut keys = keys_order_clone.borrow_mut();

        // Track which keys were freshly inserted (skip them in data comparison)
        let mut inserted_keys: std::collections::HashSet<String> = std::collections::HashSet::new();

        for op in ops {
            match op {
                ListOp::Remove { key, .. } => {
                    // Remove the item's DOM node
                    if let Some(item_state) = state.remove(&key) {
                        // Ownership decides the verb (issue #719). A row the
                        // `view` closure *built* is gone for good — the key
                        // coming back is rendered afresh by the `Insert` arm
                        // below — so the backend lets go of it. A row a
                        // *memoising* `view` handed back is only detached, so
                        // that later `Insert` can put the same subtree in
                        // place. Decided now, applied after the scope is
                        // disposed (issue #356).
                        doomed.push(ParkedRow::new(item_state.node, item_state.scope));
                    }
                    // Remove from keys order
                    if let Some(pos) = keys.iter().position(|k| k == &key) {
                        keys.remove(pos);
                    }
                }
                ListOp::Insert { key, new_index } => {
                    inserted_keys.insert(key.clone());

                    // Get the item data
                    if let Some(&item) = new_items_map.get(&key)
                        && let Some(doc) = doc_weak_clone.upgrade()
                    {
                        let mut child_scope =
                            RenderScope::with_parent(doc, parent_id, Some(creator_scope_id));
                        // Wrap in untracked so signal reads during view rendering
                        // don't subscribe the for-loop's parent effect. Items create
                        // their own effects for reactivity via {|| expr} closures.
                        //
                        // The owner guard is independent of the observer
                        // `untracked` hides (issue #141). It must stay inside this
                        // match arm: the `Remove` arm disposes scopes, and that
                        // must run under the reconcile effect's owner.
                        let node = {
                            let _owner = child_scope.push_owner();
                            crate::reactive::untracked(|| view_clone(item, &mut child_scope))
                        };

                        // Insert at the correct position as sibling.
                        // Find the node to insert after: either the previous
                        // sibling in the list or the marker itself.
                        if new_index == 0 {
                            marker_effect.insert_after(&node);
                        } else {
                            // Find the key at new_index - 1 in the current keys
                            // (after processing previous ops)
                            let prev_key = if new_index - 1 < keys.len() {
                                Some(keys[new_index - 1].clone())
                            } else if !keys.is_empty() {
                                Some(keys.last().unwrap().clone())
                            } else {
                                None
                            };

                            if let Some(prev_key) = prev_key {
                                if let Some(prev_state) = state.get(&prev_key) {
                                    prev_state.node.insert_after(&node);
                                } else {
                                    marker_effect.insert_after(&node);
                                }
                            } else {
                                marker_effect.insert_after(&node);
                            }
                        }

                        // Update state. `each` yields unique keys (issue #185),
                        // so nothing can be displaced here; the release path
                        // still unmounts and disposes anything that is, rather
                        // than leaving the #185 half-torn-down row behind. The
                        // scope is parked, not disposed inline: disposal runs
                        // user code under the `state` borrow (#141).
                        let insert_pos = new_index.min(keys.len());
                        keys.insert(insert_pos, key.clone());
                        let clobbered = state.insert(
                            key,
                            ItemState {
                                node,
                                item: item.clone(),
                                scope: Some(child_scope),
                            },
                        );
                        debug_assert!(
                            clobbered.is_none(),
                            "for_each_dom: `prepare_keys` guarantees one `ItemState` per key"
                        );
                        if let Some(clobbered) = clobbered {
                            doomed.push(reclaim_displaced(clobbered));
                        }
                    }
                }
                ListOp::Move { key, new_index, .. } => {
                    // Move the existing node to new position
                    if let Some(item_state) = state.get(&key) {
                        let node = item_state.node.clone();

                        // Unlink the key from its old slot *first*, so the
                        // anchor below is read from the list the node is about
                        // to be spliced into rather than from the list it is
                        // still occupying. Reading `keys[new_index - 1]` while
                        // the moved key still sits at its old index shifts every
                        // later entry by one: rotating `[a, b, c]` to
                        // `[b, c, a]` picked `b` as the anchor and produced
                        // `[b, a, c]` in the DOM while `keys_order` recorded
                        // `[b, c, a]` — the exact desync this module's
                        // invariants rest on.
                        if let Some(old_pos) = keys.iter().position(|k| k == &key) {
                            keys.remove(old_pos);
                        }
                        let insert_pos = new_index.min(keys.len());

                        // Find insertion point
                        let prev_key = if insert_pos == 0 {
                            None
                        } else {
                            Some(keys[insert_pos - 1].clone())
                        };

                        match prev_key.and_then(|k| state.get(&k)) {
                            Some(prev_state) => prev_state.node.insert_after(&node),
                            None => marker_effect.insert_after(&node),
                        }

                        // Update keys order
                        keys.insert(insert_pos, key);
                    }
                }
            }
        }

        // Data comparison pass: re-render surviving items whose data changed.
        // This ensures that when a todo's `completed` field changes, the item
        // gets fresh closures with the new value.
        if let Some(ref eq_fn) = eq_fn_clone {
            for item in &new_items {
                // Skip freshly inserted items — they were just rendered
                if inserted_keys.contains(&item.key) {
                    continue;
                }
                if let Some(old_state) = state.get_mut(&item.key) {
                    // Compare old data vs new data
                    if !eq_fn(&old_state.item, item) {
                        // Data changed — re-render this item
                        if let Some(doc) = doc_weak_clone.upgrade() {
                            let previous_scope = old_state.scope.take();
                            let mut child_scope =
                                RenderScope::with_parent(doc, parent_id, Some(creator_scope_id));
                            // The re-rendered item owns its new resources
                            // (issue #141); the old scope was disposed above,
                            // under the reconcile effect's owner.
                            let new_node = {
                                let _owner = child_scope.push_owner();
                                crate::reactive::untracked(|| view_clone(item, &mut child_scope))
                            };
                            old_state.node.insert_after(&new_node);
                            // Ownership decides the verb (issue #719): the node
                            // being replaced is released only if the render that
                            // produced it built it. A memoising `view` that
                            // returns one of a small set of cached subtrees may
                            // hand this very node back later. Released after
                            // its old scope is disposed (issue #356).
                            doomed.push(ParkedRow::new(
                                std::mem::replace(&mut old_state.node, new_node),
                                previous_scope,
                            ));
                            old_state.item = item.clone();
                            old_state.scope = Some(child_scope);
                        }
                    }
                }
            }
        }

        // Update keys to match new order
        *keys = new_keys;

        // Borrows released before the parked rows are torn down.
        drop(state);
        drop(keys);
        release_parked(doomed, || shown_in(&items_state_clone));

        // The batch is dropped last, and untracked. Dropping a `ForItem` drops
        // the user's data, and a `Drop` impl that reads a signal would otherwise
        // subscribe this reconcile effect to it — an unrelated write would then
        // re-run the whole list diff. `prepare_keys` untracks its own rejected
        // items for the same reason; leaving this one tracked would defeat that,
        // since every item passes through here on every pass.
        drop(new_items_map);
        crate::reactive::untracked(move || drop(new_items));
    });

    // Attach effect to parent scope
    scope.create_effect_from(effect);

    marker
}

/// Typed list rendering that avoids ForItem boxing at the user level.
///
/// Wraps items into `ForItem` internally and delegates to `for_each_dom`.
/// The user provides a typed collection, key function, and view function
/// without ever seeing `ForItem` or `downcast_ref`.
///
/// Items with matching keys whose data has changed (via `PartialEq`) are
/// automatically re-rendered with fresh closures. Items whose data is
/// unchanged keep their existing DOM nodes and state.
///
/// The view function receives an **owned** `T`, so loop variables can be
/// captured directly in `move` closures without manual extraction.
///
/// # Arguments
///
/// * `scope` - The render scope for creating DOM nodes
/// * `parent` - The parent node to insert the marker and items into
/// * `collection` - A closure that returns the current list of items
/// * `key_fn` - A closure that extracts a unique string key from each item
/// * `view` - A closure that renders a single item to a NodeHandle
///
/// # Duplicate keys
///
/// `key_fn` is the caller's choice of key, so a repeat is treated as a user
/// error: [`KeySource::Explicit`], first occurrence wins (issue #185). The rsx
/// macro calls [`for_each_dom_typed_with_key_source`] instead, passing
/// [`KeySource::Fallback`] for a list with no `key:` prop.
///
/// # Returns
///
/// The comment marker NodeHandle. Already inserted into parent.
pub fn for_each_dom_typed<T, C, K, V>(
    scope: &mut RenderScope,
    parent: &NodeHandle,
    collection: C,
    key_fn: K,
    view: V,
) -> NodeHandle
where
    T: Clone + PartialEq + 'static,
    C: Fn() -> Vec<T> + 'static,
    K: Fn(&T) -> String + 'static,
    V: Fn(T, &mut RenderScope) -> NodeHandle + 'static,
{
    for_each_dom_typed_with_key_source(scope, parent, collection, key_fn, view, KeySource::Explicit)
}

/// [`for_each_dom_typed`] with the duplicate-key policy stated explicitly.
///
/// See [`KeySource`]. This is what the rsx `for` loop expands to: a list with a
/// `key:` prop passes [`KeySource::Explicit`], and a list without one passes
/// [`KeySource::Fallback`] so its fabricated `format!("{:?}", item)` key is
/// uniquified by occurrence ordinal instead of dropping the row.
pub fn for_each_dom_typed_with_key_source<T, C, K, V>(
    scope: &mut RenderScope,
    parent: &NodeHandle,
    collection: C,
    key_fn: K,
    view: V,
    key_source: KeySource,
) -> NodeHandle
where
    T: Clone + PartialEq + 'static,
    C: Fn() -> Vec<T> + 'static,
    K: Fn(&T) -> String + 'static,
    V: Fn(T, &mut RenderScope) -> NodeHandle + 'static,
{
    let key_fn = Rc::new(key_fn);
    let view = Rc::new(view);
    let kf = key_fn.clone();

    // Build PartialEq-based equality function for data comparison
    #[allow(clippy::type_complexity)]
    let eq_fn: Rc<dyn Fn(&ForItem, &ForItem) -> bool> =
        Rc::new(|a: &ForItem, b: &ForItem| {
            match (a.data.downcast_ref::<T>(), b.data.downcast_ref::<T>()) {
                (Some(a_data), Some(b_data)) => a_data == b_data,
                _ => false,
            }
        });

    for_each_dom_with_key_source(
        scope,
        parent,
        move || {
            collection()
                .into_iter()
                .map(|item| {
                    let key = kf(&item);
                    ForItem::new(key, item)
                })
                .collect()
        },
        move |item: &ForItem, scope: &mut RenderScope| {
            let data = item
                .data
                .downcast_ref::<T>()
                .expect("for_each_dom_typed: type mismatch in ForItem downcast");
            view(data.clone(), scope)
        },
        Some(eq_fn),
        key_source,
    )
}

/// Builder for fine-grained For loop rendering.
///
/// Provides a fluent API for building list rendering with RenderScope.
///
/// # Example
///
/// ```ignore
/// let items = Signal::new(vec![...]);
///
/// FineForBuilder::new(move || items.get())
///     .view(|item, scope| {
///         let data = item.downcast::<MyItem>().unwrap();
///         let div = scope.create_element("div");
///         div.set_text(&data.name);
///         div
///     })
///     .build(scope, &parent)
/// ```
pub struct FineForBuilder<E, V>
where
    E: Fn() -> Vec<ForItem> + Clone + 'static,
    V: Fn(&ForItem, &mut RenderScope) -> NodeHandle + 'static,
{
    each: E,
    view: Option<V>,
}

impl<E> FineForBuilder<E, fn(&ForItem, &mut RenderScope) -> NodeHandle>
where
    E: Fn() -> Vec<ForItem> + Clone + 'static,
{
    /// Create a new FineForBuilder with the given items closure.
    pub fn new(each: E) -> Self {
        FineForBuilder { each, view: None }
    }
}

impl<E, V> FineForBuilder<E, V>
where
    E: Fn() -> Vec<ForItem> + Clone + 'static,
    V: Fn(&ForItem, &mut RenderScope) -> NodeHandle + 'static,
{
    /// Set the view function for rendering items.
    pub fn view<V2>(self, view: V2) -> FineForBuilder<E, V2>
    where
        V2: Fn(&ForItem, &mut RenderScope) -> NodeHandle + 'static,
    {
        FineForBuilder {
            each: self.each,
            view: Some(view),
        }
    }

    /// Build the For loop and return the marker NodeHandle.
    ///
    /// The marker and items are inserted directly into `parent`.
    /// The returned handle should NOT be appended again.
    ///
    /// # Panics
    ///
    /// Panics if `view` was not called.
    pub fn build(self, scope: &mut RenderScope, parent: &NodeHandle) -> NodeHandle {
        let view = self.view.expect("FineForBuilder: view() must be called");
        for_each_dom(scope, parent, self.each, view, None)
    }
}

#[cfg(test)]
mod tests;
