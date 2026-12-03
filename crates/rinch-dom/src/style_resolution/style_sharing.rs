//! Sharing one [`SharedComputedStyle`] between the nodes whose computed style
//! is equal.
//!
//! The cascade converts each element's Stylo style into a [`ComputedStyle`]
//! of its own, about 1.6 KB. The paragraphs of a long page, the items of a
//! list and the cells of a table compute equal ones, so the pass hands such a
//! node the allocation an earlier node already holds instead of a new one
//! ([`RinchDocument::assign_shared_style`]). Rinch runs its own style walk, not
//! Stylo's traversal, so Stylo's style sharing cache never runs and there is no
//! shared `ComputedValues` to go by. Nor is Stylo's rule node a usable key: a
//! `style` attribute is a declaration block of its own on every element, so
//! 3,000 paragraphs each saying `style="font-size: 14px"` match 3,000 rule
//! nodes and still compute one style. The candidates are found here instead:
//!
//! 1. **The node's own style.** A restyle that computes what the node already
//!    has (most of them: a hover on a parent, a class toggled back) keeps it,
//!    and allocates nothing.
//! 2. **The styles made recently with the same [`fingerprint`]**, a hash of the
//!    values that most often tell two styles apart (display, position, the
//!    font, the colour, which kind of width, margin and padding). The map
//!    persists between passes, so a paragraph inserted into a document styled
//!    long ago (an editor's Enter) still finds its siblings' style.
//!
//! A candidate is taken **only when it is equal by value** to the style the
//! node computed (`ComputedStyle: PartialEq`). The fingerprint only says where
//! to look: two styles with one fingerprint cost a comparison and a miss,
//! never a wrong style. Derived equality takes `-0.0 == 0.0`, which no style
//! value tells apart.
//!
//! Every write after the pass (transitions and animations ticking, the table
//! layout's adjustments, a test's hand edit) goes through
//! [`SharedComputedStyle::make_mut`], which copies a shared style first, so the
//! write stays on its node.

use std::hash::{Hash, Hasher};
use std::mem::discriminant;

use rustc_hash::{FxHashMap, FxHasher};

use crate::RinchDocument;
use crate::computed_style::{ComputedStyle, SharedComputedStyle};
use crate::node::RawNodeId;

/// The map is pruned of styles no node holds any more once it is this large,
/// and after each prune once it has doubled (amortized O(1) per assignment).
const PRUNE_FLOOR: usize = 256;

/// How many styles one fingerprint keeps, the most recent first: a miss
/// compares against at most this many.
const PER_FINGERPRINT: usize = 4;

/// A hash of the values that most often tell two computed styles apart. Equal
/// styles have equal fingerprints (every value hashed is compared by
/// `PartialEq`, and a float by its bits, which only splits `-0.0` from `0.0`
/// into two buckets); unequal ones may share one.
pub(crate) fn fingerprint(s: &ComputedStyle) -> u64 {
    let mut h = FxHasher::default();
    discriminant(&s.display).hash(&mut h);
    discriminant(&s.position).hash(&mut h);
    discriminant(&s.float).hash(&mut h);
    s.font_size.to_bits().hash(&mut h);
    s.font_weight.to_bits().hash(&mut h);
    s.font_family.hash(&mut h);
    discriminant(&s.font_style).hash(&mut h);
    if let Some(c) = s.color {
        c.components.map(f32::to_bits).hash(&mut h);
    }
    discriminant(&s.line_height).hash(&mut h);
    discriminant(&s.white_space).hash(&mut h);
    discriminant(&s.text_align).hash(&mut h);
    discriminant(&s.width).hash(&mut h);
    discriminant(&s.height).hash(&mut h);
    discriminant(&s.margin_top).hash(&mut h);
    discriminant(&s.margin_left).hash(&mut h);
    discriminant(&s.padding_top).hash(&mut h);
    discriminant(&s.padding_left).hash(&mut h);
    s.opacity.to_bits().hash(&mut h);
    h.finish()
}

/// The styles the cascade made, by [`fingerprint`]. See the
/// [module documentation](self).
#[derive(Default)]
pub(crate) struct StyleSharingCache {
    /// Fingerprint → the last few styles made with it, the most recent first.
    by_fingerprint: FxHashMap<u64, Vec<SharedComputedStyle>>,
    /// How many styles `by_fingerprint` holds.
    len: usize,
    /// Prune when `len` grows past this (at least [`PRUNE_FLOOR`]).
    prune_above: usize,
}

impl StyleSharingCache {
    /// The shared style to give a node whose style is now `current` and
    /// which computed `style`.
    fn share(
        &mut self,
        current: &SharedComputedStyle,
        style: ComputedStyle,
    ) -> SharedComputedStyle {
        if *current == style {
            return current.clone();
        }
        let bucket = self.by_fingerprint.entry(fingerprint(&style)).or_default();
        if let Some(hit) = bucket.iter().find(|c| ***c == style) {
            return hit.clone();
        }
        let shared = SharedComputedStyle::new(style);
        if bucket.len() == PER_FINGERPRINT {
            bucket.pop();
        } else {
            self.len += 1;
        }
        bucket.insert(0, shared.clone());
        self.prune();
        shared
    }

    /// Drop the styles only this map still holds, once it has grown enough
    /// for that to be worth a pass over it.
    fn prune(&mut self) {
        if self.len <= self.prune_above.max(PRUNE_FLOOR) {
            return;
        }
        self.by_fingerprint.retain(|_, bucket| {
            bucket.retain(|s| SharedComputedStyle::share_count(s) > 1);
            !bucket.is_empty()
        });
        self.len = self.by_fingerprint.values().map(Vec::len).sum();
        self.prune_above = self.len * 2;
    }

    /// How many styles the map holds.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.len
    }
}

/// How much of a document's computed style is shared:
/// [`RinchDocument::computed_style_sharing`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ComputedStyleSharing {
    /// Nodes in the document (elements, text nodes, generated and anonymous
    /// boxes).
    pub nodes: usize,
    /// Distinct style allocations they hold between them.
    pub styles: usize,
}

impl RinchDocument {
    /// Assign `node_id` the style it computed, `style`, sharing an equal style
    /// another node (or the node itself) already holds. See the
    /// [module documentation](self).
    pub(super) fn assign_shared_style(&mut self, node_id: RawNodeId, style: ComputedStyle) {
        let shared = self
            .style_sharing
            .share(&self.tree.nodes[node_id].computed_style, style);
        self.tree.nodes[node_id].computed_style = shared;
    }

    /// How many distinct computed-style allocations the document's nodes
    /// hold: nodes with equal styles share one (`SharedComputedStyle`). For
    /// memory diagnostics; each allocation is about
    /// `size_of::<ComputedStyle>()` plus what its lists hold.
    pub fn computed_style_sharing(&self) -> ComputedStyleSharing {
        let mut seen = rustc_hash::FxHashSet::default();
        let mut nodes = 0;
        for (_, node) in self.tree.nodes.iter() {
            nodes += 1;
            seen.insert(SharedComputedStyle::addr(&node.computed_style));
        }
        ComputedStyleSharing {
            nodes,
            styles: seen.len(),
        }
    }
}

#[cfg(test)]
#[path = "style_sharing_tests.rs"]
mod tests;
