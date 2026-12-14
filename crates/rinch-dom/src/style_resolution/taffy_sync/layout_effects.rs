//! What a restyle does to layout: the shaped text and measurements it makes
//! stale, and the IFC passes and re-syncs a change of display owes.

use crate::RinchDocument;
use crate::computed_style::ComputedStyle;
use crate::node::DisplayMode;
use crate::node::RawNodeId;

use super::{PriorStyle, TaffySyncPass};

impl RinchDocument {
    /// Drop the shaped text and the measurements a restyle of `node_id` made
    /// stale, and ask for the layout that change needs.
    #[inline(always)] // One call site: see the `taffy_sync` module doc.
    pub(super) fn invalidate_restyled_text(
        &mut self,
        node_id: RawNodeId,
        prior: &PriorStyle,
        animated_text_measure: bool,
    ) {
        let PriorStyle {
            text_layout_stale,
            measured_size_stale,
            relative_insets_moved,
            ..
        } = *prior;
        // Drop the Parley layout the old typography was baked into, and
        // every measurement taken from it (#654, #661, #678) —
        // `invalidate_text_measure_for_node` is the one place that knows
        // what those are. Its first step, `invalidate_ifc_for_node`, is the
        // one place that knows which node actually *holds* the layout: this
        // node when it is the IFC root, its `ifc_root` when it is an
        // inline inside one, and an ancestor walk for anything else.
        //
        // **It marks Taffy twice, and both marks are load-bearing on
        // different shapes** — measured, because the obvious attribution is
        // wrong. The plain `taffy.mark_dirty(root)` is what re-measures an
        // atomic inline that shrink-wraps to its text
        // (`a_moved_inline_block_is_remeasured_in_its_new_font`); deleting
        // it alone kills that fixture and nothing else. The extra
        // `mark_ifc_measure_dirty` reaches the #466 measure leaf, which a
        // mark on the root does not, and matters only for an IFC root that
        // *has* one — a root with an out-of-flow child — on a pass that
        // recomputes Taffy without rebuilding the IFC structure, since a
        // structural pass mints the leaf fresh and dirty anyway. Deleting
        // it alone leaves every other test in the crate green and kills
        // `an_ifc_root_with_a_measure_leaf_is_remeasured_in_its_new_font`.
        //
        // Gated on a real change. **The gate is not backed by a
        // measurement**, and the honest reason it is here is mechanical
        // rather than empirical: invalidating unconditionally would re-shape
        // every restyled node's text whether or not any typography changed,
        // and a scalar comparison in place of a guaranteed invalidation
        // cannot be the slower of the two. An earlier revision of #654
        // claimed a 2-9x gap on a 500-row keyed reversal. That was measured
        // without interleaving the variants, on a host running at four times
        // its core count, and it is withdrawn: neither this PR's reviewer
        // nor a re-run with the binaries built once and alternated could
        // reproduce it. `tests/it/restyle_invalidation_bench.rs` is that
        // harness, `#[ignore]`d, so the next person measures rather than
        // inherits a number. Both variants are correct, so nothing
        // behavioural can tell them apart — `the_staleness_gate_lists_what_
        // an_inline_layout_is_built_from` is the only pin on the predicate's
        // contents.
        if text_layout_stale || animated_text_measure {
            self.invalidate_text_layout_for_node(
                node_id,
                measured_size_stale || animated_text_measure,
            );
        }
        if relative_insets_moved && !text_layout_stale {
            self.move_relative_inline(node_id);
        }

        // A typography change that re-wraps the text has to re-run Taffy,
        // or the box keeps the size it was measured at in the old font
        // (issue #678). `font-family`, `font-weight`, `font-style`,
        // `line-height` (as a number), `letter-spacing`, `word-spacing`,
        // `text-transform`, `white-space` and `overflow-wrap` are not Taffy
        // properties, so the comparison further down never fires for them
        // and `layout_dirty` stayed false: `resolve_layout` took its
        // text-only branch, rebuilt the Parley layout in the new font and
        // returned without a compute, leaving a block that should have gone
        // 40 → 80 tall at 40.
        //
        // **`font-size` is on that list too, and that is not obvious.** It
        // reaches the Taffy style only through a value that *uses* it — an
        // `em` length, a `line-height` multiplier baked to px — so a box
        // sized in `px` around text sized in `px` changes no Taffy field at
        // all. The measured-inputs predicate is what catches it, and it is
        // why #661's `font-size: 16px → 32px` repro froze before this line
        // as well as after it.
        //
        // Narrower than `text_layout_stale` on purpose: a `:hover { color }`
        // must still take the cheap path, which is what the early return in
        // `resolve_layout` exists for.
        if measured_size_stale || animated_text_measure {
            self.tree.invalidation.layout_dirty = true;
        }
    }

    /// Moves a relative `display: inline` element whose insets changed and
    /// whose lines did not (#2412): its offsets are resolved on its lines
    /// again (`refresh_relative_spans`), with no reshape and no compute, since
    /// its Taffy style carries no inset. Called by the cascade and by a
    /// transition tick of an inset (#3399), which writes `computed_style`
    /// with no cascade.
    pub(crate) fn move_relative_inline(&mut self, node_id: RawNodeId) {
        // The IFC holding the span's lines; one that holds none yet
        // builds them anyway.
        match self.tree.nodes[node_id].ifc_root {
            // A split inline's offset also moves the boxes inside it
            // (#2408), which their read-back places: a compute.
            _ if self.tree.nodes[node_id].is_split_inline() => {
                self.invalidate_text_layout_for_node(node_id, false);
                self.tree.invalidation.layout_dirty = true;
            }
            Some(root)
                if self
                    .tree
                    .nodes
                    .get_live(root)
                    .is_some_and(|r| r.text_layout.is_some()) =>
            {
                self.tree.invalidation.relative_offset_roots.insert(root);
            }
            _ => self.invalidate_text_layout_for_node(node_id, false),
        }
    }

    /// Sync `node_id`'s [`DisplayMode`] from `new_style`, and queue the IFC
    /// passes and descendant re-syncs a change of display or of containing
    /// block owes.
    #[inline(always)] // One call site: see the `taffy_sync` module doc.
    pub(super) fn sync_display_mode(
        &mut self,
        node_id: RawNodeId,
        new_style: &ComputedStyle,
        prior: &PriorStyle,
        pass: &mut TaffySyncPass,
    ) {
        let PriorStyle {
            old_display,
            was_styled,
            was_abs_containing_block,
            was_fixed_containing_block,
            ..
        } = *prior;
        // Sync display_mode from computed style (always from new_style target)
        let display_mode = match new_style.display {
            // A replaced element or form control is an atomic inline even
            // at `display: inline` (#1089) — see
            // `node::is_atomic_at_display_inline`.
            crate::computed_style::DisplayValue::Inline
                if self.tree.nodes[node_id]
                    .tag()
                    .is_some_and(crate::node::is_atomic_at_display_inline) =>
            {
                DisplayMode::InlineBlock
            }
            crate::computed_style::DisplayValue::Inline => DisplayMode::Inline,
            // A control or replaced element has no inner display of its
            // own (#1288): `replaced::ignores_inner_display`.
            crate::computed_style::DisplayValue::Flex
            | crate::computed_style::DisplayValue::Grid
                if crate::replaced::ignores_inner_display(&self.tree.nodes[node_id]) =>
            {
                DisplayMode::Block
            }
            crate::computed_style::DisplayValue::InlineFlex
            | crate::computed_style::DisplayValue::InlineGrid
                if crate::replaced::ignores_inner_display(&self.tree.nodes[node_id]) =>
            {
                DisplayMode::InlineBlock
            }
            crate::computed_style::DisplayValue::InlineBlock => DisplayMode::InlineBlock,
            crate::computed_style::DisplayValue::InlineFlex => DisplayMode::InlineFlex,
            crate::computed_style::DisplayValue::Block => DisplayMode::Block,
            // A block-outside `list-item` is a block box (#725); the
            // marker is drawn by `resolve_list_marker`, not by anything
            // keyed on `DisplayMode`.
            crate::computed_style::DisplayValue::ListItem => DisplayMode::Block,
            crate::computed_style::DisplayValue::Flex => DisplayMode::Flex,
            crate::computed_style::DisplayValue::Grid => DisplayMode::Block,
            crate::computed_style::DisplayValue::InlineGrid => DisplayMode::InlineGrid,
            crate::computed_style::DisplayValue::None => DisplayMode::Block,
            crate::computed_style::DisplayValue::Contents => DisplayMode::Block,
        };
        let old_display_mode =
            std::mem::replace(&mut self.tree.nodes[node_id].display_mode, display_mode);

        // **Any** change of [`DisplayMode`] re-runs the IFC pass, because
        // that enum is exactly "how the inline formatting machinery
        // classifies this box" — and the Taffy comparison below cannot be
        // trusted to notice one, for exactly the reason the `contents`
        // crossing below it cannot (#597).
        // `DisplayValue::to_taffy` is not injective: `inline`, `block` and
        // — since #592 — `inline-block` all map to `taffy::Display::Block`,
        // `flex`, `inline-flex` and `contents` all map to
        // `taffy::Display::Flex`, and `grid` and `inline-grid` both map to
        // `taffy::Display::Grid` (#607). So `inline-block → flex` — a bare
        // `<button>` handed `display: flex` by a reactive `style:` closure,
        // which is #597's own repro — compared **equal** on every Taffy
        // field and never re-ran the IFC pass at all: the button stayed
        // detached, kept its inline-block box, and kept a stale `ifc_root`
        // that made `taffy_tree_violations`' invariant `C` exempt it.
        //
        // This used to ask only whether [`DisplayMode::is_inline_level`]
        // **crossed**, which was enough while every same-side pair differed
        // in its Taffy display. #592 broke that: `inline-block` maps to
        // `taffy::Display::Block` now, so `inline ↔ inline-block` is
        // inline-level on both sides *and* equal on every Taffy field —
        // two passes' worth of work skipped on a crossing that changes
        // whether the element is split (#513) and whether it is an IFC root
        // of its own. Measured, both directions: `inline → inline-block`
        // left the element with the split's parentless Taffy node and no
        // `ifc_root` (`C orphan`), and `inline-block → inline` left its
        // block child held by a node that is itself detached
        // (`D detached`). Both are clean under the declared twin, which is
        // what says the fault was the trigger and not the passes.
        //
        // Asking about the mode rather than re-spelling a predicate keeps
        // this and the marking pass on one authority — `Node::is_inline`
        // reads the same enum — and makes a mode added later trigger by
        // default rather than by remembering to widen a `matches!`.
        if old_display_mode != display_mode {
            self.tree
                .seed_ifc(node_id, crate::ifc_scope::IfcSeed::Subtree);
            self.tree.invalidation.layout_dirty = true;
        }

        // Whether an absolute descendant resolves against the initial
        // containing block is decided by the ancestors' `position` and
        // `transform` (`out_of_flow::out_of_flow_kind`), and such a box
        // has the viewport baked into its Taffy style. A node that starts
        // or stops being a containing block therefore owes its absolute
        // descendants a Taffy re-sync — which no cascade of theirs will
        // provide now that a restyle no longer re-cascades the subtree.
        //
        // Asked **after** `display_mode` is synced just above: whether a
        // `transform` applies depends on it (a non-atomic inline is not
        // transformable, #1080), so an `inline ↔ inline-block` flip under
        // a standing transform changes the answer with no style field of
        // the transform moving.
        if was_abs_containing_block != self.tree.nodes[node_id].establishes_abs_containing_block() {
            self.collect_absolute_descendants(node_id, &mut pass.resync_absolutes);
        }
        // A fixed box's containing block is the nearest ancestor with a
        // `transform` (or `contain: paint`, …), else the viewport (#1372).
        // Its own answer is taken here, where its ancestors already carry
        // this pass's styles (the cascade goes parents first); a node that
        // starts or stops being such an ancestor re-answers for every
        // fixed box under it, which no cascade of theirs will.
        crate::out_of_flow::sync_fixed_containment(&mut self.tree, node_id);
        if was_fixed_containing_block
            != self.tree.nodes[node_id].establishes_fixed_containing_block()
        {
            self.resync_fixed_descendants(node_id, &mut pass.resync_absolutes);
        }
        {
            use crate::computed_style::DisplayValue::Inline;
            let display = self.tree.nodes[node_id].computed_style.display;
            if was_styled && (old_display == Inline) != (display == Inline) {
                crate::table_layout::inline_table_cells_under(
                    &self.tree,
                    node_id,
                    &mut pass.resync_cells,
                );
            }
        }

        // A node crossing into or out of `display: contents` changes the
        // *tree* — `sync_display_contents` must splice or heal — which the
        // Taffy-style comparison below cannot be trusted to notice (#520):
        // `Contents` maps to `taffy::Display::Flex`, so `flex → contents`
        // compares equal, and a spliced wrapper's Taffy style was stamped
        // `Display::None` by the sync pass, so `contents → none` compares
        // equal on the display field. Set the flags on the computed-display
        // crossing itself, independent of that comparison.
        if (old_display == crate::computed_style::DisplayValue::Contents)
            != (new_style.display == crate::computed_style::DisplayValue::Contents)
        {
            self.tree
                .seed_ifc(node_id, crate::ifc_scope::IfcSeed::Subtree);
            self.tree.invalidation.layout_dirty = true;
        }
    }
}
