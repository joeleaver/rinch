//! Splitting inline boxes around blocks, restoring them, and hiding blank text items.

use super::*;

impl RinchDocument {
    /// Undo the previous pass's splits (#513), so this pass can decide them
    /// again from scratch.
    ///
    /// Splitting moves an inline element's boxes out of its own Taffy child list
    /// and into its block container's. Nothing else puts them back, so an
    /// element that *stops* being split — its block child hidden, removed, or
    /// restyled inline-level — would be left with a parentless, childless Taffy
    /// node and a container whose list does not name it. That is the missing
    /// direction #597 had to add for the marking pass and #520 for
    /// `display: contents`, arrived at a third time.
    ///
    /// **Two rebuilds, and the second one is not optional.** The element's own
    /// list has to come back — that is what `taffy_child_list_owners` walking
    /// past a split inline gives, bottom-up — but the *container's* does too, and
    /// nothing else provides it once the element stops being split: an element
    /// that is no longer split is not in that walk, so the walk stops at the
    /// element itself and the container is never visited.
    ///
    /// Skipping it is not a missing optimisation, it is a **`C orphan`**, and it
    /// was measured rather than argued. `<div><a><div>card</div></a></div>`
    /// restyled to `display: block`: the element's rebuild adopts the card back
    /// out of the container (`set_children` steals), so the container's list ends
    /// **empty**, the element's Taffy node is still parentless from the split, and
    /// the container measures `h = 0` with the card laid out by an orphan. Neither
    /// `cleanup_anonymous_block_boxes` nor `create_anonymous_block_boxes` covers
    /// it, because a block-only split inline mints no run on either pass.
    /// `a_block_only_split_inline_restyled_to_a_block_container_rejoins_its_parent`
    /// is the pin, and the mutant that drops this whole function survived the
    /// suite until it existed.
    ///
    /// Order matters and is the same rule as everywhere else here: the element
    /// first, its owner second, because `set_children` removes an adopted child
    /// from its previous parent. Called **before**
    /// `create_anonymous_block_boxes`, so there are no anonymous boxes yet whose
    /// members the element's rebuild could steal.
    ///
    /// Unconditional — it does not ask whether the element is still split. A
    /// gate would have to answer "will this pass split it again", and the pass
    /// that follows answers that anyway by re-splitting; a wrong gate here is
    /// the class of bug this function exists to fix.
    pub(super) fn restore_split_inlines(&mut self, was_split: Vec<RawNodeId>) {
        for id in was_split {
            if !self.tree.nodes.contains(id) {
                continue;
            }
            self.rebuild_effective_taffy_children(id);
            if let Some(owner) = Self::effective_taffy_owner(&self.tree.nodes, id) {
                self.rebuild_effective_taffy_children(owner);
            }
        }
    }

    /// Hide the white-space-only text items of flex and inline-grid containers
    /// (#2443): CSS Flexbox 1 §4 and CSS Grid 1 §6.1 render a child text run of
    /// nothing but white space "as if its text nodes were display:none", so it
    /// is no item — it takes no grid cell, no `gap` and no share of
    /// `justify-content`'s free space. A text child of such a container stays a
    /// Taffy text leaf, so the leaf's own `display` says so; every other text
    /// unit a container in scope holds gets the default back, for a text node
    /// that moved or whose container changed its `display`. (A block-level
    /// grid's text is an anonymous item, hidden where it is minted,
    /// `create_anonymous_block_boxes`.)
    pub(super) fn hide_blank_text_items(&mut self, scope: Option<&crate::ifc_scope::IfcScope>) {
        // Formatting containers only, as a scoped pass's `containers` are: a
        // `display: contents` wrapper is not one, and visiting it would hand
        // its text — a unit of the flex container above it — the default
        // `display` back, the winner then decided by slab order.
        let candidates: Vec<RawNodeId> = match scope {
            None => self
                .tree
                .nodes
                .iter()
                .filter(|(_, n)| crate::ifc_scope::is_formatting_container(n))
                .map(|(id, _)| id)
                .collect(),
            Some(scope) => scope.containers.clone(),
        };
        let shown = taffy::Display::DEFAULT;
        let mut units: Vec<RawNodeId> = Vec::new();
        for id in candidates {
            let Some(node) = self.tree.nodes.get_live(id) else {
                continue;
            };
            if !node.is_element() || node.is_anonymous_block_box {
                continue;
            }
            let item_container = matches!(
                node.display_mode,
                DisplayMode::Flex | DisplayMode::InlineFlex | DisplayMode::InlineGrid
            ) && !crate::replaced::ignores_inner_display(node);
            units.clear();
            Self::collect_run_units(&self.tree.nodes, id, &mut units);
            for &u in &units {
                let n = &self.tree.nodes[u];
                if !matches!(n.kind, NodeKind::Text(_)) {
                    continue;
                }
                let Some(t) = self.tree.taffy.taffy_of_node(n.id) else {
                    continue;
                };
                let want = if item_container && is_white_space_text(n) {
                    taffy::Display::None
                } else {
                    shown
                };
                if let Ok(old) = self.tree.taffy.style(t)
                    && old.display != want
                {
                    let mut st = old.clone();
                    st.display = want;
                    let _ =
                        self.tree
                            .taffy
                            .override_style(t, crate::node::OverrideSource::Display, st);
                }
            }
        }
    }

    /// Take every split inline's boxes into its block container's Taffy child
    /// list, and record the split so the next pass can undo it (#513).
    ///
    /// **Only the container's list is rebuilt, never the split inline's own**,
    /// and that asymmetry is load-bearing. By the time this runs,
    /// `create_anonymous_block_boxes` has already given each anonymous box its
    /// members, so rebuilding the inline element's list from its DOM children
    /// would steal those members straight back out of the boxes that lay them
    /// out. The element's Taffy node is left childless by the rebuild itself:
    /// every one of its children is a unit of the container — an anonymous box
    /// stands in for each inline run, and a block, out-of-flow or `display: none`
    /// child appears directly — so `set_children` on the container adopts all of
    /// them and Taffy removes each from its previous parent.
    ///
    /// **This pass is needed even when no anonymous box was minted**, which is
    /// the case `create_anonymous_block_boxes`' own rebuild cannot cover:
    /// `<a><div>card</div></a>` holds no inline content, so `has_inline` is false
    /// and no run exists, and without this the block would stay a Taffy child of
    /// the `<a>`. Measured consequence of skipping it — not hypothetical, and not
    /// merely untidy: with a block sibling before the `<a>`, Taffy positions the
    /// block relative to the `<a>` while paint reaches it directly from the
    /// container (the `<a>` is not in the box tree and its `layout` is zeroed), so
    /// it is drawn over that sibling.
    ///
    /// With a `scope`, only the scope's region nodes are looked at, and the
    /// entries the pass did not reach are kept (`kept`: what
    /// `setup_inline_formatting_contexts` left in the list after taking the
    /// in-scope ones out to restore).
    pub(super) fn split_inline_boxes(&mut self, scope: Option<&crate::ifc_scope::IfcScope>) {
        let split: Vec<RawNodeId> = match scope {
            None => self
                .tree
                .nodes
                .iter()
                .filter(|(_, node)| node.is_split_inline())
                .map(|(id, _)| id)
                .collect(),
            Some(scope) => scope
                .transparent_region()
                .filter(|&id| self.tree.nodes.get(id).is_some_and(|n| n.is_split_inline()))
                .collect(),
        };
        let kept: Vec<RawNodeId> = match scope {
            None => Vec::new(),
            Some(_) => std::mem::take(&mut self.tree.blocks.split_inlines),
        };
        if split.is_empty() {
            self.tree.blocks.split_inlines = kept;
            return;
        }

        let mut owners: Vec<RawNodeId> = Vec::new();
        for &id in &split {
            if let Some(owner) = Self::effective_taffy_owner(&self.tree.nodes, id)
                && !owners.contains(&owner)
            {
                owners.push(owner);
            }
        }
        for owner in owners {
            self.rebuild_effective_taffy_children(owner);
        }

        let mut all = kept;
        all.extend(split);
        self.tree.blocks.split_inlines = all;
    }

    /// Whether any ancestor of `id` (not `id` itself) has computed `display:
    /// none`.
    ///
    /// `display` does not inherit, so a node's own computed style says
    /// nothing about whether an ancestor's `display: none` keeps it from
    /// being rendered at all — the chain has to be walked, as
    /// `style_resolution::StyleResolver::ancestors_are_rendered` walks it for
    /// the transition start gate (#703). This is `setup_inline_formatting_contexts`'s
    /// own copy rather than a shared call: that one is private to
    /// `style_resolution` and additionally understands the restyle pass's
    /// "was hidden before this cascade" list, which has no analogue here —
    /// a layout pass only ever asks about the *current* tree.
    pub(super) fn has_display_none_ancestor(
        nodes: &crate::node_slab::NodeSlab,
        id: RawNodeId,
    ) -> bool {
        use crate::computed_style::values::DisplayValue;
        let mut current = nodes.get(id).and_then(|n| n.parent);
        while let Some(pid) = current {
            let Some(parent) = nodes.get_live(pid) else {
                break;
            };
            if parent.computed_style.display == DisplayValue::None {
                return true;
            }
            current = parent.parent;
        }
        false
    }
}
