//! An editor cut by a panic on the web (`rinch_core::leftovers`): when its borrow
//! may end, and when it must not.

use rinch_core::leftovers::{PANIC_IS_TRAP, Scar};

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

/// End the borrow of every editor cut while it was read, or in [`EditorCore::plan`];
/// give up the others.
///
/// Rule 2 of `rinch_core::leftovers`: `release` leaks the editor, and with it what the
/// cut code was lent. The state and the plugins can be replaced later, so they are
/// leaked by themselves: a plugin's own cell may have been cut half changed. (A node
/// of the document is lent by `&` too, but it and the state are immutable data.)
fn reset(empty: &rinch_core::leftovers::StackEmpty) {
    use rinch_core::leftovers::Found;

    LIVE.with(|live| {
        let Ok(live) = live.try_borrow() else { return };
        for editor in live.iter().filter_map(Weak::upgrade) {
            let mut found = empty.release_shared(&editor, |editor| editor);
            if found == Found::Shut {
                found = empty.release(&editor, |editor| editor, |core| core.planning.get());
            }
            match found {
                Found::Free => {}
                Found::Released => {
                    if let Ok(core) = editor.try_borrow() {
                        core.planning.set(false);
                        std::mem::forget((core.state.clone(), core.plugins.clone()));
                    }
                }
                Found::Shut => give_up(&editor),
            }
        }
    });
}

thread_local! {
    /// The editors that cannot be used again, by address: each was leaked, so no other
    /// takes its place. Empty but after a panic on the web.
    static GIVEN_UP: RefCell<Vec<(*const RefCell<EditorCore>, Scar)>> =
        const { RefCell::new(Vec::new()) };
}

fn give_up(editor: &Rc<RefCell<EditorCore>>) {
    GIVEN_UP.with(|given_up| {
        let mut given_up = given_up.borrow_mut();
        if !given_up.iter().any(|(at, _)| *at == Rc::as_ptr(editor)) {
            let scar = Scar::default();
            scar.mark_ended(
                "an editor can no longer be used: a panic came in the middle of a change \
                 to it, which may be half done",
            );
            given_up.push((Rc::as_ptr(editor), scar));
        }
    });
}

/// The panic that left `editor` unusable, if one did.
pub(super) fn panic_that_cut(editor: &Rc<RefCell<EditorCore>>) -> Option<&'static str> {
    if !PANIC_IS_TRAP {
        return None;
    }
    GIVEN_UP.with(|given_up| {
        let given_up = given_up.borrow();
        let (_, scar) = given_up.iter().find(|(at, _)| *at == Rc::as_ptr(editor))?;
        scar.panic()
    })
}

impl EditorHandle {
    /// Whether this editor can be used. `false` only on the web, where the page goes
    /// on after a panic, for an editor that was in the middle of a change when it came:
    /// its document may be half changed, so every call that needs it panics, saying
    /// so. Put another editor in its place. The document as the app last saved it, or
    /// as the peers of a shared one hold it, is unharmed.
    pub fn is_usable(&self) -> bool {
        panic_that_cut(&self.inner).is_none()
    }

    /// Panic with what happened if the editor cannot be used; its `RefCell` would only
    /// say that it is borrowed.
    pub(super) fn refuse_if_given_up(&self) {
        if let Some(panic) = panic_that_cut(&self.inner) {
            panic!(
                "this editor can no longer be used: an earlier panic came in the middle of \
                 a change to it. The earlier panic: {panic}"
            );
        }
    }
}
