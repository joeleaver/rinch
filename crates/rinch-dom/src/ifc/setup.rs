//! Setting up inline formatting contexts (`setup_inline_formatting_contexts`).

use super::*;

impl RinchDocument {
    /// Detect IFC roots and mark inline children.
    ///
    /// An element is an IFC root if it's a block container that has any
    /// inline children (text nodes, inline elements, etc.). Even single
    /// text children use IFC — this avoids maintaining two measurement
    /// paths (standalone Taffy vs IFC) and the sync bugs that arise when
    /// elements transition between them during editing.
    ///
    /// With a `scope` (`crate::ifc_scope`) every step runs over the scope's
    /// containers and their regions only, and everything else keeps the state
    /// the last pass that reached it left: its splices, boxes, splits, leaves,
    /// marks and root contexts, and so Taffy's cached layout for it.
    pub(crate) fn setup_inline_formatting_contexts(
        &mut self,
        scope: Option<&crate::ifc_scope::IfcScope>,
    ) {
        // Before everything else: the classification every pass below consumes.
        // `collect_run_units` reads it, so `box_tree_children` and therefore
        // `collect_effective_taffy_children` do — which means the cleanups and
        // the rebuilds below all do. Reading a previous pass's value here would
        // rebuild a Taffy child list from a classification this pass is about to
        // contradict; see the function's own doc.
        let hoist_changes = self.recompute_contributes_in_flow_block(scope);

        // Clean up the previous pass's measure leaves, anonymous block boxes and
        // splits, then recreate all three for the current DOM state.
        self.cleanup_ifc_measure_leaves(scope);
        let was_split = match scope {
            None => std::mem::take(&mut self.tree.blocks.split_inlines),
            Some(scope) => {
                // Restore the in-scope entries (and any that left the slab);
                // keep the rest, which `split_inline_boxes` appends to.
                let nodes = &self.tree.nodes;
                let (go, keep): (Vec<RawNodeId>, Vec<RawNodeId>) =
                    std::mem::take(&mut self.tree.blocks.split_inlines)
                        .into_iter()
                        .partition(|&id| scope.nodes.contains(&id) || !nodes.contains(id));
                self.tree.blocks.split_inlines = keep;
                go
            }
        };
        let retired = self.cleanup_anonymous_block_boxes(scope);
        self.restore_split_inlines(was_split);
        // Before the boxes are minted, like the split restore, so a host's
        // rebuilt list names members rather than boxes that are about to exist
        // (#591).
        self.rehome_hoisted_out_of_flow(hoist_changes);
        self.create_anonymous_block_boxes(scope, retired);
        // After the boxes exist, so the container's rebuilt list names them
        // rather than their members (#513).
        self.split_inline_boxes(scope);
        self.hide_blank_text_items(scope);

        // `ifc_root` is *derived* state — "this node's boxes are drawn by that
        // IFC, so the paint tree-walk must skip it" — and the marking pass below
        // only ever *sets* it. Nothing clears it when a node stops being inline
        // content: `clear_ifc_root_recursive` only fires on the subtree being
        // moved, so a `display:contents` wrapper that was IFC content in an
        // earlier pass keeps its mark forever once content is appended *into* it
        // (an `if` branch that starts hidden, a reactive component whose root
        // turns block-level, a `for` list that starts empty). Paint then skips
        // that wrapper and everything under it, which is exactly the bug this
        // module's contents handling exists to avoid. This pass recomputes every
        // mark, so reset them all first rather than trying to invalidate at each
        // mutation site.
        //
        // A scoped pass resets the marks of its regions only — which include
        // every stop node, whose mark is its region's to give — and never a
        // container's own: that one belongs to the region *above* it. The two
        // registries lose the same entries, and the marking below puts back
        // the ones that still hold.
        let candidates: Vec<RawNodeId> = match scope {
            None => {
                for (_id, node) in self.tree.nodes.iter_mut() {
                    node.ifc_root = None;
                }
                self.tree.ifc.ifc_root_registry.clear();
                self.tree.ifc.atomic_inline_registry.clear();
                self.tree.nodes.iter().map(|(id, _)| id).collect()
            }
            Some(scope) => {
                for &(id, _, stop) in &scope.region {
                    if let Some(node) = self.tree.nodes.get_mut(id) {
                        node.ifc_root = None;
                    }
                    self.tree.ifc.atomic_inline_registry.remove(&id);
                    if !stop {
                        self.tree.ifc.ifc_root_registry.remove(&id);
                    }
                }
                let mut c: Vec<RawNodeId> = Vec::new();
                for &container in &scope.containers {
                    self.tree.ifc.ifc_root_registry.remove(&container);
                    c.push(container);
                    c.extend(self.tree.nodes[container].run_boxes.iter().copied());
                }
                c
            }
        };
        // Old boxes (freed by the cleanup above) may still be registered.
        if let Some(scope) = scope {
            for &id in &scope.nodes {
                if !self.tree.nodes.contains(id) {
                    self.tree.ifc.ifc_root_registry.remove(&id);
                }
            }
        }

        let mut ifc_roots: Vec<RawNodeId> = Vec::new();
        for id in candidates {
            let Some(node) = self.tree.nodes.get(id) else {
                continue;
            };
            if !node.is_element() {
                continue;
            }
            // Only block containers can be IFC roots
            if !node.display_mode.is_block_container() {
                continue;
            }
            // A `display: contents` element generates no box, so it can never
            // establish an inline formatting context — its inline children belong
            // to the nearest real (block or flex) ancestor. In a flex container
            // its children blockify into flex items (issue #41); in a block
            // container that block establishes the IFC over the flattened inline
            // content (issue #61, handled below). Either way the contents node is
            // never an IFC root itself.
            if node.computed_style.display == crate::computed_style::values::DisplayValue::Contents
            {
                continue;
            }
            // A `display: none` element generates no box at all — not even
            // the degenerate one `Contents` leaves to its nearest real
            // ancestor — so it establishes no inline formatting context
            // over its own subtree either. Before this, a hidden block with
            // inline children (`div{display:none}<span>text</span>`) was
            // still made an IFC root: its children were detached from Taffy
            // and a Parley `InlineLayout` was built for text that can never
            // paint, on every rebuild-all pass (#509). The marking pass's
            // existing `NoBox` arm (`mark_inline_descendants`,
            // `inline_flow_role`) already detaches a `display: none`
            // *child* of some other root the same way `Contents` is
            // detached above, so skipping here loses no coverage — it only
            // stops this node from being asked to run that pass on itself.
            if node.computed_style.display == crate::computed_style::values::DisplayValue::None {
                continue;
            }

            // Classify the children once. A comment answers `is_inline()`
            // with `true` (it flows with inline content and must not split a
            // run), but it is not inline *content*: it renders nothing and has
            // no Taffy node. It therefore must not establish an IFC on its own
            // when non-inline children are present (#466): `show_dom`'s marker
            // comment next to its branch root under a block parent used to
            // make that parent an IFC root *while the branch root stayed
            // attached as a Taffy child* — a non-leaf carrying `InlineRoot`,
            // minted fresh every pass through this very loop, so the stale
            // sweep below could never touch it. (`create_anonymous_block_boxes`
            // already excludes comments from `has_inline` for the same reason.)
            //
            // With no other inline content in reach, withholding the mark is
            // observationally identical — the context was dead data Taffy's
            // block arm never consults (the leaf invariant on
            // [`NodeContext::InlineRoot`]). With contents-wrapped text beside
            // the comment it is a *fix* (#490): `mark_inline_descendants`
            // detached that text into the root whose measure could never run,
            // so the line contributed nothing to the height and painted at
            // y = 0 over the block sibling — `div { if x { "text" } Block{} }`
            // rendered corrupted while the same markup without the marker
            // comment rendered correctly. Unmarked, the text stays in Taffy
            // as an ordinary text leaf and the container matches its
            // comment-free twin exactly.
            //
            // Out-of-flow children are excluded from `has_non_comment_inline`
            // because [`Node::inline_flow_role`] classifies them `OutOfFlow`,
            // not `Inline` — an absolute box is not inline content. (Under the
            // hood that still rests on Stylo blockifying every out-of-flow box
            // — `style_adjuster.rs`, `blockify_if!(is_absolutely_positioned)`
            // — but the reliance is now stated once, in the classifier, not
            // leaned on silently per site; #406.)
            //
            // A child already claimed by an anonymous block box is **not this
            // node's inline content** — it is the box's, and the box is the
            // root that lays it out (#566). Before the box left the DOM tree
            // that was automatic, because the run had been reparented out of
            // `children`; now `children` still holds it and the classification
            // has to say so itself. Missing this makes a mixed container an IFC
            // root *as well as* its boxes, which trips the #466 leaf invariant
            // immediately: the container keeps the block's Taffy child, so its
            // `InlineRoot` context sits on a non-leaf and its measure is
            // structurally unreachable.
            //
            // An anonymous block box classifies over its **run**, not its
            // `children`, which are empty — it is not in the element tree
            // (#566). Without this it is never discovered as a root at all and
            // its whole run goes unlaid-out.
            // **Units, not children** (#568), for the same reason
            // `box_tree_children` reads them: a run is grouped over the
            // flattened list, so a wrapper whose inline content has been taken
            // into a run must not offer that content here a second time. Left
            // as `children`, the wrapper reaches the `Contents` arm below, the
            // container is judged to hold inline content it no longer owns, and
            // it becomes an IFC root *while also* parenting a box — which is
            // the #466 leaf invariant violated, measured, by
            // `a_transparent_wrappers_inline_content_stays_reachable`.
            //
            // An anonymous box still classifies over its **run**: its
            // `children` are empty because it is not in the element tree
            // (#566), and its units would be empty for the same reason.
            let mut unit_buf: Vec<RawNodeId> = Vec::new();
            let own_children: &[RawNodeId] = if node.is_anonymous_block_box {
                &node.run_members
            } else {
                Self::collect_run_units(&self.tree.nodes, id, &mut unit_buf);
                &unit_buf
            };
            let mut has_non_comment_inline = false;
            let mut all_children_are_comments = !own_children.is_empty();
            for &child_id in own_children {
                let Some(child) = self.tree.nodes.get_live(child_id) else {
                    continue;
                };
                if child.run_box.is_some() && !node.is_anonymous_block_box {
                    all_children_are_comments = false;
                    continue;
                }
                match child.inline_flow_role() {
                    InlineFlowRole::Comment => continue,
                    // As above: units carry no wrapper, so `Contents` rides
                    // with the non-inline arm rather than claiming to be a case.
                    InlineFlowRole::Inline => {
                        all_children_are_comments = false;
                        has_non_comment_inline = true;
                    }
                    _ => all_children_are_comments = false,
                }
            }

            // Activate IFC for any block element with inline children.
            // Even a single text child uses IFC — it's a degenerate case with one
            // text range. This avoids needing two measurement paths (standalone vs IFC)
            // and the sync bugs that arise when elements transition between them.
            //
            // A container holding nothing but comments keeps the root+measure
            // path it always had (a collapsed `show_dom` branch is exactly
            // this shape) — the comment rule above only withholds roothood
            // when a non-inline child would stay attached.
            //
            // #61's case — the only inline content lives *behind*
            // `display: contents` wrapper(s), as rsx `if`/`match` emit — needs
            // no separate test any more. It is answered by
            // `has_non_comment_inline` directly, because the scan above reads
            // the container's **units** and the collector has already flattened
            // those wrappers (#568). `contents_wraps_only_inline` supplied it
            // until #586 and is deleted; the measurement is in that issue, and
            // the short form is that it never once decided this condition
            // across the whole suite.
            // A childless block container is **not** floored at a line (#296):
            // with no in-flow content it has no line box, so its auto height is
            // 0 (CSS 2.1 §10.6.3), as in every browser. The floor that used to
            // be written here was written for `<input>`/`<textarea>`, which had
            // no content height, and also carried a blockified `<br>` and the
            // non-text input types; the line-sized ones are measured now (#297,
            // `form_control.rs`).
            //
            // A control or replaced element is a root whatever its children
            // are (#1178, #1288): the UA sheet makes every element child of one
            // `display: none`, the marking pass detaches those from Taffy — one
            // attached `None` child left the measure unreachable and the
            // element collapsed to 0x0 — and the hollow arm below gives it its
            // own measure context.
            let hollow_with_children =
                !own_children.is_empty() && crate::replaced::ignores_inner_display(node);
            if (has_non_comment_inline || all_children_are_comments || hollow_with_children)
                // A node whose own `display` isn't `none` can still sit under
                // an ancestor that is: `display` does not inherit, so this
                // node's own computed style says nothing about whether it is
                // rendered at all (css-display-3 §2.4, the "not being
                // rendered" rule #703 reads the same way for transitions).
                // Such a subtree is never painted and Taffy's own compute
                // does not descend past the `display: none` ancestor to
                // begin with, so marking a node here buys nothing but a
                // Parley `InlineLayout` that this pass rebuilds every time
                // it runs (#826 measured it growing with the hidden
                // subtree's text, unboundedly, for as long as the subtree
                // exists). Walked only here, once per node this loop has
                // already decided would otherwise be a root — not once per
                // candidate — so the O(depth) cost lands on the small set
                // that would otherwise pay far more.
                && !Self::has_display_none_ancestor(&self.tree.nodes, id)
            {
                ifc_roots.push(id);
            }
        }

        self.tree
            .ifc
            .ifc_root_registry
            .extend(ifc_roots.iter().copied());
        // Put back every box a past marking pass took out and that is no longer
        // the IFC's to hold (#597). After root discovery, because whether a
        // departed box stays out depends on whether its owner is a root *this*
        // pass, not merely whether it could be one: a block whose last inline
        // child went `display: none` is no root, and its hidden children must
        // rejoin its Taffy list as they would in a document built that way.
        // Before the marking pass below, so that a rebuilt list is re-detached
        // by it: the rebuild restores the owner's *whole* effective child list,
        // inline children included, and the pass that follows removes exactly
        // the ones that are still inline content. On a scoped pass the roots
        // are the scope containers' and their run boxes' — and so is every
        // candidate's owner, since the candidates are the scope's regions — so
        // the gate stays exact there too.
        self.reattach_departed_ifc_children(&ifc_roots, scope);

        for &root_id in &ifc_roots {
            let root_taffy = match self.tree.taffy.taffy_of_node(root_id) {
                Some(t) => t,
                None => continue,
            };

            // Remove inline children from Taffy (Parley handles their layout),
            // flattening through any `display:contents` wrappers so their inline
            // grandchildren join this root's IFC (issue #61).
            self.mark_inline_descendants(root_id, root_id, root_taffy);

            // Decide which Taffy node carries `InlineRoot` — the leaf
            // invariant (#466, see [`NodeContext::InlineRoot`]): Taffy
            // consults a measure function only on a childless node, so the
            // carrier must be one. When inline detachment emptied the root's
            // Taffy node, the root itself is the carrier (the common case,
            // below). When out-of-flow children remain attached — `has_block`
            // no longer mints an anonymous box for `text + absolute` (#406) —
            // the root is a non-leaf whose measure would be structurally
            // unreachable, so a Taffy-only **measure leaf** child carries the
            // context instead, and Taffy keeps doing 100% of the out-of-flow
            // layout (containing block, inset resolution, static position).
            //
            // The decision reads the **DOM**, not the current Taffy
            // attachment. It was written because `compute_taffy_child_index`
            // counted DOM siblings blind to attachment and Taffy's
            // out-of-range error was swallowed, so an out-of-flow child
            // inserted between frames could be attached **nowhere** (#477).
            // That is fixed — the index comes from the parent's attached list
            // now, and a refused insert reports.
            //
            // Reading the DOM stays right for a reason the fix does not touch,
            // and it is about **membership, not order**: what this loop needs
            // to know is *which* of the root's children are out-of-flow, which
            // is a fact about each child's computed style
            // (`inline_flow_role`) and not about where Taffy currently holds
            // it. The attached list cannot answer it — the measure leaf in it
            // has no DOM identity at all, and a stale splice can leave ids in
            // it that name no current child. So the DOM is the only thing that
            // can be asked.
            //
            // (Do not restate this as "a late insert lands ahead of the
            // measure leaf": that is true only when the new box has no
            // attached preceding sibling. With two out-of-flow children
            // already present the insert lands *after* the leaf and in the
            // very order this canonicalization is about to impose — measured,
            // and it is what `taffy_child_index_tests`'
            // `an_insert_into_a_container_with_a_measure_leaf_...` builds.)
            let mut out_of_flow_children: Vec<taffy::NodeId> = Vec::new();
            let mut in_flow_stays_attached = false;
            // **The root's box-tree children, not its DOM `children`** (#591).
            // An out-of-flow box beneath a non-atomic inline element is a unit
            // of its host container (`collect_run_units`), so it appears here
            // as an `OutOfFlow` unit of the root that hosts it and is collected
            // like a direct one — and is absent from a root that does not host
            // it: under a mixed-content container the IFC root is an anonymous
            // block box and the box's host is the *container*, whose Taffy list
            // `collect_effective_taffy_children` names it in, which is what
            // makes the container (the CSS containing block) rather than the
            // anonymous box the Taffy parent it resolves its insets against.
            // For an anonymous box root this is its run, verbatim (#566).
            let root_scan: Vec<RawNodeId> =
                Self::box_tree_children(&self.tree.nodes, root_id).to_vec();
            for &child_id in &root_scan {
                let Some(child) = self.tree.nodes.get_live(child_id) else {
                    continue;
                };
                match child.inline_flow_role() {
                    // A comment has no Taffy node at all; a `display: none`
                    // child generates no box and was detached by the marking
                    // pass (#487); inline content was detached into this IFC.
                    InlineFlowRole::Comment | InlineFlowRole::NoBox => {}
                    // Inline content was detached into this IFC. An out-of-flow
                    // box beneath a non-atomic inline element is not reached
                    // through it here — it is a unit of its host in its own
                    // right and arrives through the `OutOfFlow` arm (#591).
                    InlineFlowRole::Inline => {}
                    InlineFlowRole::Contents => {
                        if Self::contents_is_inline_transparent(&self.tree.nodes, child_id) {
                            // A transparent wrapper's flattened *in-flow*
                            // content was detached by the recursion above —
                            // but its out-of-flow descendants (which no
                            // longer make it opaque, #289) were reparented
                            // into this root's Taffy node by
                            // `sync_display_contents` and stay attached.
                            // Collect them so the canonicalization below
                            // keeps them laid out by Taffy.
                            Self::collect_contents_out_of_flow(
                                &self.tree,
                                child_id,
                                &mut out_of_flow_children,
                            );
                        } else {
                            // An opaque one stopped the marking pass,
                            // leaving its flattened in-flow boxes (and any
                            // later siblings) attached.
                            in_flow_stays_attached = true;
                        }
                    }
                    InlineFlowRole::OutOfFlow => {
                        if let Some(child_taffy) = self.tree.taffy.taffy_of_node(child.id) {
                            out_of_flow_children.push(child_taffy);
                        }
                    }
                    InlineFlowRole::InFlowBlock => {
                        if self.tree.taffy.taffy_of_node(child.id).is_some() {
                            in_flow_stays_attached = true;
                        }
                    }
                }
            }

            if !in_flow_stays_attached && !out_of_flow_children.is_empty() {
                // Canonicalize the root's Taffy children to exactly the
                // DOM-ordered out-of-flow children — replacing whatever
                // attachment history (including #477 damage) left behind —
                // then put the measure leaf at **index 0, deliberately**: a
                // block child's static position follows its siblings, so the
                // leaf-first order preserves today's (and browsers')
                // below-the-line static position for auto-inset absolute
                // children. Appending it would silently move them to
                // content-top.
                //
                // Floats are the exception: they go **before** the leaf,
                // which places them (rinch's Taffy fork leaves a float right
                // before a measure leaf to it: `PendingFloat`,
                // `float_wrap::is_measure_leaf`) at the top of the line each
                // stands in, as its line breaker reaches it, and wraps its
                // lines around them (`float_wrap`).
                let (floats, absolute): (Vec<_>, Vec<_>) =
                    out_of_flow_children.iter().partition(|&&t| {
                        self.tree
                            .dom_node_of(t)
                            .and_then(|id| self.tree.nodes.get_live(id))
                            .is_some_and(|n| n.computed_style.float.is_floated())
                    });
                let leaf_index = floats.len();
                let ordered: Vec<taffy::NodeId> = floats.into_iter().chain(absolute).collect();
                let _ = self.tree.taffy.set_children(root_taffy, &ordered);
                let Ok(leaf) = self.tree.taffy.new_box(
                    crate::node::LayoutBoxId::measure_leaf(root_id),
                    crate::node::measure_leaf_taffy_style(),
                    Some(NodeContext::InlineRoot(root_id)),
                ) else {
                    continue;
                };
                let _ = self
                    .tree
                    .taffy
                    .insert_child_at_index(root_taffy, leaf_index, leaf);

                // The context is a **move**, not a copy: the root itself has
                // children now, so a stale `InlineRoot` left on it from an
                // earlier pass must go (the sweep below skips this-pass
                // roots). In-place write — the canonicalization above already
                // dirtied the node.
                if let Some(ctx) = self.tree.taffy.get_node_context_mut(root_taffy)
                    && matches!(ctx, NodeContext::InlineRoot(_))
                {
                    *ctx = NodeContext::Element(root_id);
                }
            } else if crate::replaced::ignores_inner_display(&self.tree.nodes[root_id]) {
                // A hollow control (#1159): its children are its value, not
                // content, so it is measured exactly as a childless control is
                // — the context `sync_form_control_measure` gives one — and
                // `build_ifc_layouts` shapes nothing for it. Written only when
                // it differs, so a pass that finds it already hollow leaves
                // Taffy's cache alone.
                // A canvas, video or iframe is hollow the same way (#1173):
                // its children are fallback content a browser does not
                // render, and it keeps its natural-size context.
                let want =
                    crate::replaced::replaced_context(&self.tree.nodes[root_id]).or_else(|| {
                        crate::form_control::hollow_control_context(
                            &self.tree.nodes,
                            root_id,
                            self.tree.taffy.get_node_context(root_taffy),
                            &mut self.font_cx,
                            &mut self.layout_cx,
                            self.tree.font_generation,
                            &self.tree.perf,
                        )
                    });
                // Neither: the plain element's context.
                let want = want.unwrap_or(NodeContext::Element(root_id));
                if self.tree.taffy.get_node_context(root_taffy) != Some(&want) {
                    let _ = self.tree.taffy.set_node_context(root_taffy, Some(want));
                }
            } else {
                // Today's path: the root's own (now childless) Taffy node
                // carries the context so the measure function fires for it.
                // With an in-flow child still attached this leaves a non-leaf
                // carrier exactly as before — bug-for-bug; the debug validator
                // below owns flagging that shape. A node becoming a root goes
                // from its `Element` context to `InlineRoot` through
                // `set_node_context`, which marks it dirty: its measure is a
                // different function now. An existing root is left alone.
                let want = NodeContext::InlineRoot(root_id);
                if self.tree.taffy.get_node_context(root_taffy) != Some(&want) {
                    let _ = self.tree.taffy.set_node_context(root_taffy, Some(want));
                }
            }
        }

        // Stale-context sweep (#466). The loop above only ever *sets*
        // `InlineRoot` — nothing clears one when a node stops being an IFC
        // root. A container that was all-inline (and got the context) and then
        // gained a block child is no longer a root — an anonymous box takes
        // over its inline run — but its Taffy node keeps the stale `InlineRoot`
        // while now having Taffy children. That context is dead data: Taffy
        // consults a measure function only on a childless node (the leaf
        // invariant on [`NodeContext::InlineRoot`]), so clearing it is
        // observationally identical, and the write is in place.
        //
        // A **childless** stale carrier is no dead data: Taffy measures it, as
        // an IFC with no members — one empty line, and its cached sizes and
        // baseline from when it had some (#896). A block emptied by
        // `set_inner_html("")`, or whose only text went, kept that line where
        // a fresh layout of the same tree has a plain empty leaf (an `Element`
        // context, which measures nothing: `0x0`, no baseline): the first item of an `inline-flex` lined the
        // chip up by the line it no longer had. Its context goes too, through
        // `set_node_context`, which dirties it: its size changes.
        //
        // A scoped pass sweeps its own nodes: only a container of the scope can
        // have stopped being a root (its units are what changed), or a region
        // node whose own display changed — and that puts it in the scope too.
        let roots_this_pass: std::collections::HashSet<RawNodeId> =
            ifc_roots.iter().copied().collect();
        let sweep: Vec<RawNodeId> = match scope {
            None => self.tree.nodes.iter().map(|(id, _)| id).collect(),
            Some(scope) => {
                let mut v: Vec<RawNodeId> = scope.rootable.iter().copied().collect();
                v.sort_unstable();
                v
            }
        };
        for id in sweep {
            let Some(node) = self.tree.nodes.get(id) else {
                continue;
            };
            if roots_this_pass.contains(&id) {
                continue;
            }
            let Some(taffy_id) = self.tree.taffy.taffy_of_node(node.id) else {
                continue;
            };
            if !matches!(
                self.tree.taffy.get_node_context(taffy_id),
                Some(NodeContext::InlineRoot(_))
            ) {
                continue;
            }
            if self.tree.taffy.children(taffy_id).map_or(0, |c| c.len()) == 0 {
                let _ = self
                    .tree
                    .taffy
                    .set_node_context(taffy_id, Some(NodeContext::Element(id)));
                continue;
            }
            if let Some(ctx) = self.tree.taffy.get_node_context_mut(taffy_id) {
                // In-place write, not `set_node_context`, which would
                // `mark_dirty` the node and invalidate Taffy's layout cache —
                // the sweep must be observationally neutral here.
                *ctx = NodeContext::Element(id);
            }
        }

        #[cfg(debug_assertions)]
        {
            let mut violations = self.ifc_leaf_invariant_violations();
            // A scoped pass sets up nothing outside the document: a detached
            // subtree keeps whatever state it left with (an element emptied by
            // `set_text_content` and then removed still holds its new text as
            // a Taffy child of its `InlineRoot`), and attaching it seeds it
            // again. Everything **connected** must hold — including what the
            // scope did not reach, which is the claim this checks.
            if scope.is_some() {
                let nodes = &self.tree.nodes;
                let root = self.tree.root_id;
                violations.retain(|&id| {
                    let mut cur = Some(id);
                    while let Some(c) = cur {
                        if c == root {
                            return true;
                        }
                        cur = nodes.get_live(c).and_then(|n| n.parent);
                    }
                    false
                });
            }
            debug_assert!(
                violations.is_empty(),
                "IFC leaf invariant violated (#466): Taffy node(s) carrying \
                 NodeContext::InlineRoot have Taffy children after \
                 setup_inline_formatting_contexts (DOM node ids {violations:?}). \
                 Taffy consults a measure function only on a childless node, so \
                 these roots' inline measure is structurally unreachable and \
                 their auto height collapses to 0."
            );
        }
    }
}
