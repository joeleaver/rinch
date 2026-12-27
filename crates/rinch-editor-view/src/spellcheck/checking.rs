//! The handle's checks: on the checking thread, or on the web in slices.

#[cfg(test)]
use std::cell::Cell;
use std::rc::Rc;

use rinch_spell::runtime as spell;

use crate::handle::EditorHandle;

#[cfg(test)]
use super::ONE_CHUNK_SLICES;
use super::jobs::{CheckResult, dirty_blocks, jobs, run_jobs};
use super::{STATS, Slicer, SpellMeta, SpellState, SpellcheckPlugin, wanted, web_path};

impl EditorHandle {
    /// Send the dirty words to the checking thread (on the web: start
    /// checking them in slices).
    pub(crate) fn spell_check(&self, session: &spell::Session) {
        let Some(st) = self.spell_state() else {
            return;
        };
        if st.dirty.is_empty() {
            return;
        }
        if web_path() {
            self.spell_start_slices(&st);
            return;
        }
        let block_off = |pos: usize| self.spell_block_off(pos);
        let jobs = self.with_state(|s| jobs(&s.doc, &st.dirty, &st.skip, &block_off));
        let generation = st.generation;
        let weak = self.downgrade();
        let reply = rinch_core::reactive::unowned(|| {
            rinch_core::park_main_callback(move |(checked, found): CheckResult| {
                if let Some(handle) = weak.upgrade() {
                    handle.spell_meta(SpellMeta::Result {
                        generation,
                        checked,
                        found,
                        upto: None,
                    });
                    // A stale result was dropped and words are still dirty:
                    // check them again after the pause.
                    handle.spell_rearm_if_dirty();
                }
            })
        });
        let session = session.clone();
        let ui_thread = std::thread::current().id();
        let home = rinch_core::HostThread::current();
        spell::spawn(move || {
            let result = run_jobs(&session, &jobs);
            if std::thread::current().id() == ui_thread {
                // Run inline (`set_inline_jobs`): already on the UI thread.
                rinch_core::resume_main_callback(reply, result);
            } else {
                home.run(move || rinch_core::resume_main_callback(reply, result));
            }
        });
    }

    /// Listen for configuration changes (once).
    pub(super) fn spell_listen(&self) {
        if self.spell_driver(|d| d.listener.is_some()) == Some(true) {
            return;
        }
        let weak = self.downgrade();
        let id = spell::on_config_change(move || {
            if let Some(handle) = weak.upgrade() {
                handle.spell_config_changed();
            }
        });
        self.spell_driver(|d| d.listener = Some(id));
        let weak = self.downgrade();
        let words = spell::on_words_accepted(move || {
            if let Some(handle) = weak.upgrade() {
                handle.spell_words_accepted();
            }
        });
        self.spell_driver(|d| d.words = Some(words));
        // The checker's reports from other threads (a word the app adds to
        // its personal dictionary) are delivered on the listening ones.
        static WAKE: std::sync::Once = std::sync::Once::new();
        WAKE.call_once(|| {
            // Every interface thread may have listeners of its own (#3895).
            spell::set_change_wake(|| rinch_core::HostThread::run_on_all(spell::deliver_changes));
        });
    }

    fn spell_config_changed(&self) {
        if self.spell_peek(|_| ()).is_none() {
            // The web: the app's dictionaries have arrived (or checking was
            // turned on). The plugin joins the state as it is, history kept;
            // an editor the user already pressed in or typed into is checked
            // now.
            if wanted()
                && self.install_plugin(Rc::new(SpellcheckPlugin::new()), true, |plugins| {
                    plugins.len()
                })
                && self.spell_driver(|d| d.interacted) == Some(true)
            {
                self.spell_user_focus();
            }
            return;
        }
        self.spell_meta(SpellMeta::Reset);
        if let Some(session) = self.spell_session() {
            self.spell_check(&session);
        }
    }

    /// Start (or restart) checking the dirty words in slices, the first in
    /// a task of its own so a press or the debounce's timer returns at once.
    fn spell_start_slices(&self, st: &SpellState) {
        let running = self.spell_driver(|d| {
            d.slicer
                .as_ref()
                .is_some_and(|s| s.generation == st.generation)
        });
        if running == Some(true) {
            // Already on it, for this very document.
            return;
        }
        let blocks = self.with_state(|s| dirty_blocks(&s.doc, &st.dirty, &st.skip));
        let slicer = Slicer {
            generation: st.generation,
            blocks,
            next: 0,
            dirty: st.dirty.clone(),
            skip: st.skip.clone(),
            current: None,
            chunk_bytes: spell::session()
                .map_or(spell::DEFAULT_SLICE_CHUNK_BYTES, |s| s.slices().chunk_bytes),
            last_apply: std::time::Duration::ZERO,
        };
        self.spell_driver(|d| d.slicer = Some(slicer));
        self.spell_schedule_slice();
    }

    fn spell_schedule_slice(&self) {
        let weak = self.downgrade();
        let timer = rinch_core::reactive::unowned(|| {
            rinch_core::timer::yield_now(move || {
                if let Some(handle) = weak.upgrade() {
                    handle.spell_driver(|d| d.slice_timer = None);
                    handle.spell_slice();
                }
            })
        });
        if let Some(old) = self
            .spell_driver(|d| d.slice_timer.replace(timer))
            .flatten()
        {
            rinch_core::timer::clear_timeout(old);
        }
    }

    /// One slice of the web's check: words until the configured budget,
    /// less what applying the last slice's result took, has passed (or the
    /// configured most misspellings are found), the result applied, the next
    /// slice scheduled (`yield_now`: one browser task each). A slice for a document that changed since the check was
    /// taken is dropped with the rest of it: the change put its words on the
    /// dirty list and armed a check of its own, and the words already
    /// checked were taken off it.
    pub(crate) fn spell_slice(&self) {
        let Some(mut slicer) = self.spell_driver(|d| d.slicer.take()).flatten() else {
            return;
        };
        if self.spell_peek(|s| s.activated && s.generation == slicer.generation) != Some(true) {
            return;
        }
        let Some(session) = self.spell_session() else {
            return;
        };
        let started = rinch_core::timer::now();
        let limits = session.slices();
        let budget = std::time::Duration::from_millis(u64::from(limits.budget_ms))
            .saturating_sub(slicer.last_apply);
        let one_chunk = {
            #[cfg(test)]
            {
                ONE_CHUNK_SLICES.with(Cell::get)
            }
            #[cfg(not(test))]
            {
                false
            }
        };
        let block_off = |pos: usize| self.spell_block_off(pos);
        let mut checked = Vec::new();
        let mut found = Vec::new();
        let mut words = 0u64;
        let mut upto = None;
        while let Some(piece) = slicer.next_piece(&block_off) {
            let (from, to) = (piece.start, piece.end);
            let text = &slicer.current.as_ref().expect("a piece has a block").0.text;
            let bad = session.check_ranges(text, std::slice::from_ref(&piece));
            words += 1 + text[piece].matches(char::is_whitespace).count() as u64;
            let a = slicer.pos(from);
            for w in bad {
                let wa = slicer.pos(w.start);
                found.push((wa, slicer.pos(w.end)));
            }
            let b = slicer.pos(to);
            checked.push((a, b));
            if one_chunk
                || found.len() >= limits.max_found
                || rinch_core::timer::now().saturating_duration_since(started) >= budget
            {
                upto = Some(b);
                break;
            }
        }
        // A budget that ran out on the last piece leaves one more slice,
        // which finds nothing and clears the dirty list.
        let generation = slicer.generation;
        let applying = rinch_core::timer::now();
        self.spell_meta(SpellMeta::Result {
            generation,
            checked,
            found,
            upto,
        });
        let end = rinch_core::timer::now();
        if upto.is_some() {
            slicer.last_apply = end.saturating_duration_since(applying);
            self.spell_driver(|d| d.slicer = Some(slicer));
            self.spell_schedule_slice();
        } else {
            self.spell_rearm_if_dirty();
        }
        let us = end.saturating_duration_since(started).as_micros() as u64;
        let apply_us = end.saturating_duration_since(applying).as_micros() as u64;
        STATS.with(|s| {
            let mut v = s.get();
            v.slices += 1;
            v.max_us = v.max_us.max(us);
            v.max_apply_us = v.max_apply_us.max(apply_us);
            v.total_us += us;
            v.words += words;
            s.set(v);
        });
    }
}
