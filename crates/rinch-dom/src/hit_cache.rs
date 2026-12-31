//! The hit tester's memo: per-node subtree extents and per-root stacking
//! sequences, reused across pointer events until the geometry changes.
//!
//! Hit testing (`crates/rinch/src/app/hit_testing/`) runs on every pointer
//! move. Two things made it O(document) per probe: it built every stacking
//! root's [`PaintOrder`] afresh, and it had no way to skip a subtree whose
//! content lay nowhere near the pointer — a box that does not clip may have
//! descendants anywhere, so its children were always probed. This cache holds
//! the answers to both, keyed by nothing but a **generation**:
//! [`HitCache::invalidate`] bumps it, and the next lookup finds everything
//! stale and starts over. The hit tester fills it lazily; this module knows
//! nothing about what an extent means beyond the one fact a scroll needs (an
//! extent is relative to its own node — [`HitCache::invalidate_scroll`]).
//!
//! **What bumps the generation** is everything that can move a box, change the
//! tree's shape, or change a style a hit test reads: every mutating
//! `DomDocument` method on `RinchDocument` that changes something (an
//! identical attribute or text write returns first), `resolve_styles`,
//! `resolve_layout` — unless it took the paint-only path, which moves no box
//! (a restyle on that path invalidates in `resolve_styles`) — a transition or
//! animation tick that changes a node's [`HitStyleKey`], and every
//! `NodeTree::push_dirty`.
//!
//! **A scroll is the one partial invalidation** (#911).
//! `NodeTree::mark_scrolled`, which every scroll-offset write in the shell and
//! `set_scroll_top`/`set_scroll_left` go through, calls
//! [`HitCache::invalidate_scroll`]: the generation moves, but every extent the
//! scroll cannot reach is kept, so the next notch of a long list does not
//! rebuild every row's.
//!
//! A write that reaches into `tree.nodes[..]` and changes `layout`,
//! `scroll_offset` or `computed_style` **without** going through one of those
//! must call [`HitCache::invalidate`] itself, or the next hit test answers from
//! the old geometry.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use crate::computed_style::{
    ComputedStyle, DisplayValue, LengthPercentageValue, OverflowValue, PointerEventsValue,
    PositionValue, VisibilityValue,
};
use crate::node::RawNodeId;
use crate::stacking::PaintOrder;

/// Every `computed_style` input hit testing reads, and nothing else — so a
/// write that leaves it equal cannot change any hit-test answer.
///
/// The transition and animation ticks write `computed_style` directly, every
/// frame, with no `resolve_layout` around them. Invalidating the cache on
/// every tick made every pointer move cold whenever anything animated (a
/// `Loader`, a `Skeleton` shimmer) and, since the shell's `AboutToWait` ticks
/// after every batch, even when nothing did. A tick compares this key before
/// and after each node it writes and invalidates only on a difference.
///
/// The readers, which is how the list was drawn up:
/// - `stacking::paints_at_stacking_root` / `Node::creates_stacking_context`:
///   `position`, `z_index`, `opacity < 1`, whether `transform` is `none` (#415),
///   and `mask-image` and the filters (below);
/// - `Node::establishes_abs_containing_block` (the clip chain's truncation
///   point): `position`, whether `transform` is `none` (#415);
/// - `Node::clips_overflow` and `paint::clip_shape`: `overflow_x`/`_y`
///   (the radii only shape paint; hit testing tests the rect);
/// - `hit_testing::descend` / `local_point`: `position` (the fixed hoist),
///   `display` (`contents`) — and the transform's *value*, but `descend`
///   reads that live on every probe, and nothing cached holds it (below);
/// - `paint::ifc_content_box_offset`: an IFC root's `padding` and
///   `border` left/top;
/// - `hit_test_node`: `visibility`, `pointer_events`;
/// - `RinchDocument::box_tree_children`: `display`.
///
/// **Only whether `transform` is `none` is keyed, not the value**, so a
/// `Drawer` or `Popover` slide keeps pointer moves warm: nothing the cache
/// holds depends on the value — nor on whether it composes to the identity,
/// since an identity transform is a stacking context too (#415). A
/// transformed box creates a stacking context, so it is never
/// inside any flow extent (`flow_extent` skips it and `flow_subtree_may_contain`
/// never prunes it); a stacking sequence's offsets are accumulated through
/// untransformed boxes only (the collector never crosses a stacking context);
/// and its clip rects live in the collecting root's own space. The value
/// matters only to `descend`'s inverse, which is recomputed per probe.
///
/// Of these, only `opacity`, `transform`, `visibility`, the padding and the
/// border widths can be written by a tick at all (`TransitionProperty` has no
/// `display`, `position`, `overflow`, `z-index` or `pointer-events` variant);
/// the rest are here so that a future animatable property is covered the day
/// it is added, not the day its bug is found.
///
/// `filter`, `backdrop-filter` and `mask-image` make a stacking context too
/// and are **not** here: no tick writes them either (#3982), and a field
/// would not cover a tick that did. `creates_stacking_context` reads a filter
/// from the bit the cascade sets (`Node::filter_creates_stacking_context`),
/// so making one animatable means refreshing that bit after a sample and
/// adding the property here.
///
/// Geometry itself (`layout`) is not here: it changes only inside
/// `resolve_layout`, which invalidates on entry. A tick that animates `width`
/// changes the box at the next layout, not at the tick.
#[derive(PartialEq)]
pub struct HitStyleKey {
    display: DisplayValue,
    position: PositionValue,
    overflow_x: OverflowValue,
    overflow_y: OverflowValue,
    translucent: bool,
    // Paint's escaping-fixed bit ignores a fixed box at `opacity: 0` (#549).
    transparent: bool,
    visibility: VisibilityValue,
    transformed: bool,
    z_index: Option<i32>,
    pointer_events: PointerEventsValue,
    padding_left: LengthPercentageValue,
    padding_top: LengthPercentageValue,
    border_left_width: LengthPercentageValue,
    border_top_width: LengthPercentageValue,
}

impl HitStyleKey {
    /// The key of `cs`.
    pub fn of(cs: &ComputedStyle) -> Self {
        Self {
            display: cs.display,
            position: cs.position,
            overflow_x: cs.overflow_x,
            overflow_y: cs.overflow_y,
            translucent: cs.opacity < 1.0,
            transparent: cs.opacity <= 0.0,
            visibility: cs.visibility,
            transformed: !cs.transform.is_none,
            z_index: cs.z_index,
            pointer_events: cs.pointer_events,
            padding_left: cs.padding_left,
            padding_top: cs.padding_top,
            border_left_width: cs.border_left_width,
            border_top_width: cs.border_top_width,
        }
    }
}

/// A subtree extent: `[x0, y0, x1, y1]` relative to the node's own border-box
/// origin, in layout px. Opaque to this module.
pub type Extent = [f32; 4];

/// Key of a cached stacking sequence: the root's id, the exact bits of the
/// base offsets it was built at, and whether it carries
/// [`PaintOrder::bars`] (the scrollbar search's copy, #1727).
type OrderKey = (RawNodeId, u64, u64, bool);

#[derive(Default)]
struct State {
    /// The generation `extents` and `orders` were filled at.
    filled_at: u64,
    extents: Vec<Option<Extent>>,
    hoists: Vec<Option<bool>>,
    shows: Vec<Option<bool>>,
    escaping_fixed: Vec<Option<bool>>,
    escaping_fixed_paints: Vec<Option<bool>>,
    escaping_absolute: Vec<Option<bool>>,
    orders: HashMap<OrderKey, Rc<PaintOrder>>,
}

impl State {
    /// The bytes the slot-indexed tables hold on the heap.
    fn slot_table_bytes(&self) -> usize {
        fn bytes<T>(v: &Vec<T>) -> usize {
            v.capacity() * std::mem::size_of::<T>()
        }
        bytes(&self.extents)
            + bytes(&self.hoists)
            + bytes(&self.shows)
            + bytes(&self.escaping_fixed)
            + bytes(&self.escaping_fixed_paints)
            + bytes(&self.escaping_absolute)
    }

    /// Empty the slot-indexed tables, keeping their capacity: a hit test
    /// fills them again to about the same length.
    fn clear_slot_tables(&mut self) {
        self.for_each_table(|t| t.clear(), |t| t.clear());
    }

    /// Run `extents` on the extents table and `flags` on each flag table.
    fn for_each_table(
        &mut self,
        extents: impl FnOnce(&mut Vec<Option<Extent>>),
        mut flags: impl FnMut(&mut Vec<Option<bool>>),
    ) {
        extents(&mut self.extents);
        flags(&mut self.hoists);
        flags(&mut self.shows);
        flags(&mut self.escaping_fixed);
        flags(&mut self.escaping_fixed_paints);
        flags(&mut self.escaping_absolute);
    }
}

/// See the [module docs](self).
#[derive(Default)]
pub struct HitCache {
    generation: Cell<u64>,
    /// Moved by [`Self::invalidate`] and by a scroll that reaches extents,
    /// but not by one that does not: see [`Self::shape_generation`].
    shape_generation: Cell<u64>,
    state: RefCell<State>,
}

impl fmt::Debug for HitCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HitCache")
            .field("generation", &self.generation.get())
            .finish_non_exhaustive()
    }
}

impl HitCache {
    /// The bytes its tables indexed by node slot hold on the heap
    /// (`NodeTree::node_storage_bytes`, #3231).
    pub(crate) fn slot_table_bytes(&self) -> usize {
        self.state.borrow().slot_table_bytes()
    }

    /// The node slab now ends at `slot_bound` (it dropped its vacant slots
    /// at the end, #3231): cut the slot-indexed tables to it, and give back
    /// their capacity once under a quarter of it is in use. Keyed to the slab
    /// rather than to what one generation filled, so a hit test that reads
    /// only a few low slots does not shrink and regrow the tables each
    /// pointer move (that cost 4% on `shell::pointer_move_warm`).
    pub(crate) fn fit_to(&self, slot_bound: usize) {
        fn fit<T>(t: &mut Vec<T>, bound: usize) {
            t.truncate(bound);
            crate::node_slab::shrink(t);
        }
        self.state
            .borrow_mut()
            .for_each_table(|t| fit(t, slot_bound), |t| fit(t, slot_bound));
    }

    /// Everything cached so far describes geometry that may no longer hold.
    #[inline]
    pub fn invalidate(&self) {
        self.generation.set(self.generation.get().wrapping_add(1));
        self.shape_generation
            .set(self.shape_generation.get().wrapping_add(1));
    }

    /// The generation of everything but a scroll's answers: moved by
    /// [`Self::invalidate`], and by [`Self::invalidate_scroll`] only when the
    /// scroll reaches an extent (a box that does not clip on both axes). A
    /// memo of geometry that a scroll of a clipping box cannot change keys on
    /// it, so a notch of a long list keeps it: the measured extents of the
    /// absolute boxes listed for their scroll containers
    /// (`paint::scrollbar::OverflowAbsExtents`, #770), which subtract every
    /// scroll they pass.
    #[inline]
    pub fn shape_generation(&self) -> u64 {
        self.shape_generation.get()
    }

    /// The current generation. Two reads that agree bracket a span in which
    /// nothing that invalidates the cache ran — the shell uses that to reuse
    /// one hit-test result across the handlers of a single pointer move.
    #[inline]
    pub fn generation(&self) -> u64 {
        self.generation.get()
    }

    // `#[inline]`: this sits under every `extent` lookup of a pointer move's
    // hit test, and whether rustc inlines it on its own flips with unrelated
    // changes elsewhere in the crate (+6% on `shell::pointer_move_warm`
    // when it did not, #894).
    #[inline]
    fn state(&self) -> std::cell::RefMut<'_, State> {
        let mut s = self.state.borrow_mut();
        // `generation` starts at 0 and `filled_at` at 0 too, but a fresh state
        // has nothing in it, so agreeing there is harmless.
        if s.filled_at != self.generation.get() {
            s.filled_at = self.generation.get();
            s.clear_slot_tables();
            s.orders.clear();
        }
        s
    }

    /// One node's scroll offset changed, and nothing else did.
    ///
    /// Bumps the generation, like [`Self::invalidate`] — so a hit-test result
    /// held across it (the shell's `move_hit`) is not reused — but keeps
    /// every extent when the scroll cannot reach one (#911). An extent is
    /// relative to its own node's origin, and a node's scroll offset is read
    /// only by that node's own extent, when it places its children — so no
    /// extent in the scrolled node's subtree, which is where the rows of a long list are,
    /// ever reads it.
    ///
    /// Stacking sequences are all dropped: an entry's offset is accumulated
    /// through every scroller between it and its root, and the cheap question
    /// is not "which roots is `id` under" but "was anything built".
    ///
    /// `extent_reads_scroll` is whether the scrolled node's own extent reads its scroll
    /// offset at all. A box that clips on **both** axes confines its extent to
    /// its own box and never folds its children in, so scrolling one — which
    /// is every such scroll container but a non-atomic inline one — changes no
    /// extent anywhere: only the sequences go. A box clipping on only one axis
    /// (#535) still folds its children into the *open* axis, which reads this
    /// node's own scroll offset exactly as the no-clip case does. The hit
    /// tester's `flow_extent` is the authority on that rule;
    /// `NodeTree::mark_scrolled` passes `!clips_overflow_x() ||
    /// !clips_overflow_y()` — "not fully clipped" — the same condition it
    /// folds children under.
    ///
    /// A box that does **not** clip and is scrolled anyway (`set_scroll_top`
    /// can give one an offset, and the wheel finds a non-atomic inline
    /// `overflow: auto` span) changes its own extent and every ancestor extent
    /// folded out of it, so that case drops everything, as
    /// [`Self::invalidate`] does. Keeping the rest would need each extent's
    /// parent recorded as it is computed, and that bookkeeping cost the first
    /// pointer move after every layout 5% of its instructions
    /// (`shell::pointer_move_cold`, measured on #962) to speed up a case no
    /// box that clips ever is.
    ///
    /// A caller that changed anything else as well — a layout, a style, the
    /// tree's shape — calls [`Self::invalidate`] instead.
    pub fn invalidate_scroll(&self, extent_reads_scroll: bool) {
        let mut s = self.state.borrow_mut();
        let was_current = s.filled_at == self.generation.get();
        self.generation.set(self.generation.get().wrapping_add(1));
        if extent_reads_scroll {
            self.shape_generation
                .set(self.shape_generation.get().wrapping_add(1));
        }
        if !was_current || extent_reads_scroll {
            // Already stale, or the scroll reaches extents: the next lookup
            // clears.
            return;
        }
        s.filled_at = self.generation.get();
        s.orders.clear();
    }

    /// The extent stored for `id` in the current generation.
    #[inline]
    pub fn extent(&self, id: RawNodeId) -> Option<Extent> {
        self.state()
            .extents
            .get(crate::node_slab::slot_of(id))
            .copied()
            .flatten()
    }

    /// Whether the flow walk under `id` passes over a box painted at a
    /// stacking root (#1719), stored for the current generation.
    #[inline]
    pub fn hoists(&self, id: RawNodeId) -> Option<bool> {
        self.state()
            .hoists
            .get(crate::node_slab::slot_of(id))
            .copied()
            .flatten()
    }

    /// Store `id`'s hoisting bit for the current generation.
    pub fn store_hoists(&self, id: RawNodeId, hoists: bool) {
        let mut s = self.state();
        let id = crate::node_slab::slot_of(id);
        if s.hoists.len() <= id {
            s.hoists.resize(id + 1, None);
        }
        s.hoists[id] = Some(hoists);
    }

    /// Whether some element below `id` computes to `visibility: visible`
    /// (#843), stored for the current generation. The hit tester asks it only
    /// of a hidden node, to know whether its subtree can hold a hit at all.
    #[inline]
    pub fn shows(&self, id: RawNodeId) -> Option<bool> {
        self.state()
            .shows
            .get(crate::node_slab::slot_of(id))
            .copied()
            .flatten()
    }

    /// Store `id`'s "something visible below" bit for the current generation.
    pub fn store_shows(&self, id: RawNodeId, shows: bool) {
        let mut s = self.state();
        let id = crate::node_slab::slot_of(id);
        if s.shows.len() <= id {
            s.shows.resize(id + 1, None);
        }
        s.shows[id] = Some(shows);
    }

    /// Whether a `position: fixed` box under `id` escapes the clips above
    /// `id` (#549), stored for the current generation. The hit tester asks it
    /// only of a stacking context whose box a probe is clipped away from, to
    /// know whether anything under it can still be hit there. It reads no scroll
    /// offset, so a scroll keeps it (`invalidate_scroll` drops only the sequences).
    #[inline]
    pub fn escaping_fixed(&self, id: RawNodeId) -> Option<bool> {
        self.state()
            .escaping_fixed
            .get(crate::node_slab::slot_of(id))
            .copied()
            .flatten()
    }

    /// Store `id`'s "a fixed box below escapes" bit for the current generation.
    pub fn store_escaping_fixed(&self, id: RawNodeId, escapes: bool) {
        let mut s = self.state();
        let id = crate::node_slab::slot_of(id);
        if s.escaping_fixed.len() <= id {
            s.escaping_fixed.resize(id + 1, None);
        }
        s.escaping_fixed[id] = Some(escapes);
    }

    /// [`Self::escaping_fixed`] counting only a fixed box that can draw a
    /// pixel, which is what paint asks before it opens a stacking context's
    /// group layer under the clips such a box escapes (#549). Reads no scroll
    /// offset either.
    #[inline]
    pub fn escaping_fixed_paints(&self, id: RawNodeId) -> Option<bool> {
        self.state()
            .escaping_fixed_paints
            .get(crate::node_slab::slot_of(id))
            .copied()
            .flatten()
    }

    /// Store `id`'s "a fixed box below that draws escapes" bit for the current
    /// generation.
    pub fn store_escaping_fixed_paints(&self, id: RawNodeId, escapes: bool) {
        let mut s = self.state();
        let id = crate::node_slab::slot_of(id);
        if s.escaping_fixed_paints.len() <= id {
            s.escaping_fixed_paints.resize(id + 1, None);
        }
        s.escaping_fixed_paints[id] = Some(escapes);
    }

    /// Whether an absolutely positioned box under `id` has its containing
    /// block above `id`, so that it escapes the clips paint opened for `id`'s
    /// ancestors below that block (#2815). Paint asks it before it opens a
    /// stacking context's group layer under such clips. Reads no scroll
    /// offset.
    #[inline]
    pub fn escaping_absolute(&self, id: RawNodeId) -> Option<bool> {
        self.state()
            .escaping_absolute
            .get(crate::node_slab::slot_of(id))
            .copied()
            .flatten()
    }

    /// Store `id`'s "an absolute box below escapes" bit for the current
    /// generation.
    pub fn store_escaping_absolute(&self, id: RawNodeId, escapes: bool) {
        let mut s = self.state();
        let id = crate::node_slab::slot_of(id);
        if s.escaping_absolute.len() <= id {
            s.escaping_absolute.resize(id + 1, None);
        }
        s.escaping_absolute[id] = Some(escapes);
    }

    /// Store `id`'s extent for the current generation.
    pub fn store_extent(&self, id: RawNodeId, extent: Extent) {
        let mut s = self.state();
        let id = crate::node_slab::slot_of(id);
        if s.extents.len() <= id {
            s.extents.resize(id + 1, None);
        }
        s.extents[id] = Some(extent);
    }

    /// The stacking sequence cached for `root` at base `(ox, oy)`, the one
    /// with [`PaintOrder::bars`] when `bars`.
    pub fn order(&self, root: RawNodeId, ox: f64, oy: f64, bars: bool) -> Option<Rc<PaintOrder>> {
        self.state()
            .orders
            .get(&(root, ox.to_bits(), oy.to_bits(), bars))
            .cloned()
    }

    /// Cache `order` for `root` at base `(ox, oy)`; `bars` says whether it
    /// carries [`PaintOrder::bars`].
    pub fn store_order(
        &self,
        root: RawNodeId,
        ox: f64,
        oy: f64,
        bars: bool,
        order: Rc<PaintOrder>,
    ) {
        self.state()
            .orders
            .insert((root, ox.to_bits(), oy.to_bits(), bars), order);
    }
}

/// Which of a box's paint colours have any alpha (#2741): the background
/// colour (and the one under an image layer) and each border side's. A
/// window's `InputRegion::Painted` counts a box by these, so a tick that
/// moves one across alpha 0 (a fade in from `transparent`) changes the
/// region: the tick compares this before and after and moves
/// `NodeTree::region_generation` on a difference. A fade between two
/// visible colours leaves it equal.
pub fn region_paint_key(cs: &ComputedStyle) -> u8 {
    use crate::computed_style::BackgroundValue;
    let shows = |c: &peniko::Color| c.components[3] > 0.0;
    let mut key = 0u8;
    if matches!(&cs.background, BackgroundValue::Color(c) if shows(c)) {
        key |= 1;
    }
    if cs.background_underlay.as_ref().is_some_and(shows) {
        key |= 2;
    }
    // `None` is `currentcolor`: counted as showing, as the region does.
    for (bit, color) in [
        (4, &cs.border_top_color),
        (8, &cs.border_right_color),
        (16, &cs.border_bottom_color),
        (32, &cs.border_left_color),
    ] {
        if color.as_ref().is_none_or(shows) {
            key |= bit;
        }
    }
    key
}
