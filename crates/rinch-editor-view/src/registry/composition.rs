//! Compositions an editor ended itself, for the runtime to tell its input
//! method about, and whether the user left the one being written out.

use std::cell::Cell;

use rinch_core::DocList;

#[cfg(doc)]
use crate::handle::EditorHandle;

thread_local! {
    /// See [`composition_left`].
    static COMPOSITION_LEFT: Cell<bool> = const { Cell::new(false) };
}

rinch_core::doc_keyed! {
    /// See [`take_ended_composition`]: `(doc_key, text)`, at most one a
    /// document. Swept with its document (#2797).
    static ENDED: DocList<(u64, String)> = DocList::new(|(doc, _)| Some(*doc));
}

/// Note that an editor of document `doc_key` ended a composition of `text`
/// itself, the platform's input method not knowing.
pub(crate) fn note_composition_ended(doc_key: u64, text: String) {
    ENDED.with_mut(|ended| {
        ended.retain(|(doc, _)| *doc != doc_key);
        ended.push((doc_key, text));
    });
}

/// The text of the last composition an editor of document `doc_key` ended itself
/// ([`EditorHandle::finish_composition`], or a load over one in progress) since
/// this was last asked. A platform runtime that gets one restarts its input
/// method, which still believes it is composing. Never answers on the web, where
/// the browser ends the composition.
pub fn take_ended_composition(doc_key: u64) -> Option<String> {
    // Read first: this is asked on every event, and a write is what joins the
    // sweep's inventory.
    let i = ENDED.with(|ended| ended.iter().position(|(doc, _)| *doc == doc_key))?;
    Some(ENDED.with_mut(|ended| ended.remove(i).1))
}

/// Whether the edit being reported ([`EditorHandle::on_change`]) is the platform
/// runtime writing out a composition because the user **left** it: pressed
/// something other than its text, moved the keyboard, left or closed the window.
/// The text is to be saved like any other, but it is not the user typing on, so
/// an app that reacts to typing (brings the editor forward, hides its toolbars)
/// can tell. `false` for a press in the text itself, for a
/// [`finish_composition`](EditorHandle::finish_composition) of the app's own, and
/// always on the web, where the browser ends the composition.
pub fn composition_left() -> bool {
    COMPOSITION_LEFT.with(Cell::get)
}

/// Run `f`, which ends a composition the user left: [`composition_left`] answers
/// `true` inside it. What a platform runtime calls.
pub fn while_composition_left<R>(f: impl FnOnce() -> R) -> R {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            COMPOSITION_LEFT.with(|left| left.set(self.0));
        }
    }
    let _restore = Restore(COMPOSITION_LEFT.with(|left| left.replace(true)));
    f()
}
