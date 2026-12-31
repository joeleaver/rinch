//! Text-measure, text-layout, brush and IFC invalidation for a node and the
//! inline formatting context that holds it.

use crate::RinchDocument;
use crate::node::NodeKind;
use crate::node::RawNodeId;

impl RinchDocument {
    /// Everything a node's **typography** change owes the layout already taken
    /// from it (issues #654, #661, #678).
    ///
    /// Three derived things are baked from a node's font, and each is dropped by
    /// a different mechanism, which is why this is one function and not three
    /// call sites that drift:
    ///
    /// 1. the Parley layout of the IFC that holds the text —
    ///    [`Self::invalidate_ifc_for_node`], plus the IFC of each text child,
    ///    which is an **anonymous box** outside the element tree when the
    ///    run sits beside a block-level sibling or inside a split inline
    ///    (#513) and so is reached by no ancestor walk;
    /// 2. the box of any atomic inline above it, which no Taffy compute reaches
    ///    — [`Self::mark_atomic_inline_dirty`];
    /// 3. the Taffy leaf (`NodeContext::Text`) a text child is measured through
    ///    when it is a flex or grid item. Its measure reads this node's
    ///    typography live (`TextMeasure::of`), but Taffy caches a leaf measure
    ///    per available space and serves it back, so the leaf is marked dirty.
    ///
    /// Called from the cascade (`apply_stylo_styles_to_taffy`, gated on
    /// `ComputedStyle::same_text_layout_inputs`) and from the transition and
    /// animation ticks, which write `computed_style` **without** going through
    /// the cascade and so reach none of that gating by themselves.
    ///
    /// The cascade's gate is deliberately the **wider** of its two predicates —
    /// `same_text_layout_inputs` rather than `same_measured_text_inputs`, which
    /// is what decides `layout_dirty`. Step 2 is an O(depth) walk that does
    /// nothing unless a compute follows, and steps 1 and 3 are invalidations
    /// rather than work; so a property listed one predicate too wide costs a
    /// spare re-shape, and one listed too narrow leaves a box frozen.
    pub(crate) fn invalidate_text_measure_for_node(&mut self, node_id: RawNodeId) {
        self.invalidate_text_layout_for_node(node_id, true);
    }

    /// [`Self::invalidate_text_measure_for_node`], saying whether the change
    /// can move a size (`ComputedStyle::same_measured_text_inputs` failed) or
    /// only re-shapes glyphs in place (a colour): see
    /// [`Self::mark_atomic_inline_dirty_for`].
    pub(crate) fn invalidate_text_layout_for_node(&mut self, node_id: RawNodeId, sizes: bool) {
        if !self.tree.nodes.contains(node_id) {
            return;
        }
        self.invalidate_ifc_for_node(node_id);
        self.mark_atomic_inline_dirty_for(node_id, sizes);
        for child in self.tree.nodes[node_id].children.clone() {
            let Some(child_node) = self.tree.nodes.get_live(child) else {
                continue;
            };
            if !matches!(child_node.kind, NodeKind::Text(_)) {
                continue;
            }
            let taffy_id = self.tree.taffy.taffy_of_node(child_node.id);
            // A text run beside a block-level sibling is laid out by an
            // anonymous block box, and one inside a split inline (#513) by the
            // box around its fragment — neither in the element tree, so the
            // walk above, which asks this node and its ancestors, never finds
            // it. The text node's own `ifc_root` names that box. A text node is
            // never cascaded on its own, so this is the only call that can
            // reach it.
            if let Some(root) = child_node.ifc_root
                && root != node_id
            {
                self.invalidate_ifc_root(root);
            }
            if let Some(t) = taffy_id {
                let _ = self.tree.taffy.mark_dirty(t);
            }
        }
        // The anonymous boxes this node is the container of take their
        // `text-overflow: ellipsis` from it (`ellipsis_style_owner`, #1071),
        // and hold none of what that reads: neither `text-overflow` nor
        // `overflow` is inherited. The loop above reaches a box only through a
        // text child of this node, which a run inside a split `<span>` (#513)
        // is not — the span holds the text, and does not re-cascade when this
        // node's non-inherited properties change.
        // And they inherit from it: a box keeps the style it was minted with
        // until the next structural pass, and since parley 0.12 its line
        // boxes start from that style's strut (font size, line height), so a
        // `font-size` change of the container laid its text out against the
        // old strut (#663: 22px lines where a fresh layout made 20).
        self.inherit_to_run_boxes(node_id);
        for b in self.tree.nodes[node_id].run_boxes.clone() {
            self.invalidate_ifc_root(b);
        }
    }

    /// Give the anonymous boxes `node_id` is the container of the values they
    /// inherit from it as it is now.
    fn inherit_to_run_boxes(&mut self, node_id: RawNodeId) {
        let node = &self.tree.nodes[node_id];
        if node.run_boxes.is_empty() {
            return;
        }
        // One style for all of them, shared.
        let style: crate::computed_style::SharedComputedStyle =
            crate::computed_style::ComputedStyle::for_anonymous_box(&node.computed_style).into();
        for b in node.run_boxes.clone() {
            if let Some(b) = self.tree.nodes.get_mut(b) {
                b.computed_style = style.clone();
            }
        }
    }

    /// `node_id`'s `text-shadow` or text fill and stroke changed, and other
    /// nodes draw with them: its text children, which have no style of their
    /// own (a leaf in a flex box), or the root that lays their lines out, and
    /// the anonymous boxes it is the container of, which inherit them. Each
    /// is drawn anew, so each is paint-dirty (#3955).
    ///
    /// Not its element children: one that inherits the change is restyled
    /// itself, and comes here itself.
    pub(crate) fn note_text_ink_change(&mut self, node_id: RawNodeId) {
        self.inherit_to_run_boxes(node_id);
        let node = &self.tree.nodes[node_id];
        let mut boxes = node.run_boxes.clone();
        for &child in &node.children {
            if let Some(text) = self.tree.nodes.get_live(child).filter(|c| c.is_text()) {
                match text.ifc_root {
                    Some(root) if root == node_id => {}
                    Some(root) => boxes.push(root),
                    None => {
                        crate::paint::forget_phase_extents(&self.tree, child);
                        self.tree.damage.paint_dirty_nodes.push(child);
                    }
                }
            }
        }
        boxes.sort_unstable();
        boxes.dedup();
        crate::paint::forget_phase_extents(&self.tree, node_id);
        for b in boxes {
            crate::paint::forget_phase_extents(&self.tree, b);
            self.mark_restyled_for_paint(b);
        }
    }

    /// Drop the inline layouts `node_id`'s `color` is baked into as a brush:
    /// the IFC the node is in or is the root of, and the anonymous boxes that
    /// lay out its own text runs. Those are roots
    /// [`Self::invalidate_text_measure_for_node`] reaches; the rest of what
    /// that does is not owed. A colour moves no box and is no input of a text
    /// leaf's layout (paint colours a leaf from the live style, #904), so no
    /// atomic inline and no flex item's measure is marked, and a node in no
    /// IFC — a flex container whose text is a leaf — drops nothing.
    pub(crate) fn invalidate_text_brushes_for_node(&mut self, node_id: RawNodeId) {
        let node = &self.tree.nodes[node_id];
        let mut roots = node.run_boxes.clone();
        roots.extend(node.ifc_root);
        roots.extend(node.children.iter().filter_map(|&child| {
            let child = self.tree.nodes.get_live(child)?;
            matches!(child.kind, NodeKind::Text(_))
                .then_some(child.ifc_root)
                .flatten()
        }));
        if self.holds_ifc_layout(node_id) {
            roots.push(node_id);
        }
        roots.sort_unstable();
        roots.dedup();
        for root in roots {
            self.invalidate_ifc_root(root);
        }
    }

    /// Invalidate the IFC that owns a node (if any).
    ///
    /// Clears the IFC root's cached text_layout so it rebuilds on next layout pass.
    /// Also checks the parent's text_layout as a fallback when ifc_root hasn't been
    /// set yet (before the first layout pass).
    pub(crate) fn invalidate_ifc_for_node(&mut self, node_id: RawNodeId) {
        if let Some(ifc_root_id) = self.tree.nodes.get(node_id).and_then(|n| n.ifc_root) {
            self.invalidate_ifc_root(ifc_root_id);
            // An atomic inline (`inline-block`/`-flex`/`-grid`) is a member of
            // the IFC it sits in *and* the root of its own text, so its restyle
            // owes both: the outer layout (its box moved) and its own (its
            // glyphs changed). Reaching only the outer one left a `<button>`'s
            // label in its old colour and size after a class change.
            if self.holds_ifc_layout(node_id) {
                self.invalidate_ifc_root(node_id);
            }
        } else if self.holds_ifc_layout(node_id) {
            // The node itself IS the IFC root (block element containing inline text)
            self.invalidate_ifc_root(node_id);
        } else {
            self.invalidate_nearest_ifc_ancestor(node_id);
        }
    }

    /// Fallback for a node with no `ifc_root` yet (before the first layout
    /// pass): walk ancestors to the nearest one holding an IFC layout.
    fn invalidate_nearest_ifc_ancestor(&mut self, node_id: RawNodeId) {
        let mut cur = self.tree.nodes.get(node_id).and_then(|n| n.parent);
        while let Some(pid) = cur {
            if self.holds_ifc_layout(pid) {
                self.invalidate_ifc_root(pid);
                break;
            }
            cur = self.tree.nodes.get_live(pid).and_then(|n| n.parent);
        }
    }

    /// What a node being **moved** (or inserted) leaves behind: the IFC it
    /// was a *member* of, which lost it — never the node's **own** IFC, if it
    /// is a root (issue #914).
    ///
    /// A move does not change what a root is built from: its members, their
    /// text and their order all travel with it. What its new position *can*
    /// change reaches it by the two routes every other change takes. Its
    /// typography, inherited from a new parent or matched by a positional
    /// selector (`:nth-child`), arrives through the cascade, which compares the
    /// old and new text inputs and drops the layout itself when they differ
    /// (`ComputedStyle::same_text_layout_inputs`); its available width is a
    /// key of the measure cache and of `build_ifc_layouts`' rebuild test. And
    /// the structural pass re-signs it (the verb seeds its subtree), so a
    /// content change it somehow missed still drops it
    /// (`refresh_ifc_signatures`).
    ///
    /// [`Self::invalidate_ifc_for_node`] drops both for an atomic inline and
    /// the node's own for a block root; that is right for a restyle of the
    /// node, and for a move it re-shaped the moved row of every keyed `for`
    /// reorder — twice per row on a reversed list — with nothing changed.
    pub(crate) fn invalidate_ifc_left_by(&mut self, node_id: RawNodeId) {
        if let Some(ifc_root_id) = self.tree.nodes.get(node_id).and_then(|n| n.ifc_root) {
            self.invalidate_ifc_root(ifc_root_id);
        } else if !self.holds_ifc_layout(node_id) {
            self.invalidate_nearest_ifc_ancestor(node_id);
        }
    }

    /// Whether `node_id` holds a layout derived from an inline formatting
    /// context of its own: a paint layout, or sizes the measure function
    /// cached for it.
    fn holds_ifc_layout(&self, node_id: RawNodeId) -> bool {
        self.tree
            .nodes
            .get(node_id)
            .is_some_and(|n| n.text_layout.is_some())
            || self
                .tree
                .ifc
                .ifc_measure_cache
                .get(&node_id)
                .is_some_and(|e| !e.sizes.is_empty())
    }

    /// Drop everything derived from IFC root `root_id`'s content: the paint
    /// layout (`text_layout`), the measure function's cached sizes, and
    /// Taffy's own cached size for it — on the root and on its #466 measure
    /// leaf, since `mark_dirty` propagates up, not down.
    ///
    /// The Taffy marks are what make the cache drop reachable. A restyle that
    /// changes only an inline *member's* typography (a `span` inside the
    /// paragraph) marks no Taffy node on its way — the member is detached from
    /// Taffy — so without the mark on the root the compute serves the root's
    /// cached size and never calls the measure function at all. The member
    /// branch of [`Self::invalidate_ifc_for_node`] used to drop the paint
    /// layout and the cache and mark nothing, which was harmless only while an
    /// eager subtree drop on every attribute write marked the root by another
    /// route.
    pub(crate) fn invalidate_ifc_root(&mut self, root_id: RawNodeId) {
        if let Some(root) = self.tree.nodes.get_mut(root_id) {
            root.text_layout = None;
        }
        self.tree.ifc.dirty_ifc_text_roots.insert(root_id);
        self.tree.forget_ifc_measures(root_id);
        if let Some(taffy_id) = self.tree.taffy.taffy_of_node(root_id) {
            let _ = self.tree.taffy.mark_dirty(taffy_id);
        }
        self.mark_ifc_measure_dirty(root_id);
    }

    /// Clear ifc_root on a node and all its descendants — and take each out
    /// of the anonymous block box whose run it was in.
    ///
    /// Every verb that moves or removes a subtree calls this. The run is its
    /// old container's: a scoped structural pass sets the *new* container up
    /// but reaches the old one only while it is still in the document, and a
    /// member that kept its `run_box` reads as "claimed by a box" to the new
    /// container's root detection, which then withheld roothood from a grid
    /// holding nothing but that text (found by the scoped pass's random
    /// differential: a text moved out of a mixed container that was removed
    /// in the same frame). The whole-document pass cleaned every box every
    /// time, which hid it.
    pub(crate) fn clear_ifc_root_recursive(&mut self, node_id: RawNodeId) {
        // Use iterative approach to avoid stack overflow
        let mut stack = vec![node_id];
        while let Some(id) = stack.pop() {
            let Some(node) = self.tree.nodes.get_live_mut(id) else {
                continue;
            };
            node.ifc_root = None;
            stack.extend(node.children.iter().copied());
            if let Some(b) = node.run_box.take()
                && let Some(boxx) = self.tree.nodes.get_mut(b)
            {
                // Beside the last one taken out, as in the child lists: a
                // search from the front made taking out a long run quadratic
                // (#3995).
                let last = &mut self.tree.invalidation.last_run_member;
                last.remove(b, &mut boxx.run_members, id);
            }
        }
    }

    /// Invalidate IFC state for a parent element.
    /// Clears text_layout on the parent and ifc_root on all its inline children.
    /// Also marks the Taffy node dirty so the measure callback re-fires.
    pub(crate) fn invalidate_parent_ifc(&mut self, parent_id: RawNodeId) {
        // The mark on the #466 measure leaf inside matters here: without it a
        // text edit in a `text + absolute` container serves the leaf's cached
        // measure and the container's height never changes.
        self.invalidate_ifc_root(parent_id);
        // NOTE: Do NOT clear ifc_root on children here. This function handles
        // text/style invalidation where the IFC structure is unchanged. Clearing
        // ifc_root would prevent build_ifc_layouts() from finding this IFC root
        // (it discovers roots by checking child.ifc_root == Some(parent_id)),
        // and setup_inline_formatting_contexts() won't re-assign them because
        // ifc_dirty is not set for text-only changes.
    }
}
