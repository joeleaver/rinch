//! IFC content signatures: what an IFC's measure and paint layout are built from, hashed per root.

use super::*;

// ── IFC content signatures ──────────────────────────────────────────────────

/// FxHash's mixing step: fast, not cryptographic, and good enough to tell one
/// IFC's content from another's. Collisions would cost a stale measure, so
/// each member's hash is finished with a full avalanche (`finish_member`)
/// before the members are summed.
#[derive(Default)]
struct SigHasher(u64);

impl SigHasher {
    #[inline]
    fn add(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

impl std::hash::Hasher for SigHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        let (chunks, rest) = bytes.as_chunks::<8>();
        for c in chunks {
            self.add(u64::from_le_bytes(*c));
        }
        if !rest.is_empty() {
            let mut b = [0u8; 8];
            b[..rest.len()].copy_from_slice(rest);
            self.add(u64::from_le_bytes(b));
        }
    }
    fn write_u8(&mut self, i: u8) {
        self.add(i as u64);
    }
    fn write_u32(&mut self, i: u32) {
        self.add(i as u64);
    }
    fn write_u64(&mut self, i: u64) {
        self.add(i);
    }
    fn write_usize(&mut self, i: usize) {
        self.add(i as u64);
    }
    fn write_isize(&mut self, i: isize) {
        self.add(i as u64);
    }
}

/// splitmix64's finaliser, so that summing member hashes (which makes the
/// signature independent of slab order) cannot cancel structured inputs out.
#[inline]
fn finish_member(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

impl RinchDocument {
    /// The content signature of every IFC root in the document, keyed by root.
    ///
    /// A root's signature hashes everything its measure and its paint layout
    /// are built from **other than typography and the available width**:
    /// which nodes are its members (`ifc_root == Some(root)`), under which
    /// parent and at which index (so a reorder moves it), what each one is —
    /// its text, its tag, its `display` mode, its `position`, whether it is
    /// generated content — and, for an atomic inline, the size
    /// `compute_inline_block_layouts` just gave it, which the line breaks
    /// around. An **out-of-flow box** among those children is hashed the
    /// same way though it is no member: the lines keep its static position
    /// (#632), so they are built again when one comes, goes or moves. The root's own `estimated_height` (a virtualized, collapsed
    /// block) is folded in too.
    ///
    /// Typography is deliberately **not** in it: the cascade compares each
    /// re-cascaded node's text inputs and drops the IFC of the one that
    /// changed (`ComputedStyle::same_text_layout_inputs`), so hashing styles
    /// here would only repeat that at the cost of a style hash per member per
    /// structural pass. The width is the key of each cached size.
    ///
    /// O(document): one pass over the slab and a hash of every member's text.
    /// That is what the structural pass costs anyway; what this replaces was
    /// a Parley shape of every root.
    ///
    /// With a `scope`, only the roots of the scope's containers — each
    /// container and the anonymous boxes it now holds — are signed, from the
    /// parents their members can have: those same nodes and the transparent
    /// nodes of the containers' regions. A root's members are all in its
    /// container's region, so each signature is the one the whole-document
    /// walk computes.
    pub(crate) fn ifc_signatures(
        &self,
        scope: Option<&crate::ifc_scope::IfcScope>,
    ) -> HashMap<RawNodeId, u64> {
        use std::hash::{Hash, Hasher};
        let nodes = &self.tree.nodes;
        let mut sigs: HashMap<RawNodeId, u64> = HashMap::new();
        let (parents, roots): (Vec<RawNodeId>, Option<std::collections::HashSet<RawNodeId>>) =
            match scope {
                None => (nodes.iter().map(|(id, _)| id).collect(), None),
                Some(scope) => {
                    let mut roots = std::collections::HashSet::new();
                    let mut parents = Vec::new();
                    for &c in &scope.containers {
                        roots.insert(c);
                        parents.push(c);
                        if let Some(cn) = nodes.get_live(c) {
                            roots.extend(cn.run_boxes.iter().copied());
                            parents.extend(cn.run_boxes.iter().copied());
                        }
                    }
                    parents.extend(scope.transparent_region());
                    (parents, Some(roots))
                }
            };
        for parent_id in parents {
            let Some(parent) = nodes.get_live(parent_id) else {
                continue;
            };
            let children = parent.ifc_children();
            // The root of the nearest member before the child at hand, and
            // (found once, when asked) of the first member at all.
            let mut near: Option<RawNodeId> = None;
            let mut first: Option<Option<RawNodeId>> = None;
            for (index, &child_id) in children.iter().enumerate() {
                let Some(child) = nodes.get_live(child_id) else {
                    continue;
                };
                let root = match child.ifc_root {
                    Some(root) => {
                        near = Some(root);
                        root
                    }
                    // An out-of-flow box is no member, but the lines hold
                    // its static position (#632): one that appears among a
                    // root's content, leaves it or moves in it changes what
                    // those lines must remember. Signed with the root of
                    // the member before it (the first one, when none is).
                    // (`is_out_of_flow` first: it is one compare, and this
                    // arm is asked of every block child of every parent.)
                    None if (child.is_out_of_flow() || child.computed_style.float.is_floated())
                        && child.inline_flow_role() == InlineFlowRole::OutOfFlow =>
                    {
                        let found = near.or_else(|| {
                            *first.get_or_insert_with(|| {
                                children
                                    .iter()
                                    .find_map(|&c| nodes.get_live(c).and_then(|n| n.ifc_root))
                            })
                        });
                        match found {
                            Some(root) => root,
                            None => continue,
                        }
                    }
                    None => continue,
                };
                if roots.as_ref().is_some_and(|r| !r.contains(&root)) {
                    continue;
                }
                let mut h = SigHasher::default();
                child_id.hash(&mut h);
                parent_id.hash(&mut h);
                index.hash(&mut h);
                match &child.kind {
                    NodeKind::Text(t) => {
                        0u8.hash(&mut h);
                        t.content.hash(&mut h);
                    }
                    NodeKind::Element(_) => {
                        1u8.hash(&mut h);
                        child.tag().unwrap_or("").hash(&mut h);
                    }
                    _ => 2u8.hash(&mut h),
                }
                std::mem::discriminant(&child.display_mode).hash(&mut h);
                std::mem::discriminant(&child.computed_style.position).hash(&mut h);
                child.is_pseudo_element.hash(&mut h);
                if child.display_mode.is_atomic_inline() {
                    child.layout.width.to_bits().hash(&mut h);
                    child.layout.height.to_bits().hash(&mut h);
                    // And where it lines up (#896): a box can keep its size
                    // and move its baseline.
                    child.atomic_baseline.map(f32::to_bits).hash(&mut h);
                    // Its line lines up its margin box on the block axis.
                    let (top, bottom) = atomic_vertical_margins(&child.computed_style);
                    top.to_bits().hash(&mut h);
                    bottom.to_bits().hash(&mut h);
                    // And an anonymous inline-table's spacing beside it.
                    if child.computed_style.anonymous_inline_table.is_some() {
                        child.computed_style.border_spacing.0.to_bits().hash(&mut h);
                        child.computed_style.border_collapse.hash(&mut h);
                    }
                }
                let member = finish_member(h.finish());
                let sig = sigs.entry(root).or_insert(0);
                *sig = sig.wrapping_add(member);
            }
        }
        for (&root, sig) in sigs.iter_mut() {
            let collapsed = nodes.get(root).and_then(|n| n.estimated_height);
            let mut h = SigHasher::default();
            collapsed.map(f32::to_bits).hash(&mut h);
            // Whether an indented anonymous block box holds its container's
            // first formatted line (#2628) moves with its siblings, which
            // are no members: a block before it leaving the flow indents it.
            if let Some(n) = nodes.get(root)
                && n.is_anonymous_block_box
                && !n.computed_style.text_indent.is_zero()
            {
                holds_first_formatted_line(nodes, root).hash(&mut h);
            }
            *sig = sig.wrapping_add(finish_member(h.finish() ^ 0x9e37_79b9_7f4a_7c15));
        }
        sigs
    }

    /// Decide, after a structural pass, which IFC roots the change reached.
    ///
    /// A root whose content signature ([`Self::ifc_signatures`]) is the one it
    /// had at the previous structural pass keeps its cached measures and its
    /// paint layout: nothing it is built from moved. A root whose signature
    /// moved — a child appended, removed or reordered anywhere inside it, a
    /// member's text or `display` changed, an atomic inline in it resized —
    /// or that is new, loses both, and is marked dirty in Taffy so the next
    /// compute measures it at all. A node that has stopped being a root loses
    /// its entry.
    ///
    /// This is what lets the structural pass stop clearing the whole measure
    /// cache, which re-shaped every paragraph in a document to measure one
    /// appended row. It is also a second, independent net under the mutation
    /// verbs' own invalidations (`invalidate_parent_ifc` and friends), which
    /// only reach the *parent* of a change: text appended to a `<span>` inside
    /// a paragraph invalidated the span, not the paragraph, and the paragraph
    /// kept painting its old line.
    ///
    /// With a `scope`, only the scope's roots are signed and only the scope's
    /// nodes can lose an entry or a layout: a root outside it was not reached
    /// by the change, keeps its signature and so keeps both.
    pub(crate) fn refresh_ifc_signatures(&mut self, scope: Option<&crate::ifc_scope::IfcScope>) {
        let sigs = self.ifc_signatures(scope);
        // Roots signed at an earlier pass that are roots no longer. Their
        // `text_layout` alone cannot say so: a move verb has usually dropped
        // it already (`invalidate_ifc_left_by`, on the IFC its node left), so
        // a block whose only span moved to another parent held no layout by
        // now, and its glyphs stayed on screen (#1064). The signature is what
        // survives every invalidation until this pass.
        let mut unrooted: Vec<RawNodeId> = Vec::new();
        match scope {
            None => self.tree.ifc.ifc_measure_cache.retain(|root, entry| {
                let keep = sigs.contains_key(root);
                if !keep && entry.signature.is_some() {
                    unrooted.push(*root);
                }
                keep
            }),
            Some(scope) => {
                for &id in &scope.rootable {
                    if !sigs.contains_key(&id)
                        && let Some(entry) = self.tree.ifc.ifc_measure_cache.remove(&id)
                        && entry.signature.is_some()
                    {
                        unrooted.push(id);
                    }
                }
            }
        }
        // One still holding a layout is pushed below, with the layout.
        for id in unrooted {
            if self
                .tree
                .nodes
                .get(id)
                .is_some_and(|n| n.text_layout.is_none())
            {
                self.tree.damage.paint_dirty_nodes.push(id);
            }
        }
        // A node that is no longer an IFC root keeps no layout from when it
        // was one. `text_layout` is written for IFC roots only (a text leaf's
        // shaped text lives in `cached_text_parley`), and several readers take
        // its presence to mean "this is a root" — caret and selection rects,
        // layer bounds, and the ancestor walk in `invalidate_ifc_for_node`,
        // which would stop at the stale node instead of the real root.
        //
        // Its glyphs leave the screen with it (a paragraph whose only span
        // became `display: none`), so it is paint-dirty too — in both arms:
        // the scoped one is the path a `display` flip takes now.
        match scope {
            None => {
                for (id, node) in self.tree.nodes.iter_mut() {
                    if node.text_layout.is_some() && !sigs.contains_key(&id) {
                        node.text_layout = None;
                        self.tree.damage.paint_dirty_nodes.push(id);
                    }
                }
            }
            Some(scope) => {
                for &id in &scope.rootable {
                    if let Some(node) = self.tree.nodes.get_mut(id)
                        && node.text_layout.is_some()
                        && !sigs.contains_key(&id)
                    {
                        node.text_layout = None;
                        self.tree.damage.paint_dirty_nodes.push(id);
                    }
                }
            }
        }
        let mut changed: u64 = 0;
        let mut atomic_changed = false;
        for (root, sig) in sigs {
            let entry = self.tree.ifc.ifc_measure_cache.entry(root).or_default();
            if entry.signature == Some(sig) && !entry.stale {
                continue;
            }
            let seen_before = entry.signature.is_some();
            entry.signature = Some(sig);
            entry.stale = false;
            entry.sizes.clear();
            self.tree.forget_line_baselines(root);
            changed += 1;
            let Some(node) = self.tree.nodes.get_mut(root) else {
                continue;
            };
            node.text_layout = None;
            // An atomic inline is sized by its own detached compute, which
            // `compute_inline_block_layouts` ran *earlier in this pass* —
            // against the cached measures this loop is only now dropping, and
            // with no signal that its content had changed. So it is queued
            // for the same re-measure a text edit inside it gets, which runs
            // below once every changed root has been seen. A root seen for
            // the first time is not: it has no earlier measure to be stale
            // against, and re-measuring every new chip would size each one
            // twice on a first layout.
            if node.display_mode.is_atomic_inline() {
                if seen_before {
                    self.tree.ifc.dirty_atomic_inlines.insert(root);
                    atomic_changed = true;
                }
                continue;
            }
            if let Some(taffy_id) = self.tree.taffy.taffy_of_node(node.id) {
                let _ = self.tree.taffy.mark_dirty(taffy_id);
            }
            self.mark_ifc_measure_dirty(root);
            // The same holds one level out: an atomic inline that *contains*
            // this root — a paragraph in an `inline-block`, a flex item's IFC in
            // an `inline-flex` — was sized earlier in the pass, against the
            // measure this root had cached in Taffy before its content moved.
            // Queue every one above it. (Found by the scoped pass's random
            // differential, on the whole-document pass: a chip turned
            // `inline-block` inside a flex item of an `inline-flex` left the
            // `inline-flex` at the width it had without the chip.)
            if seen_before {
                let mut cur = self.tree.nodes.get(root).and_then(|n| n.parent);
                while let Some(a) = cur {
                    let Some(an) = self.tree.nodes.get(a) else {
                        break;
                    };
                    if an.display_mode.is_atomic_inline() {
                        self.tree.ifc.dirty_atomic_inlines.insert(a);
                        atomic_changed = true;
                    }
                    cur = an.parent;
                }
            }
        }
        self.tree
            .perf
            .add(crate::perf::Counter::IfcSignatureChanges, changed);
        if atomic_changed {
            self.remeasure_dirty_atomic_inlines();
        }
    }
}
