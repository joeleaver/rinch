//! Where an out-of-flow box's containing block really is.
//!
//! Taffy resolves an out-of-flow box — `position: absolute` or `position:
//! fixed` — against its **direct parent**, always. CSS says otherwise: a fixed
//! box resolves against the viewport, and an absolute box against its nearest
//! *positioned* ancestor, falling back to the initial containing block when it
//! has none. So `inset: 0` on an absolute child of an unpositioned 300×200 div
//! gives a 300×200 box in Taffy where a browser gives the whole viewport
//! (issue #204) — which is also what `rinch-web` gives, so the desktop backend
//! diverges from the web one.
//!
//! This module answers the one question the correction needs — *which*
//! containing block, when it is not the one Taffy would use — and bakes the
//! resulting **size** into the Taffy style before layout. The matching
//! **position** correction is [`place_absolute`], called as each box is read
//! back, once more after the layout's late position writes and from a scroll:
//! it writes a parent-relative value, so `LayoutResult` stays parent-relative
//! and no coordinate consumer has to learn a new rule.
//!
//! ## What is corrected
//!
//! Three cases are answered here:
//!
//! - [`OutOfFlowKind::Fixed`] — the viewport. Its insets are resolved by the
//!   read-back; an axis with none keeps the static position, placed here
//!   ([`place_fixed_static`], issue #633). Against the viewport it takes an
//!   ICB box's rules (#1980, #2002): shrunk to fit (#893), percentage and
//!   `calc()` sizes, margins and padding of the viewport, margins added to
//!   its position and taken out of the room between two insets, `auto`
//!   margins centring it.
//!
//!   A fixed box under an ancestor with a `transform` (or `contain: paint`,
//!   a `filter`, …: [`Node::establishes_fixed_containing_block`]) is not this
//!   kind (#1372): that ancestor is its containing block, so it is one of the
//!   two absolute kinds below — [`out_of_flow_kind`] walks to the nearest
//!   such ancestor, past a merely positioned one — and is placed, scrolled,
//!   clipped and painted as an absolute box is. The cascade keeps the
//!   answer on the box (`Node::fixed_contained`), and [`Node::box_position`]
//!   reads `absolute` for it, so every consumer that asks that takes the
//!   absolute arm.
//! - [`OutOfFlowKind::IcbAbsolute`] — an absolute box with no positioned
//!   ancestor at all, whose containing block is therefore the initial
//!   containing block. In rinch the `<html>` box *is* the viewport at (0, 0),
//!   so the ICB is known before layout runs.
//! - [`OutOfFlowKind::AncestorAbsolute`] — an absolute box whose containing
//!   block is an ancestor that is **not** the box Taffy lays it out in (issue
//!   #386): a `position: relative` grandparent, a transformed great-
//!   grandparent. Its containing block is that ancestor's **padding box**.
//!   The ancestor may have no box at all: a positioned **inline** span
//!   (issue #631), whose containing block is the box its fragments span on
//!   their lines — see *An inline span* below.
//!
//! ## An ancestor's size is not known before layout
//!
//! The first two have a containing block whose size exists before the compute.
//! An ancestor's does not: its used size is whatever the compute gives it. So
//! that case is a fixpoint, in the shape `calc_layout` already uses:
//!
//! 1. a style-application site bakes the size from the ancestor's **last**
//!    laid-out padding box, if it has one ([`bake_at_style_site`]) — right
//!    whenever the ancestor does not change size this pass, which is nearly
//!    always;
//! 2. after each root compute, [`RinchDocument::resolve_ancestor_absolutes`](crate::RinchDocument::resolve_ancestor_absolutes)
//!    compares every such box's Taffy style with what the ancestor's size
//!    *now* asks for and rewrites the ones that differ;
//! 3. `resolve_layout` re-runs the compute while that answers `true`. An
//!    out-of-flow box sizes nothing above it, so a containing block's size
//!    never depends on the boxes resolved against it and the loop converges
//!    in one extra compute — plus one per level when a containing block is
//!    itself an absolute resolved against a non-parent.
//!
//! A box whose size does not depend on its containing block (`left: 5px; top:
//! 5px; width: 10px`) is never rewritten and costs no compute: only its
//! position is patched.
//!
//! ## An inline span
//!
//! A `position: relative` (or `sticky`) non-atomic inline element owns no
//! box: Parley lays its text out as part of a line. CSS 2.1 §10.1 makes it a
//! containing block all the same — from the top-left of its first fragment's
//! padding box to the bottom-right of its last's. Three things follow from
//! where its geometry comes from, the lines of the inline formatting context
//! that flows it:
//!
//! - **it is measured per set of lines, not per box.**
//!   [`RinchDocument::measure_inline_containing_blocks`](crate::RinchDocument::measure_inline_containing_blocks) walks a context's
//!   lines and entries **once** for every span in it that a box hangs from
//!   ([`measure_span_fragments`](span_fragments::measure_span_fragments)) and keeps the answers beside the lines
//!   (`InlineLayout::span_fragments`); every look at a box after that is a
//!   lookup. Lines that are rebuilt come back with no answers and are
//!   measured again; lines that are not, are not. So a paragraph holding a
//!   hundred such boxes costs one linear walk when its text changes and a
//!   hundred lookups per pass otherwise (`abs_inline_measures`,
//!   `abs_inline_measure_steps`);
//! - **the lines are built after the read-back** (`build_ifc_layouts`), so at
//!   the size check of step 2 and at the placement of the read-back a span
//!   whose lines are being rebuilt has no box yet. Both are therefore done
//!   once more after the lines: `resolve_layout` measures the spans, calls
//!   [`RinchDocument::resolve_ancestor_absolutes`](crate::RinchDocument::resolve_ancestor_absolutes) again for these boxes
//!   alone, and goes round — compute, read-back, lines — when that rewrote a
//!   style; and the late re-placement ([`replace_all`]) always runs. Neither
//!   happens in a document whose last read-back met no such box
//!   (`OutOfFlowState::abs_inline_cb_seen`), and a box whose size does not depend
//!   on the span costs no compute, only the second placement;
//! - **the chain ends at the block container holding the line**
//!   ([`inline_host`]), not at the span, which no coordinate walk can stop
//!   at. The span's box is measured from that element's border box, so its
//!   own scroll carries the absolute box with the line, and a scroller
//!   between the box and the span does not.
//!
//! A fragment starts wherever its text does, between pixels, so a position
//! hung from one is snapped to the pixel grid in the host's frame — the grid
//! every box Taffy places is on. (A host that is itself an atomic inline
//! stands between pixels on its line, and so does everything in it.)
//!
//! ## What each pass iterates
//!
//! None of the passes walks the slab, and none of them looks at a box Taffy
//! already resolves correctly — an absolute child of its own positioned
//! parent, the ordinary badge, is in no index here:
//!
//! - step 2 iterates [`OutOfFlowState::ancestor_absolutes`](crate::OutOfFlowState::ancestor_absolutes), the boxes whose
//!   containing block was a non-parent ancestor when a style site last synced
//!   them. `read_layout_results` classifies every absolute box anyway, and a
//!   box it finds to be such a one that the set does not hold — an
//!   intermediate box started generating a box with no restyle of this one —
//!   is added there and the layout resolved again in the same pass
//!   ([`note_kind_at_read`]);
//! - the re-placement after the late position writes iterates
//!   `OutOfFlowState::placed_absolutes`, the boxes the read-back placed this
//!   layout — and only in a layout where one of those writes moved something
//!   (`OutOfFlowState::abs_late_moves`, [`replace_all`]);
//! - a scroll looks at one flag on the scrolled node (`Node::on_abs_chain`,
//!   set on every box between a placed box and its containing block as the
//!   read-back walks that chain) and iterates `placed_absolutes` only when it
//!   is set.
//!
//! ## The position
//!
//! [`place_absolute`] is the one answer for both absolute cases, and it is
//! written as a **parent-relative** value so `LayoutResult` keeps its meaning.
//! With `chain` the boxes strictly between the box and its containing block:
//!
//! ```text
//! layout = cb.border + inset + margin − Σ chain.layout + Σ chain.scroll   (an inset axis)
//! layout = Taffy's static position        + Σ chain.scroll                (an auto axis)
//! ```
//!
//! The scroll term is what keeps the box still when a scroller *between* it
//! and its containing block scrolls: it is the containing block's content, not
//! the scroller's (measured in Chrome 153 — a `top: 6px` box and a
//! static-position one both stay put at `scrollTop = 40`). The containing
//! block's **own** scroll is not in the sum, so that one does carry the box;
//! for the initial containing block the `<body>`'s scroll plays that part (it
//! is rinch's page scroll). Since a scroll runs no layout,
//! [`replace_after_scroll`] re-places the affected boxes from
//! `NodeTree::mark_scrolled`. That moves a box and drops no hit-test extent:
//! an absolute box is positioned, so it is in no ancestor's flow extent, and
//! the stacking sequences holding its offset are the ones a scroll drops.
//!
//! ## The static position
//!
//! An axis with both insets `auto` keeps the box where it would have been
//! in the flow (CSS 2.1 §10.3.7, §10.6.4). Taffy's answer — after the
//! preceding in-flow sibling, in the layout parent — is that place, except
//! among **inline content**, which Taffy lays out as one leaf: every box in
//! or beside a run of lines came out below the whole run (issue #632), and
//! a box that was inline-level before `position` made it a block has its
//! place *in* a line (issue #634). So the lines answer for those
//! ([`static_location`]):
//!
//! - the inline walk notes each out-of-flow box it passes
//!   (`IfcText::note_out_of_flow`; a direct child standing inside an
//!   anonymous box's run is not one of the run's members, and is noted from
//!   `RareLayout::run_out_of_flow` — one before the run's first member too, when
//!   no block stands between), and once the lines are broken each note is
//!   turned into two positions (`ifc::resolve_out_of_flow_marks`, kept as
//!   `InlineLayout::out_of_flow`): in the line where the content before the
//!   box ends, at the line box's top — an inline-level box's place — and at
//!   the content edge below that line, a block-level one's (the first line's
//!   top when nothing precedes it);
//! - which of the two is the box's is its own style
//!   (`ComputedStyle::inline_level_before_blockify`, Stylo's
//!   `original_display`), read when the box is placed;
//! - `RareLayout::static_ifc_root` names the root whose lines hold the box's
//!   place and the index of its note there, so a box with none — every box
//!   outside inline content — costs one flag read and keeps Taffy's answer,
//!   and one with a place costs one indexed look, not a search of its
//!   paragraph's notes (`abs_static_lookup_steps`);
//! - the lines are built after the read-back, so
//!   [`place_static_after_lines`] places each noted box again when they are
//!   (and when an anonymous box holding them is read back somewhere else):
//!   directly for an absolute box whose layout parent is its containing
//!   block, which is in no list here, and through [`replace_all`] for the
//!   rest.
//!
//! The position is measured **with nothing scrolled** (Chrome 153: a box
//! shown in a scroller already at `scrollTop = 40` sits where it would at
//! 0). For an absolute box that is the `+ Σ chain.scroll` above. A fixed
//! box's `layout` is a viewport position, so its static position is the sum
//! of the layouts above it with no scroll taken off
//! (`static_position::unscrolled_parent_origin`), written once per layout: no scroll moves
//! it afterwards, which is right — its containing block is the viewport. A
//! fixed box with a static axis is recorded with the placed absolute boxes
//! (`OutOfFlowState::placed_absolutes`), because the late position writes move it
//! the same way; one with insets on both axes is in no list.
//!
//! In a **flex** container Taffy places the box as the container's sole flex
//! item (css-flexbox-1 §4.1): `justify-content` on the main axis, its own
//! `align-self` or the container's `align-items` on the cross — `stretch`,
//! `normal` and `baseline` as the start (issue #1492).
//!
//! ## The shrink-to-fit width
//!
//! An absolute box with an `auto` (or `fit-content`) width is shrunk to fit
//! (CSS 2.1 §10.3.7) in what its **containing block** leaves it — and so is a
//! fixed one, in the viewport (issue #893; it filled the viewport, and its
//! height was re-derived from its children's after the compute): the block's
//! padding-box width less the insets and margins, and — with both inline
//! insets `auto` — the room its static position leaves it ([`StaticAnchor`]:
//! from the position to the block's end, or for a box a flex container
//! aligns to its end or centre, the room on that side; issue #1404). Taffy measures it in the whole width of
//! the box it lays it out in. Three routes give it the room instead:
//!
//! - a box whose layout parent is its containing block is handed the
//!   `fit-content` keyword ([`fit_in_layout_parent`](size::fit_in_layout_parent)), which Taffy measures
//!   at the block less the insets and margins — only when one of those takes
//!   room, so a plain box keeps `auto` and costs one measure;
//! - a box resolved against the ICB or a non-parent ancestor is baked
//!   `fit-content(<px>)` with the room ([`apply_out_of_flow_size_overrides`](size::apply_out_of_flow_size_overrides));
//! - the static position is known only once the lines are built, so its
//!   anchor is measured then ([`RinchDocument::resolve_static_shrink_to_fit`](crate::RinchDocument::resolve_static_shrink_to_fit)),
//!   kept on the node (`RareLayout::abs_static_anchor`) for every bake to read, and
//!   the layout goes round once when it moved. A grid container (whose
//!   keyword measure ignores insets) and an anchor away from the edge of a
//!   box's own parent take a length from the parent's last layout, checked
//!   by the same pass. What each case costs in computes is pinned by
//!   `what_shrink_to_fit_costs_in_root_computes`
//!   (`tests/it/positioning/abs_shrink_to_fit_1404_tests.rs`).
//!
//! ## What is not corrected
//!
//! - A static position follows rinch's **line boxes**, which are not always
//!   Chrome's: a line holding a 26px `inline-block` and text is 26px tall
//!   here and 30 there (issue #663), so a block-level box below it is 4px
//!   high.
//! - A percentage margin on a box placed by Taffy is of the layout parent's
//!   width.
//! - A **split** inline span — one holding a block-level child (#513), whose
//!   fragments lie in several anonymous boxes — is not measured: a box inside
//!   it keeps Taffy's answer, the block container (issue #1424).
//! - A raised span (`<sup>`, any positive `vertical-align`) is the
//!   containing block as rinch draws it: its fragment follows its glyphs, which rinch draws
//!   higher than Chrome because the line does not grow for them (issue
//!   #1357). A span in a larger font with no text of its own sits 5px high
//!   for the same kind of reason: it gives rinch's line no strut (issue
//!   #1463).
//! - A wrapped right-to-left span's right edge is 4.5px off Chrome's (parley
//!   puts a right-to-left line's trailing space at the line's left end, where
//!   Chrome hangs it out of the line).
//! - **Paint does not clip a span-hung box by a static scroller around the
//!   span** (issue #1438, older than #631): the paint sequence descends the
//!   box tree, never meets the span, and ends the box's clip chain at the
//!   next positioned *box*. Layout, the scroll range and damage do see the
//!   span.
//! - A box placed from its static position by a flex container's
//!   `justify-content` is given the room after the container's content edge,
//!   wherever it is then put. (An auto-width box shrunk to fit whose content
//!   wraps is as wide as the room since #2330, issue #1276.)
//! - A mixed `calc()` on a grid-placed absolute child resolves against the
//!   grid container's padding box, not its grid area (#1981): only Taffy
//!   computes the area, and `calc_layout` resolves after it.

mod inline_rect;
mod overflow;
mod place;
mod resolve;
mod size;
mod span_fragments;
mod static_anchor;
mod static_position;

use crate::computed_style::{DisplayValue, PositionValue};
use crate::node::{Node, NodeTree, RawNodeId};
use inline_rect::inline_host;
use span_fragments::inline_fragments_box;

pub(crate) use inline_rect::{
    InlineFontBoxes, inline_element_painted_host_rect, inline_element_painted_rect,
};
pub(crate) use overflow::{
    contributes_to_scrollable_overflow, is_scroll_container, overflow_scroller,
};
pub(crate) use place::{
    is_laid_out, place_absolute, place_fixed, replace_after_scroll, replace_all,
};
pub(crate) use size::{
    bake_at_style_site, fits_in_layout_parent_later, rebake_after_inset_write,
    sized_from_static_position,
};
pub(crate) use span_fragments::SpanFragments;
pub(crate) use static_anchor::StaticAnchor;
pub(crate) use static_position::{
    layout_parent, place_fixed_static, place_static_after_lines, static_axes, static_location,
};

/// The containing block an out-of-flow box resolves against, when it is not the
/// one Taffy would use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OutOfFlowKind {
    /// `position: fixed` whose containing block is the viewport. (One under
    /// a transformed ancestor is [`Self::AncestorAbsolute`], or `None` when
    /// that ancestor is its layout parent — #1372.)
    Fixed,
    /// `position: absolute` with no positioned ancestor — the initial
    /// containing block, which in rinch is the `<html>` box: the viewport
    /// at (0, 0).
    IcbAbsolute,
    /// `position: absolute` whose containing block is this ancestor, which is
    /// **not** the box Taffy lays it out in (issue #386): its padding box.
    AncestorAbsolute(RawNodeId),
}

/// Whether `node` generates the box its out-of-flow descendants are laid out
/// in — what Taffy calls their parent. A `display: contents` wrapper
/// generates none (its children are spliced into its own layout parent), and
/// a non-atomic `display: inline` element owns none either: an out-of-flow
/// box under it is hoisted into the block container that holds the line
/// (#591).
///
/// Read from the computed style and `display_mode` alone — not from the IFC
/// marks a structural pass leaves — so the answer is the same at a
/// style-application site, which runs before that pass, as after it.
fn generates_layout_box(node: &Node) -> bool {
    node.computed_style.display != DisplayValue::Contents && node.transform_applies()
}

/// Classify `node_id`'s containing block, or `None` when Taffy's
/// direct-parent answer already is the right one (or is a case this module
/// deliberately leaves alone).
///
/// The walk is only entered for a box that is actually out of flow, so the
/// overwhelmingly common node costs one enum compare.
pub(crate) fn out_of_flow_kind(tree: &NodeTree, node_id: RawNodeId) -> Option<OutOfFlowKind> {
    let node = tree.get_live(node_id)?;
    // An outside list marker is out of flow but resolves against nothing:
    // `crate::list_marker` places it against its item (#1356).
    if matches!(node.computed_style.display, DisplayValue::None) || node.outside_marker.is_some() {
        return None;
    }
    // `box_position`, not the computed `position`: a `display: contents`
    // element generates no box for `position` to apply to (#1038), so it has
    // no containing block to resolve against and nothing to place.
    match node.box_position() {
        PositionValue::Fixed => Some(OutOfFlowKind::Fixed),
        PositionValue::Absolute => {
            // A fixed box whose containing block is an ancestor
            // (`box_position` answers `absolute` for it, #1372) resolves
            // against the nearest one with a `transform` (or `contain:
            // paint`, …): a `position: relative` box between does not stand in
            // for it (Chrome 151, `l08_non_parent_cb` in
            // `fixed_in_transform_1372_tests.rs`).
            let establishes: fn(&Node) -> bool = if node.fixed_contained {
                Node::establishes_fixed_containing_block
            } else {
                Node::establishes_abs_containing_block
            };
            let mut current = node.parent?;
            // The nearest ancestor that generates a box: where Taffy lays
            // this one out.
            let mut layout_parent = None;
            loop {
                // `<html>`'s box is the viewport at the origin, so reaching it
                // — whatever its own `position` — means the containing block is
                // the ICB.
                if current == tree.html_id || current == tree.root_id {
                    return Some(OutOfFlowKind::IcbAbsolute);
                }
                let ancestor = tree.get_live(current)?;
                if establishes(ancestor) {
                    // The layout parent establishing it is Taffy's own answer,
                    // so there is nothing to correct. Anything else is an
                    // ancestor Taffy does not know about: a box further up
                    // (#386), or one with no box of its own at all — a
                    // positioned inline span, whose fragments are the
                    // containing block (#631) while Taffy lays the box out
                    // in the block that holds the span's line.
                    return (layout_parent.is_some() || !generates_layout_box(ancestor))
                        .then_some(OutOfFlowKind::AncestorAbsolute(current));
                }
                if layout_parent.is_none() && generates_layout_box(ancestor) {
                    layout_parent = Some(current);
                }
                current = ancestor.parent?;
            }
        }
        _ => None,
    }
}

/// A containing block's padding box, and where it starts inside the border
/// box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ContainingBox {
    pub width: f32,
    pub height: f32,
    pub border_left: f32,
    pub border_top: f32,
}

impl ContainingBox {
    fn viewport(tree: &NodeTree) -> Self {
        Self {
            width: tree.viewport.width,
            height: tree.viewport.height,
            border_left: 0.0,
            border_top: 0.0,
        }
    }

    /// `cb`'s padding box as the **last compute** left it. An atomic inline's
    /// is the one its own detached compute produced, which is the size the
    /// line was built around. An inline span's is its fragments' box in the
    /// lines **last built** for it ([`inline_fragments_box`]), measured from
    /// the border box of the block that holds those lines.
    fn of_ancestor(tree: &NodeTree, cb: RawNodeId) -> Option<Self> {
        let node = tree.get_live(cb)?;
        if !generates_layout_box(node) {
            return inline_fragments_box(tree, cb);
        }
        let layout = tree.taffy.layout(tree.taffy.taffy_of_node(node.id)?).ok()?;
        Some(Self {
            width: (layout.size.width - layout.border.left - layout.border.right).max(0.0),
            height: (layout.size.height - layout.border.top - layout.border.bottom).max(0.0),
            border_left: layout.border.left,
            border_top: layout.border.top,
        })
    }

    /// The box `kind` resolves against. `None` only for an ancestor Taffy
    /// holds no layout for.
    pub(crate) fn of(tree: &NodeTree, kind: OutOfFlowKind) -> Option<Self> {
        match kind {
            OutOfFlowKind::Fixed | OutOfFlowKind::IcbAbsolute => Some(Self::viewport(tree)),
            OutOfFlowKind::AncestorAbsolute(cb) => Self::of_ancestor(tree, cb),
        }
    }
}

/// Whether `kind`'s containing block is an element with no box of its own —
/// a positioned inline span (#631). Its geometry comes from the lines of the
/// inline formatting context that flows it, which are built **after** the
/// compute, so the passes that follow those lines run only when a box of
/// this kind was read back (`OutOfFlowState::abs_inline_cb_seen`).
pub(crate) fn has_inline_containing_block(tree: &NodeTree, kind: Option<OutOfFlowKind>) -> bool {
    matches!(kind, Some(OutOfFlowKind::AncestorAbsolute(cb))
        if tree.get_live(cb).is_some_and(|n| !generates_layout_box(n)))
}

/// Where the chain of boxes from an absolute box to its containing block
/// `cb` ends: at `cb` itself, or — for an inline span, which has no box —
/// at the block container whose lines hold the span ([`inline_host`]). The
/// span's fragments are that block's content, so its own scroll carries the
/// box and every box below it must not.
pub(crate) fn chain_end(tree: &NodeTree, cb: RawNodeId) -> Option<RawNodeId> {
    let node = tree.get_live(cb)?;
    if generates_layout_box(node) {
        Some(cb)
    } else {
        Some(inline_host(tree, node.ifc_root?)?.0)
    }
}

/// `read_layout_results` has classified the absolute box `node_id` as `kind`.
/// Check that against what the style sites recorded: a box that is
/// ancestor-resolved and not in [`OutOfFlowState::ancestor_absolutes`](crate::OutOfFlowState::ancestor_absolutes) became so
/// through a change to a box *between* it and its containing block that
/// restyled neither (the parent stopped being `display: contents`). Put it in
/// the set and ask `resolve_layout` to resolve again before it returns
/// (`OutOfFlowState::abs_resolve_owed`).
///
/// The other direction needs nothing here: a box that stopped being
/// ancestor-resolved the same way is still in the set (every baked box is),
/// so the pass after the compute has already put its style back.
pub(crate) fn note_kind_at_read(
    tree: &mut NodeTree,
    node_id: RawNodeId,
    kind: Option<OutOfFlowKind>,
) {
    if matches!(kind, Some(OutOfFlowKind::AncestorAbsolute(_)))
        && !tree.nodes[node_id].abs_ancestor_recorded
    {
        tree.nodes[node_id].abs_ancestor_recorded = true;
        tree.out_of_flow.ancestor_absolutes.insert(node_id);
        tree.out_of_flow.abs_resolve_owed = true;
    }
}

/// Forget what the last read-back recorded: the placed boxes and the chain
/// flags. Called before `read_layout_results` walks the document.
pub(crate) fn begin_read(tree: &mut NodeTree) {
    tree.out_of_flow.placed_absolutes.clear();
    tree.out_of_flow.overflow_absolutes.listed.clear();
    tree.out_of_flow.abs_static_fits.clear();
    tree.out_of_flow.abs_late_moves = false;
    tree.out_of_flow.abs_inline_cb_seen = false;
    let mut marked = std::mem::take(&mut tree.out_of_flow.abs_chain_marked);
    for id in marked.drain(..) {
        if let Some(node) = tree.nodes.get_mut(id) {
            node.on_abs_chain = false;
        }
    }
    tree.out_of_flow.abs_chain_marked = marked;
}

/// Whether a `position: fixed` box's containing block is the viewport: no
/// ancestor with a `transform` or `contain: paint`/`layout` stands in for it
/// (CSS Transforms 1 §2, CSS Containment 2 §3.2-3.3).
pub(crate) fn fixed_containing_block_is_viewport(tree: &NodeTree, node: &Node) -> bool {
    let mut current = node.parent;
    while let Some(id) = current {
        let Some(ancestor) = tree.get_live(id) else {
            break;
        };
        if ancestor.establishes_fixed_containing_block() {
            return false;
        }
        current = ancestor.parent;
    }
    true
}

/// Re-answer [`Node::fixed_contained`] for `node_id` from its computed
/// `position` and its ancestors' styles (#1372); `true` when the answer
/// changed. Called by the cascade for each node it styles and, for the fixed
/// boxes under it, for a node that starts or stops being a containing block of
/// fixed boxes ([`Node::establishes_fixed_containing_block`]).
pub(crate) fn sync_fixed_containment(tree: &mut NodeTree, node_id: RawNodeId) -> bool {
    let Some(node) = tree.get_live(node_id) else {
        return false;
    };
    let contained = node.computed_style.position == PositionValue::Fixed
        && node.computed_style.display != DisplayValue::Contents
        && !fixed_containing_block_is_viewport(tree, node);
    let node = &mut tree.nodes[node_id];
    let changed = node.fixed_contained != contained;
    node.fixed_contained = contained;
    changed
}
