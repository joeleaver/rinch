//! [`Cached`]: a cached subtree and the scope that owns it.

use super::*;

/// A cached subtree and the scope that owns everything built with it — one
/// value, made by [`RenderScope::build_cached`] (issue #1454).
///
/// The node and the scope cannot be separated, so they cannot be released out
/// of step: **dropping a `Cached` evicts it**. The drop disposes the scope —
/// its effects stop, its signals, memos and handlers are freed, its cleanups
/// run while the node is still live — and then discards the node, detaching it
/// if it is shown. Treat every handle to the node as dead afterwards.
///
/// Dropped while its document is borrowed (from inside a backend call), the
/// scope is still disposed, and the node is left in the document.
pub struct Cached {
    pub(super) node: NodeHandle,
    pub(super) scope: RenderScope,
}

impl Cached {
    /// The cached subtree's root: what a `for` view or branch closure hands
    /// back on every hit. A clone of the handle; the `Cached` keeps owning it.
    pub fn node(&self) -> NodeHandle {
        self.node.clone()
    }

    /// The scope that owns the subtree, to build more into it later — an
    /// effect, a cleanup, a child — so that it lives and dies with the entry.
    pub fn scope(&mut self) -> &mut RenderScope {
        &mut self.scope
    }
}

impl std::fmt::Debug for Cached {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cached")
            .field("node", &self.node.node_id())
            .field("scope", &self.scope.id())
            .finish()
    }
}

impl Drop for Cached {
    fn drop(&mut self) {
        // Held in a `thread_local!` and dropped at thread exit: nothing to
        // release (see `RenderScope`'s `Drop`).
        if !crate::reactive::disposal_available() {
            return;
        }
        self.scope.dispose_in_place();
        let free = self
            .node
            .doc
            .upgrade()
            .is_some_and(|doc| doc.try_borrow_mut().is_ok());
        if free {
            self.node.discard();
        }
    }
}
