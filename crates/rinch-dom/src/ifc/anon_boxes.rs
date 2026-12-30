//! Anonymous block boxes and IFC measure leaves: cleanup, retirement, run units and hoisted out-of-
//! flow boxes.

use super::*;

/// An anonymous block box `cleanup_anonymous_block_boxes` took out of its
/// container but kept in the slab, with the run it was minted for (#964).
/// `create_anonymous_block_boxes` mints that run's box into it, or frees it.
pub(crate) struct RetiredAnonBox {
    pub(super) id: RawNodeId,
    parent: RawNodeId,
    run_members: crate::node::ChildList,
}

/// The boxes one pass retired, found by the first member of their run — a
/// node is a member of one run at most, so the key names one box — so that
/// matching every run of a document to its old box is linear in the runs, not
/// quadratic. A box whose run lost every member (they all moved away) can match
/// nothing and waits in `unmatched` to be freed.
#[derive(Default)]
pub(crate) struct RetiredAnonBoxes {
    by_first_member: HashMap<RawNodeId, RetiredAnonBox>,
    unmatched: Vec<RetiredAnonBox>,
}

impl RetiredAnonBoxes {
    fn push(&mut self, r: RetiredAnonBox) {
        match r.run_members.first() {
            Some(&first) => {
                if let Some(other) = self.by_first_member.insert(first, r) {
                    self.unmatched.push(other);
                }
            }
            None => self.unmatched.push(r),
        }
    }

    /// The box retired from `parent` for exactly `run`, if there is one.
    pub(super) fn take(&mut self, parent: RawNodeId, run: &[RawNodeId]) -> Option<RetiredAnonBox> {
        let first = *run.first()?;
        let r = self.by_first_member.get(&first)?;
        if r.parent != parent || *r.run_members != *run {
            return None;
        }
        self.by_first_member.remove(&first)
    }

    fn into_boxes(self) -> impl Iterator<Item = RetiredAnonBox> {
        self.by_first_member.into_values().chain(self.unmatched)
    }
}

impl RinchDocument {
    /// Drop the previous layout pass's anonymous block boxes.
    ///
    /// Since #566 this is a **drop**, not a dissolve: the boxes were never in
    /// the DOM tree and nothing was ever reparented, so there is nothing to put
    /// back. What used to live here — finding the box in its parent's
    /// `children`, removing it, re-inserting its adopted children at recorded
    /// slots, and the `AdoptedChild { child, origin, prev, index }` record that
    /// made those slots survive a document mutated between passes — existed
    /// only to undo a move that no longer happens.
    ///
    /// It is now the same shape as [`Self::cleanup_ifc_measure_leaves`]: forget
    /// the Taffy node, forget the slab entry, and rebuild whatever list held it.
    ///
    /// With a `scope` (a scoped pass, `crate::ifc_scope`), only the boxes the
    /// scope's containers hold are removed — plus any **orphan**: a box whose
    /// container has left the slab or no longer lists it, which a freed subtree
    /// (`set_inner_html`) leaves behind and which no container in any scope
    /// would ever reach again.
    ///
    /// **A box whose container still lists it is retired, not freed** (#964):
    /// it keeps its slab entry, its paint layout and its measured sizes (with
    /// the content signature), and is handed back in [`RetiredAnonBoxes`] for
    /// `create_anonymous_block_boxes` to mint the same run's box into. A
    /// whole-document pass re-mints every box in the document whatever changed
    /// (a theme change), and a scoped pass every box of its containers; freeing
    /// them re-shaped each box's text, because both the paint layout and the
    /// cached measures (with the content signature `refresh_ifc_signatures`
    /// compares) went with the box. An orphan is freed as before.
    pub(super) fn cleanup_anonymous_block_boxes(
        &mut self,
        scope: Option<&crate::ifc_scope::IfcScope>,
    ) -> RetiredAnonBoxes {
        let all = std::mem::take(&mut self.tree.blocks.anonymous_block_boxes);
        let anon_ids = match scope {
            None => all,
            Some(scope) => {
                let nodes = &self.tree.nodes;
                let (go, keep): (Vec<RawNodeId>, Vec<RawNodeId>) =
                    all.into_iter().partition(|&b| {
                        let Some(anon) = nodes.get(b) else {
                            return true;
                        };
                        let Some(p) = anon.parent else { return true };
                        scope.rootable.contains(&p)
                            || nodes
                                .get_live(p)
                                .is_none_or(|pn| !pn.run_boxes.contains(&b))
                    });
                self.tree.blocks.anonymous_block_boxes = keep;
                go
            }
        };
        let mut retired = RetiredAnonBoxes::default();
        if anon_ids.is_empty() {
            return retired;
        }

        // The containers whose Taffy child lists held these boxes — read from
        // the box's own `parent`, which it keeps (see
        // `create_anonymous_block_boxes`).
        let mut parents_affected: Vec<RawNodeId> = Vec::new();
        for &anon_id in &anon_ids {
            let Some(anon) = self.tree.nodes.get(anon_id) else {
                continue;
            };
            let members = anon.run_members.clone();
            // Listed by a live container: retired for the run's next box.
            let listed_by = anon.parent.filter(|&p| {
                self.tree
                    .nodes
                    .get(p)
                    .is_some_and(|pn| pn.run_boxes.contains(&anon_id))
            });
            if let Some(p) = listed_by
                && !parents_affected.contains(&p)
            {
                parents_affected.push(p);
            }
            for m in members {
                // Only a member that still names this box: a freed member's
                // slab id can have been handed to an unrelated node since.
                if let Some(member) = self.tree.nodes.get_mut(m)
                    && member.run_box == Some(anon_id)
                {
                    member.run_box = None;
                    member.ifc_root = None;
                }
            }

            // Remove anonymous Taffy node (children are detached, not deleted)
            if let Some(anon_taffy) = self.tree.taffy.taffy_of_node(anon_id) {
                let _ = self.tree.taffy.remove(anon_taffy);
            }

            if let Some(parent) = listed_by {
                // Retired: the entry stays, inert — no parent, no run, no Taffy
                // node — so its id is not handed to anything else before
                // `create_anonymous_block_boxes` decides whether the run is
                // still there. Its measured sizes stay in the cache under the
                // same id.
                let node = &mut self.tree.nodes[anon_id];
                node.parent = None;
                node.set_rare_layout(|r| &mut r.run_out_of_flow, Vec::new());
                retired.push(RetiredAnonBox {
                    id: anon_id,
                    parent,
                    run_members: std::mem::take(&mut node.run_members),
                });
                continue;
            }

            // Remove anonymous DOM node from slab
            self.tree.nodes.remove(anon_id);
            // Nor may the scroll ranges' kept walks keep its record (#2054).
            self.tree.out_of_flow.deep_overflow.forget_freed(&[anon_id]);
            // And its measured sizes, for `remove_subtree`'s reason: the slab
            // recycles the id, and the box minted next — very often for the
            // same run, so with the same content signature — would otherwise
            // be answered sizes measured under the old box's inherited style.
            // (A box keeps its container's typography, and a restyle of the
            // container after a move reaches no root the members name: the
            // move cleared their marks. Found by the scoped pass's random
            // differential; the whole-document pass hid it by re-minting every
            // box in a different id order.)
            self.tree.ifc.ifc_measure_cache.remove(&anon_id);
        }

        // Rebuild each affected parent's Taffy children through the one
        // authority for that list — `collect_effective_taffy_children` (#476,
        // #566).
        for parent_id in parents_affected {
            // Cleared with the boxes it listed: every one of them has just
            // been removed from the slab, so leaving the list populated would
            // point invariant C at freed indices — and send
            // `box_tree_children` down the substituting path for a container
            // with nothing to substitute.
            if let Some(p) = self.tree.nodes.get_live_mut(parent_id) {
                p.run_boxes.clear();
            }
            self.rebuild_effective_taffy_children(parent_id);
        }
        retired
    }

    /// Free the retired boxes `create_anonymous_block_boxes` did not mint a run
    /// into: their run is gone, or has changed.
    pub(super) fn free_retired_anonymous_boxes(&mut self, retired: RetiredAnonBoxes) {
        for retired in retired.into_boxes() {
            self.record_pixels_of_retired_box(&retired);
            let id = retired.id;
            self.tree.nodes.remove(id);
            // `remove_subtree`'s reason, as for a freed box above: the slab
            // recycles the id.
            self.tree.ifc.ifc_measure_cache.remove(&id);
            self.tree.out_of_flow.deep_overflow.forget_freed(&[id]);
        }
    }

    /// Record what a retired box about to be freed was painted with: its lines,
    /// and the boxes on them, which were placed from it. Like a move to another
    /// parent (`record_pixels_left_by_move`), and for its reason: its old
    /// place is known for the last time.
    fn record_pixels_of_retired_box(&mut self, retired: &RetiredAnonBox) {
        let id = retired.id;
        if !self.tree.contains(retired.parent)
            || self.tree.get(id).is_none_or(|n| n.painted.is_none())
        {
            return;
        }
        self.tree.nodes[id].parent = Some(retired.parent);
        for &member in &retired.run_members {
            // A box: a text node's pixels are the lines', recorded below. One
            // freed or removed since was recorded then, and has no painted
            // state.
            let Some(node) = self.tree.nodes.get_live_mut(member) else {
                continue;
            };
            if !node.is_element() || node.painted.is_none() {
                continue;
            }
            let now = node.run_box.replace(id);
            self.mark_subtree_paint_dirty_below(member);
            self.tree.nodes[member].run_box = now;
            self.mark_subtree_paint_dirty_ids(member);
        }
        self.mark_subtree_paint_dirty_below(id);
        self.tree.nodes[id].parent = None;
    }

    /// Rebuild `node_id`'s Taffy child list — and, when it is a boxless
    /// `display: contents` element, the list of whatever actually holds its
    /// boxes — from the one authority for that list (#476).
    ///
    /// See [`Self::collect_effective_taffy_children`] (the order) and
    /// [`Self::taffy_child_list_owners`] (whose list, and why bottom-up).
    pub(super) fn rebuild_effective_taffy_children(&mut self, node_id: RawNodeId) {
        for owner in Self::taffy_child_list_owners(&self.tree.nodes, node_id) {
            let Some(owner_taffy) = self.tree.taffy.taffy_of_node(owner) else {
                continue;
            };
            let children = Self::collect_effective_taffy_children(&self.tree, owner);
            let _ = self.tree.taffy.set_children(owner_taffy, &children);
        }
    }

    /// Remove the previous pass's IFC measure leaves (#466).
    ///
    /// A measure leaf is a Taffy-only node — no DOM identity: its context
    /// names its root, whose own Taffy node it is not
    /// ([`crate::node::dom_node_of`]) — created by [`Self::setup_inline_formatting_contexts`] for
    /// an IFC root whose out-of-flow children stay attached. Like anonymous
    /// block boxes they are recreated from scratch each `ifc_dirty` pass, so
    /// this runs first and unconditionally. `taffy.remove` detaches the leaf
    /// from its parent whether or not it is still attached (an interim
    /// `sync_display_contents` rebuild may already have dropped it).
    ///
    /// With a `scope`, only the leaves of roots in it — and of roots that have
    /// left the slab — are removed.
    pub(super) fn cleanup_ifc_measure_leaves(
        &mut self,
        scope: Option<&crate::ifc_scope::IfcScope>,
    ) {
        let nodes = &self.tree.nodes;
        let roots: Vec<RawNodeId> = self
            .tree
            .taffy
            .measure_leaf_roots()
            .filter(|r| scope.is_none_or(|s| s.rootable.contains(r)) || !nodes.contains(*r))
            .collect();
        for root_id in roots {
            if let Some(leaf) = self.tree.taffy.measure_leaf_of(root_id) {
                let _ = self.tree.taffy.remove(leaf);
            }
            // `remove` does not dirty the old parent. The mutation that made
            // this pass run usually did, but mark it explicitly so a container
            // that stops being an IFC root altogether cannot serve a cached
            // layout that still includes the removed leaf's height.
            if let Some(root_taffy) = self.tree.taffy.taffy_of_node(root_id) {
                let _ = self.tree.taffy.mark_dirty(root_taffy);
            }
        }
    }

    /// Mark an IFC root's measure leaf dirty in Taffy, if it has one (#466).
    ///
    /// Taffy caches layout per node and `mark_dirty` propagates *up* toward
    /// the root — so marking the IFC root's own Taffy node does **not**
    /// invalidate the measure cached on its child leaf: the stale measure
    /// would be served straight back on the next compute, and a text edit in a
    /// `text + absolute` container would never change the container's height.
    /// Every site that marks an IFC root's Taffy node dirty to force a
    /// re-measure must call this beside it. (Marking the leaf also dirties the
    /// root — propagation is upward — but the sites keep their own root mark:
    /// most roots have no leaf.)
    pub(crate) fn mark_ifc_measure_dirty(&mut self, root_id: RawNodeId) {
        if let Some(leaf) = self.tree.taffy.measure_leaf_of(root_id) {
            let _ = self.tree.taffy.mark_dirty(leaf);
        }
    }

    /// Collect `node_id`'s children as **run units**: the boxes it actually
    /// holds, with every `display: contents` child replaced by what it stands
    /// for, recursively.
    ///
    /// This is [`crate::RinchDocument::collect_effective_taffy_children`]'s
    /// question asked in DOM ids, and — since #568 landed on #566's redesign —
    /// asked the *same way*. That function attaches boxes and flattens
    /// unconditionally; so does this one.
    ///
    /// **A unit is therefore never a `Contents` node**, by construction: a
    /// wrapper is recursed into, never pushed. Consumers rely on that rather
    /// than re-testing for it.
    ///
    /// # It used to keep a wrapper whole, and that rule is gone
    ///
    /// A wrapper an inline run would have taken *all* of used to be pushed
    /// whole rather than flattened, so a run moved "the shallowest node
    /// standing for exactly its content, and no deeper". **That was #566's
    /// ground**: grouping ended in reparenting the DOM, so flattening every
    /// wrapper would have adopted content out of a node the author wrote, one
    /// level further from anything they could see, and `insert_before(wrapper,
    /// new, adopted)` could not then find its reference node.
    ///
    /// Since #566 a run is *recorded*, never reparented, and the rule went on
    /// three independent grounds rather than one:
    ///
    ///  1. **Its measurement no longer reproduces.** The number that justified
    ///     it — insert a block into a wrapper before its text, one pass later —
    ///     was `y = 7` kept whole against `y = 27` flattened. It is now `y = 7`
    ///     **either way**, because the adoption that produced the divergence is
    ///     gone.
    ///  2. **CSS points the other way.** A `display: contents` element
    ///     generates no box (CSS 2.1 §9.2.1.1), so the inline-level boxes in a
    ///     run *are* the wrapper's children. Flattening is the faithful
    ///     spelling; keeping whole was the workaround.
    ///  3. **Nothing else could observe it.** With the rule disabled the whole
    ///     suite passed except the single test written to watch it, and the
    ///     acceptance matrix stayed at 13/13.
    ///
    /// It cost ~60 lines of three-condition logic carrying a warning about not
    /// adding a fourth. Two of those conditions had already lost their only
    /// witnesses to #566, because the witnesses asserted DOM parentage and
    /// nothing is reparented any more.
    ///
    /// **This list has three readers and they are one authority.** The
    /// classification below groups runs out of it,
    /// [`crate::RinchDocument::box_tree_children`] emits the boxes into it, and
    /// [`crate::RinchDocument::run_bookkeeping_violations`] checks that every
    /// member is still a unit of it. Change what a unit is and all three move
    /// together — the third exists to say so out loud if they ever do not.
    pub(crate) fn collect_run_units(
        nodes: &crate::node_slab::NodeSlab,
        node_id: RawNodeId,
        out: &mut Vec<RawNodeId>,
    ) {
        Self::collect_run_units_for(nodes, node_id, node_id, out);
    }

    /// [`Self::collect_run_units`] with the **owner** threaded through the
    /// recursion: the container whose list is being built, which a recursion
    /// into a `display: contents` wrapper or a split inline must not lose sight
    /// of, because a hoisted out-of-flow box (#591) is a unit of exactly one
    /// owner and is recognised by comparing `hoisted_out_of_flow_to` with it.
    fn collect_run_units_for(
        nodes: &crate::node_slab::NodeSlab,
        node_id: RawNodeId,
        owner: RawNodeId,
        out: &mut Vec<RawNodeId>,
    ) {
        let Some(node) = nodes.get(node_id) else {
            return;
        };
        for &child_id in &node.children {
            let Some(child) = nodes.get_live(child_id) else {
                continue;
            };
            // A hoisted out-of-flow box is a unit of its **host** and of nothing
            // else (#591): when this walk is building some other node's list —
            // the inline element the box sits in, or a wrapper under it — the
            // box is not this node's child in the box tree. Its host's walk
            // picks it up below, right after the inline element.
            if child
                .hoisted_out_of_flow_to()
                .is_some_and(|host| host != owner)
            {
                continue;
            }
            // Two kinds of child contribute their children's boxes rather than
            // one of their own, and both are recursed into rather than pushed:
            //
            //  * a `display: contents` wrapper, which generates no box at all;
            //  * a **split inline** (#513) — a `display: inline` element holding
            //    an in-flow block-level box, which CSS 2.1 §9.2.1.1 breaks
            //    around that box. Its pieces are this container's boxes, so the
            //    anonymous block boxes are minted *here* and the block becomes
            //    their sibling, which is the whole of #513's fix.
            //
            // **A unit is therefore never either of those**, by construction,
            // and the consumers below rely on that rather than re-testing.
            if child.inline_flow_role() == InlineFlowRole::Contents || child.is_split_inline() {
                Self::collect_run_units_for(nodes, child_id, owner, out);
            } else {
                out.push(child_id);
                // A third kind contributes **one** box of its own plus some of
                // its descendants' (#591): a non-atomic `display: inline`
                // element holding an out-of-flow box. CSS 2.1 §9.4.2 says the
                // box neither breaks the inline formatting context nor splits
                // the inline — so the inline stays one unit, flowed whole by
                // the IFC — and the box, which the IFC does not lay out and
                // which would otherwise leave the Taffy tree with the detached
                // inline, is a unit of this owner in its own right, emitted
                // right after the inline it sits in. It joins no run and ends
                // none (#406), so the run grouping is untouched.
                if child.hosts_hoisted_out_of_flow
                    && child.is_element()
                    && child.display_mode == DisplayMode::Inline
                {
                    Self::collect_hoisted_out_of_flow(nodes, child_id, owner, out);
                }
            }
        }
    }

    /// The out-of-flow boxes beneath the non-atomic inline element `inline_id`
    /// that are hoisted to `owner` (#591), in DOM order — walking through
    /// nested non-atomic inlines and `display: contents` wrappers, and only
    /// where `hosts_hoisted_out_of_flow` says there is something to find.
    fn collect_hoisted_out_of_flow(
        nodes: &crate::node_slab::NodeSlab,
        inline_id: RawNodeId,
        owner: RawNodeId,
        out: &mut Vec<RawNodeId>,
    ) {
        let Some(node) = nodes.get(inline_id) else {
            return;
        };
        for &child_id in &node.children {
            let Some(child) = nodes.get_live(child_id) else {
                continue;
            };
            if child.hoisted_out_of_flow_to() == Some(owner) {
                out.push(child_id);
            } else if child.hosts_hoisted_out_of_flow
                && (child.inline_flow_role() == InlineFlowRole::Contents
                    || (child.is_element() && child.display_mode == DisplayMode::Inline))
            {
                Self::collect_hoisted_out_of_flow(nodes, child_id, owner, out);
            }
        }
    }
}
