//! A stacking root's children: the sequence paint draws, read backwards.
//!
//! [`probe_sequence`] is on the walk's path once per stacking root, so it
//! keeps only what it needs across the call into the level below: the
//! sequence, the scrollbar search's place in it, and the loop. Deciding
//! whether and how to enter an entry is [`entry_clip`]; the entries that do
//! not enter one box the ordinary way are [`phased_hit`] and
//! [`own_entry_hit`], and the bars paint draws between entries are
//! [`bars_after`] (#3554).

use super::super::extent::{flow_hoists, flow_subtree_may_contain};
use super::super::paint_order::{cached_paint_order, in_relative_split_inline, phased_run_hit};
use super::super::probe::{BarSearch, DeferredScope, Probe, deferred_bar_under};
use super::super::targets::own_content_at;
use super::{Frame, Level, hit_test_node};
use rinch_dom::stacking::{PaintEntry, PaintKind, PaintOrder};

/// Probe a stacking root's sequence (`node` is the body or creates a stacking
/// context), last painted first.
///
/// A stacking-context root probes exactly the sequence paint draws, read
/// backwards — the last box painted is the first one tapped. Same function,
/// same offsets, opposite direction: the two cannot drift apart the way two
/// hand-written phase walks did.
pub(super) fn probe_sequence<P: Probe>(
    probe: &P,
    tree: &rinch_dom::NodeTree,
    node: &rinch_dom::Node,
    node_id: u64,
    level: &Level,
    clipped: Option<u64>,
) -> Option<u64> {
    if nothing_to_probe(tree, node, level) {
        return None;
    }
    let order = sequence::<P>(tree, node, node_id, level);
    let _deferred = probe.bars().map(|s| DeferredScope::enter(s, &order.bars));
    let mut walk = SequenceWalk {
        next_bar: order.bars.len(),
        probe_at: phased_entry(tree, node, &order, level, clipped),
        below_content: order.below_content(),
    };
    // The boxes in a relative split inline first (`lifted`).
    for lifted in [true, false] {
        let mut index = order.len();
        while index > 0 {
            // The root's own lines, over its negative entries and under the
            // rest (#3982). With no negative entry they are the last thing
            // tried, by whoever entered the root.
            if index == walk.below_content
                && !lifted
                && let Some(hit) = own_lines_hit(probe, tree, node, level, clipped)
            {
                return Some(hit);
            }
            index -= 1;
            match walk.step(probe, tree, node_id, &order, index, lifted, level, clipped) {
                Step::Skip => {}
                Step::Hit(hit) => return Some(hit),
                Step::Enter(enter) => {
                    let f = &level.frame;
                    let hit = hit_test_node(
                        probe,
                        tree,
                        enter.node_id,
                        enter.offset_x,
                        enter.offset_y,
                        f.x,
                        f.y,
                        f.vx,
                        f.vy,
                        enter.clipped,
                    );
                    if hit.is_some() {
                        return hit;
                    }
                }
            }
        }
    }
    None
}

/// The root's sequence at its scrolled origin, from the hit cache.
#[inline(never)]
fn sequence<P: Probe>(
    tree: &rinch_dom::NodeTree,
    node: &rinch_dom::Node,
    node_id: u64,
    level: &Level,
) -> std::rc::Rc<PaintOrder> {
    let Frame { nx, ny, .. } = level.frame;
    let (sx, sy) = (node.scroll_offset.0 as f32, node.scroll_offset.1 as f32);
    cached_paint_order::<P>(tree, node_id, (nx - sx) as f64, (ny - sy) as f64)
}

/// Where [`probe_sequence`] is in a sequence, besides the entry index.
struct SequenceWalk {
    /// The scrollbar search's place in `order.bars`: the bars after the
    /// entries not yet walked.
    next_bar: usize,
    /// The entry at which the root's in-flow run answers as one
    /// ([`phased_entry`]).
    probe_at: usize,
    /// How many entries are under the root's own lines
    /// ([`PaintOrder::below_content`]).
    below_content: usize,
}

/// What [`SequenceWalk::step`] found at an entry.
enum Step {
    /// Nothing at this entry can be under the point.
    Skip,
    /// The walk ends here, with this node.
    Hit(u64),
    /// Enter this box as an ordinary node.
    Enter(Enter),
}

/// A box [`probe_sequence`] enters: `hit_test_node`'s arguments that are not
/// the root's.
struct Enter {
    node_id: u64,
    offset_x: f32,
    offset_y: f32,
    clipped: Option<u64>,
}

impl SequenceWalk {
    /// Everything about entry `index` in the pass for `lifted` boxes (or the
    /// others) before the walk goes down into it: the bars paint draws right
    /// after it, the in-flow run painted in phases, a relative inline's own
    /// entry, and whether and how its box is entered.
    ///
    /// A function of its own (#3554): run once per entry, it returns before
    /// [`probe_sequence`] goes down a level, so in a debug build its locals
    /// are not held on every level. `#[inline]`, as it runs per entry (see
    /// `flow::may_hit`). The phased run and a relative inline's atomic inlines
    /// enter boxes from inside it, so it is on the path below those alone.
    #[inline]
    #[allow(clippy::too_many_arguments)]
    fn step<P: Probe>(
        &mut self,
        probe: &P,
        tree: &rinch_dom::NodeTree,
        node_id: u64,
        order: &PaintOrder,
        index: usize,
        lifted: bool,
        level: &Level,
        clipped: Option<u64>,
    ) -> Step {
        if !lifted
            && let Some(search) = probe.bars()
            && let Some(hit) = bars_after(
                search,
                tree,
                order,
                &mut self.next_bar,
                index,
                level,
                clipped,
            )
        {
            return Step::Hit(hit);
        }
        let entry = &order[index];
        // The cached order is dropped by every mutation that can move or
        // free a node (`hit_cache.invalidate()`), so its ids are as live
        // as the walk that built it (#723). Unchecked on purpose: this
        // runs per entry per probe. PR 2: every route that frees a slot
        // (free-on-discard included) must drop the hit cache before the
        // slot can be reused — `NodeTree::remove_subtree` does, so a
        // free that goes through it is covered; a new one must too.
        let Some(child) = tree.get_live(entry.node_id) else {
            return Step::Skip;
        };
        // A negative entry is under all the others, whatever it is in.
        if (index >= self.below_content && in_relative_split_inline(tree, child)) != lifted {
            return Step::Skip;
        }
        if index == self.probe_at
            && !lifted
            && let Some(hit) = phased_hit(probe, tree, order, level)
        {
            return Step::Hit(hit);
        }
        // An inline element that is a layer is painted here, in its place
        // among the positioned boxes (#2819), so its text is tapped here too.
        if rinch_dom::paint::paints_in_own_entry(child) {
            return match own_entry_hit(probe, tree, node_id, order, entry, child, level, clipped) {
                Some(hit) => Step::Hit(hit),
                None => Step::Skip,
            };
        }
        match entry_clip(tree, node_id, order, entry, child, level, clipped) {
            Some(clipped) => Step::Enter(Enter {
                node_id: entry.node_id,
                offset_x: entry.offset_x as f32,
                offset_y: entry.offset_y as f32,
                clipped,
            }),
            None => Step::Skip,
        }
    }
}

/// Whether the root's sequence holds nothing the probe can reach, so it is
/// not built at all.
#[inline(never)]
fn nothing_to_probe(tree: &rinch_dom::NodeTree, node: &rinch_dom::Node, level: &Level) -> bool {
    // No sequence to build for a stacking context with nothing in its box
    // tree: there is nothing below it to probe (#1719).
    rinch_dom::RinchDocument::box_tree_children(&tree.nodes, node.id).is_empty()
        // A transformed or filtered root is the containing block of its
        // fixed descendants, so its own clip is the one none of them escapes
        // (#549): paint takes the fixed floor after this root's bracket. A
        // probe outside it hits nothing in its sequence.
        || (!level.check_children && rinch_dom::paint::clips_fixed_descendants(node))
}

/// The index of the entry at which the root's in-flow run answers as one, or
/// `usize::MAX`: in a run painted in Appendix E phases (#2276), its lines
/// and floats answer before any entry's background, at the first of its
/// in-flow entries the walk meets outside the lifted pass.
#[inline(never)]
fn phased_entry(
    tree: &rinch_dom::NodeTree,
    node: &rinch_dom::Node,
    order: &PaintOrder,
    level: &Level,
    clipped: Option<u64>,
) -> usize {
    if level.check_children
        && clipped.is_none()
        && rinch_dom::paint::run_paints_in_phases(tree, node)
    {
        order
            .iter()
            .rposition(|e| e.kind == PaintKind::InFlow)
            .unwrap_or(usize::MAX)
    } else {
        usize::MAX
    }
}

/// The scrollbar search: the bars paint draws right after entry `index`,
/// over it and below everything after it (#1717), the outer scroller's over
/// the inner's. Under this root's own clip, as paint draws them inside its
/// bracket. `next_bar` is the search's place in `order.bars`, moved past the
/// bars tried.
#[inline(never)]
fn bars_after(
    search: &BarSearch,
    tree: &rinch_dom::NodeTree,
    order: &PaintOrder,
    next_bar: &mut usize,
    index: usize,
    level: &Level,
    clipped: Option<u64>,
) -> Option<u64> {
    let Frame { x, y, .. } = level.frame;
    while let Some(bar) = next_bar
        .checked_sub(1)
        .map(|b| &order.bars[b])
        .filter(|b| b.after == index)
    {
        *next_bar -= 1;
        if level.check_children
            && clipped.is_none()
            && let Some(axis) = deferred_bar_under(tree, order, bar, x, y)
        {
            return search.found(bar.node_id, axis);
        }
    }
    None
}

/// The root's in-flow run, painted in phases, probed as one: its lines and
/// floats over every entry's background (#2276).
#[inline(never)]
fn phased_hit<P: Probe>(
    probe: &P,
    tree: &rinch_dom::NodeTree,
    order: &PaintOrder,
    level: &Level,
) -> Option<u64> {
    let Frame { x, y, vx, vy, .. } = level.frame;
    phased_run_hit(
        probe,
        tree,
        order
            .iter()
            .filter(|e| e.kind == PaintKind::InFlow)
            .map(|e| (e.node_id, e.offset_x as f32, e.offset_y as f32)),
        x,
        y,
        vx,
        vy,
    )
}

/// The entry of an inline element that paints in its own (#2819): what it
/// draws over its text, then the text, whose hit is its IFC root's, as for any
/// text in its lines, and the target is found from there. It has no box, so
/// the ordinary walk would not find it.
///
/// What it draws over its text is its atomic inlines, or, of one that is a
/// stacking context, its whole sequence: those, the layered spans and moved
/// boxes in it and its absolute boxes.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn own_entry_hit<P: Probe>(
    probe: &P,
    tree: &rinch_dom::NodeTree,
    root_id: u64,
    order: &PaintOrder,
    entry: &PaintEntry,
    child: &rinch_dom::Node,
    level: &Level,
    clipped: Option<u64>,
) -> Option<u64> {
    let Frame { x, y, vx, vy, .. } = level.frame;
    let inside = level.check_children
        && clipped.is_none()
        && order
            .clips_for(entry)
            .iter()
            .all(|c| c.contains(x as f64, y as f64));
    // The boxes first, drawn over its text; placed from the root's scrolled
    // origin, as the root's own walk places them. Wherever the point is, not
    // only over its text: an inline-block beside the span's text is off that
    // text, and only this entry draws it (#2869).
    if child.creates_stacking_context() {
        if let Some(clipped) = entry_clip(tree, root_id, order, entry, child, level, clipped)
            && (clipped.is_none() || !rinch_dom::paint::contains_fixed_descendants(child))
        {
            let span = Level {
                frame: Frame {
                    nx: entry.offset_x as f32,
                    ny: entry.offset_y as f32,
                    ..level.frame
                },
                hidden: false,
                point_in_bounds: false,
                clip_x: false,
                clip_y: false,
                check_children: true,
            };
            let hit = probe_sequence(probe, tree, child, entry.node_id, &span, clipped);
            if hit.is_some() {
                return hit;
            }
        }
    } else if inside {
        for id in rinch_dom::text_query::layered_span_boxes(tree, child)
            .into_iter()
            .rev()
        {
            if let Some(hit) = hit_test_node(
                probe,
                tree,
                id,
                entry.offset_x as f32,
                entry.offset_y as f32,
                x,
                y,
                vx,
                vy,
                None,
            ) {
                return Some(hit);
            }
        }
    }
    if !inside {
        return None;
    }
    own_content_hit(
        probe,
        tree,
        child,
        entry.offset_x as f32,
        entry.offset_y as f32,
        x,
        y,
    )
}

/// The hit of what `node` draws itself on its lines, an IFC root or an inline
/// element that paints in its own entry: the IFC root, whose scrolled
/// border-box origin is `(ox, oy)`.
fn own_content_hit<P: Probe>(
    probe: &P,
    tree: &rinch_dom::NodeTree,
    node: &rinch_dom::Node,
    ox: f32,
    oy: f32,
    x: f32,
    y: f32,
) -> Option<u64> {
    let root = if rinch_dom::paint::paints_in_own_entry(node) {
        tree.get_live(node.ifc_root?)?
    } else {
        node
    };
    let (sx, sy) = (root.scroll_offset.0 as f32, root.scroll_offset.1 as f32);
    // `(ox, oy)` has the scroll in it; the point is asked from the box.
    (own_content_at(tree, root, node.id, x - ox - sx, y - oy - sy) && probe.accepts(tree, root.id))
        .then_some(root.id)
}

/// The hit of the lines a stacking root draws itself, over its negative
/// entries: a box's own, or those of an inline element that is a stacking
/// context (#3982). Where nothing on them takes the point the negative
/// entries are hit, as in Chrome 159: between and past the text, in a tall
/// line's leading, and through a `pointer-events: none` label.
#[inline(never)]
fn own_lines_hit<P: Probe>(
    probe: &P,
    tree: &rinch_dom::NodeTree,
    node: &rinch_dom::Node,
    level: &Level,
    clipped: Option<u64>,
) -> Option<u64> {
    if clipped.is_some() || !level.check_children {
        return None;
    }
    let Frame { nx, ny, x, y, .. } = level.frame;
    if rinch_dom::paint::paints_in_own_entry(node) {
        return own_content_hit(probe, tree, node, nx, ny, x, y);
    }
    // A `pointer-events: none` box is not hit for its text (`own_hit`).
    if node.text_layout.is_none()
        || node.computed_style.pointer_events == rinch_dom::computed_style::PointerEventsValue::None
    {
        return None;
    }
    let (sx, sy) = (node.scroll_offset.0 as f32, node.scroll_offset.1 as f32);
    own_content_hit(probe, tree, node, nx - sx, ny - sy, x, y)
}

/// Whether an entry entered as an ordinary node is entered at all — `None`
/// when nothing in it can be under the point — and if so, the clip the probe
/// enters it outside of (`hit_test_node`'s `clipped`).
///
/// Run once per entry, before the walk goes down into it: a function of its
/// own, so in a debug build its locals are not held by [`probe_sequence`] on
/// every level (#3554); `#[inline]` as [`SequenceWalk::step`] is.
#[inline]
fn entry_clip(
    tree: &rinch_dom::NodeTree,
    node_id: u64,
    order: &PaintOrder,
    entry: &PaintEntry,
    child: &rinch_dom::Node,
    level: &Level,
    clipped: Option<u64>,
) -> Option<Option<u64>> {
    let Frame { x, y, .. } = level.frame;
    let check_children = level.check_children;
    // A box entered as an ordinary node — in flow, or positioned with
    // `z-index: auto` — can be skipped outright when its flow subtree reaches
    // nowhere near the point. A stacking context can when nothing under it is
    // hoisted (#1719): its sequence is then its flow walk. One that hoists
    // cannot: its own hoisted descendants may be anywhere.
    if (entry.kind != PaintKind::StackingContext || !flow_hoists(tree, entry.node_id))
        && !flow_subtree_may_contain(
            tree,
            child,
            entry.offset_x as f32,
            entry.offset_y as f32,
            x,
            y,
        )
    {
        return None;
    }
    // An IFC text node's layout is stretched to the whole container
    // (write_inline_positions, for scroll-height) — those artificial bounds
    // would shadow inline-block siblings laid out in the same text flow,
    // swallowing clicks meant for e.g. a button. Skip it: the IFC root itself
    // is returned for plain-text hits and text selection resolves by walking
    // up to it.
    if child.is_text() && child.ifc_root.is_some() {
        return None;
    }
    // This root's own bounds gate, and the clipping ancestors this entry was
    // hoisted past. Since #324 an `overflow` box is not a stacking context, so
    // the walk went straight through them and the `check_children` gate never
    // saw them — the chain is what keeps a hoisted box unreachable exactly
    // where it is unpainted.
    //
    // The clips are in this root's own space, which is the space `x`/`y` are
    // in here, and at scale 1.0 because that is what this walk asked
    // `stacking_paint_order` for.
    let chain_out = if check_children {
        order
            .clips_for(entry)
            .iter()
            .find(|c| !c.contains(x as f64, y as f64))
            .map(|c| c.owner)
    } else {
        None
    };
    let inside_clips = check_children && chain_out.is_none();
    // A `position: fixed` entry escapes all of those, and every clip
    // `clipped` stands for: its containing block is the viewport, and paint
    // lifts each of them around it (`paint_sequence_entry`, #545, #549).
    // Without that a fixed modal inside an `overflow: hidden; z-index: 1`
    // panel — or under one inside a plain `overflow: hidden` shell — would be
    // painted and never tappable. One whose containing block is a transformed
    // ancestor (`box_position` reads `absolute`, #1372) is clipped by it.
    // Asked only of an entry clipped away: the common probe is inside every
    // clip and pays nothing for it.
    //
    // An absolute entry whose containing block is above this root escapes the
    // clips of that block's descendants (#2815), so it is entered unclipped
    // when the outermost clip the probe is outside of is one of them: this
    // root's own, or a link of the chain, or one above (`clipped`), outermost
    // first.
    let child_clipped = if (inside_clips && clipped.is_none())
        || child.box_position() == rinch_dom::computed_style::PositionValue::Fixed
    {
        None
    } else {
        clipped
            .or((!check_children).then_some(node_id))
            .or(chain_out)
            .filter(|&c| !rinch_dom::paint::absolute_escapes_clip(tree, node_id, child, c))
    };
    // Clipped away, the entry can still hold a fixed or absolute box that is
    // not: only a stacking context can (one that is not hoists such
    // descendants into this sequence), and only one with such a box under it
    // — a cached bit, so a probe outside a scroller full of stacking-context
    // rows walks none of them.
    if child_clipped.is_some()
        && !(entry.kind == PaintKind::StackingContext
            && (rinch_dom::paint::holds_escaping_fixed(tree, entry.node_id)
                || rinch_dom::paint::holds_escaping_absolute(tree, entry.node_id)))
    {
        return None;
    }
    Some(child_clipped)
}
