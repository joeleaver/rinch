//! Sharing one [`SharedComputedStyle`] between the nodes whose computed style
//! is equal.
//!
//! The cascade converts each element's Stylo style into a [`ComputedStyle`]
//! of its own, about 1.6 KB. The paragraphs of a long page, the items of a
//! list and the cells of a table compute equal ones, so the pass hands such a
//! node the allocation an earlier node already holds instead of a new one
//! ([`RinchDocument::assign_shared_style`]). Elements with equal cascade
//! inputs already share one Stylo `ComputedValues` (`cascade_sharing`), but
//! different inputs can still compute equal rinch styles, so the candidates
//! are found by value here:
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
//! never a wrong style. Derived equality takes `-0.0 == 0.0`, so a node whose
//! style computed `-0.0` may be given an equal style holding `0.0` (or the
//! reverse). The sign can matter where a value reaches a sign-sensitive
//! function (a transform's interpolation goes through `atan2`); CSS itself
//! does not tell the two apart, but a style computed with one sign may carry
//! the other.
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
/// It is also pruned when the document has freed half its nodes
/// ([`StyleSharingCache::note_nodes_freed`]), so a cleared page lets its
/// styles go without waiting for new ones.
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
    /// The most nodes the document has held since the last prune: once the
    /// live count falls to half of it, the freed nodes' styles are dropped.
    peak_nodes: usize,
}

/// `a == b`, kept out of line: the derived comparison is long, and inlined
/// into [`StyleSharingCache::share`]'s bucket search it costs about twice
/// as many instructions per call as the one out-of-line copy (measured in
/// `drawer_toggle`, #3731).
#[inline(never)]
fn same_style(a: &ComputedStyle, b: &ComputedStyle) -> bool {
    a == b
}

impl StyleSharingCache {
    /// The shared style to give a node whose style is now `current` and
    /// which computed `style`.
    fn share(
        &mut self,
        current: &SharedComputedStyle,
        style: ComputedStyle,
    ) -> SharedComputedStyle {
        if same_style(current, &style) {
            return current.clone();
        }
        let bucket = self.by_fingerprint.entry(fingerprint(&style)).or_default();
        if let Some(hit) = bucket.iter().find(|c| same_style(c, &style)) {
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
        if self.len > self.prune_above.max(PRUNE_FLOOR) {
            self.prune_now();
        }
    }

    /// The document holds `live` nodes and is about to assign one a style.
    fn note_live_nodes(&mut self, live: usize) {
        self.peak_nodes = self.peak_nodes.max(live);
    }

    /// The document freed nodes and holds `live` now. Once that is half the
    /// peak since the last prune, prune: the freed nodes may have held styles
    /// nothing else does (a cleared page's), which the growth trigger in
    /// [`Self::prune`] would keep until as many new styles were made. A prune
    /// costs a pass over the map, which holds at most about twice the styles
    /// live at the last prune, so it is paid for by the half of the peak's
    /// nodes freed since: amortized O(1) per freed node.
    pub(crate) fn note_nodes_freed(&mut self, live: usize) {
        if live * 2 <= self.peak_nodes && self.len > 0 {
            self.prune_now();
            self.peak_nodes = live;
        }
    }

    /// Drop the styles only this map still holds.
    fn prune_now(&mut self) {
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
        self.style_sharing.note_live_nodes(self.tree.nodes.len());
        // A change to what snapping reads moves no box, so it owes a re-snap
        // of its own (`crate::scroll_snap`). Only when something snaps, or
        // now starts to: a document with no snap container compares nothing.
        let snap_changed = (style.scroll_snap_type.is_some() || !self.tree.scroll.snap.is_empty())
            && !snap_style_eq(&self.tree.nodes[node_id].computed_style, &style);
        let shared = self
            .style_sharing
            .share(&self.tree.nodes[node_id].computed_style, style);
        self.tree.nodes[node_id].computed_style = shared;
        if snap_changed {
            self.tree.scroll.snap_owed = true;
        }
        if self.tree.nodes[node_id]
            .computed_style
            .scroll_snap_type
            .is_some()
        {
            self.tree.note_snap_container(node_id);
        }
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

/// Whether `a` and `b` agree on every property scroll snapping reads.
fn snap_style_eq(a: &ComputedStyle, b: &ComputedStyle) -> bool {
    a.scroll_snap_type == b.scroll_snap_type
        && a.scroll_snap_align == b.scroll_snap_align
        && a.scroll_snap_stop_always == b.scroll_snap_stop_always
        && a.scroll_margin == b.scroll_margin
        && a.scroll_padding == b.scroll_padding
}
