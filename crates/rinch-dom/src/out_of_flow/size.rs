//! The **size** half of the correction: baking a containing block's size into
//! an out-of-flow box's Taffy style before layout — at a style site, after an
//! inset write and for every pass ([`apply_out_of_flow_size_overrides`]) —
//! including shrink-to-fit in the layout parent and taking the bake back out.

use super::static_anchor::StaticAnchor;
use super::static_position::static_axes;
use super::{ContainingBox, OutOfFlowKind, generates_layout_box, out_of_flow_kind};
use crate::computed_style::ComputedStyle;
use crate::computed_style::DimensionValue;
use crate::computed_style::DisplayValue;
use crate::computed_style::IntrinsicSize;
use crate::computed_style::LengthPercentageAutoValue;
use crate::computed_style::LengthPercentageValue;
use crate::computed_style::PositionValue;
use crate::node::Node;
use crate::node::NodeTree;
use crate::node::RawNodeId;

/// Bake `node_id`'s out-of-flow size into a Taffy style a site has just
/// rebuilt from `computed_style`, and keep [`OutOfFlowState::ancestor_absolutes`](crate::OutOfFlowState::ancestor_absolutes)
/// and the node's `abs_ancestor_baked` flag telling the truth about it.
///
/// Call this from **every** site that rebuilds a Taffy style out of
/// `ComputedStyle` — `apply_stylo_styles_to_taffy`, `tick_transitions`,
/// `tick_animations` — or a restyle drops the override until the next layout
/// (an ancestor case, which [`RinchDocument::resolve_ancestor_absolutes`](crate::RinchDocument::resolve_ancestor_absolutes) puts
/// back at the price of a compute) or the next full cascade (the viewport
/// cases, which nothing else puts back).
///
/// An ancestor's size is the one its **last** layout gave it; one that has
/// never been laid out — a 0x0 box — bakes nothing here, and the pass after
/// the compute does it.
pub(crate) fn bake_at_style_site(
    tree: &mut NodeTree,
    node_id: RawNodeId,
    taffy_style: &mut taffy::Style,
) {
    let Some(node) = tree.nodes.get_live(node_id) else {
        return;
    };
    let mut ancestor = false;
    let mut baked_against_ancestor = false;
    if let Some(kind) = out_of_flow_kind(tree, node_id) {
        ancestor = matches!(kind, OutOfFlowKind::AncestorAbsolute(_));
        let known = ContainingBox::of(tree, kind)
            .filter(|cb| !ancestor || cb.width > 0.0 || cb.height > 0.0);
        if let Some(cb) = known {
            apply_out_of_flow_size_overrides(node, (cb.width, cb.height), taffy_style);
            baked_against_ancestor = ancestor;
        }
    } else if node.box_position() == PositionValue::Absolute {
        fit_in_layout_parent(tree, node, taffy_style);
    }
    // The style handed in was built from the computed values, so a box that
    // is not ancestor-resolved now carries no ancestor's size. The set is
    // touched only when a box becomes ancestor-resolved; one that stops
    // being is dropped from it by the pass that iterates it. Every other
    // node — nearly all of them — pays a flag read.
    if ancestor && !node.abs_ancestor_recorded {
        tree.out_of_flow.ancestor_absolutes.insert(node_id);
    }
    let node = &mut tree.nodes[node_id];
    node.abs_ancestor_recorded = ancestor;
    node.abs_ancestor_baked = baked_against_ancestor;
}

/// The #280 inset fast path has just written new insets to `node_id`'s
/// computed style and is about to write `taffy_style` — the node's current
/// Taffy style with the new inset — without going through a style site. For a
/// box resolved against a non-parent ancestor, a size baked from the **old**
/// insets is in it (`left: 0; right: 0` gives the width), so bake it again
/// from the new ones; the pass after the compute then finds nothing to
/// rewrite and the write costs one compute, as it does for any other box.
pub(crate) fn rebake_after_inset_write(
    tree: &NodeTree,
    node_id: RawNodeId,
    taffy_style: &mut taffy::Style,
) {
    let Some(node) = tree.nodes.get_live(node_id) else {
        return;
    };
    let kind = match out_of_flow_kind(tree, node_id) {
        Some(kind @ OutOfFlowKind::AncestorAbsolute(_)) => kind,
        Some(_) => return,
        // Taffy's own containing block: whether the width is shrunk to fit
        // by keyword depends on the insets ([`fit_in_layout_parent`]).
        None => {
            if node.box_position() == PositionValue::Absolute
                && matches!(node.computed_style.width, DimensionValue::Auto)
            {
                taffy_style.size.width = taffy::Dimension::auto();
                fit_in_layout_parent(tree, node, taffy_style);
            }
            return;
        }
    };
    let OutOfFlowKind::AncestorAbsolute(cb) = kind else {
        return;
    };
    // Only a style that carries a bake: one that carries none has a
    // containing block not yet laid out, which the pass after the compute
    // bakes for.
    if !node.abs_ancestor_baked {
        return;
    }
    let Some(cb) = ContainingBox::of_ancestor(tree, cb) else {
        return;
    };
    unbake(&node.computed_style, false, taffy_style);
    apply_out_of_flow_size_overrides(node, (cb.width, cb.height), taffy_style);
}

/// Bake an out-of-flow box's Taffy **size** from its real containing block,
/// `cb` — the width and height of the viewport or of an ancestor's padding
/// box.
///
/// Taffy would size the box against its direct parent, and the size has to be
/// right *before* `compute_layout` runs or the box's own subtree lays out
/// inside the wrong box — a percentage child, a `height: 100%` child, or text
/// wrapping would all be measured against the parent instead of the containing
/// block. That is why this is a pre-layout bake and not another post-layout
/// patch.
///
/// An auto (or `fit-content`) size with fewer than two insets on its axis is
/// shrunk to fit: a width in what the block leaves it, a height its
/// content's — a fixed box as well as an absolute one (#893). A percentage
/// size, `min-` and `max-` size included, and a `stretch` or `fit-content`
/// `min-`/`max-` size (#1275), is resolved against the block for
/// all three kinds (a fixed box's `width`/`height` since #2427).
///
/// For every kind (a fixed box's viewport since #1980; one whose containing
/// block is a transformed ancestor is an absolute kind, #1372) it also
/// resolves what else Taffy would take from the direct parent: the margins that come out of the
/// space between two insets, and a percentage padding or margin (of the
/// containing block's **width** on every side). A `Calc` in one of those is
/// `calc_layout`'s, which resolves it against the same box.
///
/// The result is a function of the computed style and `cb` alone **given a
/// `size` that is the computed style's own** (`ComputedStyle::to_taffy_style`'s
/// image of `width`/`height`): the branches below read which of `auto`,
/// `stretch` or a length the style carries.
pub(super) fn apply_out_of_flow_size_overrides(
    node: &Node,
    cb: (f32, f32),
    taffy_style: &mut taffy::Style,
) {
    let (cw, ch) = cb;
    let cs = &node.computed_style;
    let is_table = crate::table_layout::is_sized_table(node);
    // A percentage `width`/`height` is of the block, and so are the margin
    // and padding rules below: an absolute box's, and a fixed box's viewport
    // (#2427; the margins and padding since #1980 — the viewport is the box
    // the initial containing block is, so a fixed box takes an ICB box's
    // rules). What a margin takes out of the space between two insets. `auto`
    // takes none of it here: with an auto size the box fills the space and an
    // auto margin is zero (CSS 2.1 §10.3.7).
    let margin = |m: LengthPercentageAutoValue| m.resolve(cw).unwrap_or(0.0);
    let (ml, mr) = (margin(cs.margin_left), margin(cs.margin_right));
    let (mt, mb) = (margin(cs.margin_top), margin(cs.margin_bottom));

    // `stretch` (#691) fills the containing block less the insets, which
    // Taffy would take from the direct parent. Unpaired, a missing inset
    // counts as zero — Taffy's `resolve_absolute_sizing_keywords` rule, and
    // Chrome 153's answer (`left: 10px` in an 800px viewport gives 790).
    // A size that fills the room between the insets is the border box's: a
    // `content-box` box's `width` or `height` is that less its padding and
    // border (#1278), or it overflows the room by them. Read from the
    // computed style: the Taffy style handed here need not carry its
    // `box_sizing` yet. A percentage padding resolves against the block's
    // width on both axes.
    let (inset_x, inset_y) = if cs.box_sizing_border_box {
        (0.0, 0.0)
    } else {
        (
            cs.padding_left.resolve(cw)
                + cs.padding_right.resolve(cw)
                + cs.border_left_width.to_px()
                + cs.border_right_width.to_px(),
            cs.padding_top.resolve(cw)
                + cs.padding_bottom.resolve(cw)
                + cs.border_top_width.to_px()
                + cs.border_bottom_width.to_px(),
        )
    };
    // With both insets `auto` on an axis, `stretch` fills the room the
    // static position leaves there (rinch #3824, Chrome 159: after a 50px
    // block in a 300px block with 10px of top padding, 260): the anchors the
    // last layout found (`RareLayout::abs_static_anchor`, `_y`).
    let (l, r) = (cs.left.resolve(cw), cs.right.resolve(cw));
    let (t, b) = (cs.top.resolve(ch), cs.bottom.resolve(ch));
    let room_x = if l.is_none() && r.is_none() {
        node.rare_layout().abs_static_anchor.room(cw)
    } else {
        cw
    };
    let room_y = if t.is_none() && b.is_none() {
        node.rare_layout().abs_static_anchor_y.room(ch)
    } else {
        ch
    };
    let stretch_x = (room_x - l.unwrap_or(0.0) - r.unwrap_or(0.0) - ml - mr - inset_x).max(0.0);
    let stretch_y = (room_y - t.unwrap_or(0.0) - b.unwrap_or(0.0) - mt - mb - inset_y).max(0.0);
    if taffy_style.size.width.is_stretch() {
        taffy_style.size.width = taffy::Dimension::length(stretch_x);
    } else if taffy_style.size.width == taffy::Dimension::auto()
        || taffy_style.size.width == taffy::Dimension::fit_content()
    {
        let auto = taffy_style.size.width == taffy::Dimension::auto();
        match (cs.left.resolve(cw), cs.right.resolve(cw)) {
            // A table's insets place it only: it is as wide as its columns
            // and as tall as its rows (#2403).
            (Some(l), Some(r)) if auto && !is_table => {
                taffy_style.size.width =
                    taffy::Dimension::length((cw - l - r - ml - mr - inset_x).max(0.0));
            }
            // Otherwise the box shrinks to fit (CSS 2.1 §10.3.7) — in what
            // its **containing block** leaves it: that block's width less the
            // insets and margins, and with both insets `auto`, the room its
            // static position leaves it (`StaticAnchor`, #1404). A fixed box
            // too: its block is the viewport, which it used to fill (#893).
            // Taffy would measure it in the whole width of the box it lays
            // it out in; `fit-content(<px>)` is its spelling of "measure at
            // this available width".
            (l, r) => {
                let available = room_x - l.unwrap_or(0.0) - r.unwrap_or(0.0) - ml - mr;
                taffy_style.size.width = taffy::Dimension::fit_content_px(available.max(0.0));
            }
        }
    } else {
        // Taffy would resolve these against the direct parent. A mixed
        // calc() takes the same arm as a plain percentage (#278/#496 review).
        // A fixed box's are of the viewport too (#2427: Chrome 157 gives
        // `position: fixed; height: 50%` half the viewport, where Taffy
        // gave it half of an auto-height parent), or of the transformed
        // ancestor that contains it (#1372).
        match cs.width {
            DimensionValue::Percent(p) => {
                taffy_style.size.width = taffy::Dimension::length((cw * p).max(0.0));
            }
            DimensionValue::Calc { px, pct } => {
                taffy_style.size.width = taffy::Dimension::length((cw * pct + px).max(0.0));
            }
            _ => {}
        }
    }

    if taffy_style.size.height.is_stretch() {
        taffy_style.size.height = taffy::Dimension::length(stretch_y);
    } else if taffy_style.size.height == taffy::Dimension::auto() {
        // Between two insets it fills the space; otherwise it is its
        // content's (CSS 2.1 §10.6.4), a fixed box's too (#893).
        if let (Some(t), Some(b), false) = (cs.top.resolve(ch), cs.bottom.resolve(ch), is_table) {
            taffy_style.size.height =
                taffy::Dimension::length((ch - t - b - mt - mb - inset_y).max(0.0));
        }
    } else {
        match cs.height {
            DimensionValue::Percent(p) => {
                taffy_style.size.height = taffy::Dimension::length((ch * p).max(0.0));
            }
            DimensionValue::Calc { px, pct } => {
                taffy_style.size.height = taffy::Dimension::length((ch * pct + px).max(0.0));
            }
            _ => {}
        }
    }

    // A percentage `min-`/`max-` size is of the containing block — for a
    // fixed box the viewport, which a fixed box sized from its content needs
    // to be capped by it (#893).
    let limit = |slot: &mut taffy::Dimension, v: DimensionValue, basis: f32| {
        if let DimensionValue::Percent(p) = v {
            *slot = taffy::Dimension::length((basis * p).max(0.0));
        }
    };
    limit(&mut taffy_style.min_size.width, cs.min_width, cw);
    limit(&mut taffy_style.max_size.width, cs.max_width, cw);
    limit(&mut taffy_style.min_size.height, cs.min_height, ch);
    limit(&mut taffy_style.max_size.height, cs.max_height, ch);
    // A `stretch` or `fit-content` `min-`/`max-` size is of the containing
    // block too (#1275): Taffy resolves them against the direct parent. As for
    // `width`/`height` above, `stretch` is the block less the insets and
    // margins (a missing inset counts as zero), the border box's, and with
    // both insets `auto` the room the static position leaves; `fit-content`
    // measures the width in the room it leaves (`fit-content(<px>)`). A
    // content keyword needs no basis; `fit-content` in the block axis is the
    // content's height.
    let fit_x = (room_x - l.unwrap_or(0.0) - r.unwrap_or(0.0) - ml - mr).max(0.0);
    let keyword =
        |slot: &mut taffy::Dimension, v: DimensionValue, stretch: f32, fit: Option<f32>| match v {
            DimensionValue::Intrinsic(IntrinsicSize::Stretch) => {
                *slot = taffy::Dimension::length(stretch);
            }
            DimensionValue::Intrinsic(IntrinsicSize::FitContent) => {
                if let Some(room) = fit {
                    *slot = taffy::Dimension::fit_content_px(room);
                }
            }
            _ => {}
        };
    keyword(
        &mut taffy_style.min_size.width,
        cs.min_width,
        stretch_x,
        Some(fit_x),
    );
    keyword(
        &mut taffy_style.max_size.width,
        cs.max_width,
        stretch_x,
        Some(fit_x),
    );
    keyword(
        &mut taffy_style.min_size.height,
        cs.min_height,
        stretch_y,
        None,
    );
    keyword(
        &mut taffy_style.max_size.height,
        cs.max_height,
        stretch_y,
        None,
    );
    let pad = |slot: &mut taffy::LengthPercentage, v: LengthPercentageValue| {
        if let LengthPercentageValue::Percent(p) = v {
            *slot = taffy::LengthPercentage::length((cw * p).max(0.0));
        }
    };
    pad(&mut taffy_style.padding.left, cs.padding_left);
    pad(&mut taffy_style.padding.right, cs.padding_right);
    pad(&mut taffy_style.padding.top, cs.padding_top);
    pad(&mut taffy_style.padding.bottom, cs.padding_bottom);
    let edge = |slot: &mut taffy::LengthPercentageAuto, v: LengthPercentageAutoValue| {
        if let LengthPercentageAutoValue::Percent(p) = v {
            *slot = taffy::LengthPercentageAuto::length(cw * p);
        }
    };
    edge(&mut taffy_style.margin.left, cs.margin_left);
    edge(&mut taffy_style.margin.right, cs.margin_right);
    edge(&mut taffy_style.margin.top, cs.margin_top);
    edge(&mut taffy_style.margin.bottom, cs.margin_bottom);
}

/// Whether an inset or margin of `v` takes room from a containing block.
fn takes_room(v: LengthPercentageAutoValue) -> bool {
    use LengthPercentageAutoValue as V;
    match v {
        V::Auto => false,
        V::Length(px) => px != 0.0,
        V::Percent(p) => p != 0.0,
        V::Calc { .. } => true,
    }
}

/// The box Taffy lays `node` out in: its nearest ancestor that generates a
/// layout box (a `display: contents` wrapper is stepped over).
fn layout_parent_box(tree: &NodeTree, node: &Node) -> Option<RawNodeId> {
    let mut current = node.parent;
    while let Some(id) = current {
        let ancestor = tree.get_live(id)?;
        if generates_layout_box(ancestor) {
            return Some(id);
        }
        current = ancestor.parent;
    }
    None
}

fn is_grid(tree: &NodeTree, id: RawNodeId) -> bool {
    tree.get(id).is_some_and(|n| {
        matches!(
            n.computed_style.display,
            DisplayValue::Grid | DisplayValue::InlineGrid
        )
    })
}

/// Shrink an auto-width absolute box **whose layout parent is its containing
/// block** to fit in what that block leaves it (CSS 2.1 §10.3.7, #1404): its
/// width less the insets and margins, and with both insets `auto` the room
/// its static position leaves it (`RareLayout::abs_static_anchor`).
///
/// Where it can, by handing Taffy the `fit-content` keyword: on an absolute
/// child of a block or flex container Taffy measures that at the containing
/// block's width less the insets and margins, where it measures `auto` at the
/// whole width. Only when that changes the answer — an inset or a margin that
/// takes room, and not both insets (the box then fills the space between
/// them); a box with neither keeps `auto`, which Taffy measures once.
///
/// A child of a **grid** container is left alone: its containing block is
/// its grid area (css-grid-1 §9.1), which only Taffy knows, and Taffy sizes
/// an `auto` or `fit-content` width there in the area less its insets and
/// margins and places it from the area's start (Taffy Fork item 31, #2377;
/// a length from the whole grid's padding box made a box in `grid-column:
/// 2` of `100px 200px` as wide as the grid less its margins).
///
/// The keyword knows nothing of a static position: a box shrunk to fit from
/// one takes a length, `fit-content(<px>)`, from the containing block's
/// **last** laid-out padding box — as an ancestor-resolved box is baked
/// (`bake_at_style_site`). One with no layout yet is left to the keyword, and
/// `RinchDocument::resolve_static_shrink_to_fit` bakes it after the compute.
pub(super) fn fit_in_layout_parent(tree: &NodeTree, node: &Node, taffy_style: &mut taffy::Style) {
    use LengthPercentageAutoValue as V;
    let width = taffy_style.size.width;
    if width != taffy::Dimension::auto() && width != taffy::Dimension::fit_content() {
        return;
    }
    let cs = &node.computed_style;
    if !matches!(cs.left, V::Auto) && !matches!(cs.right, V::Auto) {
        return;
    }
    let room = takes_room(cs.left)
        || takes_room(cs.right)
        || takes_room(cs.margin_left)
        || takes_room(cs.margin_right);
    let anchor = if static_axes(cs).0 {
        node.rare_layout().abs_static_anchor
    } else {
        StaticAnchor::EDGE
    };
    let parent = layout_parent_box(tree, node);
    if parent.is_some_and(|p| is_grid(tree, p)) {
        return;
    }
    if anchor == StaticAnchor::EDGE {
        if room {
            taffy_style.size.width = taffy::Dimension::fit_content();
        }
        return;
    }
    let known = parent
        .and_then(|p| ContainingBox::of_ancestor(tree, p))
        .filter(|cb| cb.width > 0.0 || cb.height > 0.0);
    let Some(cb) = known else {
        if room {
            taffy_style.size.width = taffy::Dimension::fit_content();
        }
        return;
    };
    let cw = cb.width;
    let take = |v: V| v.resolve(cw).unwrap_or(0.0);
    let available = anchor.room(cw)
        - take(cs.left)
        - take(cs.right)
        - take(cs.margin_left)
        - take(cs.margin_right);
    taffy_style.size.width = taffy::Dimension::fit_content_px(available.max(0.0));
}

/// Whether the absolute box `node_id`, whose layout parent **is** its
/// containing block, is one [`fit_in_layout_parent`] may bake a length for —
/// and so one `RinchDocument::resolve_static_shrink_to_fit` looks at after
/// the lines: shrunk to fit from its static position, in a container that is
/// not a grid (Taffy sizes a grid's absolute children in their areas, #2377).
/// Any other box costs a few reads.
pub(crate) fn fits_in_layout_parent_later(tree: &NodeTree, node_id: RawNodeId) -> bool {
    let Some(node) = tree.get_live(node_id) else {
        return false;
    };
    let cs = &node.computed_style;
    if node.box_position() != PositionValue::Absolute || !fits_from_static_position(cs) {
        return false;
    }
    !layout_parent_box(tree, node).is_some_and(|p| is_grid(tree, p))
}

fn shrinks_to_fit(cs: &ComputedStyle) -> bool {
    use crate::computed_style::IntrinsicSize;
    matches!(
        cs.width,
        DimensionValue::Auto | DimensionValue::Intrinsic(IntrinsicSize::FitContent)
    )
}

/// Whether an absolute box with this style is **shrunk to fit from its
/// static position**: an `auto` or `fit-content` width and both inline insets
/// `auto`, so the room it has is what its containing block leaves after the
/// place the box starts at (#1404).
pub(crate) fn fits_from_static_position(cs: &ComputedStyle) -> bool {
    static_axes(cs).0 && shrinks_to_fit(cs)
}

/// Which axes of an absolute box with this style, placed against a
/// containing block further up, are **sized from its static position**
/// (rinch #3824): `(horizontal, vertical)`. Horizontally, a box shrunk to fit
/// ([`fits_from_static_position`]) or with a `stretch` width, or a `stretch`
/// or `fit-content` min or max width; vertically, a `stretch` height, min or
/// max height — each with both of the axis's insets `auto`. Such a box is
/// looked at again once the lines say where that position is
/// (`RinchDocument::resolve_static_shrink_to_fit`).
pub(crate) fn sizes_from_static_position(cs: &ComputedStyle) -> (bool, bool) {
    use crate::computed_style::IntrinsicSize::{FitContent, Stretch};
    let (horizontal, vertical) = static_axes(cs);
    let stretch = |v: DimensionValue| v == DimensionValue::Intrinsic(Stretch);
    let keyword = |v: DimensionValue| stretch(v) || v == DimensionValue::Intrinsic(FitContent);
    (
        horizontal
            && (shrinks_to_fit(cs)
                || stretch(cs.width)
                || keyword(cs.min_width)
                || keyword(cs.max_width)),
        vertical && (stretch(cs.height) || stretch(cs.min_height) || stretch(cs.max_height)),
    )
}

/// Whether either axis is [`sizes_from_static_position`]'s.
pub(crate) fn sized_from_static_position(cs: &ComputedStyle) -> bool {
    let (horizontal, vertical) = sizes_from_static_position(cs);
    horizontal || vertical
}

/// Copy the fields [`apply_out_of_flow_size_overrides`] and [`unbake`] read
/// and write — and no other — from `from` into `to`.
pub(super) fn copy_baked_fields(to: &mut taffy::Style, from: &taffy::Style) {
    to.size = from.size;
    to.min_size = from.min_size;
    to.max_size = from.max_size;
    to.padding = from.padding;
    to.margin = from.margin;
}

/// Whether `a` and `b` agree on every field [`copy_baked_fields`] copies.
pub(super) fn same_baked_fields(a: &taffy::Style, b: &taffy::Style) -> bool {
    a.size == b.size
        && a.min_size == b.min_size
        && a.max_size == b.max_size
        && a.padding == b.padding
        && a.margin == b.margin
}

/// Put back what [`apply_out_of_flow_size_overrides`] may have written, as
/// `ComputedStyle::to_taffy_style` would have produced it: the `size`, and —
/// with `all` — each percentage it turned into a length. A `Calc` field is
/// left alone; `calc_layout` owns those.
pub(super) fn unbake(cs: &ComputedStyle, all: bool, taffy_style: &mut taffy::Style) {
    taffy_style.size = taffy::Size {
        width: cs.width.to_taffy(),
        height: cs.height.to_taffy(),
    };
    if !all {
        return;
    }
    let limit = |slot: &mut taffy::Dimension, v: DimensionValue| {
        if matches!(
            v,
            DimensionValue::Percent(_)
                | DimensionValue::Intrinsic(IntrinsicSize::Stretch | IntrinsicSize::FitContent)
        ) {
            *slot = v.to_taffy();
        }
    };
    limit(&mut taffy_style.min_size.width, cs.min_width);
    limit(&mut taffy_style.max_size.width, cs.max_width);
    limit(&mut taffy_style.min_size.height, cs.min_height);
    limit(&mut taffy_style.max_size.height, cs.max_height);
    let pad = |slot: &mut taffy::LengthPercentage, v: LengthPercentageValue| {
        if matches!(v, LengthPercentageValue::Percent(_)) {
            *slot = v.to_taffy();
        }
    };
    pad(&mut taffy_style.padding.left, cs.padding_left);
    pad(&mut taffy_style.padding.right, cs.padding_right);
    pad(&mut taffy_style.padding.top, cs.padding_top);
    pad(&mut taffy_style.padding.bottom, cs.padding_bottom);
    let edge = |slot: &mut taffy::LengthPercentageAuto, v: LengthPercentageAutoValue| {
        if matches!(v, LengthPercentageAutoValue::Percent(_)) {
            *slot = v.to_taffy();
        }
    };
    edge(&mut taffy_style.margin.left, cs.margin_left);
    edge(&mut taffy_style.margin.right, cs.margin_right);
    edge(&mut taffy_style.margin.top, cs.margin_top);
    edge(&mut taffy_style.margin.bottom, cs.margin_bottom);
}
