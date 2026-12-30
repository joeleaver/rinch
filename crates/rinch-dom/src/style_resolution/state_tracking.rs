//! Interaction state tracking: hover, focus, active state changes and style recomputation.

use crate::RinchDocument;
use crate::node::RawNodeId;

impl RinchDocument {
    /// Update hover state: set the hovered node and its ancestors as hovered,
    /// clear previous hover, and invalidate styles only for nodes that Stylo
    /// flagged as hover-sensitive during selector matching.
    ///
    /// Returns `true` if a repaint is needed (some hover-sensitive node changed
    /// state). The `hovered_changed` out-parameter is set when the hovered node
    /// identity changed (used by the caller to dispatch `data-onenter`
    /// regardless of whether repaint is needed).
    pub fn update_hover(
        &mut self,
        new_hovered: Option<RawNodeId>,
        hovered_changed: &mut bool,
    ) -> bool {
        let old_hovered = self.tree.interaction.hovered_node;
        *hovered_changed = old_hovered != new_hovered;
        if !*hovered_changed {
            return false;
        }

        // Collect old hovered chain (node + ancestors)
        let mut old_chain = Vec::new();
        if let Some(old_id) = old_hovered {
            let mut current = Some(old_id);
            while let Some(id) = current {
                old_chain.push(id);
                current = self.tree.nodes.get(id).and_then(|n| n.parent);
            }
        }

        // Collect new hovered chain (node + ancestors)
        let mut new_chain = Vec::new();
        if let Some(new_id) = new_hovered {
            let mut current = Some(new_id);
            while let Some(id) = current {
                new_chain.push(id);
                current = self.tree.nodes.get(id).and_then(|n| n.parent);
            }
        }

        // Nodes whose hover state changes (symmetric difference), snapshotted
        // *before* it changes. Only nodes where Stylo's selector matching
        // actually evaluated `:hover` — meaning some CSS rule depends on this
        // node's hover state — are snapshotted: the `hover_sensitive` flag is
        // set by `match_non_ts_pseudo_class`. Which elements the change then
        // restyles (this one, its descendants for `.card:hover .title`, its
        // later siblings for `:hover + p`) is Stylo's invalidator's answer.
        let mut needs_repaint = false;
        for &id in old_chain.iter().filter(|id| !new_chain.contains(id)) {
            if self.node_is_hover_sensitive(id) {
                self.note_state_change(id);
                needs_repaint = true;
            }
        }
        for &id in new_chain.iter().filter(|id| !old_chain.contains(id)) {
            if self.node_is_hover_sensitive(id) {
                self.note_state_change(id);
                needs_repaint = true;
            }
        }

        // Clear old hover state
        for &id in &old_chain {
            if let Some(node) = self.tree.nodes.get_mut(id) {
                node.is_hovered = false;
            }
        }

        // Set new hover state
        for &id in &new_chain {
            if let Some(node) = self.tree.nodes.get_mut(id) {
                node.is_hovered = true;
            }
        }

        self.tree.interaction.hovered_node = new_hovered;

        if needs_repaint {
            self.tree.invalidation.styles_dirty = true;
        }

        needs_repaint
    }

    /// Whether `id` names a live node whose ancestor chain reaches the
    /// document root: in the document, not detached or freed.
    pub fn is_in_document(&self, id: RawNodeId) -> bool {
        self.depth_if_connected(id).is_some()
    }

    /// Re-anchor the hover state after the hovered node left the document
    /// (#2766), before the next [`Self::update_hover`].
    ///
    /// A removal does not touch hover: freeing the hovered node clears
    /// `hovered_node` and leaves its ancestors `is_hovered`, and detaching it
    /// leaves `hovered_node` naming a node whose parent chain stops at the
    /// detached subtree. Either way the next `update_hover` walked the old
    /// chain from there and never reached the ancestors still in the
    /// document, so their `:hover` stayed set however far the pointer went.
    /// As Chrome moves its hover element to the nearest ancestor still in the
    /// document when the hovered one is removed, `hovered_node` becomes the
    /// first connected node of `chain` (the hovered node and its ancestors,
    /// innermost first, as the pointer last saw them), and the nodes that
    /// left drop `is_hovered`. Nothing restyles here: the ancestors keep
    /// their state until `update_hover` compares it with what is under the
    /// pointer now. A no-op while the hovered node is still connected.
    pub fn settle_detached_hover(&mut self, chain: &[RawNodeId]) {
        let old = self.tree.interaction.hovered_node;
        if old.is_some_and(|id| self.is_in_document(id)) || (old.is_none() && chain.is_empty()) {
            return;
        }
        let mut current = old;
        while let Some(id) = current {
            let Some(node) = self.tree.nodes.get_mut(id) else {
                break;
            };
            node.is_hovered = false;
            current = node.parent;
        }
        let survivor = chain.iter().copied().find(|&id| self.is_in_document(id));
        for &id in chain {
            if Some(id) == survivor {
                break;
            }
            if let Some(node) = self.tree.nodes.get_mut(id) {
                node.is_hovered = false;
            }
        }
        self.tree.interaction.hovered_node = survivor;
    }

    fn node_is_hover_sensitive(&self, id: RawNodeId) -> bool {
        self.tree
            .nodes
            .get(id)
            .is_some_and(|n| n.hover_sensitive.get())
    }

    fn node_is_active_sensitive(&self, id: RawNodeId) -> bool {
        self.tree
            .nodes
            .get(id)
            .is_some_and(|n| n.active_sensitive.get())
    }

    /// A native range paints its pressed colours itself (#3774), so it is
    /// repainted when its `:active` flips, whatever the style sheets say.
    fn repaint_pressed_control(&mut self, id: RawNodeId) -> bool {
        let pressed_look = self.tree.nodes.get(id).is_some_and(|n| {
            n.computed_style.control.native && crate::form_control::step::is_range_input(n)
        });
        if pressed_look {
            self.push_dirty_flags(id, crate::node::DirtyFlags::PAINT);
        }
        pressed_look
    }

    fn node_is_focus_sensitive(&self, id: RawNodeId) -> bool {
        // The per-node flag is set by Stylo *matching* a focus pseudo-class
        // against the node — but a rule whose rightmost compound is a bare
        // focus pseudo (the theme's `:focus-visible { outline }`) lives in
        // stylo's state-gated `rare_pseudo_classes` bucket, which is skipped
        // entirely while the node is unfocused. The flag can then never be set
        // before the first focus arrives, so with such rules loaded every node
        // must be treated as focus-sensitive or the ring never paints
        // (`has_bare_focus_rules`, recomputed on stylesheet load).
        self.has_bare_focus_rules
            || self
                .tree
                .nodes
                .get(id)
                .is_some_and(|n| n.focus_sensitive.get())
    }

    /// Update focus state: set the focused node, clear previous focus,
    /// and invalidate styles only for nodes that Stylo flagged as
    /// focus-sensitive during selector matching.
    ///
    /// Returns `true` if a repaint is needed.
    pub fn update_focus(&mut self, new_focused: Option<RawNodeId>) -> bool {
        let old_focused = self.tree.interaction.focused_node;
        if old_focused == new_focused {
            return false;
        }

        // Snapshot before the state moves: only nodes some CSS rule depends
        // on for `:focus`.
        let mut needs_repaint = false;
        for id in [old_focused, new_focused].into_iter().flatten() {
            if self.node_is_focus_sensitive(id) {
                self.note_state_change(id);
                needs_repaint = true;
            }
        }

        // Clear old focus state. A blurred node can't show the keyboard focus
        // ring, so :focus-visible drops with :focus.
        if let Some(old_id) = old_focused
            && let Some(node) = self.tree.nodes.get_mut(old_id)
        {
            node.is_focused = false;
            node.is_focus_visible = false;
        }

        // Set new focus state
        if let Some(new_id) = new_focused
            && let Some(node) = self.tree.nodes.get_mut(new_id)
        {
            node.is_focused = true;
        }

        self.tree.interaction.focus_visible_forced = None;
        self.tree.interaction.focused_editable =
            new_focused.is_some_and(|id| crate::node::editable_by_style(&self.tree, id));
        self.tree.interaction.focused_node = new_focused;

        if needs_repaint {
            self.tree.invalidation.styles_dirty = true;
        }

        needs_repaint
    }

    /// Set or clear the keyboard focus ring (CSS `:focus-visible`) on a node.
    /// Tab-driven focus sets it; pointer-driven focus clears it (`update_focus`
    /// is a no-op when the clicked node already holds focus, so the pointer
    /// path clears the ring through here). Invalidates styles only when some
    /// CSS rule depends on this node's focus state.
    ///
    /// Returns `true` if a repaint is needed.
    pub fn set_focus_visible(&mut self, node_id: RawNodeId, visible: bool) -> bool {
        match self.tree.nodes.get(node_id) {
            Some(node) if node.is_focus_visible != visible => {}
            _ => return false,
        }
        let sensitive = self.node_is_focus_sensitive(node_id);
        if sensitive {
            self.note_state_change(node_id);
        }
        self.tree.nodes[node_id].is_focus_visible = visible;
        sensitive
    }

    /// Bring [`Interaction::focused_editable`](crate::node::Interaction::focused_editable)
    /// up to date with the style a resolve just computed (#3768): a
    /// `-webkit-user-modify` change on the focused element or an ancestor
    /// (a `contenteditable` write, a class, an inline style) makes it match
    /// `:focus-visible` or stop, with no focus move. The snapshot is taken
    /// before the copy moves, as for any state change.
    ///
    /// Returns `true` when some CSS rule depends on the node's focus state,
    /// so the caller resolves again for the new state.
    pub(crate) fn sync_focused_editable(&mut self) -> bool {
        let Some(id) = self.tree.interaction.focused_node else {
            return false;
        };
        let now = crate::node::editable_by_style(&self.tree, id);
        if now == self.tree.interaction.focused_editable {
            return false;
        }
        let sensitive = self.node_is_focus_sensitive(id);
        if sensitive {
            self.note_state_change(id);
        }
        self.tree.interaction.focused_editable = now;
        sensitive
    }

    /// Force `:focus-visible` on or off for the focused node's current focus,
    /// or stop forcing it (`None`): a focus's `focusVisible` option
    /// (`FocusOptions::focus_visible`, #3767). Kept until the node loses the
    /// focus ([`update_focus`](Self::update_focus) clears it); a node that is
    /// not focused is left alone. Invalidates styles only when some CSS rule
    /// depends on this node's focus state.
    ///
    /// Returns `true` if a repaint is needed.
    pub fn force_focus_visible(&mut self, node_id: RawNodeId, forced: Option<bool>) -> bool {
        let interaction = &self.tree.interaction;
        if interaction.focused_node != Some(node_id) || interaction.focus_visible_forced == forced {
            return false;
        }
        let sensitive = self.node_is_focus_sensitive(node_id);
        if sensitive {
            self.note_state_change(node_id);
        }
        self.tree.interaction.focus_visible_forced = forced;
        sensitive
    }

    /// Update active (mouse-pressed) state: set the active node and its
    /// ancestors, clear previous active, and invalidate styles only for
    /// nodes that Stylo flagged as active-sensitive during selector matching.
    ///
    /// Returns `true` if a repaint is needed.
    pub fn update_active(&mut self, new_active: Option<RawNodeId>) -> bool {
        let old_active = self.tree.interaction.active_node;
        if old_active == new_active {
            return false;
        }

        // Collect old active chain (node + ancestors)
        let mut old_chain = Vec::new();
        if let Some(old_id) = old_active {
            let mut current = Some(old_id);
            while let Some(id) = current {
                old_chain.push(id);
                current = self.tree.nodes.get(id).and_then(|n| n.parent);
            }
        }

        // Collect new active chain (node + ancestors)
        let mut new_chain = Vec::new();
        if let Some(new_id) = new_active {
            let mut current = Some(new_id);
            while let Some(id) = current {
                new_chain.push(id);
                current = self.tree.nodes.get(id).and_then(|n| n.parent);
            }
        }

        // Snapshot the nodes whose active state changes AND that have CSS
        // rules depending on :active, before it changes.
        let mut needs_repaint = false;
        for &id in old_chain.iter().filter(|id| !new_chain.contains(id)) {
            if self.node_is_active_sensitive(id) {
                self.note_state_change(id);
                needs_repaint = true;
            }
            needs_repaint |= self.repaint_pressed_control(id);
        }
        for &id in new_chain.iter().filter(|id| !old_chain.contains(id)) {
            if self.node_is_active_sensitive(id) {
                self.note_state_change(id);
                needs_repaint = true;
            }
            needs_repaint |= self.repaint_pressed_control(id);
        }

        // Clear old active state
        for &id in &old_chain {
            if let Some(node) = self.tree.nodes.get_mut(id) {
                node.is_active = false;
            }
        }

        // Set new active state
        for &id in &new_chain {
            if let Some(node) = self.tree.nodes.get_mut(id) {
                node.is_active = true;
            }
        }

        self.tree.interaction.active_node = new_active;

        if needs_repaint {
            self.tree.invalidation.styles_dirty = true;
        }

        needs_repaint
    }
}
