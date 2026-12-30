//! What a change behind the `backdrop-filter` elements changes of them
//! (#2719, #3933): the damage it adds to a frame ([`grow_damage`]), and which
//! kept backdrops it makes stale ([`invalidate`]).
//!
//! **One element.** Its backdrop is the pixels behind it inside its own box,
//! filtered. The filter reads none past the box (the edges are mirrored), so
//! a change matters only where it is **inside the box**, and from there it
//! spreads by the filter's reach, inside the box ([`Spreader::spread`]). A
//! change beside the box, however near, changes nothing: elements that do not
//! overlap never pass a change on to one another.
//!
//! **One over another.** What a change makes of an element is itself a change
//! behind the elements painted over it, so it goes on through those.
//! [`Spreader::is_over`] asks the paint order, and counts an element as over
//! the other where the order is not certain: a pixel too many is repainted,
//! never one too few. Two such elements then pass a change to and fro, growing
//! by the reach each time, so an element takes at most [`MAX_SPREADS`] rects
//! before all of it counts as changed.
//!
//! **What is kept** is good for as long as no change reaches it: what is
//! drawn inside an element or over it is not in its backdrop. All else it
//! depends on (the part of the box that shows, its transform, size, filter,
//! scale and backdrop root) is in its cache key. The raster of the element's
//! own `filter` holds its backdrop, so it goes with it.
//!
//! **Cost.** Nothing without such an element on the page. Else each change is
//! tested against each element's box, and the order is asked only of a change
//! that meets the box and says something new.

use std::cell::OnceCell;
use std::cmp::Ordering;
use std::collections::HashSet;

use peniko::kurbo::Rect;

use crate::node::{NodeTree, RawNodeId};
use crate::paint::{DamageRegion, MAX_SOFTWARE_DAMAGE_RECTS, filter, pixel_snap, raster_cache};

/// The most rects of an element counted as changed one by one; past them, all
/// of it is. Room for every rect of a frame's damage and as many again from
/// the elements below.
const MAX_SPREADS: usize = 2 * MAX_SOFTWARE_DAMAGE_RECTS;

/// A node's ancestors, the outermost first, and itself.
fn chain_of(tree: &NodeTree, id: RawNodeId) -> Vec<RawNodeId> {
    let mut chain = vec![id];
    let mut cur = id;
    while let Some(p) = tree.get(cur).and_then(|n| n.parent) {
        chain.push(p);
        cur = p;
    }
    chain.reverse();
    chain
}

/// A backdrop element a change behind it spreads through, on the device.
struct Spreader {
    id: RawNodeId,
    /// Its border box out to whole pixels: what `backdrop::draw` cuts the
    /// backdrop to.
    bbox: Rect,
    /// How far its filter spreads a pixel.
    reach: f64,
    /// How far its own `filter` and its ancestors' spread the backdrop drawn.
    outer: f64,
    chain: OnceCell<Vec<RawNodeId>>,
}

impl Spreader {
    /// What of the element a change of `r` behind it changes.
    fn spread(&self, r: Rect) -> Option<Rect> {
        let (b, m) = (self.bbox, self.reach);
        (r.x0 < b.x1 && r.x1 > b.x0 && r.y0 < b.y1 && r.y1 > b.y0)
            .then(|| r.intersect(b).inflate(m, m).intersect(b))
    }

    fn chain(&self, tree: &NodeTree) -> &[RawNodeId] {
        self.chain.get_or_init(|| chain_of(tree, self.id))
    }

    /// Whether what the last node of `source` (its [`chain_of`]) paints may be
    /// in this element's backdrop: not when that node is the element, is
    /// inside it, or is certainly painted after it.
    fn is_over(&self, tree: &NodeTree, source: &[RawNodeId]) -> bool {
        !source.contains(&self.id)
            && paint_order(tree, source, self.chain(tree)) != Some(Ordering::Greater)
    }

    /// Whether `below`'s own backdrop may be in this element's. As
    /// [`Self::is_over`], and not when this element is inside `below`, whose
    /// backdrop is no part of what `below`, as a backdrop root, has painted.
    fn is_over_element(&self, tree: &NodeTree, below: &Spreader) -> bool {
        !self.chain(tree).contains(&below.id) && self.is_over(tree, below.chain(tree))
    }
}

/// The elements of `tree` with a `backdrop-filter` that changes something.
fn spreaders(tree: &NodeTree, scale: f64) -> Vec<Spreader> {
    let of = |&id: &RawNodeId| {
        let node = tree.get(id)?;
        if !node.computed_style.has_backdrop_effect()
            || node.layout.width <= 0.0
            || node.layout.height <= 0.0
        {
            return None;
        }
        let (x, y, t) = crate::paint::compute_absolute_position_and_transform(tree, id, scale);
        let (w, h) = (node.layout.width as f64, node.layout.height as f64);
        let ops = filter::device_ops(&node.computed_style.backdrop_filter, scale, t);
        let [l, u, r, b] = filter::device_outsets(&ops);
        Some(Spreader {
            id,
            bbox: t
                .transform_rect_bbox(pixel_snap::box_reach(x, y, w * scale, h * scale))
                .expand(),
            reach: l.max(u).max(r).max(b).max(0) as f64,
            outer: filter::own_and_ancestor_reach(tree, id, scale),
            chain: OnceCell::new(),
        })
    };
    tree.damage.backdrop_nodes.iter().filter_map(of).collect()
}

/// What changes of each of `elements` for `changes`, each some rects and the
/// node that paints them, if that is known. An element no change reaches has
/// no rect.
fn changed<'a>(
    tree: &NodeTree,
    elements: &[Spreader],
    changes: impl Iterator<Item = (Option<RawNodeId>, &'a [Rect])>,
) -> Vec<Vec<Rect>> {
    let mut changed: Vec<Vec<Rect>> = vec![Vec::new(); elements.len()];
    // What was added to `changed` and not yet passed on.
    let mut queue: Vec<(usize, Rect)> = Vec::new();
    let mut reach = |i: usize, r: Rect, queue: &mut Vec<_>, is_over: &dyn Fn() -> bool| {
        let Some(new) = elements[i].spread(r) else {
            return;
        };
        let known = &mut changed[i];
        // The newest first: what is passed to and fro only grows.
        if known.iter().rev().any(|k| k.contains_rect(new)) || !is_over() {
            return;
        }
        let new = if known.len() < MAX_SPREADS {
            new
        } else {
            known.clear();
            elements[i].bbox
        };
        known.push(new);
        queue.push((i, new));
    };
    for (node, rects) in changes {
        let chain = OnceCell::new();
        for (i, e) in elements.iter().enumerate() {
            let is_over =
                || node.is_none_or(|n| e.is_over(tree, chain.get_or_init(|| chain_of(tree, n))));
            for &r in rects {
                reach(i, r, &mut queue, &is_over);
            }
        }
    }
    while let Some((below, r)) = queue.pop() {
        let below_it = &elements[below];
        let r = r.inflate(below_it.outer, below_it.outer);
        for (i, e) in elements.iter().enumerate() {
            if i != below {
                reach(i, r, &mut queue, &|| e.is_over_element(tree, below_it));
            }
        }
    }
    changed
}

/// Grow `region` by what the change it covers changes of `tree`'s backdrop
/// elements.
pub(in crate::paint) fn grow_damage(tree: &NodeTree, scale: f64, region: &mut DamageRegion) {
    if !tree.paint_features.backdrop_filters || region.is_full() || region.is_empty() {
        return;
    }
    let mut elements = spreaders(tree, scale);
    // Without a reach, what changes of an element is in the region already.
    elements.retain(|e| e.reach > 0.0 || e.outer > 0.0);
    if elements.is_empty() {
        return;
    }
    let rects = region.rects().to_vec();
    let changed = changed(tree, &elements, std::iter::once((None, &rects[..])));
    for (e, rects) in elements.iter().zip(changed) {
        for r in rects {
            if region.add(r.inflate(e.outer, e.outer)) {
                return;
            }
        }
    }
}

/// Forget the kept backdrops the changes since the last drain may have made
/// stale, and the filter rasters that hold them (run by
/// `raster_cache::invalidate`, where the change lists are drained). Each
/// change is measured as the frame's damage is (`compute_damage_attributed`),
/// at the scale the backdrops were drawn at: its box grown by its own ink (a
/// shadow, an outline, text past its box) and by the reach of the filters
/// above it, where it is and where it was painted, and a removed node's old
/// rect. A change damage cannot bound (a full region) clears them all.
pub(in crate::paint) fn invalidate(tree: &NodeTree) {
    if !tree.paint_features.backdrop_filters {
        return;
    }
    let drawn = |&id: &RawNodeId| {
        let node = tree.get(id)?;
        let cache = node.raster_cache.borrow();
        let cache = cache.as_ref()?;
        if !cache.has_backdrop() && !node.computed_style.has_backdrop_effect() {
            return None;
        }
        let (used, scale) = cache.last_drawn()?;
        Some((id, used, scale))
    };
    let held = tree.damage.raster_cached.borrow();
    let kept: Vec<(RawNodeId, u64, f64)> = held.iter().filter_map(drawn).collect();
    drop(held);
    let Some(&(_, _, scale)) = kept.iter().max_by_key(|&&(_, used, _)| used) else {
        return;
    };
    let clear = |id| raster_cache::clear_both(tree, id);
    if tree.damage.whole_document_damaged {
        kept.iter().for_each(|&(id, ..)| clear(id));
        return;
    }
    if tree.damage.paint_dirty_nodes.is_empty() && tree.damage.paint_dirty_removed_rects.is_empty()
    {
        return;
    }
    // A surface too large to fill: nothing is cut to it, and no area makes
    // the region "full".
    const UNBOUNDED_SURFACE: f64 = 1e9;
    let (region, changes) =
        crate::paint::compute_damage_attributed(tree, scale, UNBOUNDED_SURFACE, UNBOUNDED_SURFACE);
    if region.is_full() {
        kept.iter().for_each(|&(id, ..)| clear(id));
        return;
    }
    let elements = spreaders(tree, scale);
    let changes = changes.iter().map(|c| (c.node, &c.rects[..]));
    let changed = changed(tree, &elements, changes);
    // One without an effect now is not among them: it keeps nothing for when
    // it has it again. Nor is one last drawn at another scale good.
    let good: HashSet<RawNodeId> = elements
        .iter()
        .zip(&changed)
        .filter(|(_, changed)| changed.is_empty())
        .map(|(e, _)| e.id)
        .collect();
    for (id, _, at) in kept {
        if at != scale || !good.contains(&id) {
            clear(id);
        }
    }
}

/// Whether all that the last node of `a` paints comes before
/// ([`Ordering::Less`]) or after ([`Ordering::Greater`]) all that `b`'s does.
/// Both are [`chain_of`]s, neither holding the other's last node. `None` when
/// it is not certain.
///
/// Two boxes are painted in the order of the entries that hold them in the
/// sequence of the stacking context around both (`crate::stacking`): by
/// `z-index`, then in tree order. The entry is the outermost stacking context
/// on the way down to the box; what a box in none of its own draws may be in
/// several places of the sequence. A modal's panel after its blurred overlay,
/// and a sticky glass header over glass cards, are the cases this is for.
fn paint_order(tree: &NodeTree, a: &[RawNodeId], b: &[RawNodeId]) -> Option<Ordering> {
    let common = a.iter().zip(b).take_while(|(a, b)| a == b).count();
    if common == 0 || common == a.len() || common == b.len() {
        return None;
    }
    // The stack level of the entry below the common ancestor, and whether a box
    // on the way to it clips it.
    let entry = |chain: &[RawNodeId]| {
        let mut clipped = false;
        for &id in &chain[common..] {
            let n = tree.get(id)?;
            // Drawn somewhere else than its place in the tree says.
            if n.hoisted_out_of_flow_to().is_some() {
                return None;
            }
            if n.creates_stacking_context() {
                // One on a line may be split among lines and round blocks: its
                // order is not asked.
                return n.ifc_root.is_none().then_some((n.stack_level(), clipped));
            }
            let (x, y) = n.clip_axes();
            clipped |= x || y;
        }
        None
    };
    let ((za, clipped_a), (zb, clipped_b)) = (entry(a)?, entry(b)?);
    // Paint may move an entry past one under other clips
    // (`PaintOrder::grouped_by_clip`).
    if clipped_a && clipped_b {
        return None;
    }
    if za != zb {
        return Some(za.cmp(&zb));
    }
    let (a, b) = (a[common], b[common]);
    let siblings = &tree.get(tree.get(a)?.parent?)?.children;
    let first = siblings.iter().find(|&&c| c == a || c == b)?;
    Some(if *first == a {
        Ordering::Less
    } else {
        Ordering::Greater
    })
}
