//! Layout-tree invariant checks: IFC leaves, the DOM tree, run bookkeeping, and the tree-check
//! verdict.

use super::*;

impl RinchDocument {
    /// Every violation of the IFC leaf invariant (#466): DOM nodes whose Taffy
    /// node carries [`NodeContext::InlineRoot`] while having Taffy children.
    ///
    /// Taffy (0.12 and 0.14 alike) consults a measure function only on a node with zero
    /// children, so a non-leaf carrying `InlineRoot` can never be measured —
    /// an auto-height IFC root in that state collapses to `h = 0`. After
    /// `Self::setup_inline_formatting_contexts` this must be empty; a
    /// `debug_assertions` check there enforces it.
    ///
    /// Coverage note: this walks DOM-owned Taffy nodes (elements and anonymous
    /// block boxes both live in the slab) **and** the Taffy-only measure
    /// leaves (`LayoutTree::measure_leaf_roots`, #466), which have no DOM identity. If a
    /// future change hands the context to yet another kind of carrier, that
    /// carrier must be added to this walk. A measure-leaf violation is
    /// reported under its IFC root's DOM id.
    pub fn ifc_leaf_invariant_violations(&self) -> Vec<RawNodeId> {
        let mut violations = Vec::new();
        for (id, _) in &self.tree.nodes {
            let Some(taffy_id) = self.tree.taffy.taffy_of_node(id) else {
                continue;
            };
            if matches!(
                self.tree.taffy.get_node_context(taffy_id),
                Some(NodeContext::InlineRoot(_))
            ) && self.tree.taffy.children(taffy_id).map_or(0, |c| c.len()) > 0
            {
                violations.push(id);
            }
        }
        // Measure leaves must carry the context (a leaf without it makes its
        // root's measure unreachable just as surely as a non-leaf carrier
        // does) and must themselves be childless.
        for root_id in self.tree.taffy.measure_leaf_roots() {
            let Some(leaf) = self.tree.taffy.measure_leaf_of(root_id) else {
                continue;
            };
            let carries = matches!(
                self.tree.taffy.get_node_context(leaf),
                Some(NodeContext::InlineRoot(_))
            );
            if !carries || self.tree.taffy.children(leaf).map_or(0, |c| c.len()) > 0 {
                violations.push(root_id);
            }
        }
        violations
    }

    /// Violations of the **DOM** tree's own invariants — the check
    /// `taffy_tree_violations` structurally could not make (#578).
    ///
    /// That validator compares the Taffy tree against itself, which is why it
    /// answered `[]` for both #566 reconciler failures: a deleted row still
    /// painted and an inserted row never laid out were **DOM** corruption with
    /// a perfectly consistent Taffy tree underneath. It was not blind by
    /// accident; it validates a different thing.
    ///
    /// Three invariants, and the first is the one that catches that class:
    ///
    /// - **A** bidirectional: `nodes[n].parent == Some(p)` **iff**
    ///   `nodes[p].children` contains `n`.
    /// - **B** no node appears in two parents' `children`.
    /// - **C** no `parent` or `children` entry names a freed slab index.
    ///
    /// **A was not expressible before #566**, and that is the point worth
    /// keeping: the anonymous block box used to violate it deliberately — it
    /// reparented a run, so a member's `parent` disagreed with the author's
    /// tree on purpose and a check like this would have fired on legitimate
    /// state. Nothing is reparented now, so the invariant is true of every node
    /// and can be asserted. The redesign is what made the validator possible,
    /// which is why it lands with it rather than before it.
    ///
    /// The anonymous box itself is exempt from **A's backward direction** by
    /// construction: it names a `parent` and appears in nobody's `children`,
    /// which is exactly the state A forbids for an ordinary node. Only that
    /// direction is waived — see the comment on the backward pass. That
    /// exemption is the one place this check has to know the design exists,
    /// and it is stated rather than silently skipped.
    pub fn dom_tree_violations(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut seen_child: std::collections::HashMap<RawNodeId, RawNodeId> =
            std::collections::HashMap::new();

        for (id, node) in &self.tree.nodes {
            // C: children must name live slab entries.
            for &c in &node.children {
                if self.tree.nodes.get_live(c).is_none() {
                    out.push(format!(
                        "C freed child: {id} lists {c}, which is not in the slab"
                    ));
                    continue;
                }
                // B: one parent per node.
                if let Some(&other) = seen_child.get(&c) {
                    out.push(format!(
                        "B double-parent: {c} is a child of both {other} and {id}"
                    ));
                } else {
                    seen_child.insert(c, id);
                }
                // A, forward: a child must point back.
                if self.tree.nodes[c].parent != Some(id) {
                    out.push(format!(
                        "A one-way: {id} lists {c} as a child, but {c}.parent is {:?}",
                        self.tree.nodes[c].parent
                    ));
                }
                // A, exclusivity: exactly one list, never both.
                if node.run_boxes.contains(&c) {
                    out.push(format!(
                        "A both lists: {c} is in {id}'s children AND its run_boxes"
                    ));
                }
            }

            // The same three checks over the box list. A box is a child of the
            // box tree, not of the author's tree, so it lives here instead of
            // in `children` — but it is otherwise an ordinary node and A, B and
            // C say exactly the same things about it. Folding `run_boxes` into
            // all three is what makes A total; folding it into A alone would
            // leave B and C blind to the new list, which is the very shape
            // (a check weakest where it must hold) this validator exists to
            // avoid.
            for &b in &node.run_boxes {
                // C: box entries must name live slab entries.
                let Some(boxx) = self.tree.nodes.get(b) else {
                    out.push(format!(
                        "C freed run box: {id} lists {b}, which is not in the slab"
                    ));
                    continue;
                };
                // B: one parent per node, across both lists.
                if let Some(&other) = seen_child.get(&b) {
                    out.push(format!(
                        "B double-parent: {b} is listed by both {other} and {id}"
                    ));
                } else {
                    seen_child.insert(b, id);
                }
                // A, forward.
                if boxx.parent != Some(id) {
                    out.push(format!(
                        "A one-way: {id} lists {b} as a run box, but {b}.parent is {:?}",
                        boxx.parent
                    ));
                }
                // Only an anonymous box belongs in this list. Nothing else may
                // acquire a parent that does not list it in `children`.
                if !boxx.is_anonymous_block_box {
                    out.push(format!(
                        "A not a box: {id} lists {b} as a run box, but it is not an anonymous block box"
                    ));
                }
            }
            // C: a parent must name a live slab entry.
            if let Some(p) = node.parent
                && self.tree.nodes.get_live(p).is_none()
            {
                out.push(format!(
                    "C freed parent: {id}.parent is {p}, which is not in the slab"
                ));
            }
        }

        // A, backward: a node claiming a parent must appear in **exactly one**
        // of that parent's two lists.
        //
        // **There is no exemption, and that is the point.** The anonymous block
        // box used to need one: it carries `parent = Some(container)` and is
        // deliberately absent from `children`, which is the state A forbids for
        // an ordinary node. An invariant introduced to catch DOM corruption
        // would then have carried a carve-out for the exact construct whose old
        // shape produced the corruption — weakest precisely where it must hold.
        // Recording the downward edge in `run_boxes` removes the need: the box
        // is in one list, every other node is in the other, and A is a single
        // sentence true of every node in the slab.
        //
        // Note this direction is what would have caught §11 by itself. The
        // superseded `parent: None` build asserted the opposite — that a box
        // has no parent at all — so giving the box its parent back turned that
        // assertion from silent to firing on every box, every frame.
        for (id, node) in &self.tree.nodes {
            let Some(p) = node.parent else { continue };
            let Some(parent) = self.tree.nodes.get_live(p) else {
                continue; // reported as "C freed parent" above
            };
            let in_children = parent.children.contains(&id);
            let in_run_boxes = parent.run_boxes.contains(&id);
            if !in_children && !in_run_boxes {
                out.push(format!(
                    "A one-way: {id}.parent is {p}, but neither {p}'s children nor its run_boxes contain it"
                ));
            }
            // The "exactly one" half is reported from the forward pass, which
            // sees both lists of the same node together.
            let _ = in_run_boxes;
        }

        // D: the run relation is bidirectional, like A is for the DOM edge.
        // A member names its box and the box names it back, or one of the two
        // is stale — which is the corruption shape #566's own construct could
        // introduce, so it is checked rather than trusted.
        for (id, node) in &self.tree.nodes {
            if let Some(b) = node.run_box {
                match self.tree.nodes.get(b) {
                    None => out.push(format!(
                        "D freed run box: {id}.run_box is {b}, which is not in the slab"
                    )),
                    Some(boxx) if !boxx.is_anonymous_block_box => out.push(format!(
                        "D not a box: {id}.run_box is {b}, which is not an anonymous block box"
                    )),
                    Some(boxx) if !boxx.run_members.contains(&id) => out.push(format!(
                        "D one-way run: {id}.run_box is {b}, but {b}'s members do not contain it"
                    )),
                    Some(_) => {}
                }
            }
            for &m in &node.run_members {
                if self.tree.nodes.get(m).is_none() {
                    out.push(format!(
                        "D freed member: {id} lists member {m}, which is not in the slab"
                    ));
                } else if self.tree.nodes[m].run_box != Some(id) {
                    out.push(format!(
                        "D one-way run: {id} lists {m} as a member, but {m}.run_box is {:?}",
                        self.tree.nodes[m].run_box
                    ));
                }
            }
        }

        out
    }

    /// The box hangs off the container its run actually came from (#566, #578).
    ///
    /// **Separate from [`Self::dom_tree_violations`] on purpose, and the
    /// separation is the whole point.** That one holds at *any* moment — it is
    /// about the DOM tree, which every mutation keeps consistent. This one is
    /// about the **run bookkeeping**, which is rebuilt by
    /// `create_anonymous_block_boxes` and is therefore only meaningful
    /// immediately after a layout pass. Folding it into the any-time validator
    /// would make a clean run mean *less*, because a clean run would then
    /// depend on when you asked.
    ///
    /// The rule:
    ///
    /// > for an anonymous box `b` with `parent = Some(p)`, every `m` in
    /// > `b.run_members` has `m.parent == Some(p)`, and `run_members` is
    /// > non-empty.
    ///
    /// It closes the one direction the design's upward edge depends on and
    /// nothing else checks. Invariant A pins a box's `parent` to the container
    /// that *lists* it in `run_boxes`; it says nothing about whether that
    /// container is the one whose children the run was grouped from. A box
    /// could hang off `C` while its members are children of `D` and every check
    /// in `dom_tree_violations` would pass — measured, not argued.
    ///
    /// **Why it cannot be an any-time invariant**, also measured: ordinary DOM
    /// mutation desynchronises the two legitimately. `remove_child(c, m)`
    /// followed by `append_child(d, m)` between layout passes leaves `m.parent
    /// == d` while its box still hangs off `c` and still lists it — correct
    /// state, since the run is rebuilt on the next pass, and an any-time form
    /// of this rule would fire on it. That is the cry-wolf failure an invariant
    /// must not have.
    ///
    /// The non-empty half is not vacuous filler: a memberless box is
    /// **unreachable** at validator time — `create_anonymous_block_boxes` mints
    /// a box only from a non-empty run, and nothing empties `run_members`
    /// afterwards (`remove_child` does not touch it). Stating it keeps the rule
    /// from passing trivially if that ever changes, which is exactly how the
    /// first draft of this assertion would have gone quietly vacuous.
    ///
    /// # The three sites that must agree, and how a drift is caught
    ///
    /// The classification, [`crate::RinchDocument::box_tree_children`] and this
    /// check are three readings of one list, so all three call
    /// **`collect_run_units`** rather than keeping parallel spellings in step.
    /// That is deliberate: #518, #476 and #568 were each *two sites asking one
    /// question two ways*, and construction beats discipline.
    ///
    /// This check is the one that fails loudly if they ever drift, which is why
    /// it asks the strongest form — **membership of the container's unit list**
    /// rather than a property a member merely happens to have. A member that is
    /// no longer a unit of the container its box hangs off means the
    /// classification and the box disagree about the same run, and that is
    /// reported here whatever the reason.
    ///
    /// **This used to be `#568-hostile` and no longer is** — the exception is
    /// deleted rather than annotated. The old rule compared a member's
    /// `parent`, which is false by design once a run may span a
    /// `display: contents` wrapper: a member behind a broken-up wrapper is a
    /// child of the wrapper. Asking the unit list instead holds in the whole
    /// case and the split case alike, so there is nothing left to carve out.
    pub fn run_bookkeeping_violations(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (id, node) in &self.tree.nodes {
            if !node.is_anonymous_block_box {
                continue;
            }
            if node.run_members.is_empty() {
                out.push(format!("R memberless box: {id} lays out nothing"));
            }
            // The container's unit list, from the very function the
            // classification grouped this run out of.
            let mut units: Vec<RawNodeId> = Vec::new();
            if let Some(container) = node.parent {
                Self::collect_run_units(&self.tree.nodes, container, &mut units);
            }
            for &m in &node.run_members {
                if self.tree.nodes.get(m).is_none() {
                    continue; // reported as "D freed member"
                }
                if !units.contains(&m) {
                    out.push(format!(
                        "R not a unit: box {id} hangs off {:?}, but its member {m} is not a run unit of that container",
                        node.parent
                    ));
                }
            }
        }
        out
    }

    /// Both any-time validators, partitioned into the violations that are a
    /// **failure** and the ones that are a **known open defect** (#584).
    ///
    /// This exists because [`crate::RinchDocument::taffy_tree_violations`] and
    /// [`Self::dom_tree_violations`] answer *"what is wrong"* and the
    /// post-layout sweep in `resolve_layout` needs *"may I fail"*. Until #584
    /// the sweep answered the second question with an `eprintln!` — which the
    /// test harness swallows for every passing test, and every test passes when
    /// nothing asserts. A violation was reported 149 times under `--nocapture`
    /// and 0 times without it, for the whole life of the flag.
    ///
    /// **It fails on everything now.** For its first two days it could not:
    /// **#513** was open, block-level content inside an inline element was laid
    /// out by nobody, and 15 `D detached` lines were live across
    /// `-p rinch-dom -p rinch`; #513's fix left one standing — **#591**'s
    /// out-of-flow child of an inline — and #591's fix removed that. So the
    /// verdict carried a `waived` arm for those lines, and the waiver was a
    /// **shape**, not a count: a `D detached` node whose Taffy chain terminated
    /// at one of its own DOM ancestors that the inline formatting context had
    /// detached on purpose (`strandings_under_a_detached_inline`, deleted with
    /// #591). A count ("15 lines are expected") would have moved with every
    /// fixture and passed a brand-new detachment in for free; the shape survived
    /// #513's fix as a rename and retired itself on #591's — each time because
    /// `tree_check_hook_tests` carried a witness whose only job was to fail the
    /// moment the waiver waived nothing, which it did, twice. That is the
    /// pattern to reuse if a future open defect ever needs the arm back: a
    /// structural predicate, plus a fixture that fails when the defect is fixed.
    /// Never a count, never a blanket class exemption.
    ///
    /// `run_bookkeeping_violations` is deliberately absent, for the reason
    /// given at the sweep's call site: it is not any-time-true.
    pub fn tree_check_verdict(&self) -> TreeCheckVerdict {
        let mut fatal = self.taffy_tree_violations();
        // Nothing in the DOM-tree validator has a known open defect behind it —
        // it has reported 0 workspace-wide since #578 — so every line is fatal.
        fatal.extend(self.dom_tree_violations());
        // Nor in the agreement of rinch's layout tree with Taffy's
        // (`docs/design/taffy-own-storage.md` stage 1).
        fatal.extend(self.tree.layout_tree_violations());
        // Nor in each box's stored Taffy style being its base with its
        // overrides (stage 2).
        fatal.extend(self.taffy_style_violations());
        TreeCheckVerdict { fatal }
    }
}
