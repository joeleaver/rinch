//! An editor cut by a panic on the web (`rinch_core::leftovers`): when its borrow
//! may end, and when it must not.

use super::*;

thread_local! {
    /// Every editor of this thread, mounted or not. Kept on the web only.
    static LIVE: RefCell<Vec<Weak<RefCell<EditorCore>>>> = const { RefCell::new(Vec::new()) };
}

impl EditorHandle {
    /// The handle of a new editor.
    pub(super) fn over(core: EditorCore) -> EditorHandle {
        let inner = Rc::new(RefCell::new(core));
        if cfg!(target_arch = "wasm32") {
            LIVE.with(|live| {
                let mut live = live.borrow_mut();
                live.retain(|editor| editor.strong_count() > 0);
                live.push(Rc::downgrade(&inner));
            });
            rinch_core::leftovers::on_reset(reset);
        }
        EditorHandle { inner }
    }
}

impl EditorCore {
    /// Run code of the app's or of a plugin's that works out what to do next from the
    /// state: `update`'s closure, a transaction's `apply`, a command. The core is not
    /// changed meanwhile (`&self`, and a state is never changed in place), so an
    /// editor cut in here is as it was before the edit, and can be used again.
    ///
    /// A cut anywhere else under the mutable borrow, [`Self::commit`] above all, may
    /// have stored the edit and shown a part of it, with nothing recorded for the
    /// peers. Such an editor stays borrowed: its calls panic rather than show, save or
    /// send a document that is neither the old one nor the new.
    pub(super) fn plan<R>(&self, f: impl FnOnce(&EditorState) -> R) -> R {
        self.planning.set(true);
        let planned = f(&self.state);
        self.planning.set(false);
        planned
    }
}

/// End the borrow of every editor cut while it was read, or in [`EditorCore::plan`].
fn reset(empty: &rinch_core::leftovers::StackEmpty) {
    LIVE.with(|live| {
        let Ok(live) = live.try_borrow() else { return };
        for editor in live.iter().filter_map(Weak::upgrade) {
            if !empty.release_shared(&editor) {
                empty.release_if(&editor, |core| core.planning.get());
            }
            if let Ok(core) = editor.try_borrow() {
                core.planning.set(false);
            }
        }
    });
}
