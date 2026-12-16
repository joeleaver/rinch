//! Node ownership across scopes (issue #732): the sweep before a discard,
//! the orphans a text write files with their keeper, and insertions under
//! retired nodes.

use super::*;

/// than built — is pushed to `captured` instead (a descendant with no record
/// at all, minted by raw backend access, goes with the owned node above it): its
/// record is kept and its subtree not entered, and the caller detaches it
/// before discarding `root`, so it can be shown again. With `None`, everything
/// under `root` is purged and nothing is captured.
///
/// Bounded by the subtree being discarded, minus what is captured.
pub(crate) fn sweep_for_discard(
    root: &NodeHandle,
    owner: Option<ScopeId>,
    captured: &mut Vec<NodeHandle>,
) {
    let Some(table) = ancestry_for(root.doc_key()) else {
        return;
    };
    let Some(doc) = root.accessed_doc() else {
        return;
    };
    let doc = doc.borrow();
    let mut table = table.borrow_mut();
    // Siblings are mostly minted by one scope (a row and its text), so the
    // last answer and the references owed to the last scope are kept.
    let mut last_answer: Option<(ScopeId, bool)> = None;
    let mut owed: Option<(ScopeId, i64)> = None;
    let mut stack = vec![root.node_id()];
    let mut is_root = true;
    while let Some(id) = stack.pop() {
        let minted = table.minted_by.remove(&id);
        let record = minted.map(Minted::scope);
        if !is_root && let Some(owner) = owner {
            let owned = match (record, last_answer) {
                // No record: raw backend access (the editor view,
                // `parse_html`). It belongs to the owned node above it, as
                // every nested node did before #732.
                (None, _) => true,
                (Some(scope), Some((last, answer))) if last == scope => answer,
                (Some(scope), _) => {
                    let answer = table.descends_from(scope, owner);
                    last_answer = Some((scope, answer));
                    answer
                }
            };
            if !owned {
                if let Some(minted) = minted {
                    table.minted_by.insert(id, minted);
                    // The caller detaches it next, possibly after disposing
                    // the scope that built it: file it now (issue #1508).
                    if let Some(keeper) = table.live_keeper(minted.scope()) {
                        let orphan = Orphan {
                            node: id,
                            minted,
                            owner: minted.scope(),
                            doomed: true,
                        };
                        table.file(keeper, orphan);
                    }
                }
                captured.push(NodeHandle::new(id, root.doc.clone()));
                continue;
            }
        }
        is_root = false;
        if let Some(scope) = record {
            match &mut owed {
                Some((last, n)) if *last == scope => *n += 1,
                _ => {
                    if let Some((last, n)) = owed.replace((scope, 1)) {
                        table.release(last, n);
                    }
                }
            }
        }
        stack.extend(doc.get_children(id));
    }
    if let Some((last, n)) = owed {
        table.release(last, n);
    }
}

/// Forget the minting records of everything under `root`, not `root` itself —
/// what `set_inner_html` replaces.
pub(crate) fn purge_descendants(root: &NodeHandle) {
    let Some(table) = ancestry_for(root.doc_key()) else {
        return;
    };
    let Some(doc) = root.accessed_doc() else {
        return;
    };
    let doc = doc.borrow();
    let mut table = table.borrow_mut();
    let mut stack = doc.get_children(root.node_id());
    while let Some(id) = stack.pop() {
        table.purge(id);
        stack.extend(doc.get_children(id));
    }
}

/// The children a text write over `node` is about to detach that `node`'s own
/// render built, with the scope they will be filed under (issue #1487).
///
/// A child counts when its minting scope is the scope that minted `node`, or
/// descends from it — the question a hide asks of a branch's content
/// ([`sweep_for_discard`]). Any other child was handed to that render (a
/// captured handle, a cache scope's node) or minted by raw backend access, and
/// is only detached, as every child is.
///
/// `None`, asking the backend nothing, when `node` has no minting record or is
/// a text node (every reactive `{|| text}`), and when neither its minting
/// scope nor any ancestor of it is still alive: nothing would ever collect
/// what was filed.
pub(crate) fn orphans_at_stake(
    node: &NodeHandle,
    doc: &Rc<RefCell<dyn DomDocument>>,
) -> Option<(ScopeId, Vec<Orphan>)> {
    let table = ancestry_for(doc.borrow().doc_key())?;
    let table = table.borrow();
    let minted = *table.minted_by.get(&node.node_id())?;
    if minted.is_text() {
        return None;
    }
    let owner = minted.scope();
    let keeper = table.live_keeper(owner)?;
    let children = doc.borrow().get_children(node.node_id());
    let built: Vec<Orphan> = children
        .into_iter()
        .filter_map(|child| {
            let minted = *table.minted_by.get(&child)?;
            table
                .descends_from(minted.scope(), owner)
                .then_some(Orphan {
                    node: child,
                    minted,
                    owner,
                    doomed: false,
                })
        })
        .collect();
    (!built.is_empty()).then_some((keeper, built))
}

/// File what [`orphans_at_stake`] found under its scope, after the text write
/// (issue #1487). Only the ones the write actually took out: `rinch-dom`
/// writes an element's lone text child in place.
///
/// Nothing is discarded here. Each orphan stays a node, re-insertable through
/// any handle to it, until the scope it is filed under goes
/// ([`discard_filed_orphans`]).
pub(crate) fn file_orphans(node: &NodeHandle, at_stake: Option<(ScopeId, Vec<Orphan>)>) {
    let Some((keeper, mut built)) = at_stake else {
        return;
    };
    let Some(doc) = node.doc.upgrade() else {
        return;
    };
    {
        let doc = doc.borrow();
        built.retain(|o| doc.parent_node(o.node).is_none());
    }
    if built.is_empty() {
        return;
    }
    let Some(table) = ancestry_for(doc.borrow().doc_key()) else {
        return;
    };
    let mut table = table.borrow_mut();
    for orphan in built {
        table.file(keeper, orphan);
    }
}

/// File a node [`NodeHandle::remove`] just detached under the scope that
/// minted it — or, if that scope is gone, its nearest live ancestor — to be
/// discarded when that scope goes if nothing has put it back by then (issue
/// #1508).
///
/// `remove()` promises a re-insertable node (#719), and it still is one for
/// as long as the scope that built it lives: any insertion verb unfiles it
/// ([`unfile`]). What changes is the end: a node its minting scope built and
/// nobody put back is in no subtree, so no hide could ever walk to it, and it
/// stayed in the backend's node table and the minting table for the life of
/// the document. A node with no minting record (raw backend access) or
/// whose scope chain has no live scope left is not filed.
pub(crate) fn file_removed(node: &NodeHandle, doc_key: u64) {
    let Some(table) = ancestry_for(doc_key) else {
        return;
    };
    let mut table = table.borrow_mut();
    let Some(&minted) = table.minted_by.get(&node.node_id()) else {
        return;
    };
    let owner = minted.scope();
    let Some(keeper) = table.live_keeper(owner) else {
        return;
    };
    table.file(
        keeper,
        Orphan {
            node: node.node_id(),
            minted,
            owner,
            doomed: false,
        },
    );
}

/// Count, and once per node per document emit a `tracing` warning for, an
/// insertion verb handed a node the backend has retired (issues #733, #1456).
///
/// The backend drops such an insertion, so whatever the node was is not shown.
/// The usual way to get here is a cache handing back a subtree that was
/// discarded under it — built through a row's or branch's own scope, so the
/// helper released it the first time the row left — whether the closure
/// returns it or nests it in markup it builds fresh. Asked at every
/// `NodeHandle` insertion verb (`append_child`, `insert_before`,
/// `insert_after`, `replace_with`), so the nested shape is seen too.
///
/// Every such insertion is counted ([`__retired_insertions`](crate::dom::__retired_insertions)).
/// The warning is emitted once per `(document, node)`, for the first
/// [`RETIRED_WARNINGS`] nodes of each document; a document with no
/// `RenderScope` (raw backend use) is counted and not logged.
///
/// It is a `tracing::warn!`, seen only where a subscriber is installed: the
/// desktop shell installs one (and since issue #723 `rinch-dom` retires what it
/// discards, so the warning fires there); `rinch-web` installs none (issue
/// #1455) and neither does a `cargo test` run.
pub(crate) fn note_retired_insertion(doc: &dyn DomDocument, node: NodeId) {
    if !doc.is_retired(node) {
        return;
    }
    let _ = RETIRED_INSERTS.try_with(|c| c.set(c.get() + 1));
    let Some(table) = ancestry_for(doc.doc_key()) else {
        return;
    };
    let first = {
        let Ok(mut table) = table.try_borrow_mut() else {
            return;
        };
        table.warned.len() < RETIRED_WARNINGS && table.warned.insert(node, ()).is_none()
    };
    if first {
        let _ = RETIRED_WARNED.try_with(|c| c.set(c.get() + 1));
        tracing::warn!(
            "rinch: node {node:?} was inserted after it had been discarded, so nothing is \
             shown for it. A subtree that is built once and handed back from a cache must \
             not be built through the scope a `for` / `if` / `match` / component closure is \
             given: that scope owns it, and it was released when the row or branch last \
             went away. Build it with `scope.build_cached(..)` and keep the `Cached` it \
             returns, or build it outside the closure (issues #733, #1454)."
        );
    }
}

/// Take `node` off the orphans a text write filed, because an insertion verb
/// is putting it into a tree (issue #1487): from then on it is wherever it was
/// put, like any node, and the scope's end does not reach for it. One `Cell`
/// read while nothing is filed on the thread.
pub(crate) fn unfile(node: &NodeHandle) {
    if FILED.try_with(Cell::get).unwrap_or(0) == 0 {
        return;
    }
    let Some(table) = ancestry_for(node.doc_key()) else {
        return;
    };
    let mut table = table.borrow_mut();
    if let Some((keeper, _)) = table.filed.remove(&node.node_id()) {
        let _ = FILED.try_with(|c| c.set(c.get().saturating_sub(1)));
        if let Some(set) = table.orphans.get_mut(&keeper) {
            set.remove(&node.node_id());
        }
    }
}

/// Discard the text-write orphans filed under `scope` that are still what
/// they were: detached, not retired, and with the minting record they had
/// (issue #1487). One put back through a `NodeHandle` insertion verb was
/// unfiled then ([`unfile`]); the checks here catch what bypassed those
/// verbs — a raw backend insertion, after which the node may have been
/// discarded, freed, or had its id re-issued.
///
/// Nothing can show the rest again: they are under no root, so no hide walks
/// to them. A captured handle nested inside one is detached first and kept,
/// as on a hide, with no child observer told: everything such an observer
/// could patch is being retired.
pub(super) fn discard_filed_orphans(
    doc: &Weak<RefCell<dyn DomDocument>>,
    ancestry: &AncestryRef,
    nodes: IdMap<NodeId, ()>,
) {
    let orphans: Vec<Orphan> = {
        let mut table = ancestry.borrow_mut();
        nodes
            .into_keys()
            .filter_map(|n| table.filed.remove(&n).map(|(_, o)| o))
            .collect()
    };
    let _ = FILED.try_with(|c| c.set(c.get().saturating_sub(orphans.len())));
    let Some(live) = doc.upgrade() else {
        return;
    };
    // A scope dropped while its document is borrowed (from inside a backend
    // call) cannot discard through it; what it filed is left in the document,
    // as everything was before #1487.
    if live.try_borrow_mut().is_err() {
        return;
    }
    for orphan in orphans {
        let current = ancestry.borrow().minted_by.get(&orphan.node).copied();
        let still = current == Some(orphan.minted) && {
            let d = live.borrow();
            (orphan.doomed || d.parent_node(orphan.node).is_none()) && !d.is_retired(orphan.node)
        };
        if !still {
            continue;
        }
        let handle = NodeHandle::new(orphan.node, doc.clone());
        let mut captured = Vec::new();
        sweep_for_discard(&handle, Some(orphan.owner), &mut captured);
        crate::dom::late_child::without_notifications(|| {
            for kept in captured {
                kept.remove();
            }
        });
        handle.discard_swept();
    }
}

/// **Test-only.** How many nodes the ancestry tables of every document with a
/// live `RenderScope` on this thread currently record a minting scope for.
#[doc(hidden)]
pub fn __minted_by_len() -> usize {
    DOC_ANCESTRY.with(|slots| {
        slots
            .borrow()
            .values()
            .filter_map(Weak::upgrade)
            .map(|t| t.borrow().minted_by.len())
            .sum()
    })
}

/// `(retired insertions, warnings logged)` on this thread (issue #1456).
pub(crate) fn __retired_insertion_counts() -> (u64, usize) {
    (
        RETIRED_INSERTS.with(Cell::get),
        RETIRED_WARNED.with(Cell::get),
    )
}

/// **Test-only.** How many text-write orphans (issue #1487) are filed on this
/// thread, waiting for their scopes to go.
#[doc(hidden)]
pub fn __filed_orphans() -> usize {
    FILED.with(Cell::get)
}

/// **Test-only.** How many scope entries those tables hold — live scopes, and
/// dropped ones something still refers to.
#[doc(hidden)]
pub fn __scope_parents_len() -> usize {
    DOC_ANCESTRY.with(|slots| {
        slots
            .borrow()
            .values()
            .filter_map(Weak::upgrade)
            .map(|t| t.borrow().scopes.len())
            .sum()
    })
}

/// **Test-only.** How many per-document slots the ancestry tables hold, live or
/// dead (issue #732): a dropped document must leave none behind.
#[doc(hidden)]
pub fn __doc_table_slots() -> usize {
    DOC_ANCESTRY.with(|slots| slots.borrow().len())
}
