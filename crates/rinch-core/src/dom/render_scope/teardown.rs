//! Disposing of a scope, by hand or on drop.

use super::ownership::discard_filed_orphans;
use super::*;

impl RenderScope {
    /// Dispose of this scope and all child scopes.
    ///
    /// Equivalent to dropping it: cleanups and effects both live on
    /// `reactive_scope`, whose own `Drop` disposes it. This exists for callers
    /// that want teardown to happen at a definite point — which matters more
    /// than it looks, because disposal now *frees* the scope's signals, memos
    /// and event handlers rather than merely stopping its effects (issue #141),
    /// so doing it before the surrounding DOM is torn down rather than after is
    /// the difference between cleanups patching live nodes and patching a
    /// corpse.
    pub fn dispose(mut self) {
        self.dispose_in_place();
    }

    /// [`dispose`](RenderScope::dispose) for callers that hold only `&mut` —
    /// notably a `RenderScope` living inside a shared `Rc<RefCell<_>>`, where the
    /// by-value form is unreachable.
    ///
    /// Prefer the by-value form: it proves at the type level that nothing else
    /// can observe the scope while its cleanups run.
    pub fn dispose_in_place(&mut self) {
        // Emptied before any child is disposed, so a child's teardown cannot
        // observe (or re-enter) a half-drained list.
        for child in std::mem::take(&mut self.children) {
            child.dispose();
        }

        // Disposes effects and runs cleanups (see `on_cleanup`).
        self.reactive_scope.dispose();
    }
}

impl Drop for RenderScope {
    fn drop(&mut self) {
        // `children` are `RenderScope`s that drop recursively, and effects +
        // cleanups belong to `reactive_scope`, whose `Drop` calls its own
        // iterative `dispose()`. This is what makes `on_cleanup` fire on
        // drop-only teardown paths (issue #141).
        //
        // The scope's ancestry entry outlives it while its nodes are still
        // recorded or a child entry names it (issue #732): settle its mints
        // onto the entry and let the count decide.
        //
        // First, the nodes filed under this scope — children a text write
        // detached (issue #1487) and nodes `remove()` detached (issue #1508):
        // once it is gone nothing collects them. Its cleanups run before they
        // go, as a branch's run before its content is discarded, so a cleanup
        // still sees its own node — and a node a cleanup removes is filed
        // here too, while the scope still counts as alive. Discarding one can
        // detach a captured node whose nearest live scope is this one, which
        // files it here again, hence the loop (bounded: each pass retires
        // what it takes).
        // A scope held in a `thread_local!` drops at thread exit, possibly
        // after the locals disposal reads: the thread is ending, so there is
        // nothing to release (as `ScopeInner`'s own `Drop` decides).
        if !crate::reactive::disposal_available() {
            return;
        }
        self.dispose_in_place();
        for _ in 0..64 {
            let filed = self
                .ancestry
                .try_borrow_mut()
                .ok()
                .and_then(|mut t| t.orphans.remove(&self.id));
            let Some(filed) = filed else {
                break;
            };
            discard_filed_orphans(&self.doc, &self.ancestry, filed);
        }
        let Ok(mut table) = self.ancestry.try_borrow_mut() else {
            debug_assert!(
                false,
                "a RenderScope dropped while its ancestry table was borrowed"
            );
            return;
        };
        let Some(entry) = table.scopes.get_mut(&self.id) else {
            return;
        };
        entry.alive = false;
        entry.refs += self.minted;
        if entry.refs <= 0 {
            let parent = entry.parent;
            table.scopes.remove(&self.id);
            if let Some(parent) = parent {
                table.release(parent, 1);
            }
        }
    }
}
