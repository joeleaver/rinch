//! Which boxes contribute in-flow blocks, and re-homing hoisted out-of-flow boxes.

use super::*;

impl RinchDocument {
    /// Recompute [`Node::contributes_in_flow_block`] for every node, bottom-up
    /// in one pass (#513).
    ///
    /// The field's own doc carries the rule; this is where it is applied. Three
    /// things about the shape of the pass:
    ///
    /// **It runs first, before every other pass in the `ifc_dirty` block.** The
    /// field is read by `collect_run_units` and therefore by
    /// `box_tree_children` and `collect_effective_taffy_children` — which
    /// `sync_display_contents` and `cleanup_anonymous_block_boxes` both call. A
    /// pass reading a *previous* pass's value would rebuild a Taffy child list
    /// from a classification the rest of this pass is about to contradict, and
    /// the list nothing rebuilds again is how #476 stayed invisible.
    ///
    /// **It is a whole-tree recompute, not an invalidation**, for
    /// `setup_inline_formatting_contexts`' own stated reason about `ifc_root`:
    /// derived state that only ever gets *set* goes stale in the direction
    /// nobody notices. Cost is one DFS over the DOM, replacing a per-call
    /// subtree walk at four classification sites.
    ///
    /// **A node unreachable from the document root keeps `false`.** That is the
    /// conservative direction: `false` means "not split", which means the node
    /// stays a unit of its parent, which is the behaviour a detached subtree had
    /// before this field existed. Anonymous block boxes are not in `children`
    /// and so are not reached by this walk at all — `create_anonymous_block_boxes`
    /// sets theirs when it mints them, because by the rule above an anonymous
    /// block box (an in-flow `Block`) contributes `true`.
    pub(super) fn recompute_contributes_in_flow_block(
        &mut self,
        scope: Option<&crate::ifc_scope::IfcScope>,
    ) -> Vec<(RawNodeId, Option<RawNodeId>, Option<RawNodeId>)> {
        if let Some(scope) = scope {
            return self.recompute_contributes_in_flow_block_scoped(scope);
        }
        // **The clear is defence, not a fix, and that is measured**: the mutant
        // that deletes these lines survives `-p rinch-dom -p rinch` (51
        // targets), including the transition fixture written to catch exactly
        // this — derived state that is only ever set. The reason is that the
        // fold below *writes* every node the walk reaches, `false` included, so
        // the clear can only matter for the two classes it does not reach: an
        // anonymous block box, which is minted fresh with its value every pass,
        // and a node detached from the document root, which nothing reads while
        // it is detached and which the walk reaches again the moment it is
        // re-attached (attaching seeds a structural pass over the subtree).
        // A *scoped* pass (`crate::ifc_scope`) never clears it: it recomputes
        // only its own regions and leaves a detached subtree as it was.
        //
        // It is kept because "nothing reads it while detached" is an argument
        // about every current reader, and the direction it fails in is the bad
        // one: a node that carried `true` and left the tree would keep it, so a
        // list rebuilt for a detached container — `cleanup_anonymous_block_boxes`
        // takes its parents from boxes minted on the *previous* pass and can
        // reach one — would flatten a split inline that no longer is one.
        // `false` is the pre-field behaviour, and one pass over a slab this
        // function already walks is not a cost worth arguing about.
        //
        // For `hoisted_out_of_flow_to` the clear is **load-bearing** (#591): a
        // hoisted box whose inline element left the document is not reached by
        // the walk, so the clear is what turns its `Some(host)` into `None`, and
        // the change list below is what then takes it out of the host's Taffy
        // list. Snapshot first so the change can be seen.
        let mut previous: Vec<(RawNodeId, Option<RawNodeId>)> = Vec::new();
        for (id, node) in self.tree.nodes.iter_mut() {
            node.contributes_in_flow_block = false;
            if node.hoisted_out_of_flow_to().is_some() {
                previous.push((id, node.hoisted_out_of_flow_to()));
            }
            node.set_rare_layout(|r| &mut r.hoisted_out_of_flow_to, None);
            node.hosts_hoisted_out_of_flow = false;
        }

        // Post-order DFS. The `bool` is "children already pushed", so a node is
        // visited twice: once to queue its children, once to fold their answers.
        // Iterative because this is arbitrary author markup and may be deep.
        //
        // The first visit also runs the **top-down** half (#591): every node
        // carries, for its children, the nearest ancestor that owns a Taffy
        // child list (`host`) and whether a non-atomic `display: inline`
        // element has been crossed on the way down from it. An out-of-flow box
        // met with `crossed == true` is hoisted to `host`. A `display: contents`
        // wrapper passes both through unchanged; a non-atomic inline element
        // sets `crossed`; anything else — a block container, an **atomic**
        // inline (its interior is a Taffy root of its own, and a box inside it
        // is its own, which is what keeps `DropdownMenu`'s panels under its
        // `inline-block` root), an out-of-flow box, a text node — becomes the
        // host for its own children with `crossed` reset.
        //
        // A split inline (#513) is treated as a plain inline here, deliberately
        // and harmlessly: the box it would hoist is already a unit of the same
        // container through `collect_run_units`' split recursion, and the
        // `hoisted_out_of_flow_to` it gets names that same container, so
        // `box_tree_parent` and the list owner agree. (`is_split_inline` cannot
        // be consulted on the way down anyway — `contributes_in_flow_block` is
        // folded on the way up.)
        let mut ctx: std::collections::HashMap<RawNodeId, (Option<RawNodeId>, bool)> =
            std::collections::HashMap::new();
        ctx.insert(self.tree.root_id, (Some(self.tree.root_id), false));
        let mut stack: Vec<(RawNodeId, bool)> = vec![(self.tree.root_id, false)];
        while let Some((id, folded)) = stack.pop() {
            if !folded {
                stack.push((id, true));
                let Some(node) = self.tree.nodes.get(id) else {
                    continue;
                };
                let (host, crossed) = node
                    .parent
                    .and_then(|p| ctx.get(&p).copied())
                    .unwrap_or((Some(id), false));
                let role = node.inline_flow_role();
                let non_atomic_inline = role == InlineFlowRole::Inline
                    && node.is_element()
                    && node.display_mode == DisplayMode::Inline;
                let hoisted_to = if role == InlineFlowRole::OutOfFlow && crossed {
                    host
                } else {
                    None
                };
                let child_ctx = if role == InlineFlowRole::Contents {
                    (host, crossed)
                } else if non_atomic_inline {
                    (host, true)
                } else {
                    (Some(id), false)
                };
                ctx.insert(id, child_ctx);
                let children: Vec<RawNodeId> = node.children.to_vec();
                self.tree.nodes[id].set_rare_layout(|r| &mut r.hoisted_out_of_flow_to, hoisted_to);
                for &child_id in children.iter() {
                    stack.push((child_id, false));
                }
                continue;
            }
            let Some(node) = self.tree.nodes.get(id) else {
                continue;
            };
            let role = node.inline_flow_role();
            // `DisplayMode::Inline` exactly — see `Node::is_split_inline` for
            // why an atomic inline stops the recursion rather than continuing
            // it.
            let descends = role == InlineFlowRole::Contents
                || (role == InlineFlowRole::Inline
                    && node.is_element()
                    && node.display_mode == DisplayMode::Inline);
            let value = role == InlineFlowRole::InFlowBlock
                || (descends
                    && node.children.iter().any(|&c| {
                        self.tree
                            .nodes
                            .get(c)
                            .is_some_and(|child| child.contributes_in_flow_block)
                    }));
            // `hosts` propagates up through the transparent kinds only: the
            // host itself is the last node to carry it, and its own parent does
            // not, so the O(1) gate in `box_tree_children` fires for exactly
            // the lists that must be rebuilt from units.
            let hosts = node.children.iter().any(|&c| {
                self.tree.nodes.get_live(c).is_some_and(|child| {
                    child.hoisted_out_of_flow_to().is_some()
                        || (child.hosts_hoisted_out_of_flow
                            && (child.inline_flow_role() == InlineFlowRole::Contents
                                || (child.is_element()
                                    && child.display_mode == DisplayMode::Inline)))
                })
            });
            let n = &mut self.tree.nodes[id];
            n.contributes_in_flow_block = value;
            n.hosts_hoisted_out_of_flow = hosts;
        }

        // The hosts that changed, for `rehome_hoisted_out_of_flow`: every box
        // that was hoisted last pass and is hoisted elsewhere or not at all now,
        // and every box hoisted for the first time.
        let mut changes: Vec<(RawNodeId, Option<RawNodeId>, Option<RawNodeId>)> = Vec::new();
        let mut seen: std::collections::HashSet<RawNodeId> = std::collections::HashSet::new();
        for (id, old) in previous {
            seen.insert(id);
            let new = self
                .tree
                .nodes
                .get(id)
                .and_then(|n| n.hoisted_out_of_flow_to());
            if new != old {
                changes.push((id, old, new));
            }
        }
        for (id, node) in &self.tree.nodes {
            if node.hoisted_out_of_flow_to().is_some() && !seen.contains(&id) {
                changes.push((id, None, node.hoisted_out_of_flow_to()));
            }
        }
        changes
    }

    /// [`Self::recompute_contributes_in_flow_block`] over a scoped pass's
    /// regions only (`crate::ifc_scope`).
    ///
    /// The whole-document walk derives every value from the node's position
    /// under the nearest formatting container, and a formatting container
    /// **resets** the context its children see — `(Some(itself), false)`,
    /// whatever lies above it. So each region is walked on its own, from its
    /// container, and produces the values the whole-document walk would:
    ///
    /// - every region node's `hoisted_out_of_flow_to` (a stop node's too — its
    ///   hoisting is decided by the region it sits in);
    /// - a transparent node's `contributes_in_flow_block` and
    ///   `hosts_hoisted_out_of_flow`, folded post-order from its children as
    ///   the full walk folds them;
    /// - a stop node's `contributes_in_flow_block`, which for a formatting
    ///   container is its role alone. Its `hosts_hoisted_out_of_flow` reads
    ///   its own children and belongs to its own region — left alone unless it
    ///   is a container of this scope too;
    /// - the container's own `hosts_hoisted_out_of_flow` and
    ///   `contributes_in_flow_block` (its own hoisting belongs to its parent's
    ///   region).
    fn recompute_contributes_in_flow_block_scoped(
        &mut self,
        scope: &crate::ifc_scope::IfcScope,
    ) -> Vec<(RawNodeId, Option<RawNodeId>, Option<RawNodeId>)> {
        use crate::ifc_scope::is_inline_transparent;
        let mut changes: Vec<(RawNodeId, Option<RawNodeId>, Option<RawNodeId>)> = Vec::new();
        let hosts_of = |nodes: &crate::node_slab::NodeSlab, id: RawNodeId| -> bool {
            nodes[id].children.iter().any(|&c| {
                nodes.get_live(c).is_some_and(|child| {
                    child.hoisted_out_of_flow_to().is_some()
                        || (child.hosts_hoisted_out_of_flow
                            && (child.inline_flow_role() == InlineFlowRole::Contents
                                || (child.is_element()
                                    && child.display_mode == DisplayMode::Inline)))
                })
            })
        };
        for &container in &scope.containers {
            // (node, folded, host, crossed)
            let mut stack: Vec<(RawNodeId, bool, Option<RawNodeId>, bool)> = self.tree.nodes
                [container]
                .children
                .iter()
                .map(|&c| (c, false, Some(container), false))
                .collect();
            while let Some((id, folded, host, crossed)) = stack.pop() {
                let Some(node) = self.tree.nodes.get(id) else {
                    continue;
                };
                let role = node.inline_flow_role();
                let transparent = is_inline_transparent(node);
                if folded {
                    let value = node.children.iter().any(|&c| {
                        self.tree
                            .nodes
                            .get(c)
                            .is_some_and(|child| child.contributes_in_flow_block)
                    });
                    let hosts = hosts_of(&self.tree.nodes, id);
                    let n = &mut self.tree.nodes[id];
                    n.contributes_in_flow_block = value;
                    n.hosts_hoisted_out_of_flow = hosts;
                    continue;
                }
                let hoisted_to = if role == InlineFlowRole::OutOfFlow && crossed {
                    host
                } else {
                    None
                };
                let old = node.hoisted_out_of_flow_to();
                if old != hoisted_to {
                    changes.push((id, old, hoisted_to));
                }
                if transparent {
                    let child_crossed = crossed || role != InlineFlowRole::Contents;
                    let children = node.children.clone();
                    self.tree.nodes[id]
                        .set_rare_layout(|r| &mut r.hoisted_out_of_flow_to, hoisted_to);
                    stack.push((id, true, host, crossed));
                    for c in children {
                        stack.push((c, false, host, child_crossed));
                    }
                } else {
                    let n = &mut self.tree.nodes[id];
                    n.set_rare_layout(|r| &mut r.hoisted_out_of_flow_to, hoisted_to);
                    n.contributes_in_flow_block = role == InlineFlowRole::InFlowBlock;
                    if n.children.is_empty() {
                        n.hosts_hoisted_out_of_flow = false;
                    }
                }
            }
            let role = self.tree.nodes[container].inline_flow_role();
            let hosts = hosts_of(&self.tree.nodes, container);
            let n = &mut self.tree.nodes[container];
            n.contributes_in_flow_block = role == InlineFlowRole::InFlowBlock;
            n.hosts_hoisted_out_of_flow = hosts;
        }
        changes
    }

    /// Move the Taffy edge of every out-of-flow box whose host changed this
    /// pass (#591) — the record-and-restore half of the hoist, and the sentence
    /// in the design that was wrong ("no record/restore list is needed").
    ///
    /// A hoisted box's Taffy parent is its host, not its DOM parent, and the
    /// one authority for a list ([`Self::collect_effective_taffy_children`])
    /// now names it there. But an authority is consulted only when a list is
    /// **rebuilt**, and the passes that rebuild lists are keyed to other
    /// departures — an anonymous box dropped, a split undone, an inline that
    /// became block-level. None of them fires when the *hoist condition* ends:
    /// the span restyled to `inline-block` (an atomic inline is still
    /// `InlineFlowRole::Inline`, so `reattach_departed_ifc_children` skips it),
    /// or the span removed from the document outright. The stale edge then
    /// made the IFC root a non-leaf carrier of `InlineRoot` and the #466 leaf
    /// invariant panicked — measured by the review of PR 2 (T8, T12, T18), all
    /// clean before the hoist existed.
    ///
    /// So: for each box whose `hoisted_out_of_flow_to` differs from last pass,
    /// rebuild the old host's list (it stops naming the box), the new host's
    /// (it starts to), and the list of whatever the box's box-tree parent now
    /// is (for a box that is no longer hoisted, its DOM-side owner takes it
    /// back). `set_children` steals, so the order is immaterial. A box whose
    /// inline element left the document has no new host and no live owner; its
    /// edge was already cut at mutation time by `taffy_detach_contribution`,
    /// and the old host's rebuild here is the second lock on the same door.
    pub(super) fn rehome_hoisted_out_of_flow(
        &mut self,
        changes: Vec<(RawNodeId, Option<RawNodeId>, Option<RawNodeId>)>,
    ) {
        let mut owners: Vec<RawNodeId> = Vec::new();
        for (id, old, new) in changes {
            // Its painted offset is from the host it had then, and the new
            // offset may be the same number from another box: repainted.
            if self.tree.nodes.get(id).is_some_and(|n| n.painted.is_some()) {
                self.tree.damage.painted_hosts.entry(id).or_insert(old);
                self.tree.damage.paint_dirty_nodes.push(id);
            }
            for host in [old, new].into_iter().flatten() {
                if self.tree.nodes.contains(host) && !owners.contains(&host) {
                    owners.push(host);
                }
            }
            if self.tree.nodes.contains(id)
                && let Some(owner) = Self::effective_taffy_owner(&self.tree.nodes, id)
                && !owners.contains(&owner)
            {
                owners.push(owner);
            }
        }
        for owner in owners {
            self.rebuild_effective_taffy_children(owner);
        }
    }
}
