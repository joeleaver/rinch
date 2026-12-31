//! The CSS paint sequence for a stacking context's children.
//!
//! Paint and hit testing are the same walk run in opposite directions: paint
//! draws a stacking context's children front-to-back, hit testing probes them
//! back-to-front and returns the first that answers. They used to compute that
//! order twice, from two different sets of rules, and the two disagreed — which
//! is a class of bug where a box is drawn somewhere the taps do not go. This
//! module is the single answer both of them ask.
//!
//! # The sequence
//!
//! For a stacking-context root, [`stacking_paint_order`] returns its children in
//! CSS 2.1 Appendix E order, back to front:
//!
//! 1. **Negative-`z-index` stacking contexts**, ascending `z`, then tree order.
//!    What the root draws on its own lines comes right after these
//!    ([`PaintOrder::below_content`]).
//! 2. **In-flow, non-positioned, non-stacking-context children**, in tree order:
//!    the root's in-flow run. Paint walks it in Appendix E's own phases (block
//!    backgrounds, floats, line content) where one child reaches into an
//!    earlier one (`paint::phases`, #2276), and hit testing probes it in the
//!    reverse; the sequence holds each child once either way.
//! 3. **The `z == 0` level**, in tree order: positioned descendants with
//!    `z-index: auto` (Appendix E step 8 — the step Rinch had no phase for at
//!    all), interleaved with stacking contexts whose `z-index` is `auto` or an
//!    explicit `0`.
//! 4. **Positive-`z-index` stacking contexts**, ascending `z`, then tree order.
//!
//! Steps 3 and 4 are one sort, not two passes: every hoisted entry carries a
//! `z_index` (`auto` counting as `0`) and a tree-order index, and the sort key is
//! the pair. A positioned `z-index: auto` box is entered at `z == 0`, so a FAB
//! written after a scroller in the markup lands above it, and one written before
//! it lands below — which is what tree order means at a single z level.
//!
//! # Hoisting
//!
//! A child is *hoisted* when it does not paint in its parent's own tree-order
//! run but at the nearest stacking-context ancestor's ordered sequence. Both
//! stacking contexts and positioned `z-index: auto` boxes hoist —
//! [`paints_at_stacking_root`] is the predicate, and a parent walking its
//! children in tree order must skip everything it answers `true` for, or the
//! subtree is painted twice.
//!
//! The collection walk keeps descending *through* a hoisted positioned
//! `z-index: auto` box, so its own positioned and stacking-context descendants
//! surface in this same sequence rather than inside it. That is Appendix E step
//! 8's second half — the box is treated as if it created a stacking context,
//! "but any positioned descendants and descendants which actually create a new
//! stacking context should be considered part of the parent stacking context".
//! It stops at a real stacking context, whose descendants are that context's
//! business.
//!
//! # Clip chains
//!
//! Hoisting a box out of its parent's run moves it out of every clip bracket
//! between it and the collecting root — and `overflow` does not create a
//! stacking context, so those brackets are ordinary boxes the walk passes
//! straight through. Each entry therefore records the **chain of clipping
//! ancestors** it was hoisted past, as a [`ClipSpan`] into [`PaintOrder::clips`],
//! and its consumer re-applies them on entry: paint pushes them, hit testing
//! rejects a probe point outside them. That is what lets `creates_stacking_context`
//! match the CSS list (#324) instead of forming a context for every scroller so
//! that the bracket would happen to enclose the right set of boxes.
//!
//! A clip is recorded at the clipping node's own **pre-scroll** painted origin.
//! A container's box does not move when its content scrolls, and taking the
//! chain rect from the walk's accumulated (scrolled) offset is invisible at
//! scroll offset 0. Pinned by
//! `clip_chain_tests::a_scrolled_container_clips_a_hoisted_box_at_its_own_box`,
//! which probes both sides of the difference — the same shape
//! `clip_predicate_tests::a_scrolled_container_clips_at_its_own_box` pins for
//! the bracket.
//!
//! The **collecting root's own** clip is deliberately not in any chain. Paint
//! opens that bracket before it walks the sequence and hit testing gates the
//! whole walk on it, so putting it in the chain would apply it twice; the walk
//! starts at the root's children for exactly that reason.
//!
//! ## `position: absolute` truncates its chain
//!
//! CSS does not clip an absolutely positioned box by an `overflow` ancestor
//! that is not in its **containing-block** chain: the box is positioned against
//! its containing block, and a scroller it merely sits inside in the markup has
//! nothing to say about it. So the walk tracks how many clips were on the stack
//! at the nearest [`Node::establishes_abs_containing_block`] ancestor, and an
//! absolute entry's chain is truncated there. `position: fixed` resolves against
//! the viewport and takes an **empty** chain — unless a transformed (or
//! paint-contained) ancestor is its containing block (#1372): its chain is then
//! truncated at the nearest such ancestor, as an absolute one's is at its own.
//!
//! This is also what keeps #204's initial-containing-block correction correct:
//! an absolute that `out_of_flow` resolved against the viewport must not then
//! be clipped by the unpositioned scroller it was written inside.
//!
//! **A containing block above the root** (#2815). The chain says nothing
//! about the clips *above* the collecting root: the root's own bracket, and
//! the chains of the stacking contexts it was hoisted through, which paint
//! has open around the whole sequence. An absolute whose containing block is
//! above the root escapes those that belong to the block's descendants — an
//! `opacity: 0.9; overflow: hidden` root that is no containing block, or a
//! plain clipper between the block and the root. Paint lifts them around the
//! entry (`paint::LiftedClips::lift_absolute`), telling them apart by the
//! clipping box each [`ClipRect::owner`] names, and hit testing lets such an
//! entry clear the outermost one a probe is outside of
//! (`paint::absolute_escapes_clip`). Before #2815 the root's bracket and
//! those chains clipped it, where Chrome does not.
//!
//! # Clip groups
//!
//! Entries under one chain share one push, but the sort by `z-index` can
//! alternate two unrelated panes' rows, `[A], [B], [A], [B], …`, and each switch
//! closes one pane's clip and opens the other's. Vello allocates a clip's tiles
//! over its whole bounds (#1645). [`PaintOrder::grouped_by_clip`] gives paint the
//! same entries with such a run brought together.
//!
//! **Moving an entry is proved safe.** An entry is only moved past entries it
//! is proved apart from. It is painted inside its chain's clips on the painter's
//! own stack, so nothing it draws, a fixed descendant or a shadow included,
//! reaches outside them (a fixed box inside it is lifted out of its own root's
//! bracket and no further, #549). Two entries whose chains share no device pixel
//! touch no pixel in common, so neither one's move changes the other. That proof
//! reads only the clip rects. Every pair that may share a pixel keeps its order,
//! and hit testing keeps walking the true sequence.
//!
//! **Merging is not free of pixels.** Gathering also puts entries of one chain
//! into **one clip layer**, and on Vello a clip is an isolated layer on every
//! tile its edge crosses, so what is inside that layer decides the result there.
//! Pixels at clip edges can change on the GPU. Each of these is an accepted cost
//! (#2074):
//!
//! - **Rounded edges.** Entries in separate layers each take the edge's coverage,
//!   so an earlier entry's colour fringes a later one's; in one layer the edge
//!   applies once.
//! - **`filter: grayscale`.** Its `Saturation` layer blends against what is in
//!   the isolated layer. Alone in its clip it sees nothing, so a tile-wide ring
//!   inside the clip edge is left unfiltered; with the entries below it in the
//!   same layer, the ring goes.
//! - **An in-scene `GameViewport` clear**, the same way: it erases what is in
//!   the layer, so with the entries below it there, it clears the ring as well.
//!
//! The software painter has no such layer and its pixels do not change. Which
//! picture Vello gives already depended on how entries interleaved, and it still
//! does: an unrelated pane moving can start or end a grouping, and with it change
//! those edge pixels.
//!
//! # Transforms
//!
//! The accumulated offsets never cross a CSS transform, so an entry always lands
//! in the collecting root's own space — the space the painter's `node_transform`
//! and hit testing's probe point are both already in. A transformed box creates a
//! stacking context, so the walk stops at it; and a positioned `z-index: auto`
//! box that the walk descends *through* has, by the same rule, no transform of
//! its own. The clip chain inherits that: every clip it records is in the
//! collecting root's untransformed space, so a consumer pushes all of them under
//! the root's own transform with no per-clip composition.
//!
//! # `position: fixed`
//!
//! A fixed box is viewport-**positioned**, not viewport-**stacked**. Its
//! `layout.x`/`layout.y` are already viewport coordinates, so its entry takes
//! zeroed offsets and (per the rule above) an empty clip chain. The empty chain
//! is **not** what makes it escape the clips above the context that owns it —
//! paint's lift is; the second consequence below is the whole of it (#549). It
//! is hoisted only as far as its **nearest ancestor stacking
//! context**, exactly like any other box that creates one, because that is what
//! CSS 2.1 Appendix E says and what a browser does.
//!
//! All of this is about a fixed box whose containing block is the viewport.
//! One under a transformed (or paint-contained) ancestor is contained by it
//! (#1372): [`Node::box_position`] reads `absolute` for it, so its entry takes
//! the accumulated offsets, the collecting root's bracket and transform, and a
//! chain truncated at that ancestor (`Collector::fixed_cb_depth`), as an
//! absolute box's is at its own containing block.
//!
//! It used to be pulled out to the body's sequence whatever lay between (#545).
//! That compared `z-index` values across two stacking contexts — the same fault
//! `overflow` caused before stage B — so a `z-index: 99` dismiss backdrop
//! escaped a wrapper its `z-index: 100` panel could not, and covered it. There
//! is no `is_body` special case in this module any more; the body is simply the
//! outermost stacking context, and a fixed box with no nearer one lands there
//! by the ordinary walk.
//!
//! Three consequences its consumers must honour, because a fixed entry can now
//! appear under a root that clips or transforms:
//!
//! - **The collecting root's own clip does not apply to it.** The root is not
//!   its containing block. Paint lifts its bracket around such an entry and hit
//!   testing exempts it from the root's bounds gate; without that, a fixed modal
//!   inside an `overflow: hidden; z-index: 1` panel would be clipped away, which
//!   [is not what a browser does](https://drafts.csswg.org/css-position/#fixed-pos).
//!   That is #324 stage B's documented "Known gap", which this made live.
//! - **Nor does any clip above the collecting root — #549.** "A fixed entry
//!   takes an empty clip chain" is not enough for that on its own: the chain on
//!   the *root's* entry, in whatever sequence hoisted the root, is pushed around
//!   the root's whole subtree, the fixed box with it, so lifting the root's
//!   bracket alone left `plain clipper > stacking context > fixed` cut to the
//!   clipper, where a browser paints it. Paint lifts every clip it has open
//!   down to the nearest ancestor that *contains* fixed descendants (a fixed
//!   containing block, a `mask-image`, or the viewport — a containing block's
//!   own clip included) and puts them back after the entry
//!   (`paint::LiftedClips`): in place on the software painter, whose group
//!   layers stay open across the lift; elsewhere by popping them, where a
//!   translucent context holding such a box opens its layer under those
//!   clips, so the lift does not split its group (`paint::GroupLayer`). Hit
//!   testing carries
//!   "the probe is outside such a clip" down the walk and lets only a fixed
//!   entry clear it. Pinned by
//!   `stacking_tests::a_fixed_box_escapes_clips_above_the_context_that_owns_it`
//!   and `fixed_escape_549_tests`.
//! - **The collecting root's own transform does not apply to it either.** A
//!   fixed entry is painted under the *body's* transform, which is where its
//!   coordinates live and what `paint::compute_absolute_position_and_transform`
//!   reports for it. (A transformed ancestor should really *contain* a fixed box
//!   — position, clip and transform together — and rinch models only the
//!   clips, its own and above it (#549); `out_of_flow` answers "the
//!   viewport" for every fixed box, #1372. Keeping the
//!   body's transform here leaves that case exactly as wrong as it already was,
//!   rather than letting paint and hit testing disagree about it.)
//!
//! A fourth consumer has to know the same thing from the other side.
//! `paint::layer_bounds` measures a translucent layer by walking the
//! **tree**, not this sequence, so it sees clipping ancestors that a fixed
//! descendant's entry escapes; narrowing to one of those returns a layer smaller
//! than its own content, which tiny-skia ignores and Vello enforces. Its
//! `Extent::Escapes` case exists for exactly that — and, since #547, for either
//! of its give-up guards too, on the same principle: a walk that stopped early
//! cannot claim a clip bounds what it did not visit. The two modules are one
//! question — *which clips actually apply to a hoisted fixed box* — answered in
//! three places, and it is worth checking all three before assuming a fix is
//! local.

use std::ops::Deref;

use peniko::kurbo::Rect;

use crate::paint::radii::BorderRadii;

use crate::computed_style::PositionValue;
use crate::node::{Node, NodeTree, RawNodeId};

mod clip_groups;
mod collector;

pub use clip_groups::shared_clip_prefix;
use collector::build_order;

/// How a consumer descends into a [`PaintEntry`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaintKind {
    /// A child painted in its parent's tree-order run: an in-flow,
    /// non-positioned box that forms no stacking context. Descend into it as an
    /// ordinary child — it is not a stacking-context root.
    InFlow,
    /// A descendant stacking context, entered as a stacking-context root.
    StackingContext,
    /// A positioned descendant with `z-index: auto`. Entered as an ordinary node
    /// — it is *not* a stacking-context root, because its own positioned and
    /// stacking-context descendants are entries of this same sequence.
    PositionedAuto,
}

/// One clipping ancestor a hoisted entry was lifted past, in the collecting
/// root's own space and in the caller's units.
///
/// Exactly what [`crate::paint::clip_shape`] hands back, which is what makes
/// the chain the same shape as the bracket `paint_node` would have opened —
/// the two cannot drift apart because there is one derivation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipRect {
    /// The clipping box's **padding** box (#536) — CSS clips to the padding
    /// edge, not the border box; the two coincide with no border.
    pub rect: Rect,
    /// Its (padding-box, i.e. border-inset) `border-radius`, already resolved
    /// and scaled. All-zero for a square clip.
    pub radii: BorderRadii,
    /// The clipping box. Paint tags the clip it pushes for this link with it,
    /// so that an absolute entry whose containing block is above the
    /// collecting root can tell which open clips are its containing block's
    /// descendants', and escape exactly those (#2815).
    pub owner: RawNodeId,
}

impl ClipRect {
    /// Whether `(x, y)` is inside the clip, **ignoring the radii**.
    ///
    /// Rect-only on purpose: hit testing's own `check_children` gate tests a
    /// clipping box's plain (padding-box, #536) rect with no radii either, so
    /// a rounded chain link that cut its corners here would make a hoisted box
    /// *less* reachable than the unhoisted box beside it. Inclusive on both
    /// edges, like that gate.
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.rect.x0 && x <= self.rect.x1 && y >= self.rect.y0 && y <= self.rect.y1
    }
}

/// A range of [`PaintOrder::clips`] — one entry's chain of clipping ancestors.
///
/// A range rather than a `Vec` on the entry so that [`PaintEntry`] stays `Copy`:
/// both consumers copy entries out of the sorted sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ClipSpan {
    /// First index into [`PaintOrder::clips`].
    pub start: u32,
    /// One past the last.
    pub end: u32,
}

impl ClipSpan {
    /// No clipping ancestors: the entry paints unclipped by anything between it
    /// and the collecting root.
    pub const EMPTY: Self = Self { start: 0, end: 0 };

    /// Whether this chain is empty — the overwhelmingly common case, and the
    /// one a consumer should short-circuit on.
    pub fn is_empty(self) -> bool {
        self.start == self.end
    }

    /// How many clipping ancestors are in the chain.
    pub fn len(self) -> usize {
        (self.end - self.start) as usize
    }
}

/// One child of a stacking-context root, in paint order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PaintEntry {
    /// The node to descend into.
    pub node_id: RawNodeId,
    /// How to descend into it.
    pub kind: PaintKind,
    /// Accumulated X offset from the collecting root to this node's *parent*,
    /// in the same units as the `offset_x` handed to [`stacking_paint_order`].
    pub offset_x: f64,
    /// Accumulated Y offset, likewise.
    pub offset_y: f64,
    /// `z-index`, with `auto` counting as `0`. Always `0` for [`PaintKind::InFlow`].
    pub z_index: i32,
    /// The clipping ancestors this entry was hoisted past, as a range of
    /// [`PaintOrder::clips`] — see the module docs. Read it through
    /// [`PaintOrder::clips_for`].
    pub clips: ClipSpan,
}

/// A scroll container whose overlay scrollbars this sequence draws (#1717).
///
/// A scroller that is no stacking context draws its bars at the end of its
/// own `paint_node`, after its in-flow content. Its positioned descendants are
/// not drawn there: they are hoisted to this sequence and drawn after the
/// scroller, so they used to cover its thumb. Chrome 155 draws a scroller's
/// bars right after the last entry of the enclosing stacking context's
/// sequence the scroller *contains* — one whose clip chain runs through it,
/// i.e. whose containing-block chain does — and so below anything after that
/// entry: a later sibling, a box at a higher `z-index`, an absolute that
/// escapes the scroller. That entry is [`Self::after`].
///
/// Only entries at `z >= 0` count: a negative-`z` one is drawn before the
/// scroller itself, so a scroller whose contained entries are all negative is
/// not deferred and draws its bars itself.
///
/// Two scrollers share an `after` only when one contains the other; the inner
/// one comes first in [`PaintOrder::bars`], so the outer one's bars are drawn
/// over it, as Chrome 155 draws them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DeferredBars {
    /// The scroll container.
    pub node_id: RawNodeId,
    /// Draw the bars right after the entry at this index of
    /// [`PaintOrder::entries`].
    pub after: usize,
    /// The container's border-box origin in the sequence's own space (the
    /// space of the entries' offsets); a box does not move with its own scroll.
    pub origin_x: f64,
    /// Likewise, the Y origin.
    pub origin_y: f64,
    /// The clips the container itself is drawn under, which its bars are
    /// drawn under too, as a range of [`PaintOrder::clips`] (read it through
    /// [`PaintOrder::clips_for_span`]).
    pub clips: ClipSpan,
}

/// A stacking-context root's paint sequence, plus the clip chains its entries
/// index into.
///
/// Derefs to the entries, so `order.iter()`, `order[i]` and `order.len()` read
/// as they did when this was a plain `Vec<PaintEntry>`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PaintOrder {
    /// The children, back to front.
    pub entries: Vec<PaintEntry>,
    /// Every chain any entry references, concatenated. Append-only during
    /// collection and never reordered afterwards, so a [`ClipSpan`] survives the
    /// sort that orders `entries`.
    pub clips: Vec<ClipRect>,
    /// Scroll containers in this sequence whose overlay scrollbars are drawn
    /// here, after an entry, rather than by the container's own `paint_node`
    /// (#1717). Sorted by [`DeferredBars::after`].
    pub bars: Vec<DeferredBars>,
}

impl PaintOrder {
    /// The clipping ancestors `entry` was hoisted past, outermost first.
    pub fn clips_for(&self, entry: &PaintEntry) -> &[ClipRect] {
        self.clips_for_span(entry.clips)
    }

    /// The clip chain a [`ClipSpan`] names, outermost first.
    pub fn clips_for_span(&self, span: ClipSpan) -> &[ClipRect] {
        &self.clips[span.start as usize..span.end as usize]
    }

    /// How many entries, from the first, are below the root's own content:
    /// its negative layer (CSS 2.1 Appendix E, step 3). The root's own lines
    /// (step 7) come right after these and before everything else, whether
    /// the root is a box with inline content or an inline element that is a
    /// stacking context (#3982). Paint, hit testing and the surface map all
    /// place the lines by this.
    pub fn below_content(&self) -> usize {
        // Nearly every sequence has none.
        if self.entries.first().is_none_or(|e| e.z_index >= 0) {
            return 0;
        }
        self.entries.partition_point(|e| e.z_index < 0)
    }
}

impl Deref for PaintOrder {
    type Target = [PaintEntry];

    fn deref(&self) -> &[PaintEntry] {
        &self.entries
    }
}

/// Whether `node` is positioned with `z-index: auto` — CSS 2.1 Appendix E step
/// 8's "positioned descendants with 'z-index: auto'".
///
/// A stacking-order question, not the containing-block one: which box an
/// absolute resolves against is [`Node::establishes_abs_containing_block`]'s,
/// and this deliberately does not ask it.
///
/// A `display: contents` element answers `false` whatever its `position`: it
/// has no box to layer (#1038). A positioned one used to be hoisted to step 8,
/// so its in-flow children painted over later siblings they sit under in
/// Chrome 153.
fn is_positioned_z_auto(node: &Node) -> bool {
    node.box_position() != PositionValue::Static && node.computed_style.z_index.is_none()
}

/// Whether `node` paints at the nearest stacking-context ancestor's ordered
/// sequence rather than in its own parent's tree-order run.
///
/// A parent walking its children in tree order — paint's non-stacking-context
/// branch, hit testing's — must skip every child this answers `true` for: they
/// are already entries of an ancestor's [`stacking_paint_order`], and painting
/// them here as well would draw the subtree twice, at the wrong depth.
pub fn paints_at_stacking_root(node: &Node) -> bool {
    node.creates_stacking_context() || is_positioned_z_auto(node)
}

/// Where a box sits in the paint order, as far as its own style decides it —
/// what [`crate::node::PaintedState`] remembers so that the damage can tell a
/// restyle or a tick that **reorders** the box's subtree against the boxes
/// around it from one that only changes how it looks (#1384).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaintOrderKey {
    /// [`paints_at_stacking_root`]: an entry of an ancestor's sequence, not
    /// part of its parent's tree-order run.
    pub layered: bool,
    /// The `z-index` that entry sorts by: [`Node::stack_level`] when the box
    /// is a stacking context, `0` otherwise (a `z-index` on anything else
    /// does nothing).
    pub z: i32,
    /// [`Node::creates_stacking_context`]: whether its descendants' entries
    /// are collected here rather than hoisted past it. A change of this
    /// alone — a positioned `z-index: auto` box that becomes a context at
    /// `z` 0 — leaves the box's own entry where it was and still reaches its
    /// whole subtree: descendants that sort away from 0 are trapped or
    /// released, group opacity starts or stops compositing everything under
    /// it, and the clip chain pushed around a context's entry starts or stops
    /// applying to absolute descendants that otherwise escape it (a fixed one
    /// escapes it either way, #549).
    pub context: bool,
}

impl PaintOrderKey {
    pub fn of(node: &Node) -> Self {
        let context = node.creates_stacking_context();
        Self {
            layered: context || is_positioned_z_auto(node),
            z: if context { node.stack_level() } else { 0 },
            context,
        }
    }
}

/// The children of the stacking-context root `node_id`, back to front.
///
/// `offset_x`/`offset_y` is the root's own scroll-adjusted content origin — the
/// offset its direct children are laid out against — and every entry's offset is
/// accumulated from there through the non-hoisted boxes in between, so an entry
/// can be descended into directly with no walk of the nodes it skipped.
/// `scale` converts `layout` units to the caller's: paint passes the DPI scale
/// and works in physical pixels, hit testing passes `1.0` and works in layout
/// pixels.
///
/// Every stacking-context root is collected the same way. There is deliberately
/// no "is this the body" flag: a `position: fixed` box is hoisted to its nearest
/// ancestor stacking context like any other, and reaches the body only when
/// there is no nearer one (#545).
pub fn stacking_paint_order(
    tree: &NodeTree,
    node_id: RawNodeId,
    scale: f64,
    offset_x: f64,
    offset_y: f64,
) -> PaintOrder {
    build_order::<true>(tree, node_id, scale, offset_x, offset_y)
}

/// [`stacking_paint_order`] without [`PaintOrder::bars`]: the plain hit test
/// does not look for scrollbars, and its cold walk is paid on every pointer
/// move after a layout. The scrollbar search a press runs
/// (`find_scrollbar_hit`) walks [`stacking_paint_order`]'s sequence instead,
/// to try each deferred bar where paint draws it (#1727).
pub fn stacking_hit_order(
    tree: &NodeTree,
    node_id: RawNodeId,
    scale: f64,
    offset_x: f64,
    offset_y: f64,
) -> PaintOrder {
    build_order::<false>(tree, node_id, scale, offset_x, offset_y)
}
