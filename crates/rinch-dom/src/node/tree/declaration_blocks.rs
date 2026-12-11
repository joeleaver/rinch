//! [`DeclarationBlocks`], the `NodeTree::declaration_blocks` group of
//! per-document state: one parsed declaration block per distinct inline
//! `style` (or presentational-hint) text.

use rustc_hash::FxHashMap;
use servo_arc::Arc as ServoArc;
use style::properties::PropertyDeclarationBlock;
use style::shared_lock::{Locked, SharedRwLock};

/// The map is pruned of blocks no element holds any more once it is this
/// large, and after each prune once it has doubled.
const PRUNE_FLOOR: usize = 256;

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
    /// Prune when the map grows past this (at least [`PRUNE_FLOOR`]).
    prune_above: usize,
    /// Bytes of CSS text parsed into new blocks since the last release.
    parsed_since_release: usize,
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
    /// of parsed paths, about 1.8 MB, built up and let go every third sample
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
        self.parsed_since_release += css.len();
        if self.map.len() > self.prune_above.max(PRUNE_FLOOR) {
            self.retain_held();
        }
        block
    }

    /// Drop the blocks only this map holds: no element's `style` or hints,
    /// and no rule node (the rule tree frees unused nodes in its GC). A
    /// replaced block a dead rule node or a cached style still holds stays;
    /// [`Self::release`] runs after those are let go.
    fn retain_held(&mut self) {
        self.map.retain(|_, block| !block.is_unique());
        self.prune_above = self.map.len() * 2;
    }

    /// As [`Self::retain_held`], once the caches that hold rule nodes and the
    /// rule tree's free nodes have let go of theirs
    /// (`RinchDocument::release_unused_styles`), and the count of bytes
    /// parsed since starts again.
    pub(crate) fn release(&mut self) {
        self.retain_held();
        self.parsed_since_release = 0;
    }

    /// Whether the blocks parsed since the last release hold enough text that
    /// the ones they replaced should be let go now, not when the map's count
    /// or the rule tree's free nodes next reach their thresholds: more than
    /// [`Self::release_budget`] for a release that scans this map and
    /// `other_entries` more (the cascade-sharing cache's styles;
    /// `RinchDocument::release_unused_styles`).
    ///
    /// Counts alone bound how many blocks are kept, not how large they are:
    /// an SVG chart rewriting a few hundred points of `d` every sample makes
    /// a new hint block per path per sample, and the 256 to 512 blocks the
    /// map held, the 300 dead rule nodes the GC waits for and the styles the
    /// cascade-sharing cache kept were 11 MiB of path data (#3343).
    pub(crate) fn wants_release(&self, other_entries: usize) -> bool {
        self.parsed_since_release > Self::release_budget(self.map.len() + other_entries)
    }

    /// How many blocks the map holds.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.map.len()
    }

    /// The bytes of CSS text of the blocks the map holds.
    #[cfg(test)]
    pub(crate) fn text_bytes(&self) -> usize {
        self.map.keys().map(|css| css.len()).sum()
    }
}
