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
//! 2. after each root compute, [`RinchDocument::resolve_ancestor_absolutes`]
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
//!   [`RinchDocument::measure_inline_containing_blocks`] walks a context's
//!   lines and entries **once** for every span in it that a box hangs from
//!   ([`measure_span_fragments`]) and keeps the answers beside the lines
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
//!   [`RinchDocument::resolve_ancestor_absolutes`] again for these boxes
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
//! ([`unscrolled_parent_origin`]), written once per layout: no scroll moves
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
//!   `fit-content` keyword ([`fit_in_layout_parent`]), which Taffy measures
//!   at the block less the insets and margins — only when one of those takes
//!   room, so a plain box keeps `auto` and costs one measure;
//! - a box resolved against the ICB or a non-parent ancestor is baked
//!   `fit-content(<px>)` with the room ([`apply_out_of_flow_size_overrides`]);
//! - the static position is known only once the lines are built, so its
//!   anchor is measured then ([`RinchDocument::resolve_static_shrink_to_fit`]),
//!   kept on the node (`Node::abs_static_anchor`) for every bake to read, and
//!   the layout goes round once when it moved. A grid container (whose
//!   keyword measure ignores insets) and an anchor away from the edge of a
//!   box's own parent take a length from the parent's last layout, checked
//!   by the same pass. What each case costs in computes is pinned by
//!   `what_shrink_to_fit_costs_in_root_computes`
//!   (`tests/positioning/abs_shrink_to_fit_1404_tests.rs`).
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

use crate::RinchDocument;
use crate::computed_style::{
    ComputedStyle, DimensionValue, DisplayValue, LengthPercentageAutoValue, LengthPercentageValue,
    PositionValue,
};
use crate::node::{Node, NodeTree, RawNodeId};
use std::collections::HashMap;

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

/// Whether `child` is part of `parent`'s **scrollable overflow area**
/// (css-overflow-3 §3.1) — the question `paint::scrollbar::content_extents`
/// asks of every child box of a scroll container: a direct child, or a box
/// reached through `display: contents` children, for which `parent_id` is
/// still the scroll container (a wrapper generates no box, so it contains
/// nothing; issue #396).
///
/// A box swells its parent's scroll range only when that parent is its
/// containing block. The two out-of-flow positions therefore need the same walk
/// [`out_of_flow_kind`] does, and for the same reason: Taffy laid the box out
/// against its direct parent, which is not where CSS says it lives.
///
/// * **`position: fixed` never contributes.** It resolves against the viewport,
///   so nothing below the viewport scrolls to reach it. Measured in Chrome: an
///   `overflow: auto` div holding a viewport-filling fixed child reports
///   `scrollWidth == clientWidth` and grows no bar. rinch counted it, so a
///   closed `Drawer` — `position: fixed`, and since #751/#761 still rendered —
///   made an `overflow: auto` ancestor paint two scrollbars (issue #765).
/// * **`position: absolute` contributes only when its containing block is
///   `parent` or below it**: walking its DOM ancestors up to `parent`, one of
///   them is positioned or transformed
///   ([`Node::establishes_abs_containing_block`]), or `parent` *is* the
///   initial containing block, which in rinch is the `<html>` box. Below
///   `parent` that walk crosses only `display: contents` wrappers, which
///   establish nothing, and — for a box hoisted into its host out of a flowed
///   inline element (#591) — the inline elements between them, one of which
///   may be a `position: relative` span: its containing block, and itself
///   `parent`'s content (issue #1049). Those are exactly
///   [`out_of_flow_kind`]'s two stopping conditions, deliberately — an absolute
///   whose containing block is further up escapes this box's scroll range in
///   CSS (measured in Chrome: a static `overflow: auto` div inside a
///   `position: relative` wrapper reports no overflow for an absolute child),
///   and the two answers must not drift apart.
/// * **Everything else contributes**, `visibility: hidden` included: it still
///   generates a box, and Chrome still counts it (700×500 of
///   `scrollWidth`/`scrollHeight`). `display: none` generates none, and its
///   zeroed layout rect already contributes nothing without a special case.
///
/// Note this is *narrower* than "is the box in flow": a `relative` box is
/// out of flow for nobody and contributes normally, and so does a float.
///
/// The caller stops at the first box, so a box skipped here — and an
/// absolute box below the first box at all — is measured by the scroll
/// container [`overflow_scroller`] names instead, from
/// `OutOfFlowState::overflow_absolutes` (issue #770). Before #770 it was measured
/// by nobody, and before #765 by the *wrong* container, which is what grew the
/// phantom bar #765 was filed for.
pub(crate) fn contributes_to_scrollable_overflow(
    tree: &NodeTree,
    parent_id: RawNodeId,
    child: &Node,
) -> bool {
    // `box_position`: a fixed box contained by a transformed ancestor is
    // part of that ancestor's chain as an absolute box is (#1372).
    match child.box_position() {
        PositionValue::Fixed => false,
        PositionValue::Absolute => {
            let establishes: fn(&Node) -> bool = if child.fixed_contained {
                Node::establishes_fixed_containing_block
            } else {
                Node::establishes_abs_containing_block
            };
            // Walk the box's DOM ancestors up to and including the container,
            // exactly as `out_of_flow_kind` walks them: the first one that
            // establishes a containing block is at or below the container, so
            // the box is in its containing-block chain. Below the container
            // the chain holds only boxes the walk does not stop at — `display:
            // contents` wrappers (which establish nothing) and, for a box
            // hoisted into its host (#591), the flowed inline elements it was
            // hoisted out of, any of which may be `position: relative`
            // (issue #1049).
            let mut current = child.parent;
            while let Some(id) = current {
                if id == parent_id {
                    return id == tree.html_id
                        || id == tree.root_id
                        || tree.get(id).is_some_and(establishes);
                }
                let Some(ancestor) = tree.get_live(id) else {
                    return false;
                };
                if establishes(ancestor) {
                    return true;
                }
                current = ancestor.parent;
            }
            // The container is not a DOM ancestor of the box; nothing the
            // walk can reach puts the box in its chain.
            false
        }
        _ => true,
    }
}

/// The scroll container whose **scrollable overflow** the absolute box
/// `node_id` (of kind `kind`, [`out_of_flow_kind`]'s answer) is part of
/// (css-overflow-3 §2.2, issue #770): the nearest box at or above its
/// containing block that clips — when that box is a scroll container
/// (`overflow` `hidden`, `scroll` or `auto` on either axis). The box scrolls
/// with that container and with no box below it: a scroll container between
/// the box and its containing block does not carry it (the box escapes it),
/// and neither does one above the first scroll container (that one clips it).
///
/// * The containing block is the box's own layout parent (`kind` `None`), an
///   ancestor further up, or — for a positioned inline span (#631) — the
///   block container whose lines hold the span ([`chain_end`]).
/// * Above it the walk follows the **containing-block chain**, not the DOM: an
///   in-flow box's overflow is its parent's, but an `absolute` box on the way
///   passes it to *its* containing block (Chrome 156: under an absolute box
///   that escapes a static scroller, an absolute grandchild escapes it too),
///   and a `fixed` one to the viewport, which scrolls nothing (a `fixed`
///   `Drawer`'s absolute panel scrolls no ancestor of the drawer).
/// * A box that clips without scrolling (`overflow: clip`) ends the walk with
///   no container: what overflows it is clipped away, and nothing above
///   scrolls to reach it (Chrome 156: an `overflow: auto` box above an
///   `overflow: clip` one holding a 400x500 absolute reports no overflow).
///   Not modelled: `clip` on one axis with `visible` on the other, which
///   clips that axis alone.
/// * The **initial containing block**, and a walk that reaches it, belongs
///   to the page's scroll — in rinch the `<body>`'s (the UA sheet gives it
///   `overflow-y: auto`; its scroll is the one that carries an ICB box,
///   [`chain_to_containing_block`]) when the body is a scroll container and
///   holds the box, and the `<html>` box otherwise. Chrome scrolls the
///   viewport, which in rinch is the body (measured: the issue's 700x1500
///   absolute under a static `overflow: auto` div is
///   `documentElement.scrollHeight` 1500).
/// * `position: fixed` has none: the viewport does not scroll.
///
/// `None` also for a box the tree does not connect.
pub(crate) fn overflow_scroller(
    tree: &NodeTree,
    node_id: RawNodeId,
    kind: Option<OutOfFlowKind>,
) -> Option<RawNodeId> {
    let mut up = overflow_continues_at(tree, node_id, kind)?;
    while let Some(id) = up {
        if id == tree.html_id || id == tree.root_id {
            break;
        }
        let node = tree.get(id)?;
        let (clip_x, clip_y) = node.clip_axes();
        if clip_x || clip_y {
            return is_scroll_container(node).then_some(id);
        }
        up = match node.box_position() {
            PositionValue::Fixed => return None,
            PositionValue::Absolute => overflow_continues_at(tree, id, out_of_flow_kind(tree, id))?,
            _ => Some(node.parent?),
        };
    }
    // The initial containing block: the page's scroll.
    let body_scrolls = tree.get(tree.body_id).is_some_and(|body| {
        let (clip_x, clip_y) = body.clip_axes();
        (clip_x || clip_y) && is_scroll_container(body)
    });
    if body_scrolls && is_box_ancestor(tree, tree.body_id, node_id) {
        Some(tree.body_id)
    } else {
        Some(tree.html_id)
    }
}

/// Where the overflow of the out-of-flow box `node_id` (of kind `kind`) goes
/// on from: `Some(Some(block))` the box its containing block is (or, for an
/// inline span, the block holding its line), `Some(None)` the initial
/// containing block, `None` nowhere — the viewport of a `fixed` box, or a
/// tree that does not connect.
fn overflow_continues_at(
    tree: &NodeTree,
    node_id: RawNodeId,
    kind: Option<OutOfFlowKind>,
) -> Option<Option<RawNodeId>> {
    match kind {
        Some(OutOfFlowKind::Fixed) => None,
        Some(OutOfFlowKind::IcbAbsolute) => Some(None),
        Some(OutOfFlowKind::AncestorAbsolute(cb)) => Some(Some(chain_end(tree, cb)?)),
        None => Some(Some(layout_parent(tree, node_id)?)),
    }
}

/// `overflow` `hidden`, `scroll` or `auto` on either axis — a scroll
/// container, asked of a box [`Node::clip_axes`] says clips.
pub(crate) fn is_scroll_container(node: &Node) -> bool {
    use crate::computed_style::OverflowValue as O;
    let scrolls = |v: O| matches!(v, O::Hidden | O::Scroll | O::Auto);
    scrolls(node.computed_style.overflow_x) || scrolls(node.computed_style.overflow_y)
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
        let layout = tree.taffy.layout(node.taffy_id?).ok()?;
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

/// The block container **element** holding the lines of the inline
/// formatting context rooted at `root_id`, and where that context's content
/// box starts inside the element's border box.
///
/// The root is the element itself, or — for text beside a block-level
/// sibling — an anonymous block box inside it (#566). An out-of-flow box
/// hoisted out of the line is held by the element either way
/// (`Node::hoisted_out_of_flow_to`), so the element is the one box every
/// chain from such a box passes; an anonymous box has no padding, border or
/// scroll of its own, only a place in the element.
fn inline_host(tree: &NodeTree, root_id: RawNodeId) -> Option<(RawNodeId, (f32, f32))> {
    let root = tree.get(root_id)?;
    if root.is_anonymous_block_box {
        Some((root.parent?, (root.layout.x, root.layout.y)))
    } else {
        Some((root_id, crate::paint::ifc_root_content_origin(root)))
    }
}

/// The rect a flowed inline element is painted over, in window space at
/// `scale` (`RinchDocument::inline_element_rect`, which this measures for):
/// the union of its fragments, each its own font's ascent and descent
/// (`font_box`) around its line's baseline, grown by its padding and border
/// on the sides they close, carried through its host's painted transform,
/// less the host's scroll.
fn inline_element_rect_with(
    tree: &NodeTree,
    span_id: RawNodeId,
    scale: f64,
    font_box: &mut dyn FnMut(&ComputedStyle) -> (f32, f32),
) -> Option<(f64, f64, f64, f64)> {
    let span = tree.get(span_id)?;
    let root_id = span.ifc_root?;
    let inline = tree.get(root_id)?.text_layout.as_ref()?;
    let f = match inline.span_fragments.get(&span_id) {
        Some(cached) => (*cached)?,
        None => {
            let mut steps = 0;
            measure_span_fragments(tree, root_id, &[span_id], font_box, &mut steps)
                .remove(&span_id)
                .flatten()?
        }
    };
    let cs = &span.computed_style;
    // The border box: the padding box grown by the border (#1426).
    let border = |w: f32, s: crate::computed_style::BorderStyleValue| {
        use crate::computed_style::BorderStyleValue as S;
        if matches!(s, S::None | S::Hidden) {
            0.0
        } else {
            w.max(0.0)
        }
    };
    let bl = border(cs.border_left_width.to_px(), cs.border_left_style);
    let br = border(cs.border_right_width.to_px(), cs.border_right_style);
    let bt = border(cs.border_top_width.to_px(), cs.border_top_style);
    let bb = border(cs.border_bottom_width.to_px(), cs.border_bottom_style);
    let left = f.union_left.min(f.left - cs.padding_left.to_px() - bl);
    let right = f.union_right.max(f.right + cs.padding_right.to_px() + br);
    let top = f.top - cs.padding_top.to_px() - bt;
    let bottom = f.bottom + cs.padding_bottom.to_px() + bb;
    let (host, (ox, oy)) = inline_host(tree, root_id)?;
    let (sx, sy) = tree.get(host)?.scroll_offset;
    Some(crate::paint::rect_from_painted_box(
        tree,
        host,
        scale,
        (
            ((ox + left) as f64 - sx) * scale,
            ((oy + top) as f64 - sy) * scale,
            (right - left).max(0.0) as f64 * scale,
            (bottom - top).max(0.0) as f64 * scale,
        ),
    ))
}

/// [`RinchDocument::inline_element_rect`] from a shared borrow of the tree,
/// at `scale`: the box `paint::painted_border_box` answers for a flowed
/// inline element (#2257), and so the one `ClickContext` and the desktop
/// bounds signals carry. Its font boxes are read from
/// [`OutOfFlowState::inline_font_boxes`](crate::OutOfFlowState::inline_font_boxes), which shaping the element's lines filled;
/// one missing there (the lines were not shaped since the fonts changed) is
/// estimated from the font size. `None` when the element has no fragment
/// in the lines it holds now (see `inline_element_rect`).
pub(crate) fn inline_element_painted_rect(
    tree: &NodeTree,
    span_id: RawNodeId,
    scale: f64,
) -> Option<(f64, f64, f64, f64)> {
    let mut font = |style: &ComputedStyle| {
        tree.out_of_flow
            .inline_font_boxes
            .get(tree.font_generation, style)
            .unwrap_or((style.font_size * 0.95, style.font_size * 0.25))
    };
    inline_element_rect_with(tree, span_id, scale, &mut font)
}

/// The ascent and descent of each font an inline element is set in
/// (`font_box`), per em, keyed by what decides its primary face: the
/// computed `font-family`, `font-weight` and `font-style`
/// (#2257). Filled where lines are shaped
/// (`RinchDocument::note_inline_font_boxes`), where the font context is at
/// hand, so an inline element's box can be measured where only the tree is
/// ([`inline_element_painted_rect`]). Keyed on the document's font
/// generation too: faces registered later can change a family's face.
#[derive(Debug, Default)]
pub(crate) struct InlineFontBoxes {
    state: std::cell::RefCell<InlineFontBoxesState>,
}

type FontBoxKey = (u32, crate::computed_style::FontStyleValue);
/// One family's recorded fonts: `(weight, style)` and its box per em.
type FamilyFontBoxes = Vec<(FontBoxKey, (f32, f32))>;

#[derive(Debug, Default)]
struct InlineFontBoxesState {
    generation: u64,
    /// By family, then by size, weight and style.
    by_family: HashMap<String, FamilyFontBoxes>,
}

impl InlineFontBoxes {
    fn key(style: &ComputedStyle) -> FontBoxKey {
        (style.font_weight.to_bits(), style.font_style)
    }

    /// The font box of `style`'s font, if recorded in `generation`: the
    /// recorded box per em at its size, since a face's metrics scale with
    /// the size (so an animated `font-size` reads one entry).
    fn get(&self, generation: u64, style: &ComputedStyle) -> Option<(f32, f32)> {
        let state = self.state.borrow();
        if state.generation != generation {
            return None;
        }
        let key = Self::key(style);
        state
            .by_family
            .get(style.font_family.as_str())?
            .iter()
            .find(|(k, _)| *k == key)
            .map(|&(_, (a, d))| (a * style.font_size, d * style.font_size))
    }

    /// The font box of `style`'s font, measured with `measure` and recorded
    /// (per em) when it is not recorded in `generation`. At most one entry
    /// per family, weight and style.
    fn get_or_measure(
        &self,
        generation: u64,
        style: &ComputedStyle,
        measure: impl FnOnce() -> (f32, f32),
    ) -> (f32, f32) {
        if let Some(m) = self.get(generation, style) {
            return m;
        }
        let m = measure();
        let size = style.font_size;
        if !(size.is_finite() && size > 0.0) {
            return m;
        }
        let mut state = self.state.borrow_mut();
        if state.generation != generation {
            state.generation = generation;
            state.by_family.clear();
        }
        state
            .by_family
            .entry(style.font_family.clone())
            .or_default()
            .push((Self::key(style), (m.0 / size, m.1 / size)));
        m
    }
}

/// Where a positioned inline span's fragments lie in the lines of the inline
/// formatting context that flows it, before the span's own padding: the top
/// of its first fragment and the bottom of its last, and the two sides its
/// padding and border close (`box-decoration-break: slice`), in the lines'
/// own coordinates. Those are its first fragment's start side and its last
/// fragment's end side: the left of the first and the right of the last for
/// a left-to-right span, the right of the first and the left of the last for
/// a right-to-left one (#2616). Measured once per set of lines for every span a
/// box hangs from (`RinchDocument::measure_inline_containing_blocks`) and
/// kept beside the lines (`InlineLayout::span_fragments`), so that looking
/// at a box costs a lookup.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SpanFragments {
    /// The left of the fragment that closes on the left: the first one of a
    /// left-to-right span, the last one of a right-to-left span.
    left: f32,
    top: f32,
    /// The right of the fragment that closes on the right: the last one of
    /// a left-to-right span, the first one of a right-to-left span.
    right: f32,
    bottom: f32,
    /// The leftmost and rightmost edge of **any** of its fragments, for the
    /// union of them all (`RinchDocument::inline_element_rect`, #1779): a
    /// wrapped span's second line can start left of its first fragment.
    union_left: f32,
    union_right: f32,
}

/// The containing block a positioned **inline** element forms (CSS 2.1
/// §10.1): from the top-left of its first fragment's padding box to the
/// bottom-right of its last fragment's, or for a right-to-left element from
/// the top-right of its first to the bottom-left of its last (Chrome 157,
/// #2616), in the lines last built for the
/// inline formatting context that flows it. `border_left`/`border_top` are
/// measured from the **border box** of the block container holding those
/// lines ([`inline_host`]), which is where the chain of an absolute box
/// inside the span ends ([`chain_end`]).
///
/// `None` when the span has not been measured in the lines its context holds
/// now: the lines were rebuilt since (the pass that follows them measures it
/// again), there are none yet, or the span has no fragment in them — see
/// [`measure_span_fragments`].
///
/// rinch gives an inline element's padding no room on its line and draws no
/// inline border, so the padding box here is the fragments' box grown by the
/// padding, as the element's background is painted.
fn inline_fragments_box(tree: &NodeTree, span_id: RawNodeId) -> Option<ContainingBox> {
    let span = tree.get(span_id)?;
    let root_id = span.ifc_root?;
    let inline = tree.get(root_id)?.text_layout.as_ref()?;
    let f = (*inline.span_fragments.get(&span_id)?)?;
    let cs = &span.computed_style;
    let left = f.left - cs.padding_left.to_px();
    let top = f.top - cs.padding_top.to_px();
    let right = f.right + cs.padding_right.to_px();
    let bottom = f.bottom + cs.padding_bottom.to_px();
    let (_, (ox, oy)) = inline_host(tree, root_id)?;
    Some(ContainingBox {
        width: (right - left).max(0.0),
        height: (bottom - top).max(0.0),
        border_left: ox + left,
        border_top: oy + top,
    })
}

/// One glyph cluster of an inline layout: its bytes, its visual extent and
/// its line.
struct ClusterBox {
    start: usize,
    x0: f32,
    x1: f32,
    line: usize,
    rtl: bool,
    /// A collapsible space or tab (`ifc::collapsible_space_at`); and, once
    /// the lines are walked, one at the logical end of its line — removed
    /// there in CSS, and no part of a fragment's extent in `getClientRects`
    /// (#1779, #2607).
    space: bool,
}

/// What a span holds in its inline formatting context, gathered in one walk
/// of the context's entries.
#[derive(Default)]
struct SpanContent {
    /// Whether the span's own entry was met (it is flowed by this context).
    seen: bool,
    /// Its text, as one range of the flat text.
    text: Option<(usize, usize)>,
    /// Its atomic inlines: `(line, left, right)`.
    boxes: Vec<(usize, f32, f32)>,
    /// What stood right before the span, for a span with no content.
    before: Before,
}

/// The last content before a span's own entry.
#[derive(Default, Clone, Copy)]
enum Before {
    /// Nothing: the span opens its context.
    #[default]
    Nothing,
    /// Text ending at this byte of the flat text.
    Text(usize),
    /// An atomic inline: its line and right edge.
    Box(usize, f32),
}

/// Measure, in the lines of the inline formatting context rooted at
/// `root_id`, the fragments of every span in `spans` — in **one** walk of the
/// lines and one of the context's entries, however many spans there are.
/// `font_box` answers a style's own font's ascent and descent; `steps` counts
/// the entries, ancestors, line items and clusters looked at.
///
/// Measured in Chrome 153:
///
/// - a fragment is the **span's own font's** rounded ascent and descent
///   around the line's baseline, whatever the line box's height and whatever
///   its children are set in — a 32px span in a 16px/20px line is 39px tall
///   and starts above the line, and a 16px span holding only 32px text is
///   20px tall;
/// - a span over several lines runs from its first fragment's left edge to
///   its last fragment's right edge, and when that is left of the first the
///   width is zero (`right: 0` then hangs the box from the first fragment's
///   left edge); a right-to-left span (its own `direction`) from its last
///   fragment's left edge to its first fragment's right edge (Chrome 157,
///   #2616), the sides its padding and border close;
/// - a fragment's left and right are the visual extent of its content on
///   the line, so a span of right-to-left text is as wide as its text;
/// - an empty span is a zero-width fragment where it sits in the line;
/// - a span holding only an atomic inline is as wide as that box and as tall
///   as its font, not as the box;
/// - the span's **own** `vertical-align` shift moves the fragment with its
///   glyphs; a shifted child at its start or end does not.
///
/// A span answers `None` when it has no entry in these lines: a **split**
/// inline (one holding a block-level child, #513, whose fragments lie in
/// several anonymous boxes). A box inside such a span keeps Taffy's answer,
/// the block holding its line. Lines a `text-overflow: ellipsis` cuts are the
/// lines as laid out (#1100), so a span in them is measured.
fn measure_span_fragments(
    tree: &NodeTree,
    root_id: RawNodeId,
    spans: &[RawNodeId],
    font_box: &mut dyn FnMut(&ComputedStyle) -> (f32, f32),
    steps: &mut u64,
) -> HashMap<RawNodeId, Option<SpanFragments>> {
    use parley::layout::PositionedLayoutItem;

    let mut out: HashMap<RawNodeId, Option<SpanFragments>> =
        spans.iter().map(|&s| (s, None)).collect();
    // The clusters are read below: an evicted root is shaped again first
    // (`text_residency`), whether a query or the layout pass asks.
    crate::text_residency::ensure_shaped(tree, root_id);
    let Some(root) = tree.get(root_id) else {
        return out;
    };
    let Some(inline) = root.text_layout.as_ref() else {
        return out;
    };
    let layout = &inline.layout;

    // The lines: every cluster's extent, every atomic inline's, each line's
    // baseline and start.
    let mut clusters: Vec<ClusterBox> = Vec::new();
    let mut box_at: HashMap<RawNodeId, (usize, f32, f32)> = HashMap::new();
    let mut lines: Vec<(f32, f32)> = Vec::new();
    for (index, line) in layout.lines().enumerate() {
        let metrics = line.metrics();
        lines.push((metrics.baseline, metrics.inline_min_coord + metrics.offset));
        // A run is handed out once per style it holds; its clusters are
        // walked once, from where its first piece starts.
        let mut last_run = None;
        for item in line.items() {
            *steps += 1;
            match item {
                PositionedLayoutItem::GlyphRun(piece) => {
                    let run = piece.run();
                    if last_run == Some(run.index()) {
                        continue;
                    }
                    last_run = Some(run.index());
                    let mut x = piece.offset();
                    for cluster in run.visual_clusters() {
                        *steps += 1;
                        let advance = cluster.advance();
                        clusters.push(ClusterBox {
                            start: cluster.text_range().start,
                            x0: x,
                            x1: x + advance,
                            line: index,
                            rtl: cluster.is_rtl(),
                            space: crate::ifc::collapsible_space_at(
                                inline,
                                cluster.text_range().start,
                            ),
                        });
                        x += advance;
                    }
                }
                PositionedLayoutItem::InlineBox(b) => {
                    last_run = None;
                    if crate::ifc::is_edge_box(b.id) {
                        continue;
                    }
                    box_at.insert(b.id as RawNodeId, (index, b.x, b.x + b.width));
                }
            }
        }
    }
    clusters.sort_by_key(|c| c.start);
    // Keep `space` only on the white space that ends its line, as paint
    // finds it (`ifc::LineContent`, #2607): past all the line's other
    // content, an atomic inline included.
    let hung: Vec<Option<(f64, f64)>> = layout
        .lines()
        .map(|line| crate::ifc::LineContent::of(&line, inline).hung)
        .collect();
    for c in &mut clusters {
        c.space &= hung
            .get(c.line)
            .copied()
            .flatten()
            .is_some_and(|(h0, h1)| c.x0 as f64 >= h0 - 0.01 && c.x1 as f64 <= h1 + 0.01);
    }

    // Each text node's bytes of the flat text.
    let mut text_of: HashMap<RawNodeId, (usize, usize)> = HashMap::new();
    for range in &inline.text_ranges {
        *steps += 1;
        let e = text_of
            .entry(range.node_id)
            .or_insert((range.flat_start, range.flat_end));
        *e = (e.0.min(range.flat_start), e.1.max(range.flat_end));
    }

    // The entries, in document order: each one's content goes to every
    // wanted span above it.
    let mut content: HashMap<RawNodeId, SpanContent> = spans
        .iter()
        .filter(|&&s| tree.get(s).is_some_and(|n| !n.is_split_inline()))
        .map(|&s| (s, SpanContent::default()))
        .collect();
    let stop = if root.is_anonymous_block_box {
        root.parent
    } else {
        None
    };
    let mut before = Before::Nothing;
    for &(id, _) in &inline.child_positions {
        *steps += 1;
        let Some(node) = tree.get_live(id) else {
            continue;
        };
        if let Some(own) = content.get_mut(&id) {
            own.seen = true;
            own.before = before;
        }
        let text = text_of.get(&id).copied();
        let atomic = (node.is_element() && node.display_mode.is_atomic_inline())
            .then(|| box_at.get(&id).copied())
            .flatten();
        match (text, atomic) {
            (Some((_, end)), _) if text.is_some_and(|(s, e)| s < e) => before = Before::Text(end),
            (_, Some((line, _, right))) => before = Before::Box(line, right),
            _ => {}
        }
        if text.is_none() && atomic.is_none() {
            continue;
        }
        let mut above = node.parent;
        while let Some(p) = above {
            if p == root_id || Some(p) == stop {
                break;
            }
            *steps += 1;
            if let Some(span) = content.get_mut(&p) {
                if let Some((s, e)) = text {
                    let (a, b) = span.text.unwrap_or((s, e));
                    span.text = Some((a.min(s), b.max(e)));
                }
                if let Some(b) = atomic {
                    span.boxes.push(b);
                }
            }
            above = tree.get_live(p).and_then(|n| n.parent);
        }
    }

    for (&span_id, held) in &content {
        if !held.seen {
            continue;
        }
        let Some(span) = tree.get(span_id) else {
            continue;
        };
        let (ascent, descent) = font_box(&span.computed_style);
        // The span's **own** `vertical-align` shift: the one its direct
        // text is drawn with, which is the shifts of the span and the inline
        // elements around it in this context added up, outermost first, and
        // rounded, as parley places it (#1357;
        // `RinchDocument::composed_vertical_align_shift`). Not the shift of
        // its first or last byte, which is a child's when the span starts or
        // ends with a `<sub>`.
        let shift = {
            let mut own: Vec<f32> = Vec::new();
            let mut at = Some(span_id);
            while let Some(id) = at {
                if id == root_id || Some(id) == stop {
                    break;
                }
                *steps += 1;
                let Some(el) = tree.get_live(id) else { break };
                if el.is_element() && el.inline_flow_role() == crate::node::InlineFlowRole::Contents
                {
                    at = el.parent;
                    continue;
                }
                if !(el.is_element() && el.display_mode == crate::node::DisplayMode::Inline) {
                    break;
                }
                if el.computed_style.vertical_align
                    != crate::computed_style::VerticalAlignValue::Baseline
                {
                    let parent_size = el
                        .parent
                        .and_then(|p| tree.get_live(p))
                        .map_or(el.computed_style.font_size, |p| p.computed_style.font_size);
                    own.push(RinchDocument::vertical_align_shift_px(
                        &el.computed_style,
                        parent_size,
                    ));
                }
                at = el.parent;
            }
            own.iter().rev().fold(0.0f32, |acc, s| acc + s).round()
        };
        // The extent of every fragment, for the union (#1779).
        let mut extent: Option<(f32, f32)> = None;
        let mut join_extent = |x0: f32, x1: f32| {
            extent = Some(match extent {
                Some((a, b)) => (a.min(x0), b.max(x1)),
                None => (x0, x1),
            });
        };
        // (line, x) of the first fragment's start side and the last one's
        // end side: its left and right, or for a right-to-left span its
        // right and left (#2616), the sides its padding and border close.
        let rtl = !crate::ifc::element_is_ltr(span);
        let mut first: Option<(usize, f32)> = None;
        let mut last: Option<(usize, f32)> = None;
        let mut join_first = |line: usize, x0: f32, x1: f32| {
            let x = if rtl { x1 } else { x0 };
            first = Some(match first {
                Some((l, v)) if l < line => (l, v),
                Some((l, v)) if l == line => (l, if rtl { v.max(x) } else { v.min(x) }),
                _ => (line, x),
            });
        };
        let mut join_last = |line: usize, x0: f32, x1: f32| {
            let x = if rtl { x0 } else { x1 };
            last = Some(match last {
                Some((l, v)) if l > line => (l, v),
                Some((l, v)) if l == line => (l, if rtl { v.min(x) } else { v.max(x) }),
                _ => (line, x),
            });
        };
        if let Some((a, b)) = held.text.filter(|(a, b)| a < b) {
            let from = clusters.partition_point(|c| c.start < a);
            let to = clusters.partition_point(|c| c.start < b);
            if from < to {
                for c in clusters[from..to].iter().filter(|c| !c.space) {
                    join_extent(c.x0, c.x1);
                }
                // The white space a line ends with is no part of the first
                // or last fragment either (#2607); a span holding nothing
                // else there is an empty one.
                let line = clusters[from].line;
                for c in clusters[from..to].iter().take_while(|c| c.line == line) {
                    *steps += 1;
                    if !c.space {
                        join_first(line, c.x0, c.x1);
                    }
                }
                let line = clusters[to - 1].line;
                for c in clusters[from..to]
                    .iter()
                    .rev()
                    .take_while(|c| c.line == line)
                {
                    *steps += 1;
                    if !c.space {
                        join_last(line, c.x0, c.x1);
                    }
                }
            }
        }
        for &(line, left, right) in &held.boxes {
            *steps += 1;
            join_extent(left, right);
            join_first(line, left, right);
            join_last(line, left, right);
        }
        let (first, last) = match (first, last) {
            (Some(f), Some(l)) => (f, l),
            // Only spaces a line ends with on its first or last line: the
            // other end stands for both.
            (Some(f), None) => (f, f),
            (None, Some(l)) => (l, l),
            // Nothing of the span is on any line: an empty span. It sits
            // where the content before it ends — at the start of what
            // follows, when anything does.
            _ => {
                let at = match held.before {
                    Before::Box(line, right) => Some((line, right)),
                    Before::Nothing | Before::Text(_) => {
                        let byte = match held.before {
                            Before::Text(end) => end,
                            _ => 0,
                        };
                        let next = clusters.partition_point(|c| c.start < byte);
                        match (clusters.get(next), clusters.last()) {
                            (Some(c), _) => Some((c.line, if c.rtl { c.x1 } else { c.x0 })),
                            (None, Some(c)) => Some((c.line, if c.rtl { c.x0 } else { c.x1 })),
                            (None, None) => lines.first().map(|&(_, offset)| (0, offset)),
                        }
                    }
                };
                match at {
                    Some(at) => (at, at),
                    None => continue,
                }
            }
        };
        let (Some(&(base_first, _)), Some(&(base_last, _))) =
            (lines.get(first.0), lines.get(last.0))
        else {
            continue;
        };
        let (union_left, union_right) =
            extent.unwrap_or((first.1.min(last.1), first.1.max(last.1)));
        // The sides its padding and border close: the first fragment's
        // start and the last one's end.
        let (left, right) = if rtl {
            (last.1, first.1)
        } else {
            (first.1, last.1)
        };
        // Moved by its own `position: relative` offset and those of the
        // relative inline elements around it (#1425): measured in the lines,
        // which place it where it would be without them.
        let (dx, dy) = inline.element_relative_offset(span_id, |id| tree.get(id));
        out.insert(
            span_id,
            Some(SpanFragments {
                left: left + dx,
                top: base_first + shift - ascent.round() + dy,
                right: right + dx,
                bottom: base_last + shift + descent.round() + dy,
                union_left: union_left + dx,
                union_right: union_right + dx,
            }),
        );
    }
    out
}

/// The ascent and descent of `style`'s **primary font** at its size: the
/// face its stack resolves a Latin `x` to (as a text control's metrics are
/// read, `form_control::char_metrics`). `(0, 0)` when no face answers.
fn font_box(
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<peniko::Brush>,
    style: &ComputedStyle,
) -> (f32, f32) {
    const PROBE: &str = "x";
    let family = crate::fonts::parley_text_family(font_cx, &style.font_family, PROBE);
    let mut builder = layout_cx.ranged_builder(font_cx, PROBE, 1.0, true);
    builder.push_default(parley::style::StyleProperty::FontSize(style.font_size));
    family.push_to(&mut builder);
    if (style.font_weight - 400.0).abs() > 1.0 {
        builder.push_default(parley::style::StyleProperty::FontWeight(
            parley::style::FontWeight::new(style.font_weight),
        ));
    }
    if style.font_style != crate::computed_style::FontStyleValue::Normal {
        builder.push_default(parley::style::StyleProperty::FontStyle(
            style.font_style.to_parley(),
        ));
    }
    let mut layout = builder.build(PROBE);
    layout.break_all_lines(None);
    layout
        .lines()
        .next()
        .and_then(|line| {
            line.items().find_map(|item| match item {
                parley::layout::PositionedLayoutItem::GlyphRun(run) => {
                    let m = run.run().font_metrics();
                    Some((m.ascent, m.descent))
                }
                _ => None,
            })
        })
        .unwrap_or((0.0, 0.0))
}

/// Bake `node_id`'s out-of-flow size into a Taffy style a site has just
/// rebuilt from `computed_style`, and keep [`OutOfFlowState::ancestor_absolutes`](crate::OutOfFlowState::ancestor_absolutes)
/// and the node's `abs_ancestor_baked` flag telling the truth about it.
///
/// Call this from **every** site that rebuilds a Taffy style out of
/// `ComputedStyle` — `apply_stylo_styles_to_taffy`, `tick_transitions`,
/// `tick_animations` — or a restyle drops the override until the next layout
/// (an ancestor case, which [`RinchDocument::resolve_ancestor_absolutes`] puts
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
/// size, `min-` and `max-` size included, is resolved against the block for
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
pub(crate) fn apply_out_of_flow_size_overrides(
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
    if taffy_style.size.width.is_stretch() {
        let l = cs.left.resolve(cw).unwrap_or(0.0);
        let r = cs.right.resolve(cw).unwrap_or(0.0);
        taffy_style.size.width =
            taffy::Dimension::length((cw - l - r - ml - mr - inset_x).max(0.0));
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
                let room = if l.is_none() && r.is_none() {
                    node.abs_static_anchor.room(cw)
                } else {
                    cw
                };
                let available = room - l.unwrap_or(0.0) - r.unwrap_or(0.0) - ml - mr;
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
        let t = cs.top.resolve(ch).unwrap_or(0.0);
        let b = cs.bottom.resolve(ch).unwrap_or(0.0);
        taffy_style.size.height =
            taffy::Dimension::length((ch - t - b - mt - mb - inset_y).max(0.0));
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
    let limit = |slot: &mut taffy::LengthPercentageAuto, v: DimensionValue, basis: f32| {
        if let DimensionValue::Percent(p) = v {
            *slot = taffy::LengthPercentageAuto::length((basis * p).max(0.0));
        }
    };
    limit(&mut taffy_style.min_size.width, cs.min_width, cw);
    limit(&mut taffy_style.max_size.width, cs.max_width, cw);
    limit(&mut taffy_style.min_size.height, cs.min_height, ch);
    limit(&mut taffy_style.max_size.height, cs.max_height, ch);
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

/// Where an absolute box shrunk to fit from its static position sits on the
/// inline axis, in its containing block's padding box (`Node::abs_static_anchor`,
/// [`static_anchor`]) — what decides the room it has. Kept apart from the
/// block's width, so a bake against a resized block stays right.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum StaticAnchor {
    /// The box starts here and may run to the block's end.
    Start(f32),
    /// The box ends here (it is end-aligned) and may start at the block's
    /// start.
    End(f32),
    /// The box is centred here.
    Center(f32),
}

impl Default for StaticAnchor {
    fn default() -> Self {
        Self::EDGE
    }
}

impl StaticAnchor {
    /// At the block's start edge: the room is the whole block.
    pub(crate) const EDGE: Self = Self::Start(0.0);

    /// The room a block `cw` wide leaves a box anchored here.
    pub(crate) fn room(self, cw: f32) -> f32 {
        match self {
            Self::Start(x) => cw - x,
            Self::End(x) => x,
            Self::Center(x) => 2.0 * x.min(cw - x),
        }
        .max(0.0)
    }

    fn same(self, other: Self) -> bool {
        match (self, other) {
            (Self::Start(a), Self::Start(b))
            | (Self::End(a), Self::End(b))
            | (Self::Center(a), Self::Center(b)) => (a - b).abs() <= 0.01,
            _ => false,
        }
    }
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
/// its static position leaves it (`Node::abs_static_anchor`).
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
fn fit_in_layout_parent(tree: &NodeTree, node: &Node, taffy_style: &mut taffy::Style) {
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
        node.abs_static_anchor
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

/// Copy the fields [`apply_out_of_flow_size_overrides`] and [`unbake`] read
/// and write — and no other — from `from` into `to`.
fn copy_baked_fields(to: &mut taffy::Style, from: &taffy::Style) {
    to.size = from.size;
    to.min_size = from.min_size;
    to.max_size = from.max_size;
    to.padding = from.padding;
    to.margin = from.margin;
}

/// Whether `a` and `b` agree on every field [`copy_baked_fields`] copies.
fn same_baked_fields(a: &taffy::Style, b: &taffy::Style) -> bool {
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
fn unbake(cs: &ComputedStyle, all: bool, taffy_style: &mut taffy::Style) {
    taffy_style.size = taffy::Size {
        width: cs.width.to_taffy(),
        height: cs.height.to_taffy(),
    };
    if !all {
        return;
    }
    let limit = |slot: &mut taffy::LengthPercentageAuto, v: DimensionValue| {
        if matches!(v, DimensionValue::Percent(_)) {
            *slot = v.to_taffy_lpa();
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

/// Where one axis of an absolutely positioned box starts, measured from its
/// containing block's padding edge — or `None` when both insets are `auto`
/// and the box keeps its static position (CSS 2.1 §10.3.7, §10.6.4).
///
/// Between two insets, an `auto` margin takes the space the box leaves:
/// both `auto` centre it, one `auto` takes all of it. Chrome 153: a 100x50
/// box with `inset: 0; margin: auto` in 400x300 sits at `(150, 125)`. When
/// the box is **larger** than the space, the block axis still centres (a
/// 350px-tall box sits at `-25`) and the inline axis starts at the inset
/// (`centre_overflow` is `false` there) — also measured.
fn axis_start(
    insets: (Option<f32>, Option<f32>),
    margins: (Option<f32>, Option<f32>),
    cb_len: f32,
    size: f32,
    centre_overflow: bool,
) -> Option<f32> {
    match insets {
        (Some(start), Some(end)) => {
            let free = cb_len - start - end - size;
            Some(match margins {
                (None, None) if free >= 0.0 || centre_overflow => start + free / 2.0,
                (None, None) => start,
                (None, Some(m_end)) => start + free - m_end,
                (Some(m_start), _) => start + m_start,
            })
        }
        (Some(start), None) => Some(start + margins.0.unwrap_or(0.0)),
        (None, Some(end)) => Some(cb_len - end - margins.1.unwrap_or(0.0) - size),
        (None, None) => None,
    }
}

/// The boxes strictly between `node_id` and its containing block, summed: the
/// offset of the box's layout parent from the containing block's border-box
/// origin, and the scroll offsets of every box on the way. `None` when the
/// box tree does not lead from the box to `cb` at all.
///
/// `cb` is `None` for the initial containing block. Its chain ends at the
/// `<body>`, where every coordinate walk in the codebase ends, and the body's
/// own scroll is left out of the sum: it is the page's scroll, which carries
/// an ICB box as an ancestor's own scroll carries its boxes.
///
/// With `mark`, every box whose scroll is in the sum is flagged
/// (`Node::on_abs_chain`): a scroll of one of those, and of no other box,
/// moves this one.
fn chain_to_containing_block(
    tree: &mut NodeTree,
    node_id: RawNodeId,
    cb: Option<RawNodeId>,
    mark: bool,
) -> Option<((f32, f32), (f32, f32))> {
    let (mut ox, mut oy) = (0.0_f32, 0.0_f32);
    let (mut sx, mut sy) = (0.0_f64, 0.0_f64);
    let mut current = RinchDocument::box_tree_parent(&tree.nodes, node_id);
    loop {
        if current == cb {
            break;
        }
        let Some(id) = current else {
            // Ran out of ancestors: the ICB walk of a detached subtree ends
            // here, as `compute_absolute_position`'s does. An ancestor that
            // was never reached is not on this box's chain.
            if cb.is_some() {
                return None;
            }
            break;
        };
        let node = tree.get_live(id)?;
        // Mirrors `paint`'s origin step: an atomic inline's `layout` is
        // relative to its IFC root's content box.
        let (dx, dy) = crate::paint::ifc_content_box_offset(tree, node);
        ox += node.layout.x + dx;
        oy += node.layout.y + dy;
        if cb.is_none() && id == tree.body_id {
            break;
        }
        sx += node.scroll_offset.0;
        sy += node.scroll_offset.1;
        if mark && !node.on_abs_chain {
            tree.nodes[id].on_abs_chain = true;
            tree.out_of_flow.abs_chain_marked.push(id);
        }
        current = RinchDocument::box_tree_parent(&tree.nodes, id);
    }
    Some(((ox, oy), (sx as f32, sy as f32)))
}

/// Where an absolutely positioned box belongs, as the **parent-relative**
/// `(x, y)` `LayoutResult` holds — see the module doc for the sum.
///
/// `taffy_location` is its static position on an axis with no inset — where
/// Taffy put it, or its place in a line ([`static_location`]) — and `size`
/// its used border-box size. `None` for
/// `position: fixed`, for an ancestor Taffy holds no layout for, and when the
/// box tree does not lead to the ancestor: the box then keeps Taffy's answer.
///
/// `mark` flags the boxes between it and its containing block for
/// [`replace_after_scroll`]; the read-back passes `true`.
pub(crate) fn place_absolute(
    tree: &mut NodeTree,
    node_id: RawNodeId,
    kind: OutOfFlowKind,
    taffy_location: (f32, f32),
    size: (f32, f32),
    mark: bool,
) -> Option<(f32, f32)> {
    // Where the chain ends, and whether the containing block is an inline
    // span — whose chain ends at another node, the block holding its line.
    let (end, on_text) = match kind {
        OutOfFlowKind::Fixed => return None,
        OutOfFlowKind::IcbAbsolute => (None, false),
        OutOfFlowKind::AncestorAbsolute(cb) => {
            let end = chain_end(tree, cb)?;
            (Some(end), end != cb)
        }
    };
    // The chain first: it is flagged for a scroll even in a layout where the
    // containing block cannot be measured yet (an inline span's lines are
    // built after the read-back; the re-placement that follows them does not
    // flag).
    let ((ox, oy), (sx, sy)) = chain_to_containing_block(tree, node_id, end, mark)?;
    let cb = ContainingBox::of(tree, kind)?;
    let style = &tree.get_live(node_id)?.computed_style;
    // Percentage margins resolve against the containing block's *width* on
    // both axes, per CSS.
    let x = axis_start(
        (style.left.resolve(cb.width), style.right.resolve(cb.width)),
        (
            style.margin_left.resolve(cb.width),
            style.margin_right.resolve(cb.width),
        ),
        cb.width,
        size.0,
        false,
    );
    let y = axis_start(
        (
            style.top.resolve(cb.height),
            style.bottom.resolve(cb.height),
        ),
        (
            style.margin_top.resolve(cb.width),
            style.margin_bottom.resolve(cb.width),
        ),
        cb.height,
        size.1,
        true,
    );
    // A span's fragment starts wherever its text does, between pixels; a
    // box hung from it goes on the pixel grid, where every box Taffy places
    // already is (and where a browser paints it: Chrome 153 lays the box out
    // at 47.64 and draws its edge at 48). Snapped in the frame of the block
    // holding the line — a box Taffy placed — not in the layout parent's,
    // which may itself be an atomic inline standing between pixels.
    let snap = |v: f32| if on_text { snap_to_pixel(v) } else { v };
    // With both insets `auto` the box keeps Taffy's static position — which
    // CSS *does* take from the flow position in the parent.
    Some((
        x.map_or(taffy_location.0, |x| snap(cb.border_left + x) - ox) + sx,
        y.map_or(taffy_location.1, |y| snap(cb.border_top + y) - oy) + sy,
    ))
}

/// Where a `position: fixed` box goes, as the **viewport** position its
/// `layout` holds: [`axis_start`] against the viewport on an axis with an
/// inset, as [`place_absolute`] places an ICB box — margins added, and
/// between two insets an `auto` margin taking the space the box leaves
/// (#1980, #2002: `inset: 0; margin: auto` centres a sized dialog) — and
/// `statics` (from [`place_fixed_static`]) on an axis with none. `size` is
/// the used border-box size, which the pre-layout bake gave the room between
/// two insets less the margins, under `min-`/`max-` sizes.
///
/// Only a box whose containing block is the viewport comes here: one under an
/// ancestor that contains fixed boxes (#1372) is placed by [`place_absolute`]
/// against that ancestor ([`Node::box_position`] reads `absolute` for it).
pub(crate) fn place_fixed(
    tree: &NodeTree,
    node: &Node,
    size: (f32, f32),
    statics: (Option<f32>, Option<f32>),
) -> (f32, f32) {
    let vp = ContainingBox::viewport(tree);
    let style = &node.computed_style;
    // Percentage margins resolve against the containing block's *width* on
    // both axes, per CSS.
    let margin = |m: LengthPercentageAutoValue| m.resolve(vp.width);
    let x = axis_start(
        (style.left.resolve(vp.width), style.right.resolve(vp.width)),
        (margin(style.margin_left), margin(style.margin_right)),
        vp.width,
        size.0,
        false,
    );
    let y = axis_start(
        (
            style.top.resolve(vp.height),
            style.bottom.resolve(vp.height),
        ),
        (margin(style.margin_top), margin(style.margin_bottom)),
        vp.height,
        size.1,
        true,
    );
    (
        x.or(statics.0).unwrap_or(0.0),
        y.or(statics.1).unwrap_or(0.0),
    )
}

/// `v` on the pixel grid. Out of line on purpose: `f32::round` is a library
/// call on the baseline x86-64 target, and inlined into [`place_absolute`]
/// the compiler computed it for every box and selected afterwards — about
/// 80 instructions per placed box that is hung from no span at all
/// (`rinch-bench`'s `abs_badge_relayout.icb_500`: 2,236,846 instructions
/// inlined, 2,195,839 like this).
#[inline(never)]
fn snap_to_pixel(v: f32) -> f32 {
    v.round()
}

/// Whether a box of this `size` is one layout produced, rather than the 0x0
/// a box inside a `display: none` subtree carries (CSS 2.1 §9.2.4) — which
/// must not be dragged onto its containing block. A box with any size is; a
/// real 0x0 box — an anchor with overflowing content — is told from a hidden
/// one by its ancestors, a walk only such a box pays.
pub(crate) fn is_laid_out(tree: &NodeTree, node_id: RawNodeId, size: (f32, f32)) -> bool {
    if size.0 > 0.0 || size.1 > 0.0 {
        return true;
    }
    let mut current = tree.get_live(node_id).and_then(|n| n.parent);
    while let Some(id) = current {
        let Some(node) = tree.get_live(id) else {
            return false;
        };
        if node.computed_style.display == DisplayValue::None {
            return false;
        }
        if id == tree.root_id {
            return true;
        }
        current = node.parent;
    }
    // Not connected to the document.
    false
}

/// Whether an axis of `style` has both insets `auto`, so that the box keeps
/// its static position there: `(horizontal, vertical)`.
pub(crate) fn static_axes(style: &ComputedStyle) -> (bool, bool) {
    let auto = |v: LengthPercentageAutoValue| v.resolve(0.0).is_none();
    (
        auto(style.left) && auto(style.right),
        auto(style.top) && auto(style.bottom),
    )
}

/// The nearest ancestor of `node_id` in the box tree that generates a box:
/// the one its `layout` is relative to. (A `display: contents` wrapper is in
/// the chain and has none.)
pub(crate) fn layout_parent(tree: &NodeTree, node_id: RawNodeId) -> Option<RawNodeId> {
    let mut current = RinchDocument::box_tree_parent(&tree.nodes, node_id)?;
    loop {
        let node = tree.get_live(current)?;
        if node.computed_style.display != DisplayValue::Contents {
            return Some(current);
        }
        current = RinchDocument::box_tree_parent(&tree.nodes, current)?;
    }
}

/// The static position of the out-of-flow box `node_id` **in a line**, as an
/// offset from its layout parent's border box, margins not added — or `None`
/// when no inline formatting context holds one for it and Taffy's answer
/// (after its preceding in-flow sibling) is the static position.
///
/// The lines say where the box would have been (`InlineLayout::out_of_flow`,
/// `ifc::resolve_out_of_flow_marks`); the box's own style says which of the
/// two answers is its: in the line for a box that was inline-level before
/// `position` blockified it (#634), below it for a block-level one (#632).
///
/// `RareLayout::static_ifc_root` is only a hint: the root must still hold lines,
/// with the box among their content. (A box moved elsewhere is not left in
/// them: every verb that moves a node drops the lines of the context it
/// left.) The lines' host is the box's layout parent — the block container
/// an out-of-flow box among inline content is laid out in ([`inline_host`]).
fn inline_static_position(tree: &NodeTree, node_id: RawNodeId) -> Option<(f32, f32)> {
    let node = tree.get_live(node_id)?;
    let (root_id, index) = node.rare_layout().static_ifc_root?;
    let inline = tree.get(root_id)?.text_layout.as_ref()?;
    // By index, not by search: a paragraph of N such boxes is looked at N
    // times per layout (`abs_static_lookup_steps`).
    tree.perf.bump(crate::perf::Counter::AbsStaticLookupSteps);
    let mark = inline.out_of_flow.get(index).filter(|m| m.id == node_id)?;
    let (_, (ox, oy)) = inline_host(tree, root_id)?;
    let (x, y) = if node.computed_style.inline_level_before_blockify {
        mark.inline
    } else {
        (mark.block_x, mark.block_y)
    };
    // On the pixel grid, where Taffy puts every box (and Chrome paints this
    // one: laid out at 39.33, its edge drawn at 39).
    Some((snap_to_pixel(ox + x), snap_to_pixel(oy + y)))
}

/// Where the out-of-flow box `node_id` would have been in the flow, relative
/// to its layout parent's border box and with its own margins added — what
/// an axis with both insets `auto` keeps (CSS 2.1 §10.3.7, §10.6.4).
/// `taffy_location` is Taffy's answer, which stands unless the box sits among
/// inline content ([`inline_static_position`]).
///
/// One flag read for a box no line holds a place for, which is every box
/// outside inline content.
#[inline]
pub(crate) fn static_location(
    tree: &NodeTree,
    node_id: RawNodeId,
    kind: Option<OutOfFlowKind>,
    taffy_location: (f32, f32),
) -> (f32, f32) {
    let Some(node) = tree.nodes.get_live(node_id) else {
        return taffy_location;
    };
    if node.rare_layout().static_ifc_root.is_none() {
        // A grid container that is not the box's containing block aligns
        // it in its content box (#1986); one with an inset on each axis
        // has no use for it, and stops at the style read.
        if kind.is_some() && static_axes(&node.computed_style) != (false, false) {
            return static_location_in_grid(tree, node_id, taffy_location)
                .unwrap_or(taffy_location);
        }
        return taffy_location;
    }
    static_location_among_lines(tree, node_id, kind).unwrap_or(taffy_location)
}

/// [`static_location`] for an out-of-flow child of a **grid** container that
/// is not its containing block: aligned as the sole grid item of an area
/// whose edges are the grid's **content** edges, whatever its grid
/// placement (css-grid-1 §9.4) — by its own `justify-self`/`align-self`,
/// else the grid's `justify-items`/`align-items`, `normal` and `stretch` as
/// the start. Taffy aligns it in the grid's padding box (or in its placed
/// area), which is right only when the grid *is* the containing block
/// (#1986; Chrome 157: `justify-items: center` in a 400px grid with
/// `padding-left: 11px` centres a 40px box at 11 + (389 - 40) / 2 past the
/// grid's border, not at (400 - 40) / 2). `None` when the layout parent is
/// not a grid.
#[inline(never)]
fn static_location_in_grid(
    tree: &NodeTree,
    node_id: RawNodeId,
    taffy_location: (f32, f32),
) -> Option<(f32, f32)> {
    let parent = tree.get_live(layout_parent(tree, node_id)?)?;
    if !matches!(
        parent.computed_style.display,
        DisplayValue::Grid | DisplayValue::InlineGrid
    ) {
        return None;
    }
    let node = tree.get_live(node_id)?;
    let (horizontal, vertical) = static_axes(&node.computed_style);
    let (pt, nt) = (parent.taffy_id?, node.taffy_id?);
    let (pl, own) = (tree.taffy.layout(pt).ok()?, tree.taffy.layout(nt).ok()?);
    let (ps, ns) = (tree.taffy.style(pt).ok()?, tree.taffy.style(nt).ok()?);
    // Where in the content box, start to end, as a fraction of the room.
    let fraction = |a: Option<taffy::AlignItems>| match grid_alignment(a) {
        Align::Start => 0.0,
        Align::Center => 0.5,
        Align::End => 1.0,
    };
    let along = |start: f32, end: f32, size: f32, m: (f32, f32), f: f32| {
        start + (end - start - size - m.0 - m.1) * f + m.0
    };
    let x = along(
        pl.border.left + pl.padding.left,
        pl.size.width - pl.border.right - pl.padding.right,
        own.size.width,
        (own.margin.left, own.margin.right),
        fraction(ns.justify_self.or(ps.justify_items)),
    );
    let y = along(
        pl.border.top + pl.padding.top,
        pl.size.height - pl.border.bottom - pl.padding.bottom,
        own.size.height,
        (own.margin.top, own.margin.bottom),
        fraction(ns.align_self.or(ps.align_items)),
    );
    Some((
        if horizontal { x } else { taffy_location.0 },
        if vertical { y } else { taffy_location.1 },
    ))
}

/// Where a grid places a box on one axis by this alignment (left to right):
/// `normal`, `stretch` and the baselines as the start.
fn grid_alignment(a: Option<taffy::AlignItems>) -> Align {
    use taffy::AlignItemsKeyword as I;
    match a.map(|a| a.keyword) {
        Some(I::Center) => Align::Center,
        Some(I::End | I::FlexEnd | I::SelfEnd) => Align::End,
        _ => Align::Start,
    }
}

/// [`static_location`] for a box some lines were built around. Out of line:
/// the caller is the read-back of every placed box, nearly all of which
/// stop at the flag.
#[inline(never)]
fn static_location_among_lines(
    tree: &NodeTree,
    node_id: RawNodeId,
    kind: Option<OutOfFlowKind>,
) -> Option<(f32, f32)> {
    // A box with an inset on each axis has no use for it.
    let (horizontal, vertical) = static_axes(&tree.nodes[node_id].computed_style);
    if !horizontal && !vertical {
        return None;
    }
    let (x, y) = inline_static_position(tree, node_id)?;
    // Percentage margins are of the containing block's width, on both axes.
    let basis = match kind {
        Some(kind) => ContainingBox::of(tree, kind),
        None => layout_parent(tree, node_id).and_then(|p| ContainingBox::of_ancestor(tree, p)),
    }
    .map_or(0.0, |cb| cb.width);
    let style = &tree.nodes[node_id].computed_style;
    Some((
        x + style.margin_left.resolve(basis).unwrap_or(0.0),
        y + style.margin_top.resolve(basis).unwrap_or(0.0),
    ))
}

/// Where the box holding `node_id` starts in the viewport **with nothing
/// scrolled**: the sum of the layouts above it. A `position: fixed` box's
/// static position is measured there (Chrome 153: shown inside a scroller
/// already scrolled by 40, it sits where it would with the scroller at 0),
/// and no scroll moves it afterwards.
///
/// The sum ends at a fixed ancestor, whose own `layout` is a viewport
/// position. An absolute ancestor placed against a non-parent containing
/// block carries, in its `layout`, the scroll of the boxes between the two
/// ([`place_absolute`]); that is taken off again.
fn unscrolled_parent_origin(tree: &mut NodeTree, node_id: RawNodeId) -> (f32, f32) {
    let (mut x, mut y) = (0.0_f32, 0.0_f32);
    let mut current = RinchDocument::box_tree_parent(&tree.nodes, node_id);
    while let Some(id) = current {
        let Some(node) = tree.get_live(id) else { break };
        let (dx, dy) = crate::paint::ifc_content_box_offset(tree, node);
        x += node.layout.x + dx;
        y += node.layout.y + dy;
        match node.box_position() {
            PositionValue::Fixed => break,
            PositionValue::Absolute => {
                let end = match out_of_flow_kind(tree, id) {
                    Some(OutOfFlowKind::IcbAbsolute) => Some(None),
                    Some(OutOfFlowKind::AncestorAbsolute(cb)) => chain_end(tree, cb).map(Some),
                    _ => None,
                };
                if let Some(end) = end
                    && let Some((_, (sx, sy))) = chain_to_containing_block(tree, id, end, false)
                {
                    x -= sx;
                    y -= sy;
                }
            }
            _ => {}
        }
        current = RinchDocument::box_tree_parent(&tree.nodes, id);
    }
    (x, y)
}

/// Where a `position: fixed` box goes on each axis that has both insets
/// `auto` — its static position, as a **viewport** coordinate, which is what
/// a fixed box's `layout` holds (issue #633). `None` on an axis with an
/// inset, which the read-back resolves against the viewport itself.
///
/// `taffy_location` is where Taffy put the box in its layout parent.
pub(crate) fn place_fixed_static(
    tree: &mut NodeTree,
    node_id: RawNodeId,
    taffy_location: (f32, f32),
) -> (Option<f32>, Option<f32>) {
    let Some(node) = tree.get_live(node_id) else {
        return (None, None);
    };
    let (horizontal, vertical) = static_axes(&node.computed_style);
    if !horizontal && !vertical {
        return (None, None);
    }
    let (sx, sy) = static_location(tree, node_id, Some(OutOfFlowKind::Fixed), taffy_location);
    let (ox, oy) = unscrolled_parent_origin(tree, node_id);
    (horizontal.then_some(ox + sx), vertical.then_some(oy + sy))
}

/// The lines holding (or no longer holding) `node_id`'s static position have
/// just been built, after the box was read back: put it where they say.
///
/// A box [`out_of_flow_kind`] classifies was recorded by the read-back and
/// is placed again by [`replace_all`], which this asks for. One it does not
/// — an absolute box whose layout parent is its containing block, Taffy's
/// own answer — is in no list, and is written here.
pub(crate) fn place_static_after_lines(tree: &mut NodeTree, node_id: RawNodeId) {
    let Some(node) = tree.get_live(node_id) else {
        return;
    };
    // An outside list marker has no static position to keep: its place is
    // `crate::list_marker`'s (#1356).
    if node.outside_marker.is_some() {
        return;
    }
    let (horizontal, vertical) = static_axes(&node.computed_style);
    if !horizontal && !vertical {
        return;
    }
    if out_of_flow_kind(tree, node_id).is_some() {
        tree.out_of_flow.abs_late_moves = true;
        return;
    }
    if node.box_position() != PositionValue::Absolute
        || !is_laid_out(tree, node_id, (node.layout.width, node.layout.height))
    {
        return;
    }
    let Some(taffy) = node.taffy_id.and_then(|id| tree.taffy.layout(id).ok()) else {
        return;
    };
    let (sx, sy) = static_location(tree, node_id, None, (taffy.location.x, taffy.location.y));
    let node = &mut tree.nodes[node_id];
    let x = if horizontal { sx } else { node.layout.x };
    let y = if vertical { sy } else { node.layout.y };
    if node.layout.x == x && node.layout.y == y {
        return;
    }
    node.layout.x = x;
    node.layout.y = y;
    tree.damage.paint_dirty_nodes.push(node_id);
    // A box placed against a containing block further up, from inside this
    // one, was placed from where this one stood.
    tree.out_of_flow.abs_late_moves = true;
}

/// Write `node_id`'s placement as `kind` if it is not where it should be:
/// [`place_absolute`] (or [`place_fixed_static`]) for a box whose compute has
/// already been read back, from Taffy's last answer, the lines and the chain
/// as they stand. Returns whether it moved.
fn replace(tree: &mut NodeTree, node_id: RawNodeId, kind: OutOfFlowKind) -> bool {
    let Some(node) = tree.get_live(node_id) else {
        return false;
    };
    let size = (node.layout.width, node.layout.height);
    let at = (node.layout.x, node.layout.y);
    if !is_laid_out(tree, node_id, size) {
        return false;
    }
    let Some(taffy) = node.taffy_id.and_then(|id| tree.taffy.layout(id).ok()) else {
        return false;
    };
    let location = (taffy.location.x, taffy.location.y);
    let (x, y) = if kind == OutOfFlowKind::Fixed {
        let (x, y) = place_fixed_static(tree, node_id, location);
        (x.unwrap_or(at.0), y.unwrap_or(at.1))
    } else {
        let location = static_location(tree, node_id, Some(kind), location);
        match place_absolute(tree, node_id, kind, location, size, false) {
            Some(placed) => placed,
            None => return false,
        }
    };
    let node = &mut tree.nodes[node_id];
    if node.layout.x == x && node.layout.y == y {
        return false;
    }
    node.layout.x = x;
    node.layout.y = y;
    tree.damage.paint_dirty_nodes.push(node_id);
    true
}

/// Place again every absolute box the read-back placed, now that the boxes
/// between each and its containing block are where they will be painted.
///
/// `read_layout_results` places a box as it reads it, from its ancestors'
/// layouts — but some things on its chain are written **later**: an
/// anonymous block box's own read-back, the position an inline formatting
/// context gives an atomic inline (`inline-block`), and a scroll offset the
/// post-layout clamp pulls in. Each of those three writers says when it
/// actually moved something (`OutOfFlowState::abs_late_moves`); a layout in which
/// none did — nearly every relayout — has every box where the read-back put
/// it and looks at none here. Otherwise every placed box is compared, and one
/// whose chain did not move is not written. Run once, after all three, in
/// the order the boxes were read — parents first, so a box inside another
/// placed box sees it where it ends up.
///
/// `resolve_layout`'s text-only path (`!layout_dirty`) calls this as well:
/// it rebuilds dirty inline layouts, which is the second writer, with no
/// read-back (a `text-align` change moves an `inline-block` along its line
/// there). The flag is consumed here, so a later pass does not run on a
/// stale `true`.
pub(crate) fn replace_all(tree: &mut NodeTree) {
    if !std::mem::take(&mut tree.out_of_flow.abs_late_moves)
        || tree.out_of_flow.placed_absolutes.is_empty()
    {
        return;
    }
    // It moves boxes after the scroll ranges may have been measured (the
    // layout's clamp asks for them first), so what those measured goes.
    tree.hit_cache.invalidate();
    tree.invalidation.layout_epoch = tree.invalidation.layout_epoch.wrapping_add(1);
    let placed = std::mem::take(&mut tree.out_of_flow.placed_absolutes);
    tree.perf
        .add(crate::perf::Counter::AbsBoxesVisited, placed.len() as u64);
    for &(id, kind) in &placed {
        replace(tree, id, kind);
    }
    tree.out_of_flow.placed_absolutes = placed;
}

/// `scrolled` has a new scroll offset, and no layout will run for it: place
/// again every absolute box with `scrolled` strictly between it and its
/// containing block, so the box stays where it was — it is not that
/// scroller's content.
///
/// One flag read when `scrolled` is between no placed box and its containing
/// block, which is every scroll of a document whose absolute boxes are all
/// children of their own positioned parent. Otherwise the placed boxes are
/// asked one by one, each classified afresh: a change since the last layout
/// may have moved a box's containing block, and the layout that change owes
/// has not run.
pub(crate) fn replace_after_scroll(tree: &mut NodeTree, scrolled: RawNodeId) {
    if !tree.nodes.get(scrolled).is_some_and(|n| n.on_abs_chain) {
        return;
    }
    let placed = std::mem::take(&mut tree.out_of_flow.placed_absolutes);
    tree.perf
        .add(crate::perf::Counter::AbsBoxesVisited, placed.len() as u64);
    for &(id, _) in &placed {
        let Some(kind) = out_of_flow_kind(tree, id) else {
            continue;
        };
        let between = match kind {
            OutOfFlowKind::IcbAbsolute => scrolled != tree.body_id,
            OutOfFlowKind::AncestorAbsolute(cb) => chain_end(tree, cb) != Some(scrolled),
            OutOfFlowKind::Fixed => false,
        };
        if between && is_box_ancestor(tree, scrolled, id) {
            replace(tree, id, kind);
        }
    }
    tree.out_of_flow.placed_absolutes = placed;
}

/// Where the static position of an auto-width absolute box with both inline
/// insets `auto` lies on the inline axis, in its containing block's padding
/// box, as the room it gives the box needs it (#1404): what the box is
/// shrunk to fit in is [`StaticAnchor::room`] of that block's width.
///
/// Measured from the layouts and lines **as they stand**, so the caller runs
/// after both are final. Never from the box's own width or margins, or sizing
/// the box from it would feed back (a percentage margin is re-resolved at
/// every bake).
///
/// A box among block or inline content, or in a grid, starts at its static
/// position. In a flex container it is placed as the sole flex item, and
/// Chrome gives a box the room on the side it is aligned to (Chrome 155,
/// `a11`/`a11b` in `tests/positioning/abs_shrink_to_fit_1404_tests.rs`): start-aligned,
/// from the container's content-start edge to the containing block's end;
/// end-aligned, from the containing block's start to the content-end edge;
/// centred, twice the shorter distance from the content box's centre to a
/// containing-block edge. The alignment on the inline axis is
/// `justify-content` in a row and `align-self` / `align-items` in a column.
///
/// `kind` is `None` for a box whose layout parent is its containing block.
fn static_anchor(
    tree: &mut NodeTree,
    node_id: RawNodeId,
    kind: Option<OutOfFlowKind>,
) -> Option<StaticAnchor> {
    let parent_id = layout_parent(tree, node_id)?;
    let (end, cb) = match kind {
        // The viewport; the parent's origin in it is the unscrolled sum its
        // static position is placed from (`place_fixed_static`, #893).
        Some(OutOfFlowKind::Fixed) => (None, ContainingBox::viewport(tree)),
        Some(OutOfFlowKind::IcbAbsolute) => (None, ContainingBox::viewport(tree)),
        Some(kind @ OutOfFlowKind::AncestorAbsolute(cb)) => {
            (Some(chain_end(tree, cb)?), ContainingBox::of(tree, kind)?)
        }
        None => (
            Some(parent_id),
            ContainingBox::of_ancestor(tree, parent_id)?,
        ),
    };
    let ox = if kind == Some(OutOfFlowKind::Fixed) {
        unscrolled_parent_origin(tree, node_id).0
    } else {
        chain_to_containing_block(tree, node_id, end, false)?.0.0
    };
    // The parent's border-box start, in the containing block's padding box.
    let origin = ox - cb.border_left;
    let parent = tree.get_live(parent_id)?;
    let parent_layout = *tree.taffy.layout(parent.taffy_id?).ok()?;
    let anchor = match parent.computed_style.display {
        DisplayValue::Flex | DisplayValue::InlineFlex => {
            let l = &parent_layout;
            let start = origin + l.border.left + l.padding.left;
            let end = origin + l.size.width - l.border.right - l.padding.right;
            let node = tree.get_live(node_id)?;
            match flex_inline_alignment(tree, parent, node) {
                Align::Start => StaticAnchor::Start(start),
                Align::End => StaticAnchor::End(end),
                Align::Center => StaticAnchor::Center((start + end) / 2.0),
            }
        }
        // A grid that is not the containing block aligns the box in its
        // content box (#1986, [`static_location_in_grid`]), so the room is
        // the one that alignment leaves, as in a flex container (Chrome 157).
        // (A grid that is the containing block sizes the box in its grid
        // area itself: [`fits_in_layout_parent_later`] passes no such box.)
        DisplayValue::Grid | DisplayValue::InlineGrid => {
            let l = &parent_layout;
            let start = origin + l.border.left + l.padding.left;
            let end = origin + l.size.width - l.border.right - l.padding.right;
            let own = tree
                .get_live(node_id)?
                .taffy_id
                .and_then(|t| tree.taffy.style(t).ok())
                .and_then(|s| s.justify_self);
            let items = parent
                .taffy_id
                .and_then(|t| tree.taffy.style(t).ok())
                .and_then(|s| s.justify_items);
            match grid_alignment(own.or(items)) {
                Align::Start => StaticAnchor::Start(start),
                Align::End => StaticAnchor::End(end),
                Align::Center => StaticAnchor::Center((start + end) / 2.0),
            }
        }
        _ => match inline_static_position(tree, node_id) {
            Some((x, _)) => StaticAnchor::Start(origin + x),
            // A block-level box is aligned in the block container's content
            // box by its `justify-self`, else the container's
            // `justify-items` (#2541; Taffy's `static_aligned_x`): the room
            // is the one that alignment leaves, from the content edge it is
            // aligned to (Chrome 157, the `abs_fit_*` rows in
            // `justify_direction_1995_tests.rs`). Not from Taffy's location
            // of the box, which an aligned box's own width moves.
            None => {
                let l = &parent_layout;
                let start = origin + l.border.left + l.padding.left;
                let end = origin + l.size.width - l.border.right - l.padding.right;
                match block_inline_alignment(tree, parent, tree.get_live(node_id)?) {
                    Align::Start => StaticAnchor::Start(start),
                    Align::End => StaticAnchor::End(end),
                    Align::Center => StaticAnchor::Center((start + end) / 2.0),
                }
            }
        },
    };
    Some(anchor)
}

/// Where a flex item lies on the inline axis: start, centre or end.
enum Align {
    Start,
    Center,
    End,
}

/// Which physical side of a block container's content box `node`, an
/// absolutely positioned child with both inline insets `auto`, is aligned to
/// (#2541): its `justify-self`, else `parent`'s `justify-items`, as Taffy's
/// block layout reads them (`BlockJustify::resolve`). `normal` and `stretch`
/// start it; the inline start is the right under `direction: rtl`, and
/// `self-start` / `self-end` follow the box's own direction.
fn block_inline_alignment(tree: &NodeTree, parent: &Node, node: &Node) -> Align {
    use taffy::AlignItemsKeyword as I;
    let style = |n: &Node| n.taffy_id.and_then(|t| tree.taffy.style(t).ok());
    let (Some(own), Some(container)) = (style(node), style(parent)) else {
        return Align::Start;
    };
    let rtl = container.direction == taffy::Direction::Rtl;
    let same = own.direction == container.direction;
    let to_end = match own
        .justify_self
        .or(container.justify_items)
        .map(|a| a.keyword)
    {
        Some(I::Center) => return Align::Center,
        Some(I::End | I::FlexEnd) => true,
        Some(I::SelfEnd) => same,
        Some(I::SelfStart) => !same,
        _ => false,
    };
    if to_end != rtl {
        Align::End
    } else {
        Align::Start
    }
}

/// How the flex container `parent` would place `node`, as its sole item, on
/// the inline (horizontal) axis — as Taffy's absolute layout places it
/// (`compute/flexbox.rs`), writing-mode left to right.
fn flex_inline_alignment(tree: &NodeTree, parent: &Node, node: &Node) -> Align {
    use taffy::{AlignContentKeyword as C, AlignItemsKeyword as I, FlexDirection, FlexWrap};
    let Some(ps) = parent.taffy_id.and_then(|t| tree.taffy.style(t).ok()) else {
        return Align::Start;
    };
    match ps.flex_direction {
        FlexDirection::Row | FlexDirection::RowReverse => {
            let reversed = ps.flex_direction == FlexDirection::RowReverse;
            match ps.justify_content.map(|j| j.keyword) {
                Some(C::Center | C::SpaceAround | C::SpaceEvenly) => Align::Center,
                Some(C::End) => Align::End,
                Some(C::Start) => Align::Start,
                Some(C::FlexEnd) if !reversed => Align::End,
                Some(C::FlexEnd) => Align::Start,
                _ if reversed => Align::End,
                _ => Align::Start,
            }
        }
        FlexDirection::Column | FlexDirection::ColumnReverse => {
            let reversed = ps.flex_wrap == FlexWrap::WrapReverse;
            let own = node
                .taffy_id
                .and_then(|t| tree.taffy.style(t).ok())
                .and_then(|s| s.align_self);
            match own.or(ps.align_items).map(|a| a.keyword) {
                Some(I::Center) => Align::Center,
                Some(I::End) => Align::End,
                Some(I::FlexEnd) if !reversed => Align::End,
                Some(I::FlexStart | I::Stretch) | None if reversed => Align::End,
                _ => Align::Start,
            }
        }
    }
}

/// Whether `ancestor` is on `node_id`'s box-tree parent chain.
fn is_box_ancestor(tree: &NodeTree, ancestor: RawNodeId, node_id: RawNodeId) -> bool {
    let mut current = RinchDocument::box_tree_parent(&tree.nodes, node_id);
    while let Some(id) = current {
        if id == ancestor {
            return true;
        }
        current = RinchDocument::box_tree_parent(&tree.nodes, id);
    }
    false
}

impl RinchDocument {
    /// The rect a flowed inline element (`<span>`, `<a>`, `<strong>`, which
    /// own no box of their own) is painted over: the union of its fragments
    /// in the lines of the inline formatting context that flows it — what
    /// `getBoundingClientRect()` answers for an inline (#1779). Each fragment
    /// is the element's own font's ascent and descent around the line's
    /// baseline and the extent of its content on the line, grown by the
    /// element's padding and border (which take room on the line, #1426) on
    /// the sides they close: the left of the first fragment and the right of
    /// the last, or for a right-to-left element the right of the first and
    /// the left of the last (#2616, as paint closes them);
    /// the union is pushed into window
    /// space through the host's painted transform, less the host's own
    /// scroll. Read from the measurement the lines keep when a positioned
    /// box hangs from the span (#631), else measured now, uncached.
    ///
    /// `None` when the element has no fragment in the lines it holds now: no
    /// lines yet, or a **split** inline (#513).
    pub(crate) fn inline_element_rect(
        &mut self,
        span_id: RawNodeId,
    ) -> Option<(f64, f64, f64, f64)> {
        let (font_cx, layout_cx) = (&mut self.font_cx, &mut self.layout_cx);
        let tree = &self.tree;
        let mut font = |style: &ComputedStyle| {
            tree.out_of_flow
                .inline_font_boxes
                .get_or_measure(tree.font_generation, style, || {
                    font_box(font_cx, layout_cx, style)
                })
        };
        inline_element_rect_with(tree, span_id, 1.0, &mut font)
    }

    /// Record in [`OutOfFlowState::inline_font_boxes`](crate::OutOfFlowState::inline_font_boxes) the font box of every inline
    /// element `inline` flows that it does not hold yet (#2257): what
    /// [`inline_element_painted_rect`] reads, from a shared borrow, to
    /// measure an element's fragments. Called where an IFC's lines are
    /// shaped. A lookup per inline element, and one probe shaped per font
    /// the document has not met.
    pub(crate) fn note_inline_font_boxes(
        tree: &NodeTree,
        font_cx: &mut parley::FontContext,
        layout_cx: &mut parley::LayoutContext<peniko::Brush>,
        inline: &crate::node::InlineLayout,
    ) {
        for &(id, _) in &inline.child_positions {
            let Some(node) = tree.get(id) else { continue };
            if !(node.is_element() && node.display_mode == crate::node::DisplayMode::Inline) {
                continue;
            }
            let style = &node.computed_style;
            tree.out_of_flow
                .inline_font_boxes
                .get_or_measure(tree.font_generation, style, || {
                    font_box(font_cx, layout_cx, style)
                });
        }
    }

    /// Measure, in the lines as they stand, every inline span an absolute box
    /// hangs from (#631) — the spans of the boxes the read-back placed and of
    /// the ancestor-resolved ones — and keep the answers beside the lines
    /// (`InlineLayout::span_fragments`), where [`ContainingBox::of`] reads
    /// them.
    ///
    /// Lines that still hold an answer for each of their spans are left
    /// alone, so a layout that rebuilt no such line costs a lookup per box.
    /// Lines that were rebuilt (they come back with no answers), or that a
    /// box newly hangs from a span of, are measured **once**, for all their
    /// spans together ([`measure_span_fragments`]): the cost is the context's
    /// size plus the spans' content, not their product
    /// (`abs_inline_measure_steps`).
    ///
    /// Called where lines are rebuilt and boxes placed after them: by
    /// `resolve_layout` after `build_ifc_layouts`, on its text-only path too.
    pub(crate) fn measure_inline_containing_blocks(&mut self) {
        let tree = &self.tree;
        let mut wanted: Vec<(RawNodeId, RawNodeId)> = Vec::new();
        let mut want = |kind: Option<OutOfFlowKind>| {
            if let Some(OutOfFlowKind::AncestorAbsolute(cb)) = kind
                && let Some(span) = tree.get_live(cb)
                && !generates_layout_box(span)
                && let Some(root) = span.ifc_root
            {
                wanted.push((root, cb));
            }
        };
        for &(_, kind) in &tree.out_of_flow.placed_absolutes {
            want(Some(kind));
        }
        // A box the read-back did not place (it is 0x0, or was never laid
        // out) is still asked about by the size check.
        for &id in &tree.out_of_flow.ancestor_absolutes {
            want(out_of_flow_kind(tree, id));
        }
        wanted.sort_unstable();
        wanted.dedup();

        let mut styles: Vec<(u64, (f32, f32))> = Vec::new();
        let mut at = 0;
        while at < wanted.len() {
            let root_id = wanted[at].0;
            let end = at + wanted[at..].iter().take_while(|w| w.0 == root_id).count();
            let spans: Vec<RawNodeId> = wanted[at..end].iter().map(|w| w.1).collect();
            at = end;
            let tree = &self.tree;
            let Some(inline) = tree.get(root_id).and_then(|n| n.text_layout.as_ref()) else {
                continue;
            };
            if spans.iter().all(|s| inline.span_fragments.contains_key(s)) {
                continue;
            }
            let (font_cx, layout_cx) = (&mut self.font_cx, &mut self.layout_cx);
            let mut font = |style: &ComputedStyle| {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                style.font_family.hash(&mut h);
                style.font_size.to_bits().hash(&mut h);
                style.font_weight.to_bits().hash(&mut h);
                (style.font_style as u8).hash(&mut h);
                let key = h.finish();
                if let Some(&(_, m)) = styles.iter().find(|(k, _)| *k == key) {
                    return m;
                }
                let m = font_box(font_cx, layout_cx, style);
                styles.push((key, m));
                m
            };
            let mut steps = 0;
            let measured = measure_span_fragments(tree, root_id, &spans, &mut font, &mut steps);
            tree.perf.bump(crate::perf::Counter::AbsInlineMeasures);
            tree.perf
                .add(crate::perf::Counter::AbsInlineMeasureSteps, steps);
            if let Some(inline) = self.tree.nodes[root_id].text_layout.as_mut() {
                inline.span_fragments = measured;
            }
        }
    }

    /// Bring every absolute box that is **shrunk to fit from its static
    /// position** (#1404; `OutOfFlowState::abs_static_fits`, the ones the read-back
    /// placed) into agreement with where that position is now: the box's
    /// room is what that position leaves of its containing block
    /// ([`static_anchor`]). Returns whether any Taffy style was
    /// rewritten; the caller then goes round — compute, read-back, lines.
    ///
    /// Called once the lines are built, because that is when the position is
    /// final: it may be a place in a line (#632, #634), and a box on the way
    /// to the containing block may be an atomic inline its own line has just
    /// placed. So the boxes the late writes moved are placed first
    /// ([`replace_all`]).
    ///
    /// The anchor is kept on the node (`Node::abs_static_anchor`), where every
    /// bake of the box reads it, so a layout in which it did not move
    /// rewrites nothing: one extra compute when such a box is first laid out
    /// away from its containing block's start edge, and one when it moves.
    /// A box resolved by Taffy itself carries a length from its parent's
    /// last layout, which is compared here every layout: one more compute
    /// per resize of that parent. A box's own width does not move its static
    /// position (an out-of-flow box sizes nothing above it), so one round
    /// settles it.
    ///
    /// One `is_empty` in a document with no such box.
    pub(crate) fn resolve_static_shrink_to_fit(&mut self) -> bool {
        if self.tree.out_of_flow.abs_static_fits.is_empty() {
            return false;
        }
        replace_all(&mut self.tree);
        let fits = std::mem::take(&mut self.tree.out_of_flow.abs_static_fits);
        self.tree
            .perf
            .add(crate::perf::Counter::AbsBoxesVisited, fits.len() as u64);
        let mut changed = false;
        for &(id, kind) in &fits {
            let statics = fits_from_static_position(&self.tree.nodes[id].computed_style);
            let anchor = if statics {
                match static_anchor(&mut self.tree, id, kind) {
                    Some(anchor) => anchor,
                    None => continue,
                }
            } else {
                StaticAnchor::EDGE
            };
            let node = &self.tree.nodes[id];
            let moved = !node.abs_static_anchor.same(anchor);
            // A box resolved against a block Taffy does not know is kept in
            // step with that block's size by the bake sites and
            // `resolve_ancestor_absolutes`, which read the offset: only a
            // move is this pass's. One Taffy resolves itself carries a size
            // baked from its parent's last layout, which this pass alone
            // checks against the size the compute just gave the parent.
            if kind.is_some() && !moved {
                continue;
            }
            let Some(taffy_id) = node.taffy_id else {
                continue;
            };
            // Neither has a size built from its computed values.
            if node.estimated_height.is_some() || node.taffy_style_owned_by_contents_splice() {
                continue;
            }
            self.tree.nodes[id].abs_static_anchor = anchor;
            let node = &self.tree.nodes[id];
            let Ok(current) = self.tree.taffy.style(taffy_id) else {
                continue;
            };
            let mut next = current.clone();
            unbake(&node.computed_style, false, &mut next);
            match kind {
                Some(kind) => {
                    let Some(cb) = ContainingBox::of(&self.tree, kind) else {
                        continue;
                    };
                    apply_out_of_flow_size_overrides(node, (cb.width, cb.height), &mut next);
                }
                None => fit_in_layout_parent(&self.tree, node, &mut next),
            }
            if next.size != current.size {
                let _ = self.tree.taffy.set_style(taffy_id, next);
                // The root compute does not reach a box inside an atomic
                // inline (#661).
                self.mark_atomic_inline_dirty(id);
                self.tree.perf.bump(crate::perf::Counter::TaffyStyleChanges);
                changed = true;
            }
        }
        self.tree.out_of_flow.abs_static_fits = fits;
        changed
    }

    /// Bring every absolute box whose containing block is a non-parent
    /// ancestor (#386) into agreement with that ancestor's size **as the
    /// compute that just ran left it**. Returns whether any Taffy style was
    /// rewritten — the caller re-runs the compute until this answers `false`
    /// (see `resolve_layout` and the module doc).
    ///
    /// Each box is compared, not assumed: the fields a bake writes are
    /// rebuilt from the computed values and the ancestor's padding box and
    /// the style written only where one differs, so a box a style site
    /// already baked correctly, and one whose size does not depend on its
    /// containing block at all, cost a compare and no compute. A box that
    /// **was** baked against an ancestor and no longer has one — an
    /// intermediate box became `display: contents`, or the hoisting changed —
    /// is put back the same way.
    ///
    /// Iterates [`OutOfFlowState::ancestor_absolutes`](crate::OutOfFlowState::ancestor_absolutes) and nothing else: a document
    /// whose absolute boxes are all Taffy's own answer pays one `is_empty`.
    ///
    /// With `inline_only`, only the boxes whose containing block is an
    /// inline span (#631) are looked at: the call `resolve_layout` makes
    /// after the lines are built, which is when such a block has the size
    /// this layout gives it. For those boxes, and only in that call, a block
    /// that cannot be measured (the span became a split inline) takes a bake
    /// back, so the box is Taffy's again.
    pub(crate) fn resolve_ancestor_absolutes(&mut self, inline_only: bool) -> bool {
        if self.tree.out_of_flow.ancestor_absolutes.is_empty() {
            return false;
        }
        let mut ids: Vec<RawNodeId> = self
            .tree
            .out_of_flow
            .ancestor_absolutes
            .iter()
            .copied()
            .collect();
        if inline_only {
            ids.retain(|&id| {
                has_inline_containing_block(&self.tree, out_of_flow_kind(&self.tree, id))
            });
        }
        self.tree
            .perf
            .add(crate::perf::Counter::AbsBoxesVisited, ids.len() as u64);
        let mut changed = false;
        // The fields a bake touches, rebuilt here per box; the rest of a
        // style is only cloned for a box that is actually rewritten.
        let mut next = taffy::Style::DEFAULT;
        for id in ids {
            let live = self
                .tree
                .nodes
                .get(id)
                .is_some_and(|n| n.box_position() == PositionValue::Absolute);
            if !live {
                // Freed, or no longer absolute: a superset entry to drop.
                self.tree.out_of_flow.ancestor_absolutes.remove(&id);
                if let Some(node) = self.tree.nodes.get_mut(id) {
                    node.abs_ancestor_recorded = false;
                    node.abs_ancestor_baked = false;
                }
                continue;
            }
            let node = &self.tree.nodes[id];
            let Some(taffy_id) = node.taffy_id else {
                continue;
            };
            // Neither has a size built from its computed values to compare.
            if node.estimated_height.is_some() || node.taffy_style_owned_by_contents_splice() {
                continue;
            }
            let kind = out_of_flow_kind(&self.tree, id);
            let was_baked = node.abs_ancestor_baked;
            let Ok(current) = self.tree.taffy.style(taffy_id) else {
                continue;
            };
            copy_baked_fields(&mut next, current);
            // Whether the box stays in the set although it carries no bake.
            let mut keep = false;
            let baked = match kind {
                Some(OutOfFlowKind::AncestorAbsolute(cb)) => {
                    match ContainingBox::of_ancestor(&self.tree, cb) {
                        Some(cb) => {
                            unbake(&node.computed_style, false, &mut next);
                            apply_out_of_flow_size_overrides(
                                node,
                                (cb.width, cb.height),
                                &mut next,
                            );
                            true
                        }
                        // The lines are built and the span has no box in
                        // them: a size baked from the box it had is stale.
                        None if inline_only && was_baked => {
                            unbake(&node.computed_style, true, &mut next);
                            keep = true;
                            false
                        }
                        None => continue,
                    }
                }
                // Baked against an ancestor it no longer resolves against.
                _ if was_baked => {
                    unbake(&node.computed_style, true, &mut next);
                    match kind {
                        Some(_) => {
                            let vp = self.tree.viewport;
                            apply_out_of_flow_size_overrides(
                                node,
                                (vp.width, vp.height),
                                &mut next,
                            );
                        }
                        // Taffy's own answer again, as a style site would
                        // have written it.
                        None => fit_in_layout_parent(&self.tree, node, &mut next),
                    }
                    false
                }
                // Neither ancestor-resolved nor carrying an ancestor's size:
                // nothing here is this pass's business any more.
                _ => {
                    self.tree.out_of_flow.ancestor_absolutes.remove(&id);
                    self.tree.nodes[id].abs_ancestor_recorded = false;
                    continue;
                }
            };
            let rewritten = (!same_baked_fields(&next, current)).then(|| {
                let mut full = current.clone();
                copy_baked_fields(&mut full, &next);
                full
            });
            let node = &mut self.tree.nodes[id];
            node.abs_ancestor_baked = baked;
            if !baked && !keep {
                node.abs_ancestor_recorded = false;
                self.tree.out_of_flow.ancestor_absolutes.remove(&id);
            }
            if let Some(full) = rewritten {
                let _ = self.tree.taffy.set_style(taffy_id, full);
                // The root compute does not reach a box inside an atomic
                // inline (#661).
                self.mark_atomic_inline_dirty(id);
                self.tree.perf.bump(crate::perf::Counter::TaffyStyleChanges);
                changed = true;
            }
        }
        changed
    }
}
