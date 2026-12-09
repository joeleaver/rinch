//! `display: contents` splicing into the Taffy tree, and the box-tree walk
//! (`box_tree_parent` / `box_tree_children`) that sees anonymous block boxes.

use crate::RinchDocument;
use crate::node::RawNodeId;

impl RinchDocument {
    /// Handle display:contents nodes by reparenting their taffy children
    /// to the nearest non-display-contents ancestor in the taffy tree.
    ///
    /// This function is **idempotent**: it rebuilds the taffy children list from
    /// the DOM structure each time, so calling it multiple times produces the
    /// same result. Nested display:contents (e.g. from `else if` chains) are
    /// handled by recursively flattening.
    ///
    /// A parent is rebuilt when its contents-descendant status changed in
    /// **either direction** (#520): entering (a child now computes `Contents`)
    /// or leaving (a child a previous pass spliced no longer does —
    /// `Node::contents_spliced`). A departed wrapper additionally gets its own
    /// Taffy child list rebuilt, because the splice moved its children's Taffy
    /// ids into the ancestor's list and nothing else gives them back.
    ///
    /// With a `scope` (`crate::ifc_scope`), only the wrappers in the scope's
    /// regions are looked at. A `display: contents` wrapper is never a
    /// formatting container, so every wrapper whose splice could have moved —
    /// its children changed, it moved, it crossed into or out of `contents` —
    /// is in the region of a container of the scope, and so is the ancestor
    /// that holds its splice. Everything else keeps its splice, and the rows
    /// that hold one are not dirtied (they used to be: every wrapper in the
    /// document was re-spliced, with a `set_children` and a `mark_dirty` per
    /// child, on every structural change).
    pub(crate) fn sync_display_contents(&mut self, scope: Option<&crate::ifc_scope::IfcScope>) {
        use crate::computed_style::values::DisplayValue;

        // Find all display:contents nodes and their nearest non-contents ancestors.
        // We rebuild the taffy children of each affected ancestor from scratch.
        //
        // The check uses the resolved `computed_style.display`, not the raw inline
        // `style` attribute, so that `display: contents` set via a CSS class (e.g.
        // `.rinch-context-menu { display: contents }`) is treated the same as the
        // inline form. Without this, class-based contents elements stay in the
        // Taffy tree as ordinary boxes and trap their children inside a 0×0 (or
        // 2×2 text-sized) parent — see issue #25.
        let mut affected_parents: Vec<RawNodeId> = Vec::new();
        let mut all_contents_nodes: Vec<RawNodeId> = Vec::new();
        // Nodes a previous pass spliced as `display: contents` that no longer
        // compute `Contents` (#520): the wrapper's box must come back and its
        // children must stop contributing to the flattening ancestor.
        let mut departed_nodes: Vec<RawNodeId> = Vec::new();

        let candidates: Vec<RawNodeId> = match scope {
            None => self.tree.nodes.iter().map(|(id, _)| id).collect(),
            // Ascending, as the slab walk visits them. Order matters here and
            // should not: a wrapper's splice reads `contributes_in_flow_block`
            // from the *previous* pass (this runs before it is recomputed), so
            // an element that just stopped being a flex container can read as a
            // split inline and have its children flattened into the ancestor
            // — and it is the order in which the affected parents are rebuilt
            // that decides whether its own list gets them back. The scope's
            // set iterates in hash order; the whole-document pass in id order.
            // (Found by the random differential, which tripped over exactly
            // that and orphaned a text node.)
            Some(scope) => {
                let mut v: Vec<RawNodeId> = scope.nodes.iter().copied().collect();
                v.sort_unstable();
                v
            }
        };
        for id in candidates {
            let Some(node) = self.tree.nodes.get(id) else {
                continue;
            };
            // This pass maintains the DOM flattening of **author** wrappers,
            // and asking an anonymous block box which wrapper holds it is not
            // an unanswerable question — it is the wrong one (#566). Its Taffy
            // attachment is `create_anonymous_block_boxes`' own job, rebuilt
            // explicitly there. Same guard, same reason, as the one in that
            // function's own scan.
            //
            // The guard holds for **both** shapes this design has had, by two
            // different mechanisms, which is why it keys on
            // `is_anonymous_block_box` and not on either of them: with an
            // earlier `parent: None` the walk terminated immediately and
            // recorded nothing; with `parent = Some(container)`, which is what
            // it does now, the walk *succeeds* and double-adds the container to
            // `affected_parents`.
            //
            // **Defence, not a fix, and that is measured**: the mutant that
            // deletes it survives the entire workspace. I predicted the
            // opposite in the design audit ("a real regression if left alone")
            // and was wrong.
            //
            // Read that survival precisely, because it is weaker than it
            // looks. What is established is the **absence of a distinguishing
            // fixture**, not a demonstration that the guard is inert. The
            // account I have for why — a box reaches the `is_contents` arm
            // only by inheriting `display: contents` from a boxless container,
            // and in that state the collector flattens it to its run so
            // nothing consults its Taffy node — is an argument, and the
            // suite's silence is consistent with it being wrong in a shape
            // nobody has written down. The guard stays because it is cheap and
            // because that argument is the only thing standing between the
            // double-add and a `parents_affected` list with a duplicate in it.
            if node.is_anonymous_block_box {
                continue;
            }
            let is_contents = node.computed_style.display == DisplayValue::Contents;
            if is_contents {
                all_contents_nodes.push(id);
            } else if node.contents_spliced {
                departed_nodes.push(id);
            } else {
                continue;
            }

            // Walk up to find nearest non-display-contents ancestor. For a
            // departed node this is the ancestor still holding the splice (or
            // about to hold the wrapper's own box) — it needs the same rebuild
            // a current contents node's ancestor does.
            let mut ancestor = node.parent;
            while let Some(anc_id) = ancestor {
                let anc_is_contents =
                    self.tree.nodes[anc_id].computed_style.display == DisplayValue::Contents;
                if !anc_is_contents {
                    if !affected_parents.contains(&anc_id) {
                        affected_parents.push(anc_id);
                    }
                    break;
                }
                ancestor = self.tree.nodes[anc_id].parent;
            }
        }

        // Rebuild each departed wrapper's own Taffy child list (#520). Taffy's
        // `set_children` removes each adopted child from its previous parent,
        // so this both restores the wrapper's box contents and pulls the
        // spliced ids out of whatever list still holds them — including a
        // parent the wrapper was already detached from (a toggle followed by a
        // removal before any layout pass), which the affected-parents rebuild
        // below cannot reach because a detached wrapper has no ancestors.
        for &node_id in &departed_nodes {
            self.tree.nodes[node_id].contents_spliced = false;
            let node_taffy = match self.tree.taffy.taffy_of_node(node_id) {
                Some(t) => t,
                None => continue,
            };
            let new_children = Self::collect_effective_taffy_children(&self.tree, node_id);
            let _ = self.tree.taffy.set_children(node_taffy, &new_children);
            for &child_taffy in &new_children {
                let _ = self.tree.taffy.mark_dirty(child_taffy);
            }
            let _ = self.tree.taffy.mark_dirty(node_taffy);
        }

        // For each affected parent, rebuild its taffy children by flattening
        // display:contents nodes recursively.
        let mut any_rebuilt = false;
        for parent_id in &affected_parents {
            let parent_taffy = match self.tree.taffy.taffy_of_node(*parent_id) {
                Some(t) => t,
                None => continue,
            };

            let new_children = Self::collect_effective_taffy_children(&self.tree, *parent_id);
            // A child list the splice leaves as it was is not touched (#2136).
            // A scoped structural pass reaches every wrapper in its
            // containers' regions — a grid built by a keyed `for` holds one
            // `display: contents` wrapper per item — and rebuilding the list
            // and dirtying every item for each of them cleared the Taffy cache
            // of all 430 cards of a grid whenever anything moved in it, so the
            // next compute measured every card's text again (10,892 shapes
            // for one re-appended wrapper).
            let old_children: Vec<taffy::NodeId> =
                self.tree.taffy.children(parent_taffy).unwrap_or_default();
            if old_children == new_children {
                // The parent itself is still dirtied (review of #2142): a
                // container whose only content is inline content inside a
                // wrapper is an IFC root, whose Taffy child list is empty
                // before and after that content goes, and `set_children` was
                // the only thing that marked it — a `div` > wrapper > `span`
                // kept the span's line after the span left. Its children's
                // caches are what this keeps.
                let _ = self.tree.taffy.mark_dirty(parent_taffy);
                continue;
            }
            any_rebuilt = true;
            let _ = self.tree.taffy.set_children(parent_taffy, &new_children);

            // Mark a child that was not in this list dirty, so its own cache
            // is cleared (it may have entries from its old position under
            // another parent). One that stays — reordered or not — keeps its
            // cache: Taffy keys an entry on the inputs its parent passes, not
            // on where it sits, and the parent itself is dirtied by
            // `set_children`.
            let old: std::collections::HashSet<taffy::NodeId> = old_children.into_iter().collect();
            for &child_taffy in &new_children {
                if !old.contains(&child_taffy) {
                    let _ = self.tree.taffy.mark_dirty(child_taffy);
                }
            }
        }

        // Force the root Taffy node dirty to guarantee a full recompute.
        // Taffy's mark_dirty propagation stops at already-empty ancestors,
        // which can leave stale cached layouts when available space hasn't
        // changed but children have been swapped.
        if any_rebuilt || !departed_nodes.is_empty() {
            if let Some(root_taffy) = self.tree.taffy.taffy_of_node(self.tree.root_id) {
                let _ = self.tree.taffy.mark_dirty(root_taffy);
            }
        }

        // Set all display:contents nodes' taffy to display:none so they don't
        // participate in layout themselves. `contents_spliced` records that
        // this pass owns the node's Taffy contribution, so a later pass (or a
        // detach path) can tell a healed wrapper from a stale-spliced one.
        for node_id in all_contents_nodes {
            self.tree.nodes[node_id].contents_spliced = true;
            if let Some(node_taffy) = self.tree.taffy.taffy_of_node(node_id) {
                let _ = self
                    .tree
                    .taffy
                    .set_base_style(node_taffy, crate::node::display_contents_taffy_style());
            }
        }
    }

    /// `node_id`'s parent as the **box tree** sees it — the companion to
    /// [`Self::box_tree_children`], and required by exactly the same rule
    /// (#566).
    ///
    /// A run's member has the anonymous box as its box-tree parent even though
    /// its DOM parent is the container. The box's own parent needs no
    /// correction — it keeps a real upward edge to its container and is merely
    /// absent from that container's `children`.
    ///
    /// **Every coordinate accumulation that walks upward must use this.** A
    /// member's `layout` is positioned by the IFC *relative to the box*, so a
    /// parent-chain sum that steps straight to the container drops the box's
    /// own offset — the run lands at the container's origin instead of the
    /// run's. That is invisible for a document's first run, whose box is at
    /// `y = 0`, and wrong for every one after it: it was found by a focus test
    /// clicking a toolbar `<input>` and hitting the node above it.
    pub fn box_tree_parent(
        nodes: &crate::node_slab::NodeSlab,
        node_id: RawNodeId,
    ) -> Option<RawNodeId> {
        nodes.get_live(node_id)?.box_tree_parent()
    }

    /// `node_id`'s children as the **box tree** sees them: its DOM children,
    /// with each inline run replaced — at the position of its first member — by
    /// the anonymous block box that stands for it (#566).
    ///
    /// # Why this exists
    ///
    /// There are two trees here and they are not the same tree. The **element**
    /// tree is the author's: it is what `parent`/`children` hold, what CSS
    /// inheritance and selector matching walk, and what `insert_before` and
    /// `next_sibling` answer from. The **box** tree is what gets laid out and
    /// painted, and it contains anonymous block boxes, which are not elements
    /// (CSS 2.1 §9.2.1.1).
    ///
    /// This engine used to conflate them by putting the box *in* `children` and
    /// reparenting the run into it. That is #566, #579 and the inheritance
    /// defect, all three: every single-level read of the element tree got the
    /// box where the container should be. The box is now outside the element
    /// tree entirely, and **this function is the only place the two trees are
    /// reconciled**.
    ///
    /// # Everything that walks boxes must come through here
    ///
    /// Paint's descent, hit testing, the stacking sequence, `layer_bounds`, the
    /// viewport-hole walk and `Self::collect_effective_taffy_children` all
    /// used to walk `node.children` directly and get the box for free. They no
    /// longer can. Routing them through one function rather than open-coding
    /// the interleave six times is deliberate: four sites disagreeing about
    /// "does this node clip" produced #324, and four disagreeing about "what
    /// are this node's Taffy children" produced #476. **A new question with six
    /// consumers gets one answer, not six.**
    ///
    /// # The rule, and why a run is not a contiguous range
    ///
    /// A member carries [`crate::node::Node::run_box`]. The first member of a
    /// run yields its box; later members of the *same* box yield nothing. It is
    /// written that way rather than as "replace a contiguous slice" because a
    /// run is **not** contiguous in `children`: an out-of-flow or `display:
    /// none` child sits inside one without joining it (#406, #366), so
    /// `text <abs/> text` is one run with a non-member between its members.
    ///
    /// **Borrows** for the overwhelmingly common case of a node with no run
    /// among its children, so the per-frame walks that call it pay nothing.
    pub fn box_tree_children(
        nodes: &crate::node_slab::NodeSlab,
        node_id: RawNodeId,
    ) -> std::borrow::Cow<'_, [RawNodeId]> {
        use std::borrow::Cow;
        let Some(node) = nodes.get_live(node_id) else {
            return Cow::Borrowed(&[]);
        };
        // An anonymous box's box-tree children **are** its run, verbatim — no
        // substitution, or every member would be replaced by the box that owns
        // it and the walk would name itself.
        //
        // This is reached wherever something descends into a box: the collector
        // does when the box computes `display: contents` (which it inherits
        // from a boxless container, and which this design deliberately does not
        // change — that is #568's business, not #566's), and paint does on the
        // same path. Returning `children` there — empty, since the run is not
        // adopted — would drop the whole run from layout and from paint.
        if node.is_anonymous_block_box {
            return Cow::Borrowed(&node.run_members);
        }
        // **Borrow unless a run is actually present, and decide that in O(1).**
        // These walks run per node per frame — paint's descent, the stacking
        // sequence, `layer_bounds`, every Taffy rebuild — and mixed-content
        // containers are a small minority of nodes. The allocation this avoids
        // is the part that matters; the *scan* it also avoids — an earlier form
        // asked every child whether it carried a `run_box` — measured as
        // nothing, so `run_boxes.is_empty()` is a structural bound rather than
        // a speedup. That field is here for invariant A (see its own doc).
        //
        // **A split inline has to be flattened whether or not a run exists**
        // (#513). `<a><div>card</div></a>` — the commonest real shape, a block
        // link — holds no inline content at all, so `has_inline` is false, no
        // anonymous box is minted, and `run_boxes` stays empty. Returning
        // `children` there would put the `<a>`'s own box back in the box tree
        // and leave the block inside it exactly as orphaned as before the fix.
        // So the borrow is conditional on both, and the extra test is the same
        // per-child scan the comment above records as measuring at nothing.
        //
        // **And whenever a hoisted out-of-flow box is involved** (#591): a child
        // that hosts one (`hosts_hoisted_out_of_flow`) must have the box emitted
        // after it, and a child that *is* one (`hoisted_out_of_flow_to`) must be
        // omitted — this node is the inline element or wrapper the box sits in,
        // and the box is its host's. Both are one bit per child.
        if node.run_boxes.is_empty()
            && !node.children.iter().any(|&c| {
                nodes.get_live(c).is_some_and(|child| {
                    child.is_split_inline()
                        || child.hosts_hoisted_out_of_flow
                        || child.hoisted_out_of_flow_to().is_some()
                })
            })
        {
            return Cow::Borrowed(&node.children);
        }

        // **The units, not the children** (#568). A run is grouped over the
        // container's *flattened* child list, so a member may live behind a
        // `display: contents` wrapper and not appear in `children` at all —
        // iterating `children` would then find no member, emit no box, and drop
        // a whole run out of the box tree.
        //
        // **Three sites read this list and all three call the same function.**
        // `create_anonymous_block_boxes` groups runs out of it, this emits the
        // boxes into it, and `RinchDocument::run_bookkeeping_violations` checks
        // that every member is still a unit of it. They are one authority
        // rather than three spellings kept in step, because #518, #476 and #568
        // were each *two sites asking one question two ways*. If you change what
        // a unit is, those are the two that move with this one — and the third
        // is the one that fails loudly if they drift, which is why it asks
        // membership of this very list rather than some property a member
        // happens to have.
        //
        // A wrapper that survives as one unit is a run member itself and is
        // replaced by its box like any other; a wrapper that was broken up
        // vanishes here exactly as it does from the Taffy child list, since it
        // generates no box (CSS 2.1 §9.2.1.1) — its units stand in its place.
        let mut units: Vec<RawNodeId> = Vec::new();
        Self::collect_run_units(nodes, node_id, &mut units);

        let mut out: Vec<RawNodeId> = Vec::with_capacity(units.len());
        // A run is **not** contiguous in this list either: a comment or a
        // `display: none` child sits between two members of one run, so the box
        // must be emitted once for the whole run rather than once per
        // maximal stretch. Resetting on a non-member emits it twice and Taffy
        // panics on the duplicate in `set_children`.
        let mut last_box: Option<RawNodeId> = None;
        for unit in units {
            match nodes.get_live(unit).and_then(|c| c.run_box) {
                Some(b) => {
                    if last_box != Some(b) {
                        out.push(b);
                        last_box = Some(b);
                    }
                }
                None => out.push(unit),
            }
        }
        Cow::Owned(out)
    }
}
