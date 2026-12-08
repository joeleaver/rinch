//! Creating anonymous block boxes around block-level children of inline formatting contexts.

use super::*;

impl RinchDocument {
    /// Create anonymous block boxes for block containers with mixed content.
    ///
    /// Per CSS spec, when a block container has both inline-level and block-level
    /// children, consecutive runs of inline children are wrapped in anonymous
    /// block boxes. These boxes become IFC roots for text layout.
    pub(super) fn create_anonymous_block_boxes(
        &mut self,
        scope: Option<&crate::ifc_scope::IfcScope>,
        mut retired: RetiredAnonBoxes,
    ) {
        // Phase 1: Detect mixed-content block containers
        // Each run with the out-of-flow boxes standing inside it
        // (`RareLayout::run_out_of_flow`).
        type Run = (Vec<RawNodeId>, Vec<(usize, RawNodeId)>);
        let mut containers: Vec<(RawNodeId, Vec<Run>)> = Vec::new();
        // Reused across containers so the per-node walk allocates once.
        let mut effective: Vec<RawNodeId> = Vec::new();

        // A scoped pass looks only at its own containers: a box is minted for
        // a block container's run, and every block container that could need
        // one differently from last pass is a container of the scope.
        let candidates: Vec<RawNodeId> = match scope {
            None => self.tree.nodes.iter().map(|(id, _)| id).collect(),
            Some(scope) => scope.containers.clone(),
        };
        for id in candidates {
            let Some(node) = self.tree.nodes.get(id) else {
                continue;
            };
            if !node.is_element() || node.is_anonymous_block_box {
                continue;
            }
            // Only block containers can have anonymous boxes
            if !node.display_mode.is_block_container() {
                continue;
            }

            // A `display: contents` element generates no box, so it can never
            // be the box that holds anonymous children — its content belongs to
            // the nearest ancestor that does generate one, and the flattened
            // scan below reaches it from there (#568). `display: contents` maps
            // to `DisplayMode::Block` (`style_resolution`), so without this the
            // wrapper is classified as a container in its own right and mints a
            // box inside a boxless element. `setup_inline_formatting_contexts`
            // has carried the same guard, spelled the same way, since #61; this
            // site asking the question differently was the asymmetry.
            if node.computed_style.display == crate::computed_style::values::DisplayValue::Contents
            {
                continue;
            }

            effective.clear();
            Self::collect_run_units(&self.tree.nodes, id, &mut effective);

            let role_of = |c: RawNodeId| {
                self.tree
                    .nodes
                    .get(c)
                    .map(|n| n.inline_flow_role())
                    .unwrap_or(InlineFlowRole::NoBox)
            };

            // No `Contents` case: a unit is never a wrapper (see
            // `collect_run_units`), so there is nothing here to test for.
            let has_inline = effective
                .iter()
                .any(|&c| role_of(c) == InlineFlowRole::Inline);
            // An out-of-flow child is not block *content* (#406): per CSS 2.1
            // §9.2.1.1 an absolutely positioned box is out of flow and does not
            // force anonymous block box generation, so a container whose only
            // non-inline children are out of flow holds inline content only.
            // Counting it here minted an anonymous box CSS would never create —
            // and that box was, by accident, what kept the container's measure
            // reachable. Its principled replacement is the measure leaf that
            // `setup_inline_formatting_contexts` creates for exactly this
            // shape (see [`NodeContext::InlineRoot`]). A `display: none` child
            // generates no box either (#366): counting it minted an anonymous
            // box for a child browsers lay out nothing for, and — with the run
            // grouping below ending the run on it — split `a<none/>b` onto two
            // lines browsers render as one.
            //
            // The `display: contents` carve-out this test used to need (#518 —
            // count a wrapper only when it is **opaque**) is gone: every
            // wrapper is broken into units by `collect_run_units`, so
            // `effective` carries the block itself and the question needs no
            // special case. No wrapper survives into this list at all — the
            // collector recurses into one and never pushes it — so nothing here
            // can be `Contents`, let alone a wrapper masquerading as an
            // `InFlowBlock`. `has_block` and the run grouping read the same
            // list, which is what #518 asked for and could then only
            // approximate.
            //
            // The display-first precedence — `display: contents; position:
            // absolute` is `Contents`, never `OutOfFlow`, because Stylo does
            // not blockify contents and a boxless element has no box to take
            // out of flow — is [`Node::inline_flow_role`]'s contract (#366),
            // and is what sends such a wrapper into the unit collector rather
            // than past this scan as one out-of-flow box.
            let has_block = effective
                .iter()
                .any(|&c| role_of(c) == InlineFlowRole::InFlowBlock);

            // A **grid container** wraps every run of its text in an anonymous
            // grid item, block children or none (CSS Grid 1 §6.1: "each child
            // text sequence is wrapped in an anonymous block container grid
            // item"). Its inline-level children are blockified items already,
            // so the runs here are text and the boxless wrappers around it.
            // Without this, a grid holding only text was an IFC root itself
            // and broke the text at its own width, not its track's (#2411).
            // A run of nothing but white space is minted too, and hidden below
            // (#2443). A table is a grid in rinch (`display_from_stylo`) and is
            // left to `table_layout`, which hides its own blank runs.
            let grid = is_grid_container(node);
            if !(has_inline && (has_block || grid)) {
                continue;
            }

            // Group consecutive inline children into runs
            let mut runs: Vec<Run> = Vec::new();
            let mut current_run: Vec<RawNodeId> = Vec::new();
            let mut current_out_of_flow: Vec<(usize, RawNodeId)> = Vec::new();

            for &child_id in &effective {
                match role_of(child_id) {
                    // A comment has no Taffy node and no box. An out-of-flow
                    // box neither joins a run nor ends one (#406): ending the
                    // current run on it made `a<abs/>b` two runs, two
                    // anonymous boxes, two lines — a split `has_block` alone
                    // cannot prevent when a real block sibling is present. A
                    // `display: none` child is boxless too (#366) and used to
                    // end the run the same wrong way.
                    //
                    // Where it stood in the run is kept, for its static
                    // position (#632) — before the run's first member too:
                    // Taffy's sibling order puts such a box at the top of
                    // the run's box, but an inline-level one starts the
                    // first line, which `text-align` moves. A block that
                    // arrives while the run is still empty takes the boxes
                    // before it out again: they stand in no line.
                    InlineFlowRole::OutOfFlow => {
                        // (A box hoisted out of an inline element (#591)
                        // is a unit right after that element, so it is kept
                        // here too; the walk of the element meets it first,
                        // in its real place, and the first note is the one
                        // read.)
                        current_out_of_flow.push((current_run.len(), child_id));
                        continue;
                    }
                    InlineFlowRole::Comment | InlineFlowRole::NoBox => {
                        continue;
                    }
                    // A wrapper never reaches here: `collect_run_units`
                    // flattens every one, so a unit is always a real box.
                    InlineFlowRole::Contents => {}
                    InlineFlowRole::Inline => current_run.push(child_id),
                    // Only an in-flow block-level box ends a run, and it is the
                    // same list `has_block` just read, so the two cannot
                    // disagree about a node (#518).
                    InlineFlowRole::InFlowBlock => {
                        if !current_run.is_empty() {
                            runs.push((
                                std::mem::take(&mut current_run),
                                std::mem::take(&mut current_out_of_flow),
                            ));
                        } else {
                            current_out_of_flow.clear();
                        }
                    }
                }
            }
            if !current_run.is_empty() {
                runs.push((current_run, current_out_of_flow));
            }

            if !runs.is_empty() {
                containers.push((id, runs));
            }
        }

        // Phase 2: mint a box per run and **record** it — nothing is reparented
        //
        // The box is deliberately outside the DOM tree (#566): in no node's
        // `children`, holding its run in `run_members` while each member points
        // back through `run_box`. It keeps a real `parent` — the edge is
        // one-way, upward only, which is the half no reader of the author's
        // tree ever follows. An anonymous box is a box-tree
        // construct (CSS 2.1 §9.2.1.1) and the DOM is the element tree; making
        // it a DOM node made it lie to every single-level read of that tree —
        // `remove_child`'s `retain`, `insert_before`'s `position()`,
        // `next_sibling`, `:nth-child`, and `find_parent_computed_style`.
        //
        // What used to be here — reparenting the run, rewriting the container's
        // `children`, and a restore path to undo both — is gone. That deletion
        // *is* the fix.
        for (parent_id, runs) in containers {
            let guard = self.tree.guard.clone();
            // Every box of one container has the same style, so they share
            // one (`SharedComputedStyle`).
            let anon_style: crate::computed_style::SharedComputedStyle =
                crate::computed_style::ComputedStyle::for_anonymous_box(
                    &self.tree.nodes[parent_id].computed_style,
                )
                .into();

            for (run, run_out_of_flow) in runs {
                // The box this run had last pass, retired by
                // `cleanup_anonymous_block_boxes` (#964): same container, same
                // members in the same order. Minted into its slab entry, so its
                // id — which its measures are cached under and an out-of-flow
                // box's `static_ifc_root` names — does not move. (Anything
                // else the run's lines are built from, the out-of-flow boxes
                // standing in it included, is in the content signature.)
                let kept = retired.take(parent_id, &run);
                // Create anonymous block box DOM node
                let anon_id = match &kept {
                    Some(r) => r.id,
                    None => self.tree.nodes.vacant_key(),
                };
                let mut anon_node = Node::element(anon_id, "div", guard.clone());
                anon_node.is_anonymous_block_box = true;
                anon_node.display_mode = DisplayMode::Block;
                // An anonymous block box is an in-flow block-level box, so the
                // rule on [`Node::contributes_in_flow_block`] answers `true`
                // for it. Set here rather than in the recompute pass because a
                // box is not in anybody's `children` and that pass walks
                // `children`. Nothing reads it today — a box is never a unit of
                // its container — and it is set anyway so the field stays total
                // over the slab and the differential fixture can say so.
                anon_node.contributes_in_flow_block = true;
                // **A parent, but not a child.** The box keeps an upward edge
                // to its container and appears in nobody's `children`; its run
                // lives in `run_members` and is never reparented.
                //
                // Exactly two edges caused #566, #579 and the inheritance
                // defect, and the box's own `parent` is neither: the box
                // appearing in `container.children` shifted every following
                // sibling's index, and members' `parent` pointing at the box
                // broke `remove_child`, `insert_before`, `next_sibling` and the
                // cascade. Cutting those two is the whole fix.
                //
                // Keeping the upward edge is not incidental. `parent: None` was
                // tried and is **wrong**:
                // `compute_absolute_position_and_transform` walks up via
                // `node.parent` twice and both loops end on `None`, so a
                // parentless box is summed **as if it were the root** — its
                // line painted at the viewport origin instead of inside its
                // container. Silent: no panic, no wrong number, just a box in
                // the wrong place.
                //
                // And this is what makes the safety a proof rather than a
                // survey. The line that used to follow — `child.parent =
                // Some(anon_id)` — was the **only** site in the codebase that
                // made anything a child of the box. With it gone, no node has
                // the box as its parent, so the box is a **leaf of the parent
                // relation**: reachable upward from itself, never traversed
                // *through*. Every ancestor walk in the engine is unaffected by
                // construction rather than by enumeration.
                anon_node.parent = Some(parent_id);
                anon_node.run_members = run.clone();
                anon_node.set_rare_layout(|r| &mut r.run_out_of_flow, run_out_of_flow);
                // Inherited properties only (CSS 2.1 §9.2.1.1). Cloning the
                // parent's whole style gave the anonymous box a box model its
                // Taffy style (below) does not have, and paint double-counted
                // the parent's padding+border for everything this IFC draws
                // (#319) — see [`ComputedStyle::for_anonymous_box`].
                //
                // The style parent is passed explicitly now that the box has no
                // DOM parent to read it from. It must be the parent the **run**
                // has, which on this base is the container: a box that inherits
                // from the wrong node draws its text in the wrong colour and at
                // the wrong size, and nothing else in the suite sees it.
                anon_node.computed_style = anon_style.clone();

                // Create Taffy node for the anonymous box. In a grid container
                // a run of nothing but white space is not rendered, "just as if
                // its text nodes were display:none" (CSS Grid 1 §6.1), so it
                // takes no cell (#2443): its box is `display: none`, which grid
                // placement skips.
                let blank_grid_run = is_grid_container(&self.tree.nodes[parent_id])
                    && run
                        .iter()
                        .all(|&m| is_white_space_text(&self.tree.nodes[m]));
                let mut anon_style = taffy::Style {
                    display: if blank_grid_run {
                        taffy::Display::None
                    } else {
                        taffy::Display::Block
                    },
                    ..Default::default()
                };
                // A run in a legacy `-webkit-box` is one of its flex items,
                // with a `-webkit-box-flex` of 0 (#2581).
                let container = &self.tree.nodes[parent_id].computed_style;
                if container.webkit_box && container.line_clamp.is_none() {
                    crate::computed_style::taffy_conversion::legacy_item_taffy_style(
                        &mut anon_style,
                        0.0,
                        container.webkit_box_vertical,
                    );
                }
                let anon_taffy = self
                    .tree
                    .taffy
                    .new_box(
                        crate::node::LayoutBoxId::node(anon_id),
                        anon_style,
                        Some(NodeContext::Element(anon_id)),
                    )
                    .unwrap();
                anon_node.taffy_id = Some(anon_taffy);

                match kept {
                    Some(_) => {
                        // The old box's layout and measures are kept as they
                        // stand, exactly as a box outside a scoped pass keeps
                        // them: whatever has touched them since the last pass
                        // has already dropped them. A restyle of the container
                        // drops the layouts of every box it lists
                        // (`invalidate_text_layout_for_node`, through
                        // `run_boxes`), a change to a member drops its box's,
                        // and `refresh_ifc_signatures`, which runs after this,
                        // drops a box whose content signature moved. What it
                        // was last laid out and painted at is kept for damage
                        // (`prev_layout`, `painted`), as a box that stayed would.
                        let old = &mut self.tree.nodes[anon_id];
                        anon_node.text_layout = old.text_layout.take();
                        anon_node.layout = old.layout;
                        anon_node.prev_layout = old.prev_layout;
                        anon_node.painted = old.painted.take();
                        self.tree.nodes[anon_id] = anon_node;
                    }
                    None => {
                        // Insert anonymous node into slab
                        self.tree.nodes.insert(anon_node);
                    }
                }

                // Point every member at its box. This is what
                // `box_tree_children` reads, and it must be set before the
                // Taffy rebuild below, which consults it.
                for &child_id in &run {
                    if let Some(child) = self.tree.nodes.get_live_mut(child_id) {
                        child.run_box = Some(anon_id);
                    }
                }

                // The downward half of the box's edge. Recorded here, beside
                // the upward `parent` and the members' back-pointers, so all
                // three are written in one place and cannot drift — and so
                // invariant A can be stated for every node without exempting
                // this one.
                self.tree.nodes[parent_id].run_boxes.push(anon_id);

                // Track for cleanup on next layout pass
                self.tree.blocks.anonymous_block_boxes.push(anon_id);
            }

            // Rebuild the container's Taffy children — and each new box's own —
            // through the one authority for that list,
            // `collect_effective_taffy_children`, which flattens
            // `display: contents` children (#476) and now also substitutes a
            // run's box for its members (#566).
            //
            // A box's own list is built from `run_members` rather than from
            // `children`, which is empty. `mark_inline_descendants` detaches
            // those members again a few lines later — this attaches them only
            // so that the detach has something to detach *from*, which is what
            // keeps a member's Taffy node from being left parented to the
            // container.
            // The container's own `run_boxes` rather than the document-wide
            // list: the boxes whose parent is this container are exactly the
            // ones it lists, in the order they were minted, so the filter below
            // selects the same ones — without an O(every box) scan per container.
            let new_boxes: Vec<RawNodeId> = self.tree.nodes[parent_id]
                .run_boxes
                .iter()
                .copied()
                .filter(|&b| {
                    self.tree.nodes[b]
                        .run_members
                        .first()
                        .and_then(|&m| self.tree.nodes.get(m))
                        .and_then(|m| m.parent)
                        == Some(parent_id)
                })
                .collect();
            for anon_id in new_boxes {
                // Through the **one** rebuild authority (#476), not a
                // hand-rolled member → `taffy_id` map.
                //
                // The hand-rolled map was wrong while a member could be a
                // `display: contents` wrapper — briefly true on this branch,
                // under a keep-whole rule since deleted. Such a wrapper
                // generates no box, so mapping members to their own `taffy_id`
                // handed the box the *wrapper's* Taffy node, which
                // `mark_inline_descendants` never detached: it detaches the
                // wrapper's `Inline` descendants, not the wrapper. The box
                // stayed an IFC root with a Taffy child and tripped #466's
                // leaf invariant.
                //
                // **A member cannot be a wrapper today** — `collect_run_units`
                // recurses into every `Contents` child and never pushes one, so
                // no input produces such a unit. The two spellings therefore
                // agree on everything now, and this one is kept because one
                // rebuild authority beats two that happen to agree (#476).
                self.rebuild_effective_taffy_children(anon_id);
            }
            self.rebuild_effective_taffy_children(parent_id);
        }
        self.free_retired_anonymous_boxes(retired);
    }
}
