//! A rendered row's state, and parking departing rows until the pass's
//! borrows are released (issues #141, #356).

use std::cell::RefCell;
use std::collections::HashMap;

use crate::dom::{NodeHandle, NodeId, RenderScope, ScopeId};
use crate::element::ForItem;

/// State for a rendered item in the fine-grained For loop.
pub(super) struct ItemState {
    /// The root node handle for this item.
    pub(super) node: NodeHandle,
    /// The ForItem data (stored for re-rendering if needed).
    pub(super) item: ForItem,
    /// The render scope for this item (cleaned up on removal).
    pub(super) scope: Option<RenderScope>,
}

/// A row taken out of a list during a pass, parked until the pass's borrows
/// are released and its scope has been disposed (issue #356).
///
/// **Dispose first, then release** — the order `show_dom`, `match_dom` and the
/// component re-render already use, and `RootHandle::unmount` before them: a
/// row's cleanups legitimately touch their own node, and a node that is already
/// `discard`ed is retired on `rinch-web` (every read answers `None`, every
/// write is a silent no-op) while it is still live on desktop. The scope cannot
/// be disposed where the row is taken out, because disposal runs user code
/// under the list's `RefMut`s (#141), so the *node* is parked with it.
///
/// `owned` is the verb (issue #719), decided **when the row is parked** —
/// before its scope is disposed, as every other helper decides it: a row the
/// `view` closure built through this scope is `discard`ed, one it was handed is
/// only detached. `None` for the scope (a row whose scope was already parked)
/// reads as "not ours", the safe direction: a missed `discard` costs memory on
/// `rinch-web`, a wrong one costs a subtree someone can still show.
pub(crate) struct ParkedRow {
    node: NodeHandle,
    /// The row's scope id when the row's scope built `node`, decided now —
    /// the row is then `discard`ed, except for anything under it the row's
    /// render did not build (issue #732), which is only detached.
    owner: Option<ScopeId>,
    scope: Option<RenderScope>,
}

impl ParkedRow {
    pub(crate) fn new(node: NodeHandle, scope: Option<RenderScope>) -> Self {
        let owner = scope
            .as_ref()
            .filter(|s| s.created(node.node_id()))
            .map(RenderScope::id);
        Self { node, owner, scope }
    }
}

/// Tear parked rows down: every scope disposed, *then* every node released.
///
/// Call with no borrow of the list's own state held — disposal runs user code
/// that may re-enter the list (#141). `shown` is asked once, after disposal,
/// for the nodes the list's live rows hold: a memoising `view` can hand the very
/// node a departing key showed to a key that arrived in the same pass, and the
/// insert has already put it in place by the time the parked release runs.
/// Releasing it anyway would take out the row the list is now showing; the
/// inline release this replaced ran *before* that insert and so never met it.
/// Asked once rather than per row, so tearing down `m` rows of an `n`-row list
/// costs `O(n + m)`, not `O(n * m)`.
///
/// **A panicking cleanup still releases every node.** The release is done by a
/// drop guard, so it runs on unwind too. Unwinding drops the rows the loop had
/// not reached yet first, and a `RenderScope` disposes itself on drop, so every
/// other row's cleanups still run before any node goes — the same order as the
/// normal path. Without the guard a panic caught above the reconcile left every
/// departing row mounted and in no list's bookkeeping, where the inline release
/// this replaced had already taken them out.
pub(crate) fn release_parked(
    parked: Vec<ParkedRow>,
    shown: impl FnOnce() -> std::collections::HashSet<NodeId>,
) {
    if parked.is_empty() {
        return;
    }
    let _release = ReleaseNodes {
        nodes: parked
            .iter()
            .map(|row| (row.node.clone(), row.owner))
            .collect(),
        shown: Some(shown),
    };
    for row in parked {
        if let Some(scope) = row.scope {
            scope.dispose();
        }
    }
}

/// The node half of [`release_parked`], run when it is dropped — at the end of
/// the call, or on unwind out of a row's cleanup.
struct ReleaseNodes<F: FnOnce() -> std::collections::HashSet<NodeId>> {
    nodes: Vec<(NodeHandle, Option<ScopeId>)>,
    shown: Option<F>,
}

impl<F: FnOnce() -> std::collections::HashSet<NodeId>> Drop for ReleaseNodes<F> {
    fn drop(&mut self) {
        // On unwind, run no queued effect from inside the node verbs: a second
        // panic there would abort the process.
        let _quiet = std::thread::panicking().then(crate::reactive::suppress_effect_flush);
        let shown = self.shown.take().map(|f| f()).unwrap_or_default();
        // Either verb cancels the subtree's transitions and animations in the
        // document implementation (#699); stamping inline `transition: none`
        // here disarmed that permanently (#704).
        for (node, owner) in self.nodes.drain(..) {
            if shown.contains(&node.node_id()) {
                continue;
            }
            match owner {
                Some(owner) => {
                    // Anything under the row its render did not build is
                    // detached first (issue #732): the discard is recursive.
                    // The row's scope is gone, but its ancestry entry is kept
                    // while the row's nodes are recorded.
                    let mut captured = Vec::new();
                    crate::dom::sweep_for_discard(&node, Some(owner), &mut captured);
                    for captured_node in captured {
                        captured_node.remove();
                    }
                    node.discard_swept();
                }
                None => node.remove(),
            }
        }
    }
}

/// The nodes of the rows `state` still holds.
pub(super) fn shown_in(
    state: &RefCell<HashMap<String, ItemState>>,
) -> std::collections::HashSet<NodeId> {
    state
        .borrow()
        .values()
        .map(|row| row.node.node_id())
        .collect()
}

/// Tear down an [`ItemState`] that a duplicate key displaced out of `items_state`.
///
/// Unreachable in practice — [`prepare_keys`](super::keys::prepare_keys) guarantees one `ItemState` per key,
/// and both call sites `debug_assert!` it — but a `debug_assert!` is a hard panic
/// in dev and *nothing at all* in release, so the release path must still leave
/// the DOM in a state someone can reason about.
///
/// Issue #185 was exactly this situation handled badly: the displaced state was
/// dropped inline, which disposed its [`RenderScope`] while its node stayed
/// mounted — a row that renders, swallows clicks and never updates again,
/// unreachable from every data structure. So park the row — node and scope —
/// for the caller to tear down once its `RefMut`s are released (disposal runs
/// user code, issue #141; the node goes after the scope, issue #356), and say
/// so out loud: reaching this is a rinch bug, not an app bug, and the `warn!` is
/// the only trace of it a release build will ever produce.
pub(super) fn reclaim_displaced(displaced: ItemState) -> ParkedRow {
    tracing::warn!(
        "for_each_dom: duplicate key {:?} reached the render path — unmounting \
         and disposing the row it displaced. This is a rinch bug (issue #185); \
         please report it.",
        displaced.item.key
    );
    // Ownership decides the verb (issue #719): a row the `view` closure built
    // through this scope can never be shown again, so the backend lets go of
    // it; a row a *memoising* `view` handed back is only detached, so the same
    // key rendering again puts it back.
    ParkedRow::new(displaced.node, displaced.scope)
}
