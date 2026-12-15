//! [`DeclarationBlocks`], the `NodeTree::declaration_blocks` group of
//! per-document state: one parsed declaration block per distinct inline
//! `style` (or presentational-hint) text, and one per distinct set of SVG
//! presentation attributes.

use std::hash::BuildHasher;

use rustc_hash::{FxBuildHasher, FxHashMap, FxHashSet};
use servo_arc::Arc as ServoArc;
use style::properties::PropertyDeclarationBlock;
use style::shared_lock::{Locked, SharedRwLock};

/// The map is pruned of blocks no element holds any more once it is this
/// large, and after each prune once it has doubled.
const PRUNE_FLOOR: usize = 256;

/// The most hashes of released texts kept ([`DeclarationBlocks::release`]);
/// past this the set starts again. rinchmon lets go of about 190 blocks a
/// sample, so this remembers about twenty samples: a value cycling through
/// that many others is still recognised when it comes back. At most a few
/// dozen KB.
const RELEASED_REMEMBERED: usize = 4096;

/// The parsed inline declaration blocks the document's elements hold, by
/// their CSS text, so elements with equal inline styles hold **one** block.
///
/// Stylo's rule tree tells sources apart by the block's address: 1,000 rows
/// each with its own block for `padding-left: 8px` made 1,000 rule nodes, and
/// so 1,000 cascades whose results could not be shared
/// (`style_resolution::cascade_sharing`). With one block they make one rule
/// node. A block is never written after it is parsed (a new `style` value
/// parses or finds another), so sharing it is safe. Parsing is a function of
/// the text alone (`dom_impl::parse_inline_style`), and a hit skips it.
///
/// A field group of [`NodeTree`](crate::NodeTree), reached as
/// `tree.declaration_blocks`.
#[derive(Default)]
pub struct DeclarationBlocks {
    map: FxHashMap<Box<str>, ServoArc<Locked<PropertyDeclarationBlock>>>,
    /// The hint blocks of SVG content, by the attributes they were built
    /// from (`svg_hints::write_hints_key`), apart from `map`: a key is no CSS
    /// text, so it must never find, or be found as, an inline style's block
    /// ([`Self::get_or_build_hints`], #3527). Pruned, released and counted
    /// with `map`, as one cache.
    hints: FxHashMap<Box<str>, ServoArc<Locked<PropertyDeclarationBlock>>>,
    /// The key [`Self::get_or_build_hints`] writes and looks up, kept for its
    /// room so that a lookup allocates nothing.
    hint_key: String,
    /// Prune when the map grows past this (at least [`PRUNE_FLOOR`]).
    prune_above: usize,
    /// Bytes of CSS text parsed into new blocks since the last release.
    parsed_since_release: usize,
    /// Bytes of CSS text parsed again since the last release whose blocks a
    /// release had let go: these count only against the fixed
    /// [`Self::RELEASE_BUDGET`], with the new text, not against the scaled
    /// one ([`Self::get_or_parse`], [`Self::wants_release`]).
    reparsed_since_release: usize,
    /// The hashes of the texts whose blocks releases let go, since the set
    /// last filled ([`RELEASED_REMEMBERED`]).
    released: FxHashSet<u64>,
    /// Bytes of CSS text parsed into new blocks ever.
    #[cfg(test)]
    parsed_total: usize,
    /// The [`Self::release_budget`] of the entries the last release left
    /// (0 before the first: [`Self::RELEASE_FLOOR`]).
    release_after: usize,
}

impl DeclarationBlocks {
    /// The most bytes of CSS text parsed into new blocks since the last
    /// release before the document asks for one at the end of the frame
    /// ([`Self::wants_release`]), however large its caches. A block's parsed
    /// size follows its text (a path's commands are a few times its `d`), so
    /// this bounds what replaced blocks can hold between releases at a small
    /// multiple of it (#3343).
    pub(crate) const RELEASE_BUDGET: usize = 256 << 10;

    /// The fewest bytes of new block text a release waits for, so that a
    /// document with almost nothing cached does not release for every block.
    pub(crate) const RELEASE_FLOOR: usize = 4 << 10;

    /// The bytes of new block text a release waits for per entry it scans
    /// (this map's blocks and the cascade-sharing cache's styles).
    ///
    /// A release costs a pass over both caches; parsing 64 bytes of CSS
    /// costs far more than checking one entry, so a release paid for by this
    /// much parsing adds little to it. A fixed budget made the replaced
    /// blocks a saw-tooth instead: rinchmon's charts parse about 96 KB of
    /// `d` a sample against some 700 entries, so 256 KiB was three samples
    /// of parsed paths, about 1.6 MB, built up and let go every third sample
    /// (#3351). Scaled to the caches it releases every sample.
    pub(crate) const RELEASE_BYTES_PER_ENTRY: usize = 64;

    /// The bytes of new block text past which a release is due, for a
    /// release that scans `entries` entries: [`Self::RELEASE_BYTES_PER_ENTRY`]
    /// each, within [`Self::RELEASE_FLOOR`] and [`Self::RELEASE_BUDGET`].
    pub(crate) fn release_budget(entries: usize) -> usize {
        entries
            .saturating_mul(Self::RELEASE_BYTES_PER_ENTRY)
            .clamp(Self::RELEASE_FLOOR, Self::RELEASE_BUDGET)
    }

    /// The block for inline style text `css`: the one an element already
    /// holds for the same text, or `css` parsed and wrapped in `lock`.
    pub(crate) fn get_or_parse(
        &mut self,
        css: &str,
        lock: &SharedRwLock,
    ) -> ServoArc<Locked<PropertyDeclarationBlock>> {
        if let Some(block) = self.map.get(css) {
            return block.clone();
        }
        let block = ServoArc::new(lock.wrap(crate::dom_impl::parse_inline_style(css)));
        self.map.insert(css.into(), block.clone());
        self.note_new_block(css);
        block
    }

    /// The hint block of an element whose hints are a function of the pairs
    /// `write_key` writes (`svg_hints::write_hints_key`): the one an element
    /// already holds for the same key, or the one `build` makes, wrapped in
    /// `lock`. `None`, and nothing kept, when `build` finds no declaration.
    ///
    /// The block is built from the attributes once and stored as it is, not
    /// serialized to CSS text and parsed again to find or make the shared
    /// one (#3527). Its key's bytes count as the text of a parse does
    /// ([`Self::wants_release`]).
    pub(crate) fn get_or_build_hints(
        &mut self,
        write_key: impl FnOnce(&mut String),
        build: impl FnOnce() -> Option<PropertyDeclarationBlock>,
        lock: &SharedRwLock,
    ) -> Option<ServoArc<Locked<PropertyDeclarationBlock>>> {
        let mut key = std::mem::take(&mut self.hint_key);
        key.clear();
        write_key(&mut key);
        let block = match self.hints.get(key.as_str()) {
            Some(block) => Some(block.clone()),
            None => build().map(|block| {
                let block = ServoArc::new(lock.wrap(block));
                self.hints.insert(key.as_str().into(), block.clone());
                self.note_new_block(&key);
                block
            }),
        };
        // Its room is kept, unless it is far more than this key needed (a
        // large path's data that has since shrunk).
        if key.capacity() <= 2 * key.len().max(2048) {
            self.hint_key = key;
        }
        block
    }

    /// Count a block just made from `css` (CSS text or a hint key) against
    /// the release budgets, and prune the maps when they have grown.
    fn note_new_block(&mut self, css: &str) {
        // A text a release let go that comes back (a style toggled between
        // two values, a chart alternating between series) counts against
        // the fixed budget only, not the scaled one. Against the scaled
        // one, its parse paid for the next release, which let the other
        // value go for it to be parsed in turn: with the budget scaled to
        // small caches (#3351), a parse and a release every frame. Not counted at all, a
        // loop of many large values (a recorded chart replayed) would never
        // release, and only the counts would bound its bytes, the 11 MiB of
        // #3343. Against the fixed budget it releases no more often than
        // before #3351, and its bytes stay bounded.
        if self.released.contains(&text_hash(css)) {
            self.reparsed_since_release += css.len();
        } else {
            self.parsed_since_release += css.len();
        }
        #[cfg(test)]
        {
            self.parsed_total += css.len();
        }
        if self.map.len() + self.hints.len() > self.prune_above.max(PRUNE_FLOOR) {
            self.retain_held();
        }
    }

    /// Drop the blocks only this map holds: no element's `style` or hints,
    /// and no rule node (the rule tree frees unused nodes in its GC). A
    /// replaced block a dead rule node or a cached style still holds stays;
    /// [`Self::release`] runs after those are let go.
    fn retain_held(&mut self) {
        self.map.retain(|_, block| !block.is_unique());
        self.hints.retain(|_, block| !block.is_unique());
        self.prune_above = (self.map.len() + self.hints.len()) * 2;
    }

    /// Let go of the blocks only this map holds, once the caches that hold
    /// rule nodes and the rule tree's free nodes have let go of theirs
    /// (`RinchDocument::release_unused_styles`), and start the count of bytes
    /// parsed since again. `other_entries` is what the other cache the
    /// release scans kept (the cascade-sharing cache's styles): with this
    /// map's kept blocks, they set the next release's budget.
    ///
    /// It records the hashes of the texts it lets go, so that parsing one
    /// again counts against the fixed budget ([`Self::get_or_parse`]).
    pub(crate) fn release(&mut self, other_entries: usize) {
        let released = &mut self.released;
        if released.len() > RELEASED_REMEMBERED {
            released.clear();
        }
        let mut keep = |css: &str, block: &ServoArc<Locked<PropertyDeclarationBlock>>| {
            let held = !block.is_unique();
            if !held {
                released.insert(text_hash(css));
            }
            held
        };
        self.map.retain(|css, block| keep(css, block));
        self.hints.retain(|key, block| keep(key, block));
        let kept = self.map.len() + self.hints.len();
        self.prune_above = kept * 2;
        self.parsed_since_release = 0;
        self.reparsed_since_release = 0;
        self.release_after = Self::release_budget(kept + other_entries);
    }

    /// Whether the blocks parsed since the last release hold enough text that
    /// the ones they replaced should be let go now, not when the map's count
    /// or the rule tree's free nodes next reach their thresholds: new text
    /// past the [`Self::release_budget`] of what the last release left in
    /// this map and the cascade-sharing cache ([`Self::release`]), or new
    /// and reparsed text together past the fixed [`Self::RELEASE_BUDGET`].
    ///
    /// The fixed bound is on the sum (#3366). Each kind against its own
    /// bound let a chart half of whose paths replay a recorded loop while
    /// the other half draw new data parse up to twice the fixed budget
    /// between releases, each count staying under its own. On the sum, any
    /// mix releases at least as often as everything did before #3351, when
    /// all parsing counted against the one 256 KiB; values that alternate
    /// still release only once per 256 KiB of their parsing.
    ///
    /// The budget is fixed at the last release, not read from the caches
    /// now: the replaced blocks waiting in them would raise it, and blocks
    /// shorter than [`Self::RELEASE_BYTES_PER_ENTRY`] (a `style:` animation)
    /// would raise it faster than they are parsed, so it would never be
    /// reached. The release still scans them too, each paid for by its own
    /// parsing.
    ///
    /// Counts alone bound how many blocks are kept, not how large they are:
    /// an SVG chart rewriting a few hundred points of `d` every sample makes
    /// a new hint block per path per sample, and the 256 to 512 blocks the
    /// map held, the 300 dead rule nodes the GC waits for and the styles the
    /// cascade-sharing cache kept were 11 MiB of path data (#3343).
    pub(crate) fn wants_release(&self) -> bool {
        self.parsed_since_release > self.release_after.max(Self::RELEASE_FLOOR)
            || self.parsed_since_release + self.reparsed_since_release > Self::RELEASE_BUDGET
    }

    /// The bytes of new block text parsed since the last release: 0 right
    /// after one.
    #[cfg(test)]
    pub(crate) fn parsed_since_release(&self) -> usize {
        self.parsed_since_release
    }

    /// The budget of new block text the last release set
    /// ([`Self::release_budget`] of what it kept; 0 before the first).
    #[cfg(test)]
    pub(crate) fn release_after(&self) -> usize {
        self.release_after
    }

    /// The bytes of CSS text ever parsed into new blocks.
    #[cfg(test)]
    pub(crate) fn parsed_total(&self) -> usize {
        self.parsed_total
    }

    /// How many blocks the maps hold.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.map.len() + self.hints.len()
    }

    /// The bytes of CSS text and hint keys of the blocks the maps hold.
    #[cfg(test)]
    pub(crate) fn text_bytes(&self) -> usize {
        let keys = self.map.keys().chain(self.hints.keys());
        keys.map(|key| key.len()).sum()
    }
}

/// The hash a release records of a text it let go
/// ([`DeclarationBlocks::release`]). A collision only counts one new text's
/// parse against the fixed budget.
fn text_hash(css: &str) -> u64 {
    FxBuildHasher.hash_one(css)
}
