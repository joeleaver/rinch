//! `display: contents` transparency, collecting out-of-flow boxes, reattaching departed children,
//! and marking inline descendants.

use super::*;

impl RinchDocument {
    /// Whether a `display:contents` node is *transparent to the surrounding
    /// inline formatting context* — i.e. it wraps no block-level box, so every
    /// box it flattens into the ancestor belongs to that ancestor's IFC.
    ///
    /// `display:contents` is common in rsx output (`Vec<NodeHandle>` children,
    /// reactive text spans), and such a wrapper very often holds *block*
    /// content. A wrapper like that is NOT part of the ancestor's IFC: its
    /// blocks are ordinary in-flow boxes that the paint tree-walk must descend
    /// into. Marking it with `ifc_root` (which tells paint "the IFC draws this,
    /// skip it") would silently drop the whole subtree from the scene (the
    /// regression `a433811` introduced: rows kept their layout boxes but were
    /// never drawn).
    ///
    /// It does **not** require that inline content actually be found: an empty
    /// or comment-only wrapper has nothing to paint either way, and treating it
    /// as transparent keeps document order intact for the inline content around
    /// it. (A sibling predicate that *did* require it,
    /// `contents_wraps_only_inline`, was deleted in #586 once the IFC-root scan
    /// began reading units and answered its question directly.)
    ///
    /// # It is the memoized classifier now, not a per-call scan
    ///
    /// This used to walk the wrapper's subtree on every call
    /// (`scan_contents_children`, deleted with #513's split), so a chain of
    /// nested wrappers was rescanned once per ancestor. It reads
    /// [`Node::contributes_in_flow_block`] instead — the same question, answered
    /// bottom-up once per `ifc_dirty` pass by
    /// [`Self::recompute_contributes_in_flow_block`].
    ///
    /// **The two answers are not identical, and the difference is the point.**
    /// The field recurses through a `display: inline` element and the old scan
    /// did not, so a wrapper holding `<a>x<div/>y</a>` is *opaque* here and was
    /// *transparent* before. That is the correct answer — the wrapper does hold
    /// an in-flow block-level box — and it was not safe to adopt before the split
    /// existed: such a container was still an IFC root, so calling the wrapper
    /// opaque stopped the marking pass and the walk at it and dropped everything
    /// after it (`split_inline_predicate_tests`'
    /// `the_transparency_scan_is_not_switched_over_yet`, landed with the
    /// classifier for exactly this, and rewritten here).
    ///
    /// It is safe now because the container is no longer a root: the `<a>` is
    /// flattened into its units, so it holds an in-flow block-level unit, an
    /// anonymous box takes each inline run, and nothing asks this question of it
    /// at all. Measured, not argued — the fixture asserts the shape renders like
    /// its wrapper-free twin.
    ///
    /// # The *opaque* answer has no witness, and the argument is now closed
    ///
    /// The mutant that makes this return `true` unconditionally — "every wrapper
    /// is transparent" — survives `-p rinch-dom -p rinch`. It was filed with the
    /// two `break` arms in `mark_inline_descendants` and `walk_inline_children`
    /// as one cause, three arms (#615). **Those two turned out to be reachable
    /// and now have witnesses; this one is different, and the route that
    /// witnessed them cannot witness it.** Do not carry the three over as one
    /// fact any more.
    ///
    /// The induction, over the fold's own recursion. `contributes_in_flow_block`
    /// is `true` only for a node `recompute_contributes_in_flow_block` reached,
    /// i.e. an attached one. Take an attached wrapper `W` with the field set, and
    /// ask who could pass it to this function:
    ///
    /// * **a child of an IFC root `R`** (the marking pass, and the measure-leaf
    ///   decision loop) — `W`'s field is set only because some descendant reached
    ///   through boxless/`display: inline` nodes is an `InFlowBlock`, which is
    ///   exactly the chain `collect_run_units` follows, so that block **is** a
    ///   unit of `R`. Then `has_block` holds, every inline unit carries a
    ///   `run_box`, and **`R` is not a root** — which is what saves both sites.
    ///   Note the measure-leaf loop reaches its `Contents` arm over `R`'s *raw*
    ///   `children` and never calls the collector at all, so "the collector
    ///   flattens it" is not that site's reason; not being a root is.
    ///   Contradiction;
    /// * **a child of a `display: inline` element `E` the walk recursed into** —
    ///   if `W` contributes then so does `E` (the fold descends into an inline
    ///   element unconditionally), so `E` is a split inline, so `E` is never a
    ///   unit and the walk never reaches it. Contradiction;
    /// * **a child of a transparent wrapper the walk recursed into** — that
    ///   wrapper's field is `false`, so no child of it contributes.
    ///   Contradiction.
    ///
    /// And the staleness route that falsified the other two arms' version of this
    /// argument **inverts here**: a detached subtree has the field cleared to
    /// `false`, so however many blocks a wrapper in it holds, it answers
    /// *transparent*. That is the half of the argument a future reader can check.
    /// `ifc_classifier_tests`'
    /// `a_detached_contents_wrapper_answers_transparent_inside_a_detached_inline`
    /// pins it, and it pins the *answer* rather than only the field it reads: the
    /// wrapper ends up carrying `ifc_root`, and only the transparent branch marks —
    /// the opaque one `break`s first — so the mark is proof this function ran and
    /// answered `true`. (The fixture puts the wrapper inside an `<a>` for exactly
    /// that reason. Directly under the container it would never be reached, which
    /// is the induction's first case, and an earlier version of this sentence
    /// claimed a reach that was not happening.)
    ///
    /// **A fourth arm rides on the same zero** and is recorded here rather than
    /// left to be re-derived: the `else { in_flow_stays_attached = true }` branch of
    /// `setup_inline_formatting_contexts`' measure-leaf loop is entered only on an
    /// opaque answer, so it is unwitnessed by this same induction.
    ///
    /// Of 67 constructed shapes, the ones carrying a `display: contents` wrapper
    /// do reach this function — stylesheet flips, class flips,
    /// `position: absolute → static`, `display: none → block`,
    /// `inline-block → block`, `set_inner_html`, `replace_node`, nested wrappers,
    /// detached wrappers — and neither they nor the whole suite **ever** take the
    /// opaque branch. It is kept rather than collapsed to `true` because
    /// the induction assumes a fresh fold, which is guaranteed only for the
    /// marking pass — the walk may read a fold one pass old — and because the
    /// transparent answer is very much live (rsx emits a `display: contents`
    /// wrapper for every `if`/`match`/`for`). **Deleting it is a behaviour change
    /// in a direction no test can see**, which is the #585 standard for keeping
    /// it.
    pub(super) fn contents_is_inline_transparent(
        nodes: &crate::node_slab::NodeSlab,
        node_id: RawNodeId,
    ) -> bool {
        nodes
            .get(node_id)
            .is_none_or(|node| !node.contributes_in_flow_block)
    }

    /// Collect, in flattened DOM order, the Taffy ids of the out-of-flow boxes
    /// a **transparent** `display:contents` wrapper flattens into its IFC root,
    /// descending through nested (necessarily transparent) wrappers.
    ///
    /// `sync_display_contents` reparented these boxes into the root's Taffy
    /// node, and — unlike the wrapper's in-flow content, which the marking pass
    /// detaches — they stay attached there: the IFC never claims an out-of-flow
    /// box (#289). The measure-leaf canonicalization must therefore count them
    /// exactly like the root's own out-of-flow children, or `set_children`
    /// silently drops them from layout.
    ///
    /// Classification is [`Node::inline_flow_role`] — display before
    /// position, always (#366): a nested `Contents` wrapper is recursed into
    /// even when it also declares `position: absolute` (boxless — no box to
    /// take out of flow), and `display:none` generates no box. A flip of that
    /// precedence here would silently drop the wrapper's out-of-flow
    /// descendants from layout. An in-flow block-level box cannot occur here:
    /// the wrapper was judged transparent, which the scan answers only when no
    /// such box exists at any depth.
    pub(super) fn collect_contents_out_of_flow(
        tree: &crate::node::NodeTree,
        wrapper_id: RawNodeId,
        out: &mut Vec<taffy::NodeId>,
    ) {
        let nodes = &tree.nodes;
        for &child_id in &nodes[wrapper_id].children {
            let Some(child) = nodes.get_live(child_id) else {
                continue;
            };
            match child.inline_flow_role() {
                InlineFlowRole::Contents => {
                    Self::collect_contents_out_of_flow(tree, child_id, out);
                }
                InlineFlowRole::OutOfFlow => {
                    if let Some(child_taffy) = tree.taffy.taffy_of_node(child.id) {
                        out.push(child_taffy);
                    }
                }
                // Comments and `display: none` have no box; inline content
                // was detached into the IFC by the marking pass — an out-of-flow
                // box beneath an inline element is a unit of its host and is
                // collected by the root loop from the units, not from here
                // (#591); an in-flow block cannot occur (see above).
                InlineFlowRole::Comment
                | InlineFlowRole::NoBox
                | InlineFlowRole::Inline
                | InlineFlowRole::InFlowBlock => {}
            }
        }
    }

    /// Restore every box a previous [`Self::mark_inline_descendants`] pass
    /// detached and that is no longer inline content (#597).
    ///
    /// # The shape of the bug
    ///
    /// The detach is correct and the *re*-attach did not exist. Inline content
    /// is laid out by Parley and drawn by its IFC root, so the marking pass
    /// removes it from the root's Taffy child list. Nothing ever put a box back
    /// when the reason for removing it went away, so an element restyled from
    /// inline-level to block-level at runtime — a bare `<button>` handed
    /// `display: flex`, a `<span>` whose parent became a flex container and
    /// blockified it — ended with **no Taffy parent at all**, its parent's child
    /// list empty, and the box it happened to have while it was inline: a stale
    /// one, or `0x0` where it had never been laid out as a box. Laid out by
    /// nobody, and drawn by nobody either once its `ifc_root` cleared.
    ///
    /// This is [`crate::node::Node::contents_spliced`]'s shape exactly (#520),
    /// one pass along: a departure the tree records so a later pass can undo it.
    ///
    /// # The gate is "will the marking pass take this back", asked of both ends
    ///
    /// [`Self::mark_inline_descendants`] detaches in two arms — inline content,
    /// and a `display: none` child whose attached Taffy node would make its
    /// root's measure structurally unreachable (#466, #487) — and both record
    /// the departure. What decides a heal is not which arm ran but whether the
    /// marking pass would detach the node **again**, and that takes **two**
    /// facts, not one:
    ///
    /// - the node's own role today. Only `Inline`, `Comment` and `NoBox` are
    ///   ever detached, so a departed node whose role is now `InFlowBlock` or
    ///   `OutOfFlow` is one no IFC will take back.
    /// - whether its owner **is** an IFC root on this pass — the `ifc_roots`
    ///   the root scan just found, which is why this runs after that scan. The
    ///   role half alone leaves a text node
    ///   stranded for ever when the **container** stops being a block container:
    ///   a text node's role is `Inline` whatever happens to it, so the gate
    ///   skipped it, while no marking pass runs for a root that is no longer
    ///   one. `<div>text</div>` restyled to `display: flex` left the text with
    ///   no Taffy parent and `ifc_root = None` — a `C orphan`, reproduced on
    ///   `main` before #592 went anywhere near it — and #592 widened the shape
    ///   to every `inline-block`, a bare `<button>` included, because an
    ///   `inline-block` is a block container now and so detaches its own text.
    ///
    /// A child that is still hidden under an owner that is still a root keeps
    /// its record and stays out.
    ///
    /// The owner half used to ask only whether the owner *could* be a root —
    /// a block container that is not `display: contents` — and that stranded a
    /// box. A block whose last rendered inline child is switched to
    /// `display: none` can still establish an IFC but no longer does, so no
    /// marking pass runs for it, and every child it had detached (the newly
    /// hidden span, and a hidden sibling detached under #487) stayed out of its
    /// Taffy list for good. The block kept the one-line box it measured as a
    /// root: 22px where the same document built hidden measures 0
    /// (`hidden_last_inline_tests`). Asking about the roots this pass actually
    /// found is exact rather than permissive. It is not free — the steady state
    /// walks to each departed node's owner and builds one set of the roots —
    /// but only on a structural pass, and on a scoped one only over its regions.
    ///
    /// **What the gate is measured to do, and what it is not.** Its first job is
    /// that the steady state costs nothing. Its second is that it does not
    /// rebuild lists it has no business rebuilding: the mutant that removes it
    /// entirely is killed across `-p rinch-dom -p rinch` by exactly one fixture,
    /// `ifc_leaf_invariant_tests`'
    /// `the_validator_fires_inside_setup_on_a_marked_root_that_kept_a_child`,
    /// whose deliberately doctored extra Taffy child an ungated heal silently
    /// removes before the leaf-invariant validator can see it.
    ///
    /// The `NoBox` arm specifically is **not** distinguished by anything in that
    /// scope — a mutant that heals hidden children survives it. That is because
    /// the placement below makes it harmless rather than because it is
    /// pointless: the heal runs before the marking pass, whose `NoBox` arm
    /// detaches such a child again on the same pass. It is written this way
    /// because the question the gate asks is "will the marking pass take this
    /// back", and for a hidden child the answer is yes; do not read the mutant's
    /// survival as licence to widen it.
    ///
    /// `Contents` is deliberately not healed here even though it is not
    /// detachable either: a boxless wrapper has no id in any effective child
    /// list, so the rebuild below could not restore it, and
    /// [`Self::sync_display_contents`]'s own departed-wrapper pass owns that
    /// case. Its record is **kept**, so the heal still fires if it later becomes
    /// a box again.
    ///
    /// # Whole-list rebuild, before the marking pass
    ///
    /// The restore rebuilds the departed node's **effective Taffy parent's**
    /// entire child list from
    /// [`Self::collect_effective_taffy_children`] — the authority for that
    /// order, and the only thing that knows about anonymous block boxes and
    /// `display: contents` flattening — rather than inserting one id at a
    /// guessed index. That list also contains the owner's *inline* children, so
    /// this must run **before** the marking pass and not after it: the pass
    /// removes them again.
    ///
    /// That ordering is measured, not argued, and the shape it shows up in is
    /// narrower than "an IFC's content would stay attached" — which is why it
    /// took a fixture of its own to see. The owner of a healed node is almost
    /// never a live IFC root: a container holding a block-level child alongside
    /// inline content is mixed content, so `create_anonymous_block_boxes` boxes
    /// the run and the container is not discovered as a root at all. The
    /// exception is `text + absolute`, which mints no anonymous box (#406) — so
    /// the container stays a root, and a root whose only attached child is
    /// out-of-flow is given a Taffy-only measure leaf (#466). Healing after the
    /// root loop rebuilds that root's list from the DOM and throws the leaf
    /// away with it, along with the detach of its text.
    /// `a_healed_out_of_flow_child_leaves_its_roots_measure_leaf_alone` is the
    /// pin; before it was written, the mutant that moves this call after the
    /// loop survived all twelve other fixtures.
    ///
    /// In the steady state it does nothing at all: a node that is still inline
    /// content fails the gate, so no list is rebuilt and no Taffy node is
    /// dirtied on a pass where nothing crossed.
    pub(super) fn reattach_departed_ifc_children(
        &mut self,
        ifc_roots: &[RawNodeId],
        scope: Option<&crate::ifc_scope::IfcScope>,
    ) {
        let mut departed: Vec<RawNodeId> = Vec::new();
        let roots: std::collections::HashSet<RawNodeId> = ifc_roots.iter().copied().collect();
        let mut owners: Vec<RawNodeId> = Vec::new();
        // A node can only stop being inline content of its IFC through a
        // change to itself or to the container holding it, and either one puts
        // it in the scope of a scoped pass.
        let candidates: Vec<RawNodeId> = match scope {
            None => self.tree.nodes.iter().map(|(id, _)| id).collect(),
            Some(scope) => scope.region.iter().map(|r| r.0).collect(),
        };
        for id in candidates {
            let Some(node) = self.tree.nodes.get(id) else {
                continue;
            };
            if !node.ifc_detached {
                continue;
            }
            let owner = Self::effective_taffy_owner(&self.tree.nodes, id);
            match node.inline_flow_role() {
                // Not restorable by a list rebuild whatever the owner is: a
                // boxless wrapper has no id in any effective child list.
                InlineFlowRole::Contents => continue,
                // Still detachable — but only while something is there to
                // detach it. Keep the record and leave it alone; otherwise fall
                // through and heal.
                InlineFlowRole::Inline | InlineFlowRole::Comment | InlineFlowRole::NoBox
                    if owner.is_some_and(|o| roots.contains(&o)) =>
                {
                    continue;
                }
                _ => {}
            }
            departed.push(id);
            if let Some(owner) = owner
                && !owners.contains(&owner)
            {
                owners.push(owner);
            }
        }
        if departed.is_empty() {
            return;
        }

        for owner in owners {
            let Some(owner_taffy) = self.tree.taffy.taffy_of_node(owner) else {
                continue;
            };
            let children = Self::collect_effective_taffy_children(&self.tree, owner);
            let _ = self.tree.taffy.set_children(owner_taffy, &children);
            // As in `sync_display_contents`: a reparented child may carry cache
            // entries from its old position, and Taffy's dirty propagation stops
            // at an already-empty ancestor. Belt and braces, and said so
            // honestly — the mutant that deletes both calls survives
            // `-p rinch-dom -p rinch`, so no fixture here is known to need them.
            for &child_taffy in &children {
                let _ = self.tree.taffy.mark_dirty(child_taffy);
            }
            let _ = self.tree.taffy.mark_dirty(owner_taffy);
        }

        // Re-derive the record from what actually happened rather than assuming
        // the rebuild reached every node: an owner with no box, or a node
        // whose owner's list legitimately does not name it, keeps its record and
        // is tried again next pass. Cheap accuracy rather than a fix — leaving
        // the record set forever costs a redundant rebuild per pass and nothing
        // else, and the mutant that does exactly that survives the suite.
        for id in departed {
            let still_out = self
                .tree
                .taffy
                .taffy_of_node(id)
                .is_none_or(|t| self.tree.taffy.parent(t).is_none());
            self.tree.nodes[id].ifc_detached = still_out;
        }
    }

    /// Detach the inline descendants of an IFC root from Taffy and mark their
    /// `ifc_root`, flattening through `display:contents` wrappers.
    ///
    /// Direct inline children are removed from the root's Taffy node (so Parley
    /// lays them out) and get `ifc_root` set. A `display:contents` wrapper
    /// generates no box, so it is transparent *when it wraps no block-level
    /// box*: it is then marked with this root's id (so IFC discovery finds this
    /// container and paint skips the wrapper in the normal tree walk) and
    /// recursed into, so its inline grandchildren — which
    /// `sync_display_contents` reparented into `root_taffy` — are detached and
    /// joined to this IFC too (issue #61). A wrapper that *does* hold a block box
    /// is left unmarked and ends the marking pass, mirroring
    /// [`Self::walk_inline_children`], which stops building the line there.
    ///
    /// The set of nodes marked here must be *exactly* the set
    /// [`Self::walk_inline_children`] flows into this IFC, so both consume
    /// [`Node::inline_flow_role`] and act on it the same way (#366): inline
    /// content joins, an out-of-flow or boxless child is walked past, an
    /// in-flow block-level child (or the opaque contents wrapper standing for
    /// one) **stops** the pass. The recursion follows the walk's rule too:
    /// down through `display: inline` elements and transparent
    /// `display:contents` wrappers, and **not** into an **atomic inline**
    /// ([`crate::node::DisplayMode::is_atomic_inline`]), which is a box the IFC
    /// only measures and places — its interior is laid out and painted by
    /// Taffy, on its own.
    pub(super) fn mark_inline_descendants(
        &mut self,
        root_id: RawNodeId,
        node_id: RawNodeId,
        root_taffy: taffy::NodeId,
    ) {
        // Read the root's Taffy children once. Taffy hands back an owned `Vec`,
        // so asking per child cloned the whole list on every iteration — and the
        // recursion below multiplies that by the number of inline descendants.
        let root_taffy_children = self.tree.taffy.children(root_taffy).unwrap_or_default();
        // An anonymous block box reaches its run through `run_members`, not
        // `children` — it has none, and is not in the element tree at all
        // (#566). Every other node walks its children as before.
        let children: Vec<RawNodeId> = self.tree.nodes[node_id].ifc_children().to_vec();
        for child_id in children {
            let (role, is_inline_element, is_text, child_taffy) =
                match self.tree.nodes.get_live(child_id) {
                    Some(c) => (
                        c.inline_flow_role(),
                        c.is_element() && c.display_mode == DisplayMode::Inline,
                        c.is_text(),
                        self.tree.taffy.taffy_of_node(c.id),
                    ),
                    None => continue,
                };
            match role {
                InlineFlowRole::Contents => {
                    // Only a wrapper that holds *no block-level box* is part of
                    // this IFC. One that wraps blocks (an rsx `Vec<NodeHandle>`
                    // child, a component's subtree) keeps `ifc_root == None` so the
                    // paint tree-walk still descends into it — marking it would
                    // make paint skip the wrapper and every box beneath it.
                    //
                    // `break`, not `continue`: `walk_inline_children` treats such a
                    // wrapper exactly like the block it wraps and *stops* building
                    // the line at it, so anything after it never reaches Parley.
                    // Marking a later sibling would make paint skip a box that the
                    // IFC then never draws — the same silent disappearance, one
                    // sibling along. Stopping here leaves those boxes in Taffy, so
                    // they still lay out and paint (as a block would after a block).
                    if !Self::contents_is_inline_transparent(&self.tree.nodes, child_id) {
                        break;
                    }
                    if let Some(c) = self.tree.nodes.get_live_mut(child_id) {
                        c.ifc_root = Some(root_id);
                        if c.display_mode.is_atomic_inline() {
                            self.tree.ifc.atomic_inline_registry.insert(child_id);
                        }
                    }
                    self.mark_inline_descendants(root_id, child_id, root_taffy);
                }
                // A comment rides with the inline arm: it has no Taffy node to
                // detach and no interior to recurse into, but the mark keeps
                // IFC discovery (`build_ifc_layouts` finds roots by marked
                // children) seeing a comment-only container.
                InlineFlowRole::Comment | InlineFlowRole::Inline => {
                    // Detach from the Taffy node's *actual current parent*
                    // (`taffy.parent`), not from a test against
                    // `root_taffy_children` (#653, review of #1333). That test
                    // only ever matches a member whose own `taffy_id` is a
                    // *direct* Taffy child of the outermost root — true for a
                    // `<span>` found at this recursion's top level, never true
                    // for a text node (or anything else) nested one level
                    // deeper inside it, because *its* Taffy parent is the
                    // span's Taffy node, not the root's. Such a member used to
                    // be marked `ifc_root = Some(root_id)` with its Taffy
                    // attachment left untouched, orphaned only as a side
                    // effect of the span above it being detached — and if
                    // that attachment was ever reachable and computed again
                    // (e.g. the span briefly became its own IFC root on an
                    // intervening `display` toggle, #1333's review fixture),
                    // the stale box it picked up then survived every pass
                    // after, forever, with nothing to correct it. Asking Taffy
                    // for the actual parent instead removes the member from
                    // wherever it really is, at any nesting depth, so no
                    // lingering attachment is ever left for a later,
                    // unrelated reachability change to feed a real compute.
                    //
                    // A text node is not detached but **released**: IFC
                    // content has no Taffy node at all (`text_leaf.rs`), so
                    // a leaf it was given as a possible Taffy box goes.
                    if is_text {
                        self.release_text_leaf(child_id);
                    } else if let Some(child_taffy) = child_taffy
                        && let Some(actual_parent) = self.tree.taffy.parent(child_taffy)
                    {
                        let _ = self.tree.taffy.remove_child(actual_parent, child_taffy);
                        // Record the departure (#597). Only where the removal
                        // actually happened: a node with no current Taffy
                        // parent is already detached and is not this root's to
                        // claim.
                        if let Some(c) = self.tree.nodes.get_live_mut(child_id) {
                            c.ifc_detached = true;
                        }
                    }
                    if let Some(c) = self.tree.nodes.get_live_mut(child_id) {
                        c.ifc_root = Some(root_id);
                        // A member is no text leaf: its root lays out and
                        // paints its text. A leaf layout left from when it was
                        // a flex or grid item's text answered the caret and
                        // glyph queries (#970). Only a text node can hold one;
                        // for an element taking this arm (a span, an atomic
                        // inline) the clear is a no-op.
                        c.cached_text_parley = None;
                        if c.display_mode.is_atomic_inline() {
                            self.tree.ifc.atomic_inline_registry.insert(child_id);
                        }
                    }
                    // Everything inside a `display: inline` element belongs to this
                    // IFC too. Marking the `<a>` and stopping was enough for text —
                    // `walk_inline_children` recurses through it either way — but it
                    // left any inline-block descendant with `ifc_root == None`, so
                    // `compute_inline_block_layouts` never measured it and the
                    // `InlineBox` pushed for it read a `layout` that was still zero:
                    // an `<img>` inside a link disappeared, right `src` and computed
                    // size, 0x0 box.
                    //
                    // An `inline-block` is where the recursion stops, exactly as it
                    // does in `walk_inline_children`. Its interior is Taffy's, not
                    // this IFC's: marking it would make `read_layout_results` hold a
                    // nested inline-block at its stale x/y (it keeps the IFC's
                    // position for anything carrying an `ifc_root`), make
                    // `ifc_content_box_offset` add this root's padding to its hit
                    // rect, resolve its percentage sizes against the wrong
                    // containing block, and strip `cached_text_parley` from the text
                    // inside every `<button>`.
                    if is_inline_element {
                        self.mark_inline_descendants(root_id, child_id, root_taffy);
                    }
                }
                InlineFlowRole::NoBox => {
                    // A `display: none` child generates no box at all — which is
                    // exactly why `contributes_in_flow_block` does not count it
                    // when deciding that a contents wrapper is transparent to
                    // this IFC. But its
                    // Taffy node — reparented here by `sync_display_contents`, or
                    // a direct sibling of the wrapper — still counts toward
                    // Taffy's `has_children`, and one attached child makes this
                    // root's measure structurally unreachable (the leaf invariant
                    // on [`NodeContext::InlineRoot`]): the container collapsed to
                    // `h = 0` with its visible text laid out but never given a
                    // box. Detach it like the inline children. When it becomes
                    // visible again, the display change seeds a structural pass and
                    // `sync_display_contents`'s rebuild re-attaches it from DOM
                    // order. Not marked with `ifc_root` — it is not this IFC's
                    // content, it is nobody's content.
                    //
                    // **This comment used to claim the detach was free (#543)**
                    // — "it takes no space under any algorithm, so the only
                    // geometry this changes is the collapse itself". False.
                    // `read_layout_results` reads `taffy.layout()` per DOM node,
                    // and Taffy keeps serving a **detached** node the layout it
                    // last computed, so the box survived the detach and was
                    // written straight back onto the node every pass. A closed
                    // overlay stayed drawn, and — because `hit_test_node` reads
                    // `layout` and tests `visibility`, not `display` — stayed
                    // clickable.
                    //
                    // Nothing is zeroed *here*: the repair belongs where the box
                    // is written, beside the `Contents` branch of
                    // `read_layout_results` that already exists for exactly this
                    // hazard. Zeroing here as well would be a second authority
                    // for the same fact, and this pass does not run on every
                    // frame (only a structural change runs it) while that one does.
                    if let Some(child_taffy) = child_taffy
                        && root_taffy_children.contains(&child_taffy)
                    {
                        let _ = self.tree.taffy.remove_child(root_taffy, child_taffy);
                        // Recorded like the inline detach (#597) — *departed*,
                        // not *inline*. The heal gate reads the node's current
                        // role, not the arm that removed it, so a child that is
                        // still `display: none` is skipped and one that has
                        // become block-level is restored.
                        if let Some(c) = self.tree.nodes.get_live_mut(child_id) {
                            c.ifc_detached = true;
                        }
                    }
                }
                InlineFlowRole::OutOfFlow => {
                    // Left in place, unmarked, and walked past — deliberately:
                    // an absolute or fixed box keeps its Taffy node and an
                    // `ifc_root` of `None`, which is what lets it paint from
                    // its stacking root rather than from this IFC (#289), and
                    // `walk_inline_children` walks past it the same way (#406).
                    // Any future change here that starts marking block-level
                    // children must keep excluding `OutOfFlow`, or the box
                    // loses its only route to the screen.
                    //
                    // "Keeps its Taffy node" is worth something only when the
                    // node it keeps it on is computed. For a direct child of the
                    // root it is. For one nested inside an `Inline` element —
                    // reached through the recursive call above — the parent it
                    // keeps it on is the inline this very pass detached, so it
                    // is **hoisted**: `Node::hoisted_out_of_flow_to` names its
                    // host, it is a unit of that host (`collect_run_units`), the
                    // host's Taffy list names it, and the root loop collects it
                    // from the units (#591). Nothing to do here either way.
                }
                InlineFlowRole::InFlowBlock => {
                    // **Reachable, in a detached subtree — #615 is answered, and
                    // the earlier "believed unreachable" note was wrong.**
                    //
                    // The argument it rested on is sound *for an attached tree*:
                    // an IFC root's units cannot contain an `InFlowBlock`, because
                    // `has_inline && has_block` would both hold,
                    // `create_anonymous_block_boxes` would mint a run for every
                    // maximal inline stretch, every inline unit would carry a
                    // `run_box`, and the root scan skips those — so
                    // `has_non_comment_inline` is false and the container is never
                    // discovered as a root.
                    //
                    // What it missed is that the step "an inline holding a block
                    // is flattened into its container's units" reads
                    // [`Node::contributes_in_flow_block`], and
                    // `recompute_contributes_in_flow_block` walks from the
                    // document root, so **a node unreachable from it keeps
                    // `false`** — deliberately, as that function's own doc says,
                    // because `false` is the pre-#513 behaviour and the
                    // conservative direction. In a detached subtree the `<a>` of
                    // `<div><a>text<div/>tail</a></div>` is therefore *not* split,
                    // stays a unit of its container, `has_block` reads false, no
                    // anonymous box is minted, the container is an IFC root again,
                    // and this pass recurses into the `<a>` and meets the block —
                    // exactly as it did before #513. Two ordinary routes reach it:
                    // a subtree `remove_child`-ed from the document while its
                    // handles are still alive, and one built before it is
                    // appended. Both are pinned in `ifc_classifier_tests`
                    // (`a_removed_subtree_still_stops_the_mark_and_the_walk_at_a_block`,
                    // `a_never_attached_subtree_stops_them_at_a_block_too`), and
                    // the mutant that makes this arm `continue` fails both.
                    //
                    // So the arm is what makes that conservative direction *safe*:
                    // it is #366's rule doing its job in the one place that still
                    // needs it. The 67-shape sweep that found the route found no
                    // attached shape that reaches it, which is consistent with the
                    // first paragraph rather than a gap in it.
                    //
                    // An in-flow block-level child ends the marking pass —
                    // `break`, not `continue`, matching where
                    // `walk_inline_children` stops building the line (#366).
                    // Continuing used to stamp `ifc_root` on every later
                    // sibling — `<a>text<div>block</div>tail</a>` marked
                    // `tail` — so every consumer of the field (paint's
                    // `already_drawn_inline` skip, IFC invalidation routing,
                    // the inline-block special cases) believed an IFC owned a
                    // box no IFC lays out or draws. The block itself and
                    // everything after it stay in Taffy, unmarked.
                    break;
                }
            }
        }
    }
}
