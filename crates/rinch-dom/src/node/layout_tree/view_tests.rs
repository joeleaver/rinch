//! Rinch's view ([`super::view::LayoutView`]) lays a tree out exactly as
//! `TaffyTree` did: the same layouts, rounded and unrounded, the same
//! measure calls in the same order (so the same cache hits), and the same
//! boxes dirty after each edit. And each defaulted tree-trait method the
//! view overrides is shown to be overridden.

use taffy::prelude::{auto, fr, length, percent};
use taffy::{
    AvailableSpace, BlockContext, Dimension, Display, LayoutBlockContainer, LayoutInput,
    LayoutOutput, LayoutPartialTree, LengthPercentage, LengthPercentageAuto, Position, Size, Style,
};

use super::oracle::Mirrored;
use super::view::LayoutView;
use super::{LayoutBoxId, LayoutTree};
use crate::node::NodeContext;

/// A xorshift generator: `next(bound)` is in `0..bound`.
fn rng(seed: u64) -> impl FnMut(usize) -> usize {
    let mut state = seed | 1;
    move |bound: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % bound.max(1) as u64) as usize
    }
}

/// A fractional length, so rounding has something to do.
type Next<'a> = &'a mut dyn FnMut(usize) -> usize;

fn frac(next: Next<'_>, scale: f32) -> f32 {
    next(40) as f32 * scale
}

fn dim(next: Next<'_>) -> Dimension {
    match next(5) {
        0 => Dimension::length(next(60) as f32 * 3.37),
        1 => Dimension::percent(next(100) as f32 / 100.0),
        _ => Dimension::auto(),
    }
}

fn lp(next: Next<'_>) -> LengthPercentage {
    LengthPercentage::length(frac(next, 0.35))
}

fn lpa(next: Next<'_>) -> LengthPercentageAuto {
    match next(6) {
        0 => LengthPercentageAuto::auto(),
        1 => LengthPercentageAuto::percent(0.05),
        _ => LengthPercentageAuto::length(frac(next, 0.3)),
    }
}

fn random_style(next: Next<'_>) -> Style {
    let mut s = Style {
        display: [
            Display::Block,
            Display::Block,
            Display::Flex,
            Display::Grid,
            Display::FlowRoot,
            Display::None,
        ][next(6).min(next(6))],
        ..Style::default()
    };
    s.size.width = dim(next);
    s.size.height = dim(next);
    s.max_size.width = if next(6) == 0 {
        Dimension::length(40.5)
    } else {
        Dimension::auto()
    };
    s.padding = taffy::Rect {
        left: lp(next),
        right: lp(next),
        top: lp(next),
        bottom: lp(next),
    };
    s.border.left = lp(next);
    s.border.top = lp(next);
    s.margin = taffy::Rect {
        left: lpa(next),
        right: lpa(next),
        top: lpa(next),
        bottom: lpa(next),
    };
    s.float = [
        taffy::Float::None,
        taffy::Float::None,
        taffy::Float::None,
        taffy::Float::Left,
        taffy::Float::Right,
    ][next(5)];
    s.clear = [taffy::Clear::None, taffy::Clear::None, taffy::Clear::Both][next(3)];
    if next(8) == 0 {
        s.position = Position::Absolute;
        s.inset.left = LengthPercentageAuto::length(frac(next, 0.7));
        s.inset.top = LengthPercentageAuto::percent(0.1);
    }
    s.flex_grow = next(3) as f32;
    s.flex_wrap = [taffy::FlexWrap::NoWrap, taffy::FlexWrap::Wrap][next(2)];
    s.flex_direction = [taffy::FlexDirection::Row, taffy::FlexDirection::Column][next(2)];
    if next(2) == 0 {
        s.grid_template_columns = vec![fr(1.0), length(33.3), auto()];
    } else {
        s.grid_template_columns = vec![percent(0.3), fr(2.0)];
    }
    s
}

/// One measure call: the `TaffyTree` node, its inputs with the boxes of the
/// floats pending for it, and whether it was handed a block context.
type Call = (taffy::NodeId, String, bool);

/// How a compute names a box to the algorithms, back to the box: a pending
/// float's id is the only algorithm id rinch reads (`float_wrap`).
type ToBox<'a> = &'a dyn Fn(taffy::NodeId) -> LayoutBoxId;

/// A pure measure: a "paragraph" of a width that depends on the box,
/// wrapped to the room it is offered.
/// It places the floats pending for it (a paragraph placing the floats in
/// its lines), each a little lower than the last.
fn measure(
    log: &mut Vec<Call>,
    to_box: ToBox<'_>,
    inputs: LayoutInput,
    node: taffy::NodeId,
    context: Option<&NodeContext>,
    style: &Style,
    block_ctx: Option<&mut BlockContext<'_>>,
) -> LayoutOutput {
    let has_ctx = block_ctx.is_some();
    if let Some(ctx) = block_ctx.filter(|ctx| !ctx.is_intrinsic()) {
        let pending: Vec<LayoutBoxId> = ctx
            .pending_floats()
            .iter()
            .map(|p| to_box(p.node_id))
            .collect();
        log.push((node, format!("{inputs:?} pending {pending:?}"), has_ctx));
        for i in 0..pending.len() {
            if ctx.pending_floats()[i].placed().is_none() {
                ctx.place_pending_float(i, i as f32 * 2.5);
            }
        }
    } else {
        log.push((node, format!("{inputs:?}"), has_ctx));
    }
    let seed = match context {
        Some(NodeContext::Element(i) | NodeContext::InlineRoot(i)) => *i,
        _ => 0,
    };
    let text = 13.37 * (seed % 5 + 1) as f32;
    taffy::compute_leaf_layout(
        inputs,
        style,
        |_, _| 0.0,
        |known, avail| {
            let w = known.width.unwrap_or(match avail.width {
                AvailableSpace::Definite(w) => w.min(text),
                AvailableSpace::MinContent => text / 3.0,
                AvailableSpace::MaxContent => text,
            });
            let lines = (text / w.max(1.0)).ceil().max(1.0);
            Size {
                width: w,
                height: known.height.unwrap_or(lines * 7.25),
            }
        },
    )
}

fn places_floats(_: taffy::NodeId, context: Option<&NodeContext>) -> bool {
    matches!(context, Some(NodeContext::InlineRoot(_)))
}

const ROOM: Size<AvailableSpace> = Size {
    width: AvailableSpace::Definite(317.3),
    height: AvailableSpace::MaxContent,
};

/// Lay `root` out both ways and assert that they agree on every box.
#[track_caller]
fn assert_same_layout(tree: &mut Mirrored, root: taffy::NodeId, live: &[taffy::NodeId], at: &str) {
    let mut ours = Vec::new();
    tree.tree
        .compute_layout_with_block_measure(
            root,
            ROOM,
            |i, n, c, s, b| measure(&mut ours, &LayoutBoxId::of_view_node, i, n, c, s, b),
            places_floats,
        )
        .unwrap();
    let back = tree.ours_by_theirs();
    let taffy_to_box = |n: taffy::NodeId| LayoutBoxId::of_view_node(back[&n]);
    let mut theirs = Vec::new();
    tree.compute_with_taffy_tree(
        root,
        ROOM,
        |i, n, c, s, b| measure(&mut theirs, &taffy_to_box, i, n, c, s, b),
        places_floats,
    );
    assert_eq!(ours, theirs, "{at}: the measure calls differ");
    PENDING_SEEN.with(|seen| {
        seen.set(seen.get() + ours.iter().filter(|c| c.1.contains("pending [b")).count())
    });
    for &n in live {
        assert_eq!(
            tree.style(n).unwrap(),
            tree.their_style(n),
            "{at}: style of {n:?}"
        );
        assert_eq!(
            tree.layout(n).unwrap(),
            tree.their_layout(n),
            "{at}: rounded layout of {n:?}"
        );
        assert_eq!(
            *tree.unrounded_layout(n),
            tree.their_unrounded_layout(n),
            "{at}: unrounded layout of {n:?}"
        );
        assert_eq!(
            tree.dirty(n).unwrap(),
            tree.their_dirty(n),
            "{at}: dirty {n:?} after layout"
        );
    }
}

thread_local! {
    /// How many measure calls had floats pending, so the random test can
    /// say it reached that path.
    static PENDING_SEEN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[track_caller]
fn assert_same_dirt(tree: &Mirrored, live: &[taffy::NodeId], at: &str) {
    for &n in live {
        assert_eq!(
            tree.dirty(n).unwrap(),
            tree.their_dirty(n),
            "{at}: dirty {n:?}"
        );
    }
}

/// Random trees of block, flex, grid, flow-root and hidden boxes, floats,
/// absolute boxes and measured leaves, edited between layouts: each layout
/// and each edit agrees with `TaffyTree`'s.
#[test]
fn the_view_lays_random_trees_out_as_taffy_tree_did() {
    const N: usize = 14;
    for seed in 1..=160u64 {
        let mut next = rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut tree = Mirrored::new();
        let context = |next: Next<'_>, i: usize| match next(3) {
            0 => Some(NodeContext::InlineRoot(i as u64)),
            _ => Some(NodeContext::Element(i as u64)),
        };
        let mut ids: Vec<taffy::NodeId> = (0..N)
            .map(|i| {
                let style = random_style(&mut next);
                let ctx = context(&mut next, i);
                tree.new_box(LayoutBoxId::node(i as u64), style, ctx)
                    .unwrap()
            })
            .collect();
        // Each box's parent comes before it, so the tree has no cycle.
        let mut parent = [usize::MAX; N];
        for c in 1..N {
            let p = next(c);
            parent[c] = p;
            tree.add_child(ids[p], ids[c]).unwrap();
        }
        // The root is a block, so the edits below cannot hide the tree.
        let block = Style {
            display: Display::Block,
            ..Style::default()
        };
        tree.set_base_style(ids[0], block).unwrap();
        assert_same_layout(&mut tree, ids[0], &ids, &format!("seed {seed}"));
        for round in 0..6 {
            let at = format!("seed {seed} round {round}");
            for _ in 0..1 + next(3) {
                let i = 1 + next(N - 1);
                match next(10) {
                    0 => tree
                        .set_base_style(ids[i], random_style(&mut next))
                        .unwrap(),
                    1 => tree.mark_dirty(ids[i]).unwrap(),
                    2 => tree
                        .set_node_context(ids[i], context(&mut next, i))
                        .unwrap(),
                    3 => {
                        // Move `i` under another box that comes before it.
                        tree.remove_child(ids[parent[i]], ids[i]).unwrap();
                        let p = next(i);
                        parent[i] = p;
                        tree.add_child(ids[p], ids[i]).unwrap();
                    }
                    4 => {
                        // Move `i` to a place among another box's children.
                        tree.remove_child(ids[parent[i]], ids[i]).unwrap();
                        let p = next(i);
                        parent[i] = p;
                        let at = next(tree.child_count(ids[p]) + 1);
                        tree.insert_child_at_index(ids[p], at, ids[i]).unwrap();
                    }
                    5 => {
                        // Give a box its children back reversed, with `i`
                        // taken from its old parent and added first.
                        let p = next(i);
                        let mut kids = tree.children(ids[p]).unwrap();
                        kids.retain(|&k| k != ids[i]);
                        kids.reverse();
                        kids.insert(0, ids[i]);
                        tree.set_children(ids[p], &kids).unwrap();
                        parent[i] = p;
                    }
                    6 if !parent.contains(&i) => {
                        // Remove a childless box and make a new one for the
                        // same node, so the slot and its layout state are
                        // used again.
                        tree.remove(ids[i]).unwrap();
                        let style = random_style(&mut next);
                        let ctx = context(&mut next, i);
                        ids[i] = tree
                            .new_box(LayoutBoxId::node(i as u64), style, ctx)
                            .unwrap();
                        let p = next(i);
                        parent[i] = p;
                        tree.add_child(ids[p], ids[i]).unwrap();
                    }
                    7 => {
                        // An override after the cascade, as the out-of-flow
                        // sizing and `calc()` passes write: some of the
                        // fields they may rewrite, taken from a random style.
                        let from = random_style(&mut next);
                        let mut style = tree.style(ids[i]).unwrap().clone();
                        style.size = from.size;
                        style.inset = from.inset;
                        style.margin = from.margin;
                        style.padding = from.padding;
                        style.display = from.display;
                        tree.override_style(ids[i], super::OverrideSource::Calc, style)
                            .unwrap();
                    }
                    8 => {
                        // A measure's pin and its restore: the style ends
                        // where it began, the box and its ancestors dirty.
                        let held = tree.style(ids[i]).unwrap().clone();
                        tree.set_pinned_style(ids[i], random_style(&mut next))
                            .unwrap();
                        assert_same_dirt(&tree, &ids, &at);
                        tree.restore_pinned_style(ids[i], held).unwrap();
                    }
                    _ => {
                        // An edit that changes nothing for layout.
                    }
                }
                assert_same_dirt(&tree, &ids, &at);
            }
            assert_same_layout(&mut tree, ids[0], &ids, &at);
        }
    }
    let pending = PENDING_SEEN.with(std::cell::Cell::get);
    assert!(
        pending > 0,
        "no paragraph had floats pending: the float path went untested"
    );
}

/// A measure that measures nothing, for the tests that call the view's
/// trait methods directly.
type NoMeasure = fn(
    LayoutInput,
    taffy::NodeId,
    Option<&NodeContext>,
    &Style,
    Option<&mut BlockContext<'_>>,
) -> LayoutOutput;

fn no_measure(
    _: LayoutInput,
    _: taffy::NodeId,
    _: Option<&NodeContext>,
    _: &Style,
    _: Option<&mut BlockContext<'_>>,
) -> LayoutOutput {
    LayoutOutput::HIDDEN
}

type PlacesFloats = fn(taffy::NodeId, Option<&NodeContext>) -> bool;

fn view_over(tree: &mut LayoutTree) -> LayoutView<'_, NoMeasure, PlacesFloats> {
    LayoutView {
        boxes: &mut tree.boxes,
        measure: no_measure,
        leaf_facts: places_floats,
        logs_measures: false,
    }
}

const NO_INPUT: LayoutInput = LayoutInput {
    run_mode: taffy::RunMode::ComputeSize,
    sizing_mode: taffy::SizingMode::InherentSize,
    axis: taffy::RequestedAxis::Both,
    known_dimensions: Size::NONE,
    known_dimensions_are_definite: Size {
        width: true,
        height: true,
    },
    parent_size: Size::NONE,
    available_space: ROOM,
    vertical_margins_are_collapsible: taffy::Line::FALSE,
    known_height_is_outer: false,
    parent_applies_height_styles: false,
    block_stretch_ignores_margins: taffy::Line::FALSE,
};

/// `table_baseline_cache_get` returns what `_store` kept (the default keeps
/// nothing).
#[test]
fn the_view_keeps_a_cells_baseline_measure() {
    let mut tree = LayoutTree::new();
    tree.new_box(LayoutBoxId::node(1), Style::default(), None)
        .unwrap();
    let node = LayoutBoxId::node(1).view_node();
    let mut view = view_over(&mut tree);
    view.table_baseline_cache_store(node, &NO_INPUT, (12.5, Some(9.0)));
    assert_eq!(
        view.table_baseline_cache_get(node, &NO_INPUT),
        Some((12.5, Some(9.0)))
    );
}

/// `leaf_places_preceding_floats` asks `places_floats` with the box's
/// context (the default says no).
#[test]
fn the_view_asks_which_leaves_place_floats() {
    let mut tree = LayoutTree::new();
    tree.new_box(
        LayoutBoxId::node(1),
        Style::default(),
        Some(NodeContext::InlineRoot(1)),
    )
    .unwrap();
    tree.new_box(
        LayoutBoxId::node(2),
        Style::default(),
        Some(NodeContext::Element(2)),
    )
    .unwrap();
    let view = view_over(&mut tree);
    assert!(view.leaf_places_preceding_floats(LayoutBoxId::node(1).view_node()));
    assert!(!view.leaf_places_preceding_floats(LayoutBoxId::node(2).view_node()));
}

/// A leaf after a float in a block is measured with the block context
/// (the default `compute_block_child_layout` drops it), and while the float
/// is beside it, it is measured afresh at every layout rather than read
/// from its cache.
#[test]
fn a_leaf_beside_a_float_gets_the_block_context_uncached() {
    let mut tree = LayoutTree::new();
    let block = Style {
        display: Display::Block,
        ..Style::default()
    };
    let root = tree
        .new_box(LayoutBoxId::node(0), block.clone(), None)
        .unwrap();
    let float = tree
        .new_box(
            LayoutBoxId::node(1),
            Style {
                display: Display::Block,
                float: taffy::Float::Left,
                size: Size {
                    width: Dimension::length(50.0),
                    height: Dimension::length(30.0),
                },
                ..Style::default()
            },
            None,
        )
        .unwrap();
    let leaf = tree
        .new_box(LayoutBoxId::node(2), block, Some(NodeContext::Element(2)))
        .unwrap();
    tree.set_children(root, &[float, leaf]).unwrap();
    for layout in 0..2 {
        // Only the root is dirtied: a leaf read from its cache would not be
        // measured in the second layout.
        tree.mark_dirty(root).unwrap();
        let mut log = Vec::new();
        tree.compute_layout_with_block_measure(
            root,
            ROOM,
            |i, n, c, s, b| measure(&mut log, &LayoutBoxId::of_view_node, i, n, c, s, b),
            places_floats,
        )
        .unwrap();
        let leaf_calls: Vec<&Call> = log.iter().filter(|(n, _, _)| *n == leaf).collect();
        assert!(
            !leaf_calls.is_empty(),
            "layout {layout}: the leaf was not measured"
        );
        assert!(leaf_calls.iter().all(|(_, _, ctx)| *ctx), "{leaf_calls:?}");
    }
}

/// The rounded layout read back is the one `round_layout` makes from the
/// boxes' absolute positions, not each box's own position rounded.
#[test]
fn rounding_works_from_absolute_positions() {
    let mut tree = Mirrored::new();
    let pad = LengthPercentage::length(0.6);
    let boxed = Style {
        padding: taffy::Rect {
            left: pad,
            right: pad,
            top: pad,
            bottom: pad,
        },
        ..Style::default()
    };
    let ids: Vec<taffy::NodeId> = (0..4)
        .map(|i| {
            tree.new_box(LayoutBoxId::node(i), boxed.clone(), None)
                .unwrap()
        })
        .collect();
    for w in ids.windows(2) {
        tree.add_child(w[0], w[1]).unwrap();
    }
    assert_same_layout(&mut tree, ids[0], &ids, "nested padding");
    // 0.6, 1.2, 1.8 from the root: rounded 1, 1, 2, each relative to the
    // rounded parent: 1, 0, 1.
    let xs: Vec<f32> = ids[1..]
        .iter()
        .map(|&n| tree.layout(n).unwrap().location.x)
        .collect();
    assert_eq!(xs, [1.0, 0.0, 1.0]);
}
