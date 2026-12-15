//! Whole-document and whole-subtree recomputes, and the Taffy child slot a
//! node takes among its parent's attached children.

use crate::RinchDocument;
use crate::node::RawNodeId;
use crate::node::{DirtyFlags, NodeTree};

impl RinchDocument {
    /// Recompute taffy styles for all element nodes, clearing cached style props
    /// so that CSS variables are re-resolved. Use this after `update_theme_variables()`.
    pub fn recompute_all_styles_full(&mut self) {
        self.tree
            .note_full_restyle(crate::perf::FullRestyleReason::Theme);
        // Clear cached Stylo element data so styles are recomputed.
        //
        // The text layouts are **not** cleared here (issue #913). Every
        // element is re-cascaded below, and `apply_stylo_styles_to_taffy`
        // compares each one's old and new typography
        // (`ComputedStyle::same_text_layout_inputs`, colour included — it is
        // baked into the glyphs' brush) and drops the layout of the IFC it
        // feeds only when that moved: the #654 staleness gate, the same one a
        // targeted restyle relies on. The comparison reads
        // `Node::computed_style`, which this loop leaves alone, so it still
        // sees the style the old layout was built from. Clearing them all made
        // a dark-mode toggle that changes one variable no text reads re-shape
        // every paragraph in the window. Generated `::before`/`::after`
        // content that is minted or freed still invalidates its root
        // regardless, in the cascade; a box that still generates is kept.
        let node_ids: Vec<RawNodeId> = self.tree.nodes.iter().map(|(id, _)| id).collect();
        // A generated box's style is cleared with the rest: the box is
        // recognised by a flag, not by its style (`Node::is_generated_box`,
        // #3433), and its originator's cascade below gives it the new one in
        // place (#1023).
        for &nid in &node_ids {
            self.tree.nodes[nid].stylo_element_data.clear();
        }
        // Disable transitions during full restyle — theme changes should apply
        // instantly. Without this, elements with `transition: color` would start
        // animating from old values, baking stale colors into Parley text layouts.
        let transitions_were_enabled = self.tree.animations.transitions_enabled;
        self.tree.animations.transitions_enabled = false;
        self.tree.animations.active_transitions.clear();
        // `active_animations` is deliberately **not** cleared (issue #762).
        // Measured in Chrome 150.0.7871.100, replacing a `<style>` element's
        // text under a running `animation: … 10s linear infinite`: the
        // animation keeps running and `currentTime` does not move, so long as
        // its declaration still names a live `@keyframes` rule; it is cancelled
        // when the declaration or the rule goes away. The re-cascade below
        // reproduces all three — `animation::start_animations` matches an
        // existing animation by name and keeps its `start_time_ms`, drops one
        // whose declaration the new sheet no longer carries, and (through the
        // refresh described below) drops one whose rule it no longer carries.
        //
        // Clearing here was the second half of #762: with the animation block
        // gated on the flag this function had just forced off, nothing
        // re-registered them, so a single theme change stopped every `Loader`,
        // `Skeleton` and `Progress` stripe in the app permanently. Restarting
        // them instead of preserving them would be wrong in the smaller way —
        // every spinner in the window would jump back to 0° on a dark-mode
        // toggle.
        //
        // What the re-cascade keeps is the **clock**, and only the clock: as on
        // every cascade of an animated node (#766, #780, #781),
        // `start_animations` looks the rule up again (dropping the animation if
        // the new sheet no longer defines it — Chrome cancels it), re-extracts
        // the stops when the rule or their base-style inputs changed, and takes
        // the new `animation-duration` / `animation-delay`. Chrome 153,
        // measured under a seeked `currentTime`: a redefined `@keyframes` body
        // plays at once on the kept clock, a 10s → 20s duration keeps
        // `currentTime` and halves the progress, and an `em` stop follows the
        // new font-size.
        //
        // That also repairs what #747's restart walk does on this pass. The
        // walk runs on a shown panel's cascade, before its descendants', and
        // mints their entries from their pre-restyle `computed_style`; each
        // descendant's own cascade comes after it here — every node is
        // re-cascaded — and re-extracts the stops.
        // Clear roots to force full tree walk
        self.tree.invalidation.style_roots.clear();
        crate::node::invalidate_sibling_marks();
        self.tree.invalidation.full_style_walk = true;
        // Resolve styles using Stylo
        self.tree.invalidation.styles_dirty = true;
        self.resolve_styles();
        self.apply_stylo_styles_to_taffy();
        self.tree.animations.transitions_enabled = transitions_were_enabled;
        // Run the whole-document IFC setup pass: the new sheet can change any
        // element's `display` or `position`, which moves the formatting
        // structure. That pass re-shapes only the roots whose content
        // signature moved; a root whose typography moved was dropped by the
        // cascade above. Also set layout_dirty so resolve_layout doesn't
        // early-return before reaching the ifc_dirty branch.
        self.tree
            .request_full_ifc(crate::ifc_scope::IfcFullReason::Theme);
        self.tree.invalidation.layout_dirty = true;
    }

    /// Recompute styles recursively for a node and all its descendants.
    /// This is needed when a node is inserted into a new parent, as ancestor-based
    /// CSS selectors (like `.parent .child`) need to be re-evaluated with the new ancestor chain.
    /// Recompute Stylo styles for a node and all its descendants, then apply
    /// to Taffy. Called after bulk DOM operations to batch style resolution
    /// into a single pass.
    pub fn recompute_node_styles_recursive(&mut self, node_id: RawNodeId) {
        if !self.tree.nodes[node_id].is_element() {
            return;
        }

        // Invalidate cached Stylo data for this node and its descendants
        fn invalidate_recursive(tree: &mut NodeTree, node_id: RawNodeId) {
            tree.nodes[node_id].stylo_element_data.clear();
            let children = tree.nodes[node_id].children.clone();
            for &child_id in &children {
                invalidate_recursive(tree, child_id);
            }
        }
        invalidate_recursive(&mut self.tree, node_id);

        // Resolve styles using Stylo. Only the inserted subtree is cascaded on
        // the spot; whatever else is pending — above all the siblings an
        // insertion marks for a structural selector (`note_child_list_changed`)
        // — waits for the next `resolve_styles`, once per frame, as in a
        // browser. Resolving everything pending here made every insertion
        // re-cascade every marked sibling: building a 1000-row list under
        // `li:last-of-type` one row at a time was 36s instead of 57ms.
        self.tree.invalidation.styles_dirty = true;
        if !self.resolve_inserted_subtree(node_id) {
            self.tree.invalidation.style_roots.push(node_id);
            self.resolve_styles();
        }
        self.apply_stylo_styles_to_taffy();
        self.push_dirty_flags(
            node_id,
            DirtyFlags::STYLE | DirtyFlags::LAYOUT | DirtyFlags::PAINT,
        );
    }

    /// Where in `parent_id`'s **Taffy** child list a DOM child that now sits at
    /// DOM index `dom_index` belongs.
    ///
    /// This used to count preceding DOM siblings that merely *have* a
    /// `taffy_id`, which rests on a premise that is false three separate ways
    /// (#477): *a node's Taffy child list ≡ its DOM children that have a
    /// `taffy_id`, in DOM order*.
    ///
    /// 1. **The IFC detach.** `mark_inline_descendants` removes every inline
    ///    child of an IFC root from the root's Taffy list — and every
    ///    `display: none` child (#487) — but leaves their `taffy_id` set. An
    ///    all-inline container has DOM children with `taffy_id`s and an
    ///    **empty** Taffy list, so the old count overshot and Taffy refused the
    ///    insert outright.
    /// 2. **`display: contents` flattening.** `sync_display_contents` splices a
    ///    wrapper's grandchildren into the parent's list in the wrapper's own
    ///    place, so **one** DOM sibling contributes **zero or N** slots. The
    ///    old count was wrong in *both* directions here, and in the "N" one it
    ///    stayed in range — a silently misplaced box, not a refused insert, so
    ///    clamping alone would not have caught it.
    /// 3. **The #466 measure leaf.** A Taffy child of an IFC root with no DOM
    ///    identity at all, deliberately at index 0. Any DOM-derived count is
    ///    off by one against such a parent.
    ///
    /// So ask the truth instead. Walk the preceding DOM siblings backwards;
    /// the first one that has **anything attached** decides — the answer is one
    /// past the last slot that sibling occupies. A sibling's occupancy is its
    /// *contribution* ([`Self::collect_taffy_contribution`]), not its own id,
    /// because a spliced wrapper's slots are its descendants'. This is correct
    /// under all three gap sources without enumerating them: a detached sibling
    /// is simply absent from the list, a wrapper answers with its real ids, and
    /// the measure leaf — matching no DOM node's contribution — is skipped
    /// rather than miscounted.
    ///
    /// The result is **always in range**: it is either `0` or `pos + 1` for a
    /// `pos` that indexes the live list. Callers clamp anyway
    /// ([`RinchDocument::attach_taffy_child_at`]) so that the property is local
    /// rather than remote.
    ///
    /// One imprecision is deliberate, and it is about the measure leaf. When no
    /// preceding sibling is attached the answer is `0`, which puts the new box
    /// *ahead* of a leaf sitting in slot 0. The leaf stands in for inline
    /// content scattered through DOM order, so no single slot for it is right;
    /// the IFC canonicalization rebuilds the whole list leaf-first on the next
    /// `ifc_dirty` pass regardless (`ifc/`), and every mutation entry point
    /// sets that flag. Ordering against the leaf is therefore transient in a
    /// way that attachment is not.
    ///
    /// The **nearest** attached preceding sibling decides, not the furthest —
    /// i.e. this stops at the first hit rather than taking the maximum over
    /// every preceding sibling. The two agree whenever the Taffy list is in
    /// (flattened) DOM order, which every rebuild pass puts it in. They differ
    /// only on a list already out of order, where the maximum would land after
    /// *all* preceding siblings and this can land between two of them —
    /// neither is right, and the next rebuild overwrites both. Taking the
    /// maximum would cost a full scan of the preceding siblings on every
    /// insert, including the common append-to-a-long-list, so the cheap rule
    /// wins a choice between two guesses.
    pub(crate) fn compute_taffy_child_index(
        &self,
        parent_id: RawNodeId,
        dom_index: usize,
    ) -> usize {
        let Some(parent_taffy) = self.tree.taffy.taffy_of_node(parent_id) else {
            return 0;
        };
        let Ok(attached) = self.tree.taffy.children(parent_taffy) else {
            return 0;
        };
        // An empty list has exactly one valid index, and this is the common
        // case — every all-inline IFC root is here after the detach pass.
        if attached.is_empty() {
            return 0;
        }
        let children = &self.tree.nodes[parent_id].children;
        let mut contribution: Vec<taffy::NodeId> = Vec::new();
        for i in (0..dom_index.min(children.len())).rev() {
            contribution.clear();
            Self::collect_taffy_contribution(&self.tree, children[i], &mut contribution);
            // The *last* slot this sibling occupies. `max` rather than "the
            // position of the last contributed id" is **defensive, not
            // demonstrated**: the contribution is collected in DOM pre-order,
            // so the two agree unless the parent's attached list is itself out
            // of contribution order, and every rebuild pass writes flattened
            // DOM order. Swapping this for `.last()` survives the suite. Kept
            // because it costs nothing and is right under a list this function
            // did not produce.
            let last = contribution
                .iter()
                .filter_map(|id| attached.iter().position(|a| a == id))
                .max();
            if let Some(pos) = last {
                return pos + 1;
            }
        }
        0
    }
}
