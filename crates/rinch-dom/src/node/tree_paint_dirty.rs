//! [`NodeTree::consume_paint_dirty`]: turning the frame's dirty nodes into
//! painted state and subtree reaches.

use std::collections::HashSet;

use super::{Node, NodeTree, PaintedEffects, PaintedState, RawNodeId, unrounded_rect};
use crate::computed_style::DisplayValue;

impl NodeTree {
    /// The paint that consumed `paint_dirty_nodes` has run: forget them, and
    /// record that each one's pixels are now at its current box
    /// (`prev_layout = layout`, see [`Node::prev_layout`](super::Node::prev_layout)).
    ///
    /// Every paint that drains the dirty lists must call this — the software
    /// dirty-region frame, a full software repaint and a GPU scene build alike
    /// — or a node's `prev_layout` keeps naming a box it has since been
    /// repainted out of, and a later frame clears that stale rect too
    /// (over-repaint, never ghosting, but it can push a small change over the
    /// full-repaint threshold). Every writer of `layout` that changes it in
    /// `read_layout_results` pushes the node to `paint_dirty_nodes`, which is
    /// what makes the list enough to find every node whose `prev_layout` is
    /// behind.
    ///
    /// It also snapshots what each one was painted *with* into
    /// [`Node::painted`](super::Node::painted) — own ink reach and own transform — which is O(1) per
    /// node: nothing here walks a subtree.
    pub fn consume_paint_dirty(&mut self) {
        // What the accessibility tree has not taken yet stays with it
        // (#3672). One branch while no assistive technology listens.
        self.note_a11y_paint_consumed();
        // The kept filter and backdrop rasters these changes made stale,
        // before the lists they are read from are drained (#2719): every
        // shell path drains them before it paints.
        crate::paint::raster_cache::invalidate(self);
        // The descendant walks the moves since the last paint made stale
        // (#2054), while the lists that name them are still here.
        self.out_of_flow.deep_overflow.before_paint_consumed(self);
        // The containers whose bars this paint may have moved, asked before
        // the painted boxes below are rewritten (`bar_watch_scrollers` reads
        // `prev_layout`), and their bars recorded after.
        let watched = crate::paint::bar_watch_scrollers(self);
        let members = self.walks_inline_members();
        let taffy = &self.taffy;
        let nodes = &mut self.nodes;
        let svg_inks = &mut self.damage.painted_svg_ink;
        let tints = &mut self.damage.painted_image_tints;
        let origins = &mut self.damage.painted_content_origins;
        let effects = &mut self.damage.painted_effects;
        let mut svg_roots: Vec<RawNodeId> = Vec::new();
        // Each state is read with the slab borrowed shared (an IFC root's ink
        // reads its inline elements' styles, #1048), then written.
        // Answers whether the node's subtree reach is to be measured after
        // the paint: a box painted for the first time, or one that moved —
        // what a later move would read. Or one whose opacity or filter
        // changed: the next step of a fade reads it (#1395). A box that
        // changed otherwise in place is left unmeasured until it moves (a
        // text edit does not pay for it). Raw text always: nothing keeps its
        // reach but this paint, and it is one node to measure.
        let mut refresh = |nodes: &mut crate::node_slab::NodeSlab, id: RawNodeId, layout: bool| {
            let Some(node) = nodes.get(id) else {
                return false;
            };
            let effect = PaintedEffects::of(node);
            // No hash in a document with no such box.
            let recomposited =
                (effect.is_some() || !effects.is_empty()) && effects.get(&id) != effect.as_ref();
            let refiltered =
                recomposited && PaintedEffects::spread_changed(effects.get(&id), effect.as_ref());
            let raw_text = node.is_text();
            let measure = layout
                && (node.painted.is_none()
                    || raw_text
                    || recomposited
                    || node.prev_layout.x != node.layout.x
                    || node.prev_layout.y != node.layout.y);
            if recomposited {
                match effect {
                    Some(effect) => effects.insert(id, effect),
                    None => effects.remove(&id),
                };
            }
            let mut state = PaintedState::of_in(node, members, |i| nodes.get(i));
            crate::paint::grow_by_thumb(&mut state.ink, taffy, node);
            // SVG content's ink is recorded per `<svg>`, below.
            match crate::paint::svg_content_root(&|i| nodes.get(i), node) {
                Some(root) => svg_roots.push(root),
                // Skip the hash where no SVG was painted (#783).
                None if !svg_inks.is_empty() => {
                    svg_inks.remove(&id);
                }
                None => {}
            }
            match crate::paint::selected_image_tint(node, |i| nodes.get(i)) {
                Some(tint) => {
                    tints.insert(id, tint);
                }
                None if !tints.is_empty() => {
                    tints.remove(&id);
                }
                None => {}
            }
            // The other half of `prev_layout`, where an IFC places the box.
            match crate::paint::ifc_content_box_offset_in(node, |i| nodes.get(i)) {
                (0.0, 0.0) if origins.is_empty() => {}
                (0.0, 0.0) => {
                    origins.remove(&id);
                }
                origin => {
                    origins.insert(id, origin);
                }
            }
            state.unrounded = unrounded_rect(taffy, node);
            if (node.layout.width <= 0.0 || node.layout.height <= 0.0)
                && !crate::paint::is_displayed(node, |i| nodes.get(i))
            {
                state.hidden = true;
                state.lines_past_box = false;
            }
            // A box that only moved, or faded, keeps its subtree's reach
            // (#2222): its size, ink, filter, scroll offset, clip and which
            // boxes it contains are what of its own the reach reads beyond
            // its subtree. The ink is one number a side: the largest of what
            // the box draws, plus its filter's spread. A part that grows
            // under the largest leaves it as it was, so the kept reach is
            // made to hold it, and then every part of it, as the walk would
            // measure them (but for lines less than a CSS pixel past the
            // box, which are no ink). A change under it drops the reach
            // below. A
            // whole-document restyle (`layout` false) drops it. Text keeps
            // none: its lines and its parent's style are in no field here.
            // Compared as bits: the cheapest way, once for every moved row.
            let ink = state.ink.map(f32::to_bits);
            let kept = node.painted.as_ref().filter(|old| {
                layout
                    && !raw_text
                    && !refiltered
                    && old.scroll == state.scroll
                    && old.ink.map(f32::to_bits) == ink
                    && (old.clips_x, old.clips_y) == (state.clips_x, state.clips_y)
                    && (old.contains_abs, old.contains_fixed)
                        == (state.contains_abs, state.contains_fixed)
                    && node.prev_layout.width == node.layout.width
                    && node.prev_layout.height == node.layout.height
            });
            if let Some(old) = kept {
                state.subtree_reach = old.subtree_reach;
                state.reach_apart = old.reach_apart;
                // Most boxes draw nothing past themselves.
                if ink != [0; 4]
                    && let Some(reach) = &mut state.subtree_reach
                {
                    reach.hold_ink(state.ink, (node.layout.width, node.layout.height));
                }
            }
            let node = &mut nodes[id];
            if layout {
                node.prev_layout = node.layout;
            }
            node.painted = Some(state);
            measure
        };
        // A whole-document restyle changes styles without pushing the nodes
        // it changed, and the paint consuming it drew *every* node with the
        // restyled values. So every painted node's state is re-read here, or
        // a node not pushed since would keep describing a style the pixels on
        // screen were never drawn with — its ink and transform, and the
        // clipping and position the damage's clip chain reads (#909). O(n),
        // on a frame that has just restyled and repainted all n.
        if self.damage.whole_document_damaged {
            let painted: Vec<RawNodeId> = nodes
                .iter()
                .filter(|(_, n)| n.painted.is_some())
                .map(|(id, _)| id)
                .collect();
            for id in painted {
                let _ = refresh(nodes, id, false);
            }
        }
        let mut dirty = std::mem::take(&mut self.damage.paint_dirty_nodes);
        // Once per node, however many times it was pushed.
        dirty.sort_unstable();
        dirty.dedup();
        // A box-less inline's own `text-shadow`, background, border,
        // `vertical-align` shift and wavy underline are ink of the IFC root
        // that draws them, and the paint that consumes it redrew that root
        // with them as they are now (#1048, #1815). A root whose painted ink
        // stayed behind would name a pill's old padding nowhere once the pill
        // shrinks again. Each root once, after its members, and not at all
        // when it was itself dirty (refreshed above): a root's ink walks its
        // spans' lines, and once per member was quadratic in the pills of a
        // paragraph (review of #1837: one text edit among 500 pills, 500 ms).
        let mut roots: Vec<RawNodeId> = Vec::new();
        let mut measure: Vec<RawNodeId> = Vec::new();
        for &id in &dirty {
            if refresh(nodes, id, true) {
                measure.push(id);
            }
            if let Some(root) = nodes.get(id).and_then(|n| n.ifc_root)
                && root != id
            {
                roots.push(root);
            }
        }
        roots.sort_unstable();
        roots.dedup();
        for root in roots {
            if dirty.binary_search(&root).is_ok() {
                continue;
            }
            let Some(r) = nodes.get(root).filter(|r| r.painted.is_some()) else {
                continue;
            };
            let ink = crate::paint::ink_outsets_in(r, members, |i| nodes.get(i));
            if let Some(state) = nodes[root].painted.as_mut() {
                state.ink = ink;
            }
        }
        // The ink of everything in each `<svg>` a change was painted in
        // (`paint::svg::record_content_inks`).
        svg_roots.sort_unstable();
        svg_roots.dedup();
        for root in svg_roots {
            crate::paint::record_svg_content_inks(&|i| self.nodes.get(i), root, svg_inks);
        }
        // Before the visits are folded: measuring an IFC root's reach walks
        // its spans' lines, and those visits belong to this frame.
        self.record_subtree_reaches(&dirty, &measure);
        self.perf.add(
            crate::perf::Counter::InlineSpanLineVisits,
            crate::paint::take_span_line_visits(),
        );
        self.perf.add(
            crate::perf::Counter::InlineHeldBoxVisits,
            crate::paint::take_held_box_visits(),
        );
        dirty.clear();
        self.damage.paint_dirty_nodes = dirty;
        self.damage.paint_dirty_removed_rects.clear();
        // The bars as this paint drew them. A whole-document restyle may have
        // changed any box's (made it a scroll container, changed its
        // `scrollbar-width` or its palette) with none of them pushed, so every
        // scroll container is read then — the record must hold every bar on
        // screen, since the damage takes a container with none for one that
        // painted none. O(n), on a frame that repainted all n.
        let mut record: Vec<RawNodeId> = watched;
        if self.damage.whole_document_damaged {
            self.damage.painted_bars.clear();
            record.extend(
                self.nodes
                    .iter()
                    .filter(|(_, n)| n.scrolls_x() || n.scrolls_y())
                    .map(|(id, _)| id),
            );
        }
        for id in record {
            if self.nodes.get(id).is_some() {
                let bars = crate::paint::scrollbar::scrollbars(self, id, 1.0);
                self.damage.painted_bars.insert(id, bars);
            } else {
                self.damage.painted_bars.remove(&id);
            }
        }
        self.damage.bar_check_parents.clear();
        self.damage.painted_hosts.clear();
        self.damage.whole_document_damaged = false;
        self.out_of_flow.deep_overflow.after_paint_consumed();
    }

    /// Bring [`PaintedState::subtree_reach`] level with the paint that
    /// consumed `dirty` (#2222): drop it on every ancestor of a changed node
    /// (and of a parent a subtree left), whose subtree is no longer the one
    /// it describes, then measure it for each box of `measure` (painted for
    /// the first time, or moved) that has none, deepest first so a box's walk
    /// reads its children's fresh reaches.
    /// Ancestors are measured when they next change themselves; until then a
    /// move of one walks its subtree. O(depth) per changed node, each
    /// ancestor once.
    fn record_subtree_reaches(&mut self, dirty: &[RawNodeId], measure: &[RawNodeId]) {
        for id in self.boxes_over(dirty) {
            if let Some(p) = self.nodes.get_mut(id).and_then(|n| n.painted.as_mut()) {
                p.subtree_reach = None;
            }
        }
        // Room for all at once: a filtered `collect` grows push by push.
        let mut todo: Vec<(u32, RawNodeId)> = Vec::with_capacity(measure.len());
        let unmeasured = measure
            .iter()
            .filter(|&&id| {
                self.nodes.get(id).is_some_and(|n| {
                    n.painted
                        .as_ref()
                        .is_some_and(|p| p.subtree_reach.is_none())
                        && n.layout.width > 0.0
                        && n.layout.height > 0.0
                })
            })
            .map(|&id| {
                let mut depth = 0;
                let mut cur = self.nodes.get(id).and_then(|n| n.parent);
                while let Some(a) = cur {
                    depth += 1;
                    cur = self.nodes.get(a).and_then(|n| n.parent);
                }
                (depth, id)
            });
        todo.extend(unmeasured);
        todo.sort_unstable_by_key(|&(depth, _)| std::cmp::Reverse(depth));
        for (_, id) in todo {
            let (reach, apart) = crate::paint::measure_subtree_reach(self, id);
            if let Some(p) = self.nodes.get_mut(id).and_then(|n| n.painted.as_mut()) {
                p.subtree_reach = reach;
                p.reach_apart = apart;
            }
        }
    }

    /// The boxes that draw a node of `dirty`, or a subtree removed since the
    /// last paint, as part of their subtree: the ones whose recorded reach a
    /// change of it makes stale. May name one twice.
    ///
    /// They are its ancestors, and the anonymous boxes round runs of inline
    /// content, which are on no `parent` chain: each step names its own
    /// (`Node::run_box`), and an inline element split round a block (#513)
    /// is drawn by the boxes of the runs in it.
    ///
    /// What a node draws from *another* node's style is not found from here:
    /// that node's restyle pushes it (`RinchDocument::note_text_ink_change`).
    pub(crate) fn boxes_over(&self, dirty: &[RawNodeId]) -> Vec<RawNodeId> {
        // Mostly a parent and a run box per node, the ancestors shared: room
        // for those at once, not grown to push by push on every frame.
        let mut over = Vec::with_capacity(2 * dirty.len());
        let mut seen: HashSet<RawNodeId> = HashSet::new();
        let mut last = None;
        let mut climb = |start: Option<RawNodeId>, over: &mut Vec<RawNodeId>| {
            // A sibling of the last one (a reflow's moved rows): its chain
            // is done, with no hashing per row.
            if start.is_none() || start == last {
                return;
            }
            last = start;
            let mut cur = start;
            while let Some(a) = cur {
                if !seen.insert(a) {
                    break;
                }
                let Some(n) = self.nodes.get(a) else {
                    break;
                };
                over.push(a);
                over.extend(n.run_box);
                cur = n.parent;
            }
        };
        let splits = !self.blocks.split_inlines.is_empty();
        for &id in dirty {
            let Some(n) = self.nodes.get(id) else {
                continue;
            };
            if let Some(run_box) = n.run_box {
                over.push(run_box);
            }
            if splits && n.is_split_inline() {
                self.push_split_run_boxes(n, &mut over);
            }
            climb(n.parent, &mut over);
        }
        for &p in &self.damage.bar_check_parents {
            climb(Some(p), &mut over);
        }
        over
    }

    /// The anonymous boxes of the runs in the split inline `span`.
    fn push_split_run_boxes(&self, span: &Node, over: &mut Vec<RawNodeId>) {
        let mut stack = span.children.to_vec();
        while let Some(child) = stack.pop() {
            let Some(child) = self.nodes.get(child) else {
                continue;
            };
            if child.run_box.is_some() {
                over.extend(child.run_box);
            } else if child.is_split_inline()
                || child.computed_style.display == DisplayValue::Contents
            {
                stack.extend(child.children.iter().copied());
            }
        }
    }
}
