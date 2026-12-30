//! Which Taffy node owns a child and what a node contributes to its parent's
//! Taffy child list, and the checked add / remove / detach of Taffy children.

use crate::RinchDocument;
use crate::node::RawNodeId;

impl RinchDocument {
    /// **THE** answer to "which Taffy nodes are this DOM node's Taffy
    /// children" — the effective list, in DOM order, with every
    /// `display: contents` child replaced by the boxes it flattens (#476).
    ///
    /// A `display: contents` element generates no box, so its own Taffy id
    /// is never in the list and its grandchildren appear directly in the
    /// ancestor's; the recursion handles wrappers nested to any depth. The
    /// flattening key is `computed_style.display == Contents`, which selects
    /// the same nodes [`crate::node::Node::inline_flow_role`] answers
    /// `Contents` for — display before position, always (#366) — so for every
    /// node that can carry a box the flattening and every IFC decision agree.
    /// (`inline_flow_role` short-circuits on `is_comment()` *before* the
    /// display match, so a comment declaring `display: contents` would be the
    /// one node they classify differently. It cannot occur: a comment never
    /// goes through style resolution, so its `computed_style.display` keeps
    /// the default and it has no box.)
    ///
    /// **Every whole-list rebuild must derive its order from here.** There
    /// are four, and they run in this order inside `resolve_layout`'s
    /// `ifc_dirty` block:
    ///
    /// 1. [`Self::sync_display_contents`] — departed wrappers
    /// 2. [`Self::sync_display_contents`] — affected parents
    /// 3. `cleanup_anonymous_block_boxes` (`ifc/anon_boxes.rs`) — parents that held an
    ///    anonymous box last pass
    /// 4. `create_anonymous_block_boxes` (`ifc/anon_box_create.rs`) — mixed-content block
    ///    containers, and the anonymous boxes it mints
    ///
    /// 3 and 4 used to rebuild from **raw `nodes[parent].children`**, which
    /// cannot see the flattening, so they ran right after 1/2 and undid it:
    /// they re-added the wrapper's own boxless Taffy node and dropped the
    /// grandchildren it stands for. Because a flattened grandchild is not a
    /// DOM child of the parent, nothing re-added it anywhere — it was left
    /// **orphaned** in Taffy, laid out `0x0` and painted not at all, stably,
    /// on every subsequent pass (#476). What was spared is exactly what
    /// `create_anonymous_block_boxes` skips — `DisplayMode::Flex` — which is
    /// why the whole `display: contents` test suite, written over flex
    /// containers, stayed green. That is narrower than "only plain blocks":
    /// `display: grid` maps to `DisplayMode::Block` (`style_resolution`), so
    /// grid containers were affected too.
    ///
    /// The IFC **measure-leaf canonicalization** (`ifc/`, #466 PR2) is a
    /// deliberate exception and not a fifth *caller*: it is selecting the
    /// *out-of-flow* children of one IFC root, which is a different question,
    /// and it reads the DOM rather than the attachment on purpose (#477). It
    /// does its own contents flattening through `collect_contents_out_of_flow`.
    ///
    /// It **is** a fifth whole-list `set_children`, and #477 counts it as one:
    /// it is the pass that heals a late-inserted out-of-flow child, which is
    /// why that issue's forecast about #466 PR2 came out inverted. "Four" here
    /// means four rebuilds that must take their **order** from this function —
    /// not four places that replace a Taffy child list.
    ///
    /// **"THE answer" is scoped to rebuilds, and one neighbour is deliberately
    /// outside that scope**: [`Self::collect_taffy_contribution`], immediately
    /// below, walks the same flattening with a **wider gate** (`Contents` **or**
    /// `contents_spliced`). It is not a rival authority and not a bug — it
    /// answers a different question, *"which ids might this node be occupying
    /// right now"*, for the incremental insert index at **mutation time**
    /// (#477), where this function's `Contents`-only gate is momentarily wrong:
    /// a wrapper restyled away from `contents` between syncs still has its
    /// children in the parent's list, and asking here would answer with the
    /// wrapper's own detached id instead. Read the two together before changing
    /// either gate.
    pub(crate) fn collect_effective_taffy_children(
        tree: &crate::node::NodeTree,
        node_id: RawNodeId,
    ) -> Vec<taffy::NodeId> {
        let nodes = &tree.nodes;
        use crate::computed_style::values::DisplayValue;

        let mut result = Vec::new();
        if nodes.get(node_id).is_none() {
            return result;
        }
        // The **box** tree, not the element tree (#566): an inline run is
        // represented by the anonymous box that lays it out, at the position of
        // its first member, and the members themselves contribute nothing.
        //
        // Taking `children` here instead would emit both. The members keep a
        // `taffy_id` — `mark_inline_descendants` detaches them from their Taffy
        // *parent* and never clears the id — so `set_children` would re-attach
        // every one of them beside the box, and the detach a few lines later
        // would miss them (it only removes from the box's own Taffy children,
        // where they are not). The run would be laid out twice: once as Taffy
        // blocks and once as an IFC line.
        //
        // `get`, not indexing, on both hops. The anonymous-box rebuilds this
        // replaced skipped an id missing from the slab (`nodes.get_live(child_id)`),
        // and routing them here must not turn that into a panic — a DOM
        // `children` list holding a freed id is a bug, but a wrong picture beats
        // a crash and this function is not where it should be discovered.
        for &child_id in Self::box_tree_children(nodes, node_id).iter() {
            let Some(child) = nodes.get_live(child_id) else {
                continue;
            };
            if child.computed_style.display == DisplayValue::Contents {
                // Recursively flatten: add grandchildren directly
                result.extend(Self::collect_effective_taffy_children(tree, child_id));
            } else if let Some(child_taffy) = tree.taffy.taffy_of_node(child.id) {
                result.push(child_taffy);
            }
        }
        result
    }

    /// The node whose effective Taffy child list holds `node_id`'s box — the
    /// **inverse** of [`Self::collect_effective_taffy_children`], and required
    /// to agree with it: `collect_effective_taffy_children(owner)` names
    /// `node_id`'s Taffy id exactly when this answers `owner` (#597).
    ///
    /// Two hops, for the two ways a node's box-tree parent is not its DOM
    /// parent. [`Self::box_tree_parent`] handles the first — a run member's box
    /// is held by the anonymous block box that lays the run out, not by the
    /// container (#566). The loop handles the second — a `display: contents`
    /// element generates no box, so it holds none of its children's either and
    /// they belong to the nearest ancestor that does, however many wrappers deep
    /// (#476).
    ///
    /// Returns `None` for a node with no such ancestor: the document root, and
    /// anything in a subtree that is not attached to it.
    ///
    /// **The first hop is currently defence, and that is measured**: replacing
    /// it with a plain `parent` walk survives `-p rinch-dom -p rinch`. Its only
    /// caller heals nodes that are no longer inline-level, and a run member is
    /// inline content by construction, so none of them carries a `run_box`.
    /// It is written as the general inverse rather than to that caller's shape,
    /// because a caller that asks about a run member would otherwise be handed
    /// the container — whose list names the anonymous box, not the member.
    ///
    /// **A hoisted out-of-flow box (#591) needs no hop at all**: its box-tree
    /// parent *is* its host — `box_tree_parent` answers
    /// `Node::hoisted_out_of_flow_to` first — and `collect_effective_taffy_children(host)`
    /// names it, because `collect_run_units` makes it a unit of the host. So the
    /// "exactly when" above holds for it in both directions, which it did not
    /// while the hoist was a canonicalization over this authority's answer
    /// (the review of PR 2 measured both directions broken).
    ///
    /// **The split-inline hop is defence too, measured the same way**, and it is
    /// kept for a reason the `Contents` hop does not need: after #513,
    /// `collect_effective_taffy_children` of a **split inline** still names its
    /// own children's boxes, because `restore_split_inlines` reads it that way to
    /// put them back — while the boxes are in fact held by that element's block
    /// container. So two nodes' lists name them, and the "exactly when" above is
    /// one-directional for that one node. This function answers about the *live*
    /// tree, which is the container, and that is why the hop stays even though no
    /// caller reaches it today: a caller that asks about a box inside a split
    /// inline and is handed the element would rebuild a list nothing lays out.
    pub(crate) fn effective_taffy_owner(
        nodes: &crate::node_slab::NodeSlab,
        node_id: RawNodeId,
    ) -> Option<RawNodeId> {
        use crate::computed_style::values::DisplayValue;

        let mut ancestor = Self::box_tree_parent(nodes, node_id)?;
        loop {
            let node = nodes.get_live(ancestor)?;
            // Two kinds of ancestor hold none of their children's boxes, so
            // neither can be the answer: a `display: contents` element, which
            // generates no box (#476), and a **split inline** (#513), whose
            // pieces belong to the block container that minted the anonymous
            // boxes around them. Both are the same fact — the node contributes
            // its children's boxes rather than one of its own — which is why the
            // walk tests for both and `box_tree_parent` (a different question:
            // whose *coordinate space* is this box in) tests for neither.
            if node.computed_style.display != DisplayValue::Contents && !node.is_split_inline() {
                return Some(ancestor);
            }
            ancestor = Self::box_tree_parent(nodes, ancestor)?;
        }
    }

    /// Every Taffy id `node_id` may occupy in its **parent's** Taffy child
    /// list: its own, plus — when it is or was spliced away by
    /// `sync_display_contents` — its flattened descendants' (#477).
    ///
    /// **This is not a competing answer to
    /// [`Self::collect_effective_taffy_children`]'s question; it is a different
    /// question**, and the two live side by side so nobody reads one as a bug.
    /// That function answers *"which boxes belong in this node's child list"* —
    /// the authority for a whole-list **rebuild**, which runs inside
    /// `resolve_layout`'s `ifc_dirty` block. This one answers *"which Taffy ids
    /// might this node currently be occupying in its parent's list"*, at
    /// **mutation time**, between passes, for the incremental insert index
    /// ([`crate::RinchDocument::compute_taffy_child_index`]). A rebuild replaces
    /// the list, so it wants the exact set; an index searches the live list, so
    /// it wants a superset.
    ///
    /// **The gates differ, and the difference is load-bearing.**
    /// `collect_effective_taffy_children` gates on computed `display: contents`
    /// alone, which is right for a rebuild running inside the sync that
    /// maintains it. Here the gate is `Contents` **or**
    /// [`crate::node::Node::contents_spliced`], mirroring
    /// [`Self::taffy_detach_contribution`]'s (#517/#520) — because between
    /// syncs a wrapper restyled *away* from `contents` still has its children
    /// sitting in the parent's list, and the `Contents`-only gate would answer
    /// with the wrapper's own already-detached id and lose the sibling
    /// entirely. Pinned by
    /// `an_insert_after_a_wrapper_restyled_off_contents_still_clears_its_slots`
    /// (dropping the flag half is killed by it) — so the two are **not**
    /// interchangeable in this direction.
    ///
    /// The other half of the gate is not load-bearing here, measured: dropping
    /// the `Contents` test survives the whole workspace, because
    /// `sync_display_contents` sets the flag for *every* `Contents` node at the
    /// end of every pass, and a wrapper that computes `Contents` without yet
    /// being spliced still has its **own** id in the parent's list — which
    /// `out.push(taffy_id)` adds unconditionally, so the sibling is found
    /// without the recursion. Kept as belt-and-braces symmetry with the detach
    /// gate, not because a case here is known to need it.
    ///
    /// Erring wide is free — an id that is not actually attached contributes no
    /// position and is skipped, so a wide gate can only *miss* an absent id,
    /// never pick a wrong slot — while erring narrow silently loses the sibling
    /// and sends the search one step further back than it should go.
    pub(crate) fn collect_taffy_contribution(
        tree: &crate::node::NodeTree,
        node_id: RawNodeId,
        out: &mut Vec<taffy::NodeId>,
    ) {
        let nodes = &tree.nodes;
        use crate::computed_style::values::DisplayValue;

        let Some(node) = nodes.get_live(node_id) else {
            return;
        };
        if let Some(taffy_id) = tree.taffy.taffy_of_node(node.id) {
            out.push(taffy_id);
        }
        if node.computed_style.display == DisplayValue::Contents || node.contents_spliced {
            for &child_id in &node.children {
                Self::collect_taffy_contribution(tree, child_id, out);
            }
        }
        // A non-atomic inline element that hosts hoisted out-of-flow boxes
        // (#591) occupies its parent's list through *them*: its own node is
        // detached into the IFC, the boxes sit in the parent's list right after
        // where it would be. Erring wide is free here (see above), so every
        // hoisted descendant is offered, whatever its host.
        if node.hosts_hoisted_out_of_flow {
            let mut stack: Vec<RawNodeId> = node.children.to_vec();
            while let Some(id) = stack.pop() {
                let Some(n) = nodes.get_live(id) else {
                    continue;
                };
                if n.hoisted_out_of_flow_to().is_some()
                    && let Some(t) = tree.taffy.taffy_of_node(n.id)
                {
                    out.push(t);
                }
                if n.hosts_hoisted_out_of_flow {
                    stack.extend(n.children.iter().copied());
                }
            }
        }
    }

    /// Every node whose Taffy child list has to be rebuilt when `node_id`'s
    /// **DOM** children change: `node_id` itself, then — if it is a
    /// `display: contents` element, which generates no box — each contents
    /// ancestor in turn and finally the nearest non-contents one, which is
    /// where [`Self::collect_effective_taffy_children`] actually puts those
    /// boxes.
    ///
    /// Returned **bottom-up**, and it must be consumed in that order: Taffy's
    /// `set_children` removes each adopted child from its previous parent's
    /// list, so rebuilding the deepest owner first and the flattening one last
    /// leaves the boxes where the flattening says they belong.
    ///
    /// **What reaches the walk, since #568: only
    /// `cleanup_anonymous_block_boxes`** (#585). It takes each affected parent
    /// from the anonymous box's `parent`, recorded on the pass that *minted*
    /// the box, while #568's phase-1 guard applies at classification time on
    /// the current pass. So a container that was `display: block` when it
    /// minted a box and has since been restyled to `display: contents` — by an
    /// inline `style` write or through the cascade, both measured — arrives
    /// here as a `Contents` node and the walk runs.
    /// `create_anonymous_block_boxes`' two call sites cannot reach it: its
    /// `parent_id` passed that guard, and a box it mints is always `Block`,
    /// because `ComputedStyle::for_anonymous_box` copies `Contents` only from a
    /// `Contents` parent.
    ///
    /// Without the walk that restyle strands the container's boxes. Rebuilding
    /// only the now-boxless container hands them to a Taffy node nothing lays
    /// out, and `set_children` steals them out of the list that should hold
    /// them on the way. It shows only where the flattening ancestor is one
    /// phase 1 skips — anything that is not a block container, i.e. `Inline`,
    /// `InlineBlock`, `InlineFlex`, `InlineGrid` or `Flex`; the flex column is
    /// the one measured. Against a **block** ancestor the flattened
    /// `text + block` makes that ancestor mixed content in its own right, so
    /// phase 2 rebuilds its list anyway, and the walk changes nothing (also
    /// measured, as this section's control).
    /// `anon_box_contents_flatten_tests`' "owners walk, after #568" section is
    /// the witness, on a flex column, with a chain of two so it discriminates
    /// the loop and not merely the walk.
    ///
    /// **What used to reach it, and no longer can.** #567 wrote this for a
    /// wrapper classified as mixed content in its own right: `display: contents`
    /// computes to `DisplayMode::Block` (`style_resolution`), so a wrapper
    /// holding `text + block` minted the anonymous box inside a boxless
    /// element, and the ancestor's list — built by `sync_display_contents`
    /// before that box existed — had to be rebuilt after it. #568's guard
    /// removed that shape and with it every fixture that discriminated this
    /// function at all: on `4fe65ed` both `owners = vec![node_id]` and a
    /// loop-free single step survived `cargo test -p rinch-dom -p rinch`
    /// (41 binaries) with nothing failing. They all still pass. That is #585.
    /// `ComputedStyle::for_anonymous_box`'s `Contents` branch (#319) went with
    /// it — a minted box could be `Contents` only inside such a wrapper — so
    /// this walk no longer covers an anonymous box of its own.
    ///
    /// **A split inline (#513) is deliberately NOT in this walk**, even though it
    /// holds none of its children's boxes either and so satisfies the same
    /// description. It was, briefly, and the mutant that removed it survived the
    /// suite — because the one caller that passes a split node,
    /// `restore_split_inlines`, rebuilds the block container **explicitly** beside
    /// it. Two mechanisms that happen to agree about one list is the shape #476
    /// came from, so the explicit one is kept and this arm was taken out rather
    /// than documented as defence. Anything new that calls
    /// [`crate::RinchDocument::rebuild_effective_taffy_children`] with a split
    /// inline must rebuild that element's container itself, as that function's one
    /// such caller does.
    pub(crate) fn taffy_child_list_owners(
        nodes: &crate::node_slab::NodeSlab,
        node_id: RawNodeId,
    ) -> Vec<RawNodeId> {
        use crate::computed_style::values::DisplayValue;

        let mut owners = vec![node_id];
        let mut current = node_id;
        while nodes
            .get(current)
            .is_some_and(|n| n.computed_style.display == DisplayValue::Contents)
        {
            let Some(parent) = nodes[current].parent else {
                break;
            };
            owners.push(parent);
            current = parent;
        }
        owners
    }

    /// Append `child_taffy` under `parent_taffy`, asserting in debug builds that
    /// no Taffy list still holds it.
    ///
    /// Taffy's `add_child` does not remove a child from a previous parent (only
    /// `set_children` does), so attaching a node that some list still names
    /// makes two lists claim one node — `A double-claim`, which the next
    /// canonicalization may or may not happen to collapse. Since #591 and #513 a
    /// node's Taffy parent is not always its DOM parent's Taffy node, which is
    /// exactly how a DOM move could arrive here with an edge still standing; the
    /// mutation-time detach (`taffy_detach_contribution`) is what keeps this
    /// quiet, and this is what says so if it ever stops.
    pub(crate) fn taffy_add_child_checked(
        &mut self,
        parent_taffy: taffy::NodeId,
        child_taffy: taffy::NodeId,
    ) {
        debug_assert!(
            self.tree.taffy.parent(child_taffy).is_none(),
            "rinch-dom: attaching a Taffy node while another list still holds it — \
             detach from `taffy.parent()` first, or the tree carries a double-claim (#591)"
        );
        let _ = self.tree.taffy.add_child(parent_taffy, child_taffy);
    }

    /// Safely remove a child from a Taffy parent, checking membership first.
    /// Taffy's `remove_child` panics if the child isn't actually a child of the parent,
    /// which can happen when inline children were detached by `setup_inline_formatting_contexts`.
    ///
    /// Asked of the child, which names its one parent: no list holds a child
    /// that names another (each attach asserts that, #591, and the tree check
    /// looks for it). Asked of the parent's list, every removal copied and
    /// searched it (#3045).
    pub(crate) fn taffy_remove_child_safe(
        &mut self,
        parent_taffy: taffy::NodeId,
        child_taffy: taffy::NodeId,
    ) {
        if self.tree.taffy.parent(child_taffy) == Some(parent_taffy) {
            let _ = self.tree.taffy.remove_child(parent_taffy, child_taffy);
        }
    }

    /// Remove `node_id`'s *contribution* to `parent_taffy`'s Taffy children —
    /// which is not always the node's own `taffy_id` (#517).
    ///
    /// A `display: contents` node owns no box: after a layout pass,
    /// `sync_display_contents` has spliced the node's effective children
    /// (recursively flattened through nested contents nodes) directly into
    /// the parent's Taffy child list and detached the node's own Taffy node.
    /// Detaching only the node's own id there is a silent no-op
    /// (`taffy_remove_child_safe` swallows it), and the spliced-in children
    /// stay behind as invisible siblings claiming layout space forever.
    ///
    /// The gate is `computed_style.display == Contents` **or**
    /// `Node::contents_spliced` (#520). Computed display alone is not enough:
    /// it describes the node *now*, while the splice describes what a past
    /// `sync_display_contents` pass did. A wrapper restyled away from
    /// `contents` (eagerly — e.g. `append_child`'s
    /// `recompute_node_styles_recursive` flushes every pending style root)
    /// and then detached before the next layout pass computes a box display
    /// while its children still sit spliced in the parent's list; only the
    /// flag records that. Conversely a freshly attached wrapper computes
    /// `Contents` while its own id is what the parent holds (the splice
    /// happens only in `resolve_layout`), so the node's own id is removed
    /// unconditionally as well.
    ///
    /// When the gate fires, the removal set is every descendant's Taffy id,
    /// flattening through children that are or were spliced
    /// (`collect_taffy_detach_candidates`) — not just the *current* effective
    /// children, which would miss the grandchildren of a nested wrapper whose
    /// own toggle hasn't been synced yet. Nothing is over-removed: every
    /// candidate is a proper descendant of `node_id`, and a descendant's id
    /// found directly in `parent_taffy`'s list can only be (possibly stale)
    /// splice attachment — the whole subtree is leaving, so it must go
    /// either way. Whatever is absent, `taffy_remove_child_safe` swallows.
    /// Every detach path (`remove_child`, `replace_node`,
    /// `set_text_content`/`set_inner_html` child-clearing, and the reparent
    /// legs of `append_child`/`insert_before`/`insert_child`) goes through
    /// here.
    ///
    /// `remove_node` goes through here too (#515). It was written with an
    /// either/or — flattened set for a `Contents`-computing node, own id
    /// otherwise — and that was changed to this deliberately, not folded in as
    /// a deduplication. Two reasons. The either/or misses the window where a
    /// node computes `Contents` while its own Taffy node is still attached
    /// (between a display toggle and the sync that heals it), and it cannot
    /// see `contents_spliced` at all. And it made a whole mutant class
    /// invisible: forcing its `is_contents` true — so a *plain* node's own id
    /// is never removed — passed the entire rinch-dom suite. Removing both
    /// sets unconditionally cannot express that bug.
    ///
    /// And the node's own id is removed from **whichever Taffy list holds it**,
    /// which since #591 and #513 is not always `parent_taffy` — see the comment
    /// at the bottom.
    pub(crate) fn taffy_detach_contribution(
        &mut self,
        parent_taffy: taffy::NodeId,
        node_id: RawNodeId,
    ) {
        use crate::computed_style::values::DisplayValue;

        let node = &self.tree.nodes[node_id];
        if node.computed_style.display == DisplayValue::Contents || node.contents_spliced {
            let mut candidates = Vec::new();
            Self::collect_taffy_detach_candidates(&self.tree, node_id, &mut candidates);
            for candidate_taffy in candidates {
                self.taffy_remove_child_safe(parent_taffy, candidate_taffy);
            }
        }
        if let Some(node_taffy) = self.tree.taffy.taffy_of_node(node_id) {
            self.taffy_remove_child_safe(parent_taffy, node_taffy);
            // **And from the list that actually holds it** (#591). The DOM
            // parent's Taffy node is not always the node's Taffy parent: an
            // out-of-flow box beneath an inline element is a Taffy child of the
            // IFC root that lays the line out (`setup_inline_formatting_contexts`'
            // canonicalization), and a block inside a split inline is a child of
            // its block container (#513). Detaching from the DOM parent alone was
            // a silent no-op for those — `taffy_remove_child_safe` swallows a
            // non-member — and left the removed node's Taffy id in a list the
            // next pass then found one child too long. Measured for the
            // out-of-flow case: the root had no out-of-flow DOM child left to
            // canonicalize, carried `InlineRoot` on a non-leaf, and the #466 leaf
            // invariant fired
            // (`out_of_flow_in_inline_tests::removing_the_hoisted_absolute_leaves_a_clean_tree`).
            // Taffy knows the answer, so it is asked rather than re-derived.
            if let Some(actual) = self.tree.taffy.parent(node_taffy) {
                self.taffy_remove_child_safe(actual, node_taffy);
            }
        }
        // **And every edge that leaves the subtree** (#591). A hoisted
        // out-of-flow box beneath this node — or a block inside a split inline
        // (#513) — is a Taffy child of a list *outside* the subtree being
        // removed or moved, so detaching the node's own edge leaves that list
        // one stale id long. Measured by the review of PR 2: removing the span
        // while its container kept other inline text made the container a
        // non-leaf `InlineRoot` carrier and the #466 leaf invariant panicked;
        // removing it as the only child left the box silently reachable. Walk
        // the subtree, and cut every edge whose Taffy parent is not a subtree
        // member. O(subtree), like the `ifc_root` clear the same DOM ops run.
        let mut subtree: Vec<RawNodeId> = vec![node_id];
        let mut i = 0;
        while i < subtree.len() {
            if let Some(n) = self.tree.nodes.get(subtree[i]) {
                subtree.extend(n.children.iter().copied());
            }
            i += 1;
        }
        let members: std::collections::HashSet<taffy::NodeId> = subtree
            .iter()
            .filter_map(|&id| self.tree.taffy.taffy_of_node(id))
            .collect();
        for &id in &subtree[1..] {
            let Some(t) = self.tree.taffy.taffy_of_node(id) else {
                continue;
            };
            if let Some(p) = self.tree.taffy.parent(t)
                && !members.contains(&p)
            {
                self.taffy_remove_child_safe(p, t);
            }
        }
    }

    /// Every Taffy id under `node_id` that a splice may have left in an
    /// ancestor's Taffy child list (#517, #520): each child's own id, recursing
    /// through children that either compute `Contents` now or were spliced by
    /// a past pass and not yet healed (`Node::contents_spliced`).
    ///
    /// This is deliberately a superset of `collect_effective_taffy_children`:
    /// it exists for *removal* via `taffy_remove_child_safe`, where an id that
    /// was never attached is swallowed, so erring wide is free — while erring
    /// narrow (flattening only through *current* contents children) leaves a
    /// nested wrapper's grandchildren stranded when both wrappers were toggled
    /// away from `contents` in the same flush.
    fn collect_taffy_detach_candidates(
        tree: &crate::node::NodeTree,
        node_id: RawNodeId,
        out: &mut Vec<taffy::NodeId>,
    ) {
        let nodes = &tree.nodes;
        use crate::computed_style::values::DisplayValue;

        for &child_id in &nodes[node_id].children {
            let Some(child) = nodes.get_live(child_id) else {
                continue;
            };
            if let Some(child_taffy) = tree.taffy.taffy_of_node(child.id) {
                out.push(child_taffy);
            }
            if child.computed_style.display == DisplayValue::Contents || child.contents_spliced {
                Self::collect_taffy_detach_candidates(tree, child_id, out);
            }
        }
    }
}
