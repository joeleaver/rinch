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
}

impl DeclarationBlocks {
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
        if self.map.len() > self.prune_above.max(PRUNE_FLOOR) {
            // Only this map holds it: no element's `style`, and no rule node
            // (the rule tree frees unused nodes on its own).
            self.map.retain(|_, block| !block.is_unique());
            self.prune_above = self.map.len() * 2;
        }
        block
    }

    /// How many blocks the map holds.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.map.len()
    }
}
