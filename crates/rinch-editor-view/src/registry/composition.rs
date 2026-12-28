//! Compositions an editor ended itself, for the runtime to tell its input
//! method about.

use rinch_core::DocList;

#[cfg(doc)]
use crate::handle::EditorHandle;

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
///
/// For a platform runtime, not for apps: whoever asks first is answered.
#[doc(hidden)]
pub fn take_ended_composition(doc_key: u64) -> Option<String> {
    // Read first: this is asked on every event, and a write is what joins the
    // sweep's inventory.
    let i = ENDED.with(|ended| ended.iter().position(|(doc, _)| *doc == doc_key))?;
    Some(ENDED.with_mut(|ended| ended.remove(i).1))
}
