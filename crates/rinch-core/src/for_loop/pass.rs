//! One reconcile pass of a keyed `for`: from the rows it shows to the new list.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};

use super::rows::{ItemState, ParkedRow, reclaim_displaced, release_parked, shown_in};
use crate::dom::{DomDocument, NodeHandle, NodeId, RenderScope, ScopeId};
use crate::element::ForItem;
use crate::reconcile::{ListOp, diff_keyed};

/// Compares a surviving row's old item with its new one.
pub(super) type EqFn = Rc<dyn Fn(&ForItem, &ForItem) -> bool>;

/// What a keyed `for` keeps between passes.
pub(super) struct List<V> {
    /// Each shown row, by key.
    pub(super) items_state: Rc<RefCell<HashMap<String, ItemState>>>,
    /// The keys of the shown rows, in the order the DOM shows them.
    pub(super) keys_order: Rc<RefCell<Vec<String>>>,
    pub(super) doc_weak: Weak<RefCell<dyn DomDocument>>,
    pub(super) view: Rc<V>,
    /// `None`: a surviving row is never rendered again.
    pub(super) eq_fn: Option<EqFn>,
    /// The comment node the rows follow.
    pub(super) marker: NodeHandle,
    pub(super) parent_id: NodeId,
    /// The scope every row scope names as its parent (issue #732).
    pub(super) creator_scope_id: ScopeId,
}

impl<V> List<V>
where
    V: Fn(&ForItem, &mut RenderScope) -> NodeHandle + 'static,
{
    /// Render `item` in a fresh row scope, untracked and owned by that scope.
    fn render(&self, item: &ForItem) -> Option<(NodeHandle, RenderScope)> {
        let doc = self.doc_weak.upgrade()?;
        let mut child_scope =
            RenderScope::with_parent(doc, self.parent_id, Some(self.creator_scope_id));
        // Untracked, so signal reads during the view don't subscribe the
        // reconcile effect: rows make their own effects through `{|| expr}`.
        //
        // The owner guard is independent of the observer `untracked` hides
        // (issue #141). It must end before the caller touches `state`: the
        // `Remove` arm disposes scopes, and that must run under the reconcile
        // effect's owner.
        let node = {
            let _owner = child_scope.push_owner();
            crate::reactive::untracked(|| (self.view)(item, &mut child_scope))
        };
        Some((node, child_scope))
    }

    /// Bring the shown rows in line with `new_items`.
    ///
    /// **Order** (issue #2129): after the removes, every move and insert
    /// places its row directly after the row *the new list* puts before it
    /// (the marker for the first), in ascending new index, as `diff_keyed`
    /// orders them. Going left to right, that row is always in its final place
    /// already: it is in the stable subsequence (never moved), or it was placed
    /// earlier in this pass. So once every row is placed the DOM shows the new
    /// order, whatever mix of moves and inserts the update made. The pass used
    /// to anchor on the slot before the target in its half-updated key list
    /// instead, which while earlier moves or any inserts were still to come is
    /// some other row; `keys_order` then recorded the new order over a DOM that
    /// did not show it, and nothing later repaired it.
    pub(super) fn reconcile(&self, new_items: Vec<ForItem>) {
        let old_keys: Vec<String> = self.keys_order.borrow().clone();
        let new_keys: Vec<String> = new_items.iter().map(|i| i.key.clone()).collect();
        let new_items_map: HashMap<&str, &ForItem> =
            new_items.iter().map(|i| (i.key.as_str(), i)).collect();
        let ops = diff_keyed(&old_keys, &new_keys);

        // Rows displaced by this reconcile — node and scope together — torn
        // down at the very end of the pass once `state` and `keys` are no
        // longer borrowed: each scope disposed, *then* its node released, so a
        // row's cleanups still see a live row (issue #356).
        //
        // Disposal runs user code — cleanups, handler-closure drops, signal
        // value drops (issue #141) — and any of it that writes a signal flushes
        // effects synchronously, re-entering this very pass. Disposing under
        // the `RefMut`s below would make that a `BorrowMutError` rather than a
        // reconcile. The cost is that a removed item's effects stay live for the
        // remainder of this pass; they have no signal to wake them in that
        // window, since nothing re-enters the flush before the drop. The other
        // cost is that a removed row's node stays in the DOM for the rest of
        // the pass. Nothing here reads DOM order: every insert and move is
        // anchored on a live row's node or the marker, so a parked node between
        // two of them changes none of their placements.
        let mut doomed: Vec<ParkedRow> = Vec::new();

        let mut state = self.items_state.borrow_mut();
        let mut keys = self.keys_order.borrow_mut();

        // Freshly inserted keys, skipped by the data comparison below.
        let mut inserted_keys: HashSet<String> = HashSet::new();

        // Place `node` directly after the row the new list puts before
        // `new_index`, or after the marker at index 0. That row is placed
        // already (see the method's doc), so it is in `state`; a row missing
        // from it can only be one whose render was skipped because the document
        // is gone, and then nothing is shown anyway.
        let place = |state: &HashMap<String, ItemState>, node: &NodeHandle, new_index: usize| {
            let before = new_index
                .checked_sub(1)
                .and_then(|i| state.get(&new_keys[i]));
            match before {
                Some(before) => before.node.insert_after(node),
                None => self.marker.insert_after(node),
            }
        };

        for op in ops {
            match op {
                ListOp::Remove { key, .. } => {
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
                }
                ListOp::Insert { key, new_index } => {
                    inserted_keys.insert(key.clone());
                    let Some(&item) = new_items_map.get(key.as_str()) else {
                        continue;
                    };
                    let Some((node, child_scope)) = self.render(item) else {
                        continue;
                    };
                    place(&state, &node, new_index);
                    // `each` yields unique keys (issue #185), so nothing can be
                    // displaced here; the release path still unmounts and
                    // disposes anything that is, rather than leaving the #185
                    // half-torn-down row behind. The scope is parked, not
                    // disposed inline: disposal runs user code under the
                    // `state` borrow (#141).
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
                ListOp::Move { key, new_index, .. } => {
                    if let Some(item_state) = state.get(&key) {
                        let node = item_state.node.clone();
                        place(&state, &node, new_index);
                    }
                }
            }
        }

        // Data comparison pass: re-render surviving items whose data changed,
        // so that when a todo's `completed` field changes the item gets fresh
        // closures with the new value. The new row takes the old one's place.
        if let Some(eq_fn) = &self.eq_fn {
            for item in &new_items {
                if inserted_keys.contains(&item.key) {
                    continue;
                }
                let Some(old_state) = state.get_mut(&item.key) else {
                    continue;
                };
                if eq_fn(&old_state.item, item) {
                    continue;
                }
                let previous_scope = old_state.scope.take();
                // The re-rendered item owns its new resources (issue #141).
                let Some((new_node, child_scope)) = self.render(item) else {
                    old_state.scope = previous_scope;
                    continue;
                };
                old_state.node.insert_after(&new_node);
                // Ownership decides the verb (issue #719): the node being
                // replaced is released only if the render that produced it
                // built it. A memoising `view` that returns one of a small set
                // of cached subtrees may hand this very node back later.
                // Released after its old scope is disposed (issue #356).
                doomed.push(ParkedRow::new(
                    std::mem::replace(&mut old_state.node, new_node),
                    previous_scope,
                ));
                old_state.item = item.clone();
                old_state.scope = Some(child_scope);
            }
        }

        // The DOM now shows the new order, so this is what it records.
        *keys = new_keys;

        // Borrows released before the parked rows are torn down.
        drop(state);
        drop(keys);
        release_parked(doomed, || shown_in(&self.items_state));

        // The batch is dropped last, and untracked. Dropping a `ForItem` drops
        // the user's data, and a `Drop` impl that reads a signal would otherwise
        // subscribe this reconcile effect to it — an unrelated write would then
        // re-run the whole list diff. `prepare_keys` untracks its own rejected
        // items for the same reason; leaving this one tracked would defeat that,
        // since every item passes through here on every pass.
        drop(new_items_map);
        crate::reactive::untracked(move || drop(new_items));
    }
}
