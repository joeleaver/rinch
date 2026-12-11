//! Letting go, at the end of a frame's styling, of the styles, rule nodes
//! and declaration blocks no element holds any more.
//!
//! Stylo frees an unused rule node only through the rule tree's GC, which
//! its own traversal runs and rinch's hand-rolled cascade did not. Every
//! frame of a `color` / `font-size` animation mints rule nodes for its
//! samples (#777, #787), so without a GC here they and their declaration
//! blocks piled up for as long as it ran (review of #2564: +14.8 MB over 30k
//! frames). `maybe_gc` collects once ~300 nodes are free.
//!
//! That bounds how many are kept, not how large they are. A replaced
//! declaration block is held by three things, each let go by a count:
//! `NodeTree::declaration_blocks` (pruned at 256 blocks, then each time it
//! doubles), the dead rule node that names it (until 300 are free), and the
//! cascade-sharing cache's style whose rules name that node (pruned at 256
//! styles, then each time it doubles). An SVG chart that rewrites a few
//! hundred points of `d` every sample makes a new hint block per path per
//! sample, and those counts held 11 MiB of path data (#3343). So once the
//! blocks parsed since the last release hold enough text
//! (`DeclarationBlocks::release_budget`), all three let go of what no element
//! holds, in the order that frees each holder's referent for the next: the
//! cascade-sharing styles, then the rule tree's free nodes, then the blocks.
//! Each step is a pass over its cache or free list, paid for by the text
//! parsed since the last one: 64 bytes per entry the two caches kept at the
//! last release, at least 4 KiB and at most 256 KiB. A fixed 256 KiB made the
//! replaced blocks a saw-tooth in an app whose caches are small and whose
//! charts parse a lot (rinchmon's live heap rose ~1.6 MB over three samples
//! and dropped back, #3351); scaled to the caches, it releases as soon as the
//! parsing outweighs the scan.
//!
//! A GC frees one level of a dead rule path: a node whose last child it
//! frees joins the next free list, not this one. Author rules come after
//! presentational hints in a rule path, so a replaced hint block whose path
//! also matched author rules is let go only once its levels beneath are. A
//! chart that churns hints frees one node per level per path each sample, so
//! `maybe_gc`'s 300 free nodes are reached within a frame or two and the
//! levels go one by one between releases (the test's paths match three
//! author rules and stay within the budget). (The
//! computed-style sharing cache keeps at most four styles per fingerprint,
//! and pruning it here measured no lower.)

use crate::RinchDocument;

impl RinchDocument {
    /// Free what no element holds any more: the rule tree's free nodes once
    /// ~300 are free, and every unused style, rule node and declaration
    /// block once the blocks parsed since the last release pass their
    /// budget. Single-threaded, which the rule tree's GC requires. See the
    /// [module documentation](self).
    pub(crate) fn release_unused_styles(&mut self) {
        if !self.tree.declaration_blocks.wants_release() {
            self.stylist.rule_tree().maybe_gc();
            return;
        }
        self.tree.cascade_sharing.prune();
        self.stylist.rule_tree().gc();
        let cached_styles = self.tree.cascade_sharing.len();
        self.tree.declaration_blocks.release(cached_styles);
    }
}

#[cfg(test)]
#[path = "unused_styles_tests.rs"]
mod tests;
