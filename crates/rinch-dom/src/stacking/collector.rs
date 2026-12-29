//! The walk that builds a stacking root's sequence: [`build_order`] and the
//! [`Collector`] it drives down the root's flow descendants.

use crate::computed_style::{DisplayValue, PositionValue};
use crate::node::{Node, NodeTree, RawNodeId};
use crate::paint::clip_shape;

use super::{
    ClipRect, ClipSpan, DeferredBars, PaintEntry, PaintKind, PaintOrder, paints_at_stacking_root,
};

/// The sequence, with [`PaintOrder::bars`] when `BARS`. A const parameter, so
/// the hit-test copy of the walk carries none of the bar bookkeeping.
pub(super) fn build_order<const BARS: bool>(
    tree: &NodeTree,
    node_id: RawNodeId,
    scale: f64,
    offset_x: f64,
    offset_y: f64,
) -> PaintOrder {
    tree.perf.bump(crate::perf::Counter::StackingOrderBuilds);
    let Some(_node) = tree.get(node_id) else {
        return PaintOrder::default();
    };

    // Steps 1, 3 and 4: everything hoisted to this root, gathered in tree order
    // and then sorted by (z, tree order). Collected first so `order` counts
    // every node the walk passes, direct children included.
    let mut collector = Collector::<BARS> {
        tree,
        scale,
        hoisted: Vec::new(),
        clips: Vec::new(),
        live: Vec::new(),
        cb_depth: 0,
        fixed_cb_depth: 0,
        order: 0,
        bar_owners: Vec::new(),
        open_bars: Vec::new(),
    };
    // The box tree, not the element tree (#566).
    let box_children = crate::RinchDocument::box_tree_children(&tree.nodes, node_id);
    collector.collect_hoisted(&box_children, offset_x, offset_y);

    let Collector {
        mut hoisted,
        mut clips,
        bar_owners,
        ..
    } = collector;
    hoisted.sort_by_key(|(dom_order, e)| (e.z_index, *dom_order));

    let split = hoisted.partition_point(|(_, e)| e.z_index < 0);
    let mut entries: Vec<PaintEntry> = Vec::with_capacity(hoisted.len() + box_children.len());
    entries.extend(hoisted[..split].iter().map(|(_, e)| *e));

    // Step 2: the root's own in-flow, non-positioned children, in tree order.
    // Nothing was hoisted past anything to reach here, so the chain is empty by
    // construction — the root's own bracket is all that applies.
    entries.extend(box_children.iter().filter_map(|&child_id| {
        let child = tree.get_live(child_id)?;
        (!paints_at_stacking_root(child)).then_some(PaintEntry {
            node_id: child_id,
            kind: PaintKind::InFlow,
            offset_x,
            offset_y,
            z_index: 0,
            clips: ClipSpan::EMPTY,
        })
    }));

    let first_hoisted = entries.len();
    entries.extend(hoisted[split..].iter().map(|(_, e)| *e));

    // The scrollers whose bars wait for their last contained entry (#1717).
    // Their chains go after every entry's, so the entries' tail reuse in
    // `Collector::span` is untouched.
    let mut bars: Vec<DeferredBars> = bar_owners
        .into_iter()
        // Innermost first among scrollers sharing an `after`: an outer
        // scroller's bars are drawn over an inner one's (Chrome 155).
        .rev()
        .filter_map(|owner| {
            let last = owner.last?;
            let at = hoisted[split..].partition_point(|(d, e)| (e.z_index, *d) <= last);
            debug_assert!(at > 0, "a contained entry is in the sequence");
            let span = if owner.chain.is_empty() {
                ClipSpan::EMPTY
            } else {
                let start = clips.len();
                clips.extend_from_slice(&owner.chain);
                ClipSpan {
                    start: start as u32,
                    end: clips.len() as u32,
                }
            };
            Some(DeferredBars {
                node_id: owner.node_id,
                after: first_hoisted + at - 1,
                origin_x: owner.origin_x,
                origin_y: owner.origin_y,
                clips: span,
            })
        })
        .collect();
    bars.sort_by_key(|b| b.after);
    PaintOrder {
        entries,
        clips,
        bars,
    }
}

/// The hoisting walk's state: the entries found so far, and the chain of
/// clipping ancestors currently open above the cursor.
struct Collector<'a, const BARS: bool> {
    tree: &'a NodeTree,
    scale: f64,
    /// Hoisted entries, paired with the tree-order index that breaks ties
    /// within a z level.
    hoisted: Vec<(usize, PaintEntry)>,
    /// The output side table, append-only.
    clips: Vec<ClipRect>,
    /// The clipping ancestors between the collecting root and the cursor,
    /// outermost first. A stack: pushed on entering a clipping box, popped on
    /// leaving it.
    live: Vec<ClipRect>,
    /// `live.len()` as of the nearest ancestor that establishes a containing
    /// block for absolutely positioned boxes — the point an absolute entry's
    /// chain is truncated at. Counted *after* that ancestor's own clip is
    /// pushed, because a `position: relative; overflow: hidden` box does clip
    /// its own absolute children.
    cb_depth: usize,
    /// [`Self::cb_depth`] for a `position: fixed` box whose containing block
    /// is an ancestor (#1372): `live.len()` as of the nearest ancestor that
    /// establishes one for fixed boxes ([`Node::establishes_fixed_containing_block`]),
    /// `0` above the first. A `position: relative` box between does not end
    /// the escape (Chrome 151: an `overflow: hidden; position: relative` box
    /// between a transformed div and its fixed grandchild does not clip it).
    fixed_cb_depth: usize,
    order: usize,
    /// Scroll containers met on the way down, whose bars may be deferred to
    /// this sequence (#1717), in the order they were met.
    bar_owners: Vec<BarOwner>,
    /// Indices into [`Self::bar_owners`] of the scroll containers the cursor
    /// is inside, outermost first.
    open_bars: Vec<usize>,
}

/// A scroll container the collector descended into, and the last entry it
/// contains so far — see [`DeferredBars`].
struct BarOwner {
    node_id: RawNodeId,
    /// The index of the container's own clip in [`Collector::live`]: an entry
    /// whose chain takes more links than this is clipped, so contained, by it.
    own: usize,
    /// How many links of `live` the container itself is drawn under.
    chain_len: usize,
    origin_x: f64,
    origin_y: f64,
    /// The greatest `(z_index, tree order)` sort key of a contained entry at
    /// `z >= 0`.
    last: Option<(i32, usize)>,
    /// `live[..chain_len]`, copied when the first contained entry is met: by
    /// the time the sequence is sorted `live` has moved on.
    chain: Vec<ClipRect>,
}

impl<'a, const BARS: bool> Collector<'a, BARS> {
    /// How many links of [`Self::live`] apply to `node` — what [`Self::span`]
    /// materialises.
    fn chain_len(&self, node: &Node) -> usize {
        match node.box_position() {
            // Viewport-relative: no ancestor between here and the root is in
            // its containing-block chain.
            PositionValue::Fixed => 0,
            // A fixed box whose containing block is an ancestor (#1372).
            PositionValue::Absolute if node.is_contained_fixed() => self.fixed_cb_depth,
            PositionValue::Absolute => self.cb_depth,
            _ => self.live.len(),
        }
    }

    /// An entry at `key` with a chain of `chain_len` links was hoisted: every
    /// open scroll container whose clip is in that chain contains it.
    fn note_contained(&mut self, chain_len: usize, key: (i32, usize)) {
        for &b in &self.open_bars {
            let owner = &mut self.bar_owners[b];
            if owner.own >= chain_len {
                continue;
            }
            if owner.last.is_none() {
                owner.chain = self.live[..owner.chain_len].to_vec();
            }
            owner.last = owner.last.max(Some(key));
        }
    }

    /// Materialise the chain that applies to `node`, as a range of
    /// [`Self::clips`].
    fn span(&mut self, node: &Node) -> ClipSpan {
        let n = self.chain_len(node);
        if n == 0 {
            return ClipSpan::EMPTY;
        }

        // Siblings under one scroller all want the same chain, and a scroll
        // region with fifty positioned rows would otherwise copy it fifty
        // times. Reuse the tail when it is already exactly this chain — a
        // memoisation, so correctness never rests on the compare.
        let tail = self.clips.len().saturating_sub(n);
        if self.clips.len() >= n && self.clips[tail..] == self.live[..n] {
            return ClipSpan {
                start: tail as u32,
                end: self.clips.len() as u32,
            };
        }

        let start = self.clips.len();
        self.clips.extend_from_slice(&self.live[..n]);
        ClipSpan {
            start: start as u32,
            end: self.clips.len() as u32,
        }
    }

    /// Gather every hoisted descendant of `children` in tree order.
    ///
    /// The walk's spine: it recurses once per level of flow boxes between the
    /// collecting root and the boxes hoisted to it, so the stack a deep chain
    /// needs is its depth times this one frame (#3614). It keeps only what is
    /// live across the call into the level below: the loop over `children`,
    /// the offset they are placed against, the level's [`Level`] and its own
    /// children. Deciding a child ([`Self::visit`]), entering one
    /// ([`Self::enter`]) and leaving it ([`Self::leave`]) are helpers that
    /// return before that call.
    fn collect_hoisted(
        &mut self,
        children: &[RawNodeId],
        parent_offset_x: f64,
        parent_offset_y: f64,
    ) {
        for &child_id in children {
            let Some(child) = self.visit(child_id, parent_offset_x, parent_offset_y) else {
                continue;
            };
            let level = self.enter(child.node, child.offset_x, child.offset_y);
            self.collect_hoisted(
                &crate::RinchDocument::box_tree_children(&self.tree.nodes, child.node.id),
                level.offset_x,
                level.offset_y,
            );
            self.leave(level);
        }
    }

    /// Decide one child of a level: skip it, enter it as a hoisted entry, or
    /// pass through it. Returns the box to descend into and the offset its
    /// parent is placed at, or `None` when nothing below it is this
    /// sequence's.
    ///
    /// A separate function, so a debug build's spine does not hold its locals
    /// on every level (#3614). `#[inline]`: it runs once per child, and out of
    /// line it cost `pointer_move_cold` 7% more instructions; a release build
    /// keeps the spine's frame small with it inlined, as the rare hoisted case
    /// is [`Self::hoist`], out of line.
    #[inline]
    fn visit(
        &mut self,
        child_id: RawNodeId,
        parent_offset_x: f64,
        parent_offset_y: f64,
    ) -> Option<Descent<'a>> {
        let child = self.tree.get_live(child_id)?;
        // Nothing under `display: none` renders, positioned and fixed
        // descendants included. Descending into such a subtree hoisted
        // every positioned box or stacking context in it (a dimmed toolbar
        // button is one: `opacity < 1`) into this sequence, where paint
        // entered each and, finding no area, pushed an opacity layer over
        // the whole plane: Pimble's hidden toolbars and closed menus put 64
        // such layers in every frame, 2.04M of the 2.81M tiles its 4K window
        // asked Vello for, past Vello's fixed buffer.
        if matches!(child.computed_style.display, DisplayValue::None) {
            return None;
        }
        // Nor does anything under a `visibility: hidden` box with nothing
        // visible below it (#2137) — a closed `Drawer`, `Popover` or menu.
        // `visibility` inherits and a descendant may set it back to
        // `visible`, so this is not the first hidden node but one whose
        // whole box subtree is hidden (`visibility::shows_below`, the hit
        // tester's memo): paint draws nothing for any of it, and hit
        // testing hits none of it, so its positioned boxes and stacking
        // contexts are entries neither walk does anything with. Hoisting
        // them made paint enter each, and push an empty group layer for a
        // translucent one, every frame the overlay stayed closed.
        //
        // Not under an open scroll container that draws bars (#1717): its
        // bars are drawn after its last contained entry, and a hidden one
        // can be that entry, so dropping it would move the bars ahead of
        // whatever sorts between — over which they used to be drawn. Paint
        // still skips each such entry on arrival (`paints_nothing_within`).
        if !(BARS && !self.open_bars.is_empty())
            && crate::visibility::subtree_shows_nothing(self.tree, child)
        {
            return None;
        }
        let dom_order = self.order;
        self.order += 1;

        if paints_at_stacking_root(child) {
            return self.hoist(child_id, child, dom_order, parent_offset_x, parent_offset_y);
        }
        // Not hoisted: descend through it, accumulating its offset (and its
        // clip, if it has one), to reach the hoisted boxes below.
        Some(Descent {
            node: child,
            offset_x: parent_offset_x,
            offset_y: parent_offset_y,
        })
    }

    /// Enter `child` (`child_id`), which [`paints_at_stacking_root`], as an entry of this
    /// sequence, and return it to descend into when it is a positioned
    /// `z-index: auto` box. `dom_order` is its place in tree order.
    ///
    /// Out of line: [`Self::visit`] is inlined into the spine, and this rarer
    /// case's locals would otherwise sit in the spine's frame.
    #[inline(never)]
    fn hoist(
        &mut self,
        child_id: RawNodeId,
        child: &'a Node,
        dom_order: usize,
        parent_offset_x: f64,
        parent_offset_y: f64,
    ) -> Option<Descent<'a>> {
        // Against the viewport: a fixed box whose containing block is a
        // transformed ancestor is placed as an absolute one (#1372).
        let is_fixed = child.box_position() == PositionValue::Fixed;
        let is_sc = child.creates_stacking_context();

        // Fixed boxes are viewport-relative: `layout.x`/`layout.y` are already
        // absolute, so the accumulated offset must not be added — to the entry,
        // or to anything hoisted out from under it.
        let (base_x, base_y) = if is_fixed {
            (0.0, 0.0)
        } else {
            (parent_offset_x, parent_offset_y)
        };

        // The chain the *ancestors* impose. Not this box's own clip: paint
        // opens that bracket itself when it enters the entry, and hit
        // testing gates on it there.
        let clips = self.span(child);
        let z_index = child.computed_style.z_index.unwrap_or(0);
        if BARS && z_index >= 0 && !self.open_bars.is_empty() {
            self.note_contained(clips.len(), (z_index, dom_order));
        }

        // No `ifc_content_box_offset` on the entry itself, deliberately, though
        // the obvious symmetry with `enter` below says there should be — and
        // NOT because the correction would be dead code. This sequence is
        // shared with hit testing, whose own walk
        // (`crates/rinch/src/app/hit_testing/walk/`) adds the IFC offset itself
        // when it enters a node, so the entry's offset must stay the plain
        // border-box chain or every tap on a hoisted inline-block lands one
        // padding+border off (the offset double-added).
        // `a_hoisted_inline_block_is_tapped_where_its_ifc_paints_it` in that
        // file pins it. Paint, for its part, adds it for the one kind it draws
        // from this entry, a relative atomic inline (#3956,
        // `sequence_entry::own_entry_origin`); any other with a live IFC is
        // skipped by `drawn_by_its_ifc`, and with a virtualized one
        // (`estimated_height`) it is not painted at all.
        self.hoisted.push((
            dom_order,
            PaintEntry {
                node_id: child_id,
                kind: if is_sc {
                    PaintKind::StackingContext
                } else {
                    PaintKind::PositionedAuto
                },
                offset_x: base_x,
                offset_y: base_y,
                z_index,
                clips,
            },
        ));

        // A positioned `z-index: auto` box is entered as an ordinary node,
        // so its own hoisted descendants are this sequence's, not its.
        // A stacking context, by contrast, owns its descendants outright
        // — its fixed ones included, since #545.
        (!is_sc).then_some(Descent {
            node: child,
            offset_x: base_x,
            offset_y: base_y,
        })
    }

    /// Enter `child` on the way down: fold its own layout offset, scroll and
    /// clip into the walk's state, and return the offset its children are
    /// placed at with what [`Self::leave`] restores.
    ///
    /// A separate function, so a debug build's spine does not hold its locals
    /// on every level (#3614); `#[inline]` as [`Self::visit`] is, with the
    /// scroll container's bookkeeping out of line ([`Self::open_bar_owner`]).
    #[inline]
    fn enter(&mut self, child: &Node, parent_offset_x: f64, parent_offset_y: f64) -> Level {
        // Unlike the entry push in `visit` (which must NOT add this — see the
        // comment there), the offset IS added here: this walk is entering
        // `child`'s own coordinate space to place its hoisted descendants, and an
        // IFC-positioned box's `layout.{x,y}` is content-box-relative, so
        // descending through one without the correction puts every hoisted
        // descendant a padding+border out (#407).
        let (ifc_dx, ifc_dy) = crate::paint::ifc_content_box_offset(self.tree, child);

        // `child`'s own painted origin, *before* its scroll offset: the box does
        // not move when its content scrolls, so this is where its clip is. Its
        // children, which do move, are placed at the scrolled origin below.
        let cx = parent_offset_x + (child.layout.x + ifc_dx) as f64 * self.scale;
        let cy = parent_offset_y + (child.layout.y + ifc_dy) as f64 * self.scale;

        let pushed = self.push_clip(child, cx, cy);
        // A scroll container that may draw bars: its contained entries are
        // noted as they are hoisted (#1717). Only one that clips — its clip is
        // what an entry's chain is checked against.
        let bar_owner = BARS && pushed && (child.scrolls_y() || child.scrolls_x());
        if bar_owner {
            self.open_bar_owner(child, cx, cy);
        }
        let level = Level {
            offset_x: cx - child.scroll_offset.0 * self.scale,
            offset_y: cy - child.scroll_offset.1 * self.scale,
            outer_cb: self.cb_depth,
            outer_fixed_cb: self.fixed_cb_depth,
            pushed,
            bar_owner,
        };
        if child.establishes_abs_containing_block() {
            self.cb_depth = self.live.len();
        }
        if child.establishes_fixed_containing_block() {
            self.fixed_cb_depth = self.live.len();
        }
        level
    }

    /// Push `child`'s own clip, at its pre-scroll origin `(cx, cy)`, onto
    /// [`Self::live`] if it clips; whether it did.
    ///
    /// Out of line: the clip's shape (a rect and four radii) would otherwise
    /// sit in the spine's release frame, where [`Self::enter`] is inlined.
    #[inline(never)]
    fn push_clip(&mut self, child: &Node, cx: f64, cy: f64) -> bool {
        let Some((rect, radii)) = clip_shape(child, self.scale, cx, cy) else {
            return false;
        };
        self.live.push(ClipRect {
            rect,
            radii,
            owner: child.id,
        });
        true
    }

    /// Open `child`, a scroll container whose own clip [`Self::enter`] just
    /// pushed, as a [`BarOwner`]; its origin is `(cx, cy)`.
    #[inline(never)]
    fn open_bar_owner(&mut self, child: &Node, cx: f64, cy: f64) {
        // The links `child` itself is drawn under: `chain_len` as it was
        // before its own clip was pushed.
        let own = self.live.len() - 1;
        let chain_len = match child.box_position() {
            PositionValue::Fixed => 0,
            PositionValue::Absolute if child.is_contained_fixed() => self.fixed_cb_depth,
            PositionValue::Absolute => self.cb_depth,
            _ => own,
        };
        self.open_bars.push(self.bar_owners.len());
        self.bar_owners.push(BarOwner {
            node_id: child.id,
            own,
            chain_len,
            origin_x: cx,
            origin_y: cy,
            last: None,
            chain: Vec::new(),
        });
    }

    /// Leave the box [`Self::enter`] entered, once its children are walked.
    #[inline]
    fn leave(&mut self, level: Level) {
        self.cb_depth = level.outer_cb;
        self.fixed_cb_depth = level.outer_fixed_cb;
        if level.bar_owner {
            self.open_bars.pop();
        }
        if level.pushed {
            self.live.pop();
        }
    }
}

/// A box [`Collector::visit`] decided to descend into, and the offset of its
/// parent's content origin it is placed against.
struct Descent<'a> {
    node: &'a Node,
    offset_x: f64,
    offset_y: f64,
}

/// What [`Collector::enter`] hands the spine for one level: the offset the
/// entered box's children are placed at, and the state [`Collector::leave`]
/// restores after them.
struct Level {
    /// The entered box's scrolled content origin: where its children are
    /// laid out against.
    offset_x: f64,
    offset_y: f64,
    /// [`Collector::cb_depth`] and [`Collector::fixed_cb_depth`] above the box.
    outer_cb: usize,
    outer_fixed_cb: usize,
    /// Whether the box pushed its clip onto [`Collector::live`].
    pushed: bool,
    /// Whether it opened a [`BarOwner`].
    bar_owner: bool,
}
