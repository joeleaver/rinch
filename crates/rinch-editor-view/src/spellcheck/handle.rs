//! The handle's spellcheck state, its public queries, and when it checks.

use rinch_editor_core::Selection;
use rinch_editor_core::pos::Pos;
use rinch_spell::runtime as spell;

use crate::handle::EditorHandle;

use super::plugin::text_of;
use super::{META, Misspelling, ON, SPELLCHECK_KEY, SpellMeta, SpellState};

impl EditorHandle {
    /// The spellchecker's state, when the plugin is installed.
    pub(crate) fn spell_state(&self) -> Option<SpellState> {
        self.spell_peek(SpellState::clone)
    }

    /// `f` of the spellchecker's state, when the plugin is installed, without
    /// copying its marks.
    pub(super) fn spell_peek<R>(&self, f: impl FnOnce(&SpellState) -> R) -> Option<R> {
        self.with_state(|s| s.plugin_state::<SpellState>(SPELLCHECK_KEY).map(f))
    }

    /// Whether this editor is to be checked now: the plugin is installed, the
    /// app has spellcheck on with a dictionary, the editor is editable, and
    /// its container's `spellcheck` state (its own or the nearest ancestor's)
    /// is on.
    pub(super) fn spell_session(&self) -> Option<spell::Session> {
        if !ON {
            return None;
        }
        self.spell_peek(|_| ())?;
        let session = spell::session()?;
        if self.is_read_only() {
            return None;
        }
        if let Some(container) = self.container_node() {
            let on = spell::resolve_inherited(
                container,
                |n| n.parent_node(),
                |n| {
                    n.get_attribute("spellcheck")
                        .and_then(|v| spell::attribute_state(&v))
                },
            );
            if !on {
                return None;
            }
        }
        Some(session)
    }

    /// The misspelled word at `pos` (a mark that contains it, its ends
    /// included), if the spellchecker marked one there. What the text
    /// context menu asks at a right press (#2862, stage 3).
    pub fn misspelling_at(&self, pos: Pos) -> Option<Misspelling> {
        let st = self.spell_state()?;
        let &(a, b) = st.marks.iter().find(|&&(a, b)| a <= pos.0 && pos.0 <= b)?;
        let word = self.with_state(|s| text_of(&s.doc, a, b));
        Some(Misspelling {
            from: Pos(a),
            to: Pos(b),
            word,
        })
    }

    /// Select the misspelled word at `pos` and answer it: what a right press
    /// does before a menu with its suggestions opens (Chrome's rule, #2862).
    /// Called after the press's caret rule, so a selection still standing
    /// there that is something else (a press inside a wider selection) is
    /// kept, and `None` answered.
    pub fn select_misspelling(&self, pos: Pos) -> Option<Misspelling> {
        let m = self.misspelling_at(pos)?;
        let selection = self.selection();
        if !selection.is_empty() && (selection.from(), selection.to()) != (m.from, m.to) {
            return None;
        }
        self.set_selection(Selection::text(m.from, m.to));
        Some(m)
    }

    /// The misspelled word the selection is, exactly: whether the word a
    /// menu was opened for is still there to be replaced.
    pub fn selected_misspelling(&self) -> Option<Misspelling> {
        let selection = self.selection();
        self.misspelling_at(selection.from())
            .filter(|m| (m.from, m.to) == (selection.from(), selection.to()))
    }

    /// Every word the spellchecker has marked, in document order. Empty when
    /// the plugin is not installed or nothing is marked.
    pub fn misspellings(&self) -> Vec<Misspelling> {
        let Some(st) = self.spell_state() else {
            return Vec::new();
        };
        self.with_state(|s| {
            st.marks
                .iter()
                .map(|&(a, b)| Misspelling {
                    from: Pos(a),
                    to: Pos(b),
                    word: text_of(&s.doc, a, b),
                })
                .collect()
        })
    }

    /// The checker accepted more words: drop the marks whose word it now
    /// takes. Asks only the loaded checker, and only about marked words.
    pub(super) fn spell_words_accepted(&self) {
        let Some(st) = self.spell_state() else {
            return;
        };
        let Some(checker) = spell::session().and_then(|s| s.loaded_checker()) else {
            return;
        };
        let gone: Vec<(usize, usize)> = self.with_state(|s| {
            st.marks
                .iter()
                .copied()
                .filter(|&(a, b)| checker.check(&text_of(&s.doc, a, b)))
                .collect()
        });
        if !gone.is_empty() {
            self.spell_meta(SpellMeta::Drop(gone));
        }
    }

    /// The user focused the editor (a press in it, a Tab onto it): its first
    /// interaction checks the whole document. The runtime calls it; nothing
    /// happens unless the app has spellcheck on (#2862).
    pub fn spell_user_focus(&self) {
        self.spell_touched();
        if self.spell_activate()
            && let Some(session) = self.spell_session()
        {
            self.spell_check(&session);
        }
    }

    /// After a dispatch: an edit the user made (`input`) activates the
    /// checker, which then checks all of it after the pause. Scheduling the
    /// check of later edits is not this path's: any change that leaves words
    /// dirty arms it on its way out of the core ([`Self::spell_owed`]), so a
    /// command, an undo, a picture insert or a collaborator's edit is checked
    /// too.
    pub(crate) fn spell_after_dispatch(&self, doc_changed: bool, input: bool) {
        if !doc_changed || !input || self.spell_peek(|s| s.activated) == Some(true) {
            return;
        }
        self.spell_touched();
        self.spell_activate();
    }

    /// The user interacted with the editor. Remembered whether or not it can
    /// be checked now, and the configuration listened to: a checker that
    /// becomes ready later (the web's dictionaries arriving, another one put
    /// in, checking turned on) checks it then (#3068).
    fn spell_touched(&self) {
        if !ON {
            return;
        }
        self.spell_driver(|d| d.interacted = true);
        if self.spell_peek(|_| ()).is_some() {
            self.spell_listen();
        }
    }

    /// Activate the checker of an editor the user has interacted with, if it
    /// is to be checked now; answers whether this call did.
    pub(super) fn spell_activate(&self) -> bool {
        let owed = self.spell_driver(|d| d.interacted) == Some(true)
            && self.spell_peek(|s| !s.activated) == Some(true)
            && self.spell_session().is_some();
        if owed {
            self.spell_meta(SpellMeta::Activate);
        }
        owed
    }

    /// The core left an activated editor with newly dirty words (any path):
    /// check them once typing pauses.
    pub(crate) fn spell_owed(&self) {
        if let Some(session) = self.spell_session() {
            self.spell_arm(session.debounce_ms());
        }
    }

    /// Arm the pause again when words are still waiting.
    pub(super) fn spell_rearm_if_dirty(&self) {
        if self.spell_peek(|s| s.activated && !s.dirty.is_empty()) == Some(true) {
            self.spell_owed();
        }
    }

    /// Whether the textblock at `pos` is turned off by a `spellcheck`
    /// attribute on its host element or an element up to the container.
    pub(super) fn spell_block_off(&self, pos: usize) -> bool {
        let (Some(container), Some(host)) = (self.container_node(), self.block_host(pos)) else {
            return false;
        };
        let mut cur = Some(host);
        while let Some(n) = cur {
            if n.node_id() == container.node_id() {
                return false;
            }
            if let Some(on) = n
                .get_attribute("spellcheck")
                .and_then(|v| spell::attribute_state(&v))
            {
                return !on;
            }
            cur = n.parent_node();
        }
        false
    }

    /// Make the marks follow whether the editor is to be checked now: when it
    /// is not (read-only, its `spellcheck` turned off, the app's switch off)
    /// every mark goes; when it is again, an editor the user had interacted
    /// with is checked again. [`set_read_only`](Self::set_read_only) and the
    /// `Editor` component call it; an app that changes a `spellcheck`
    /// attribute on the editor or an ancestor calls it after.
    pub fn refresh_spellcheck(&self) {
        let Some(st) = self.spell_state() else {
            return;
        };
        match self.spell_session() {
            None => {
                if !st.marks.is_empty() || !st.dirty.is_empty() {
                    self.spell_meta(SpellMeta::Clear);
                }
            }
            Some(session) => {
                if st.activated {
                    self.spell_meta(SpellMeta::Reset);
                } else if !self.spell_activate() {
                    return;
                }
                self.spell_check(&session);
            }
        }
    }

    pub(super) fn spell_meta(&self, meta: SpellMeta) {
        self.update_internal(move |s| {
            let mut tr = s.tr();
            tr.set_meta(META, meta);
            tr.set_add_to_history(false);
            Some(tr)
        });
    }

    fn spell_arm(&self, delay_ms: u32) {
        let weak = self.downgrade();
        let timer = rinch_core::reactive::unowned(|| {
            rinch_core::timer::set_timeout(delay_ms, move || {
                if let Some(handle) = weak.upgrade() {
                    handle.spell_driver(|d| d.timer = None);
                    if let Some(session) = handle.spell_session() {
                        handle.spell_check(&session);
                    }
                }
            })
        });
        if let Some(old) = self.spell_driver(|d| d.timer.replace(timer)).flatten() {
            rinch_core::timer::clear_timeout(old);
        }
    }
}
