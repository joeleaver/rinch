//! The rich-text editor's spellchecker (#2862, stage 2).
//!
//! [`SpellcheckPlugin`] keeps the misspelled words as document ranges and
//! hands them out as inline decorations of class [`SPELL_ERROR_CLASS`]
//! (styled by `styles.rs`: a wavy underline in `--rinch-spellcheck-color`).
//! The ranges map through every transaction, so an edit elsewhere never
//! re-checks or moves them wrongly, and a decoration-only result skips the
//! view's document diff. The words a change touches are dropped at once and
//! put on the plugin's dirty list.
//!
//! The checking itself is the handle's ([`EditorHandle`]): once the user has
//! interacted with the editor (a press, a Tab, or typing; Chrome's rule, as
//! for text fields), it checks the whole document, and after each change
//! waits for the configured pause, then sends the dirty words to the
//! `rinch-spellcheck` thread. The result comes back as a meta-only
//! transaction, which the plugin applies only if the document has not changed
//! since (its generation), so a stale result is never drawn.
//!
//! **On the web** there is no thread: the check runs on the page's own thread
//! in slices (`Slicer`), each one a few milliseconds of words in its own
//! browser task, and each slice's result is applied as it comes (the plugin
//! trims its dirty list to the slice's end, so an edit between slices loses
//! nothing already checked). The first whole-document check of a long
//! document is sliced the same way.
//!
//! The plugin is installed by [`create_editor`](crate::create_editor) only
//! when the thread has a spellcheck configuration (an app run through
//! `App::run`, an embedded `RinchContext`), never in a test that configured
//! none, and on the web only when the configuration is on and holds the
//! app's own dictionaries (the browser lends rinch none of its own): an editor
//! made before they arrive gets the plugin, its undo history kept, when they
//! do (`watch_for_dictionaries`).

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use rinch_editor_core::pos::Pos;
use rinch_editor_core::{Node, PluginKey};
use rinch_spell::runtime as spell;

use crate::handle::EditorHandle;

/// The plugin's key.
pub const SPELLCHECK_KEY: PluginKey = PluginKey("spellcheck");

/// The class of a misspelled word's decoration (`<span data-pm-deco
/// class="pm-spell-error">`).
pub const SPELL_ERROR_CLASS: &str = "pm-spell-error";

/// The transaction meta key the handle talks to the plugin through.
const META: &str = "spellcheck";

/// The next [`SpellState::generation`]: one counter for the process, so a
/// generation never repeats, not even across a `load_html` (which builds a
/// fresh state) or between two editors.
fn fresh_generation() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// What the handle tells the plugin.
#[derive(Debug)]
pub(crate) enum SpellMeta {
    /// The user interacted with the editor: check all of it.
    Activate,
    /// The configuration changed, or the editor is to be checked again:
    /// drop every mark, check everything again.
    Reset,
    /// The editor is not to be checked now (read-only, `spellcheck` off):
    /// drop every mark and forget what is pending.
    Clear,
    /// These marks' words are correct now (added to the dictionary,
    /// ignored): drop them. The document did not change, so nothing else is
    /// stale.
    Drop(Vec<(usize, usize)>),
    /// A check came back: `found` are the misspelled words in `checked`, for
    /// the document at `generation`. `upto` is `None` when the check covered
    /// every dirty word (the dirty list is cleared), or the position a sliced
    /// check stopped at (only the dirty words before it are done).
    Result {
        generation: u64,
        checked: Vec<(usize, usize)>,
        found: Vec<(usize, usize)>,
        upto: Option<usize>,
    },
}

/// The plugin's state.
#[derive(Clone, Debug, Default)]
pub(crate) struct SpellState {
    /// The user has interacted with the editor.
    pub(crate) activated: bool,
    /// The misspelled words, sorted document ranges.
    pub(crate) marks: Vec<(usize, usize)>,
    /// What is waiting to be checked, document ranges.
    pub(crate) dirty: Vec<(usize, usize)>,
    /// A fresh value ([`fresh_generation`]) at every document change and
    /// every widening of `dirty`: a result for an older one is stale.
    pub(crate) generation: u64,
    /// The plugin's settings, for the handle building a check.
    pub(crate) skip: Rc<Skip>,
}

/// What a [`SpellcheckPlugin`] leaves out.
#[derive(Clone, Debug, Default)]
pub(crate) struct Skip {
    nodes: Vec<String>,
    marks: Vec<String>,
}

mod checking;
mod handle;
mod jobs;
mod plugin;

pub use plugin::SpellcheckPlugin;

/// A word the spellchecker marked, as [`EditorHandle::misspelling_at`]
/// answers it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Misspelling {
    /// Where the word starts.
    pub from: Pos,
    /// Where it ends.
    pub to: Pos,
    /// The word.
    pub word: String,
}

/// One textblock's text to check: `text` holds one char per document
/// position from `start` (an inline leaf is U+FFFC, a word boundary), and
/// `ranges` are the byte ranges of it to check.
pub(crate) struct BlockJob {
    start: usize,
    text: String,
    ranges: Vec<Range<usize>>,
}

/// Whether this build checks the editor at all: always off the web; on the
/// web with the `spellcheck` feature (`rinch-web`'s, on by default). Off,
/// nothing reaches the checking code and the linker drops it.
const ON: bool = cfg!(any(feature = "spellcheck", not(target_family = "wasm")));

// The web's slices are configured per app: `SpellcheckConfig::slice_budget_ms`
// (how long one slice may take, applying its marks included),
// `slice_max_found` (applying a result builds a `<span>` per new mark, and in
// a browser that, not the checking, is most of a long slice: 6,400 new marks
// took 25 ms to apply on #2862's long document) and `slice_chunk_bytes` (the
// piece checked between two looks at the clock).

thread_local! {
    /// Native tests take the web's path (slices, the plugin only with the
    /// app's dictionaries).
    #[cfg(test)]
    static WEB_PATH: Cell<bool> = const { Cell::new(false) };
    /// Native tests check one chunk per slice.
    #[cfg(test)]
    static ONE_CHUNK_SLICES: Cell<bool> = const { Cell::new(false) };
    static STATS: Cell<SliceStats> = const { Cell::new(SliceStats { slices: 0, max_us: 0, total_us: 0, max_apply_us: 0, words: 0 }) };
}

/// Whether checking runs on the UI thread in slices (the web) rather than on
/// the checking thread.
fn web_path() -> bool {
    #[cfg(test)]
    if WEB_PATH.with(Cell::get) {
        return true;
    }
    cfg!(target_family = "wasm")
}

/// Whether a new editor gets the plugin: the thread has a configuration and,
/// on the web, it is on and has the app's own dictionaries.
pub(crate) fn wanted() -> bool {
    if !ON {
        false
    } else if web_path() {
        spell::session().is_some()
    } else {
        spell::config().is_some()
    }
}

/// An editor made on the web before the app's dictionaries arrived (or
/// while checking was off, or before the app configured anything at all: a
/// handle made before `App::run`, an island whose app configures after its
/// fetch): when a configuration change makes checking possible, the plugin
/// is added then, keeping the editor's state. One listener, nothing else.
pub(crate) fn watch_for_dictionaries(handle: &EditorHandle) {
    if ON && web_path() && handle.spell_peek(|_| ()).is_none() {
        handle.spell_listen();
    }
}

/// What the web's slices cost, for measuring ([`slice_stats`]): each slice
/// timed from its start to its result applied.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SliceStats {
    /// Slices run.
    pub slices: u32,
    /// The longest one, microseconds.
    pub max_us: u64,
    /// All of them, microseconds.
    pub total_us: u64,
    /// The longest time one slice spent applying its result (the plugin,
    /// the decorations, the view), microseconds.
    pub max_apply_us: u64,
    /// Words checked.
    pub words: u64,
}

/// The cost of the slices run on this thread since [`reset_slice_stats`].
#[doc(hidden)]
pub fn slice_stats() -> SliceStats {
    STATS.with(Cell::get)
}

/// Start [`slice_stats`] again.
#[doc(hidden)]
pub fn reset_slice_stats() {
    STATS.with(|s| s.set(SliceStats::default()));
}

/// A check on the web, worked through a slice at a time ([`EditorHandle::spell_slice`]).
pub(crate) struct Slicer {
    /// The plugin generation it was taken at: a slice for another is dropped.
    generation: u64,
    /// The textblocks to check, in document order, and the next one.
    blocks: Vec<(usize, Node)>,
    next: usize,
    /// The dirty ranges it was taken for.
    dirty: Vec<(usize, usize)>,
    skip: Rc<Skip>,
    /// The block being checked.
    current: Option<Current>,
    /// The piece size (`slice_chunk_bytes`).
    chunk_bytes: usize,
    /// How long the last slice took to apply its result: the next one stops
    /// checking that much sooner, so the whole slice keeps to the budget.
    last_apply: std::time::Duration,
}

/// The block a [`Slicer`] is in: its text, its remaining pieces, and how far
/// into its text positions have been counted (`(byte, char)`).
type Current = (
    BlockJob,
    std::collections::VecDeque<Range<usize>>,
    (usize, usize),
);

/// The handle's half: when to check, and the trip to the checking thread (or,
/// on the web, the slices).
#[derive(Default)]
pub(crate) struct Driver {
    timer: Option<rinch_core::timer::TimeoutHandle>,
    listener: Option<u64>,
    /// The web's check in progress, and the timer that runs its next slice.
    slicer: Option<Slicer>,
    slice_timer: Option<rinch_core::timer::TimeoutHandle>,
    /// The user has pressed in or typed into the editor, whether or not it
    /// could be checked then ([`SpellState::activated`] says it was).
    interacted: bool,
    /// The [`spell::on_words_accepted`] listener.
    words: Option<u64>,
}

impl Drop for Driver {
    fn drop(&mut self) {
        for t in [self.timer.take(), self.slice_timer.take()]
            .into_iter()
            .flatten()
        {
            rinch_core::timer::clear_timeout(t);
        }
        if let Some(id) = self.listener.take() {
            spell::remove_config_listener(id);
        }
        if let Some(id) = self.words.take() {
            spell::remove_words_listener(id);
        }
    }
}

#[cfg(test)]
mod tests;
