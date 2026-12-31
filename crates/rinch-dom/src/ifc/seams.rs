//! Unhung spaces and wrap seams: where a line may wrap between elements of different white-space
//! modes.

use super::*;

/// The preserved text of an inline formatting context whose spaces and tabs
/// do not hang at a soft wrap, as sorted, disjoint flat byte ranges.
#[derive(Default)]
pub(crate) struct UnhungSpaces {
    /// `pre` text (#1212): it wraps nowhere, so CSS Text 3 §4.1.3 hangs none
    /// of its spaces and a line ending in them is aligned with them.
    pub pre: Vec<std::ops::Range<usize>>,
    /// `break-spaces` text (#1043): its spaces never hang
    /// ([`LineUnit::breaks`]).
    pub breaking: Vec<std::ops::Range<usize>>,
    /// Text whose element does not wrap (`nowrap`, `pre`), filled only for
    /// an IFC holding edge boxes (#1426) or [`Self::seams`]: no soft wrap
    /// after it ([`LineUnit::wrap_after`]). Less the collapsible spaces of
    /// [`Self::space_breaks`], which are handed to parley as wrapping.
    pub nowrap: Vec<std::ops::Range<usize>>,
    /// The first space of each run of spaces that does not wrap but has a
    /// break opportunity before it (`IfcText::last_wraps`, #2238), as a
    /// sorted flat byte ([`LineUnit::break_before`]).
    pub space_breaks: Vec<usize>,
    /// Where `white-space` allows a soft wrap after a text node or an atomic
    /// inline, in a paragraph broken at a width that holds atomic inlines
    /// and some element that does not wrap (#1238); `None` otherwise, where
    /// parley's own rule around boxes is CSS's.
    pub seams: Option<WrapSeams>,
    /// [`Self::seams`] are for atomic inlines next to an element that does
    /// not wrap (#1238): always in force.
    pub box_seams: bool,
    /// [`Self::seams`] are for text that does not wrap followed right away
    /// by text of another element, where the element both are in wraps and
    /// the characters on either side have an opportunity between them
    /// ([`RinchDocument::nowrap_text_seams`], #2390): always in force, and
    /// every soft wrap is looked at again, since parley allows no break after
    /// text that does not wrap and so stops at an earlier opportunity.
    pub text_seams: bool,
    /// The paragraph holds a `pre` element's spaces and is broken at a
    /// width (#1243): [`Self::seams`] are filled, and in force when
    /// [`pre_seams_needed`] says so of parley's lines ([`Self::pre_seams`]).
    pub pre_candidate: bool,
    /// The paragraph takes [`Self::seams`] for a `pre` element's spaces
    /// (#1243): [`pre_seam`] and the rules only such a paragraph gets. Set
    /// by [`break_lines_hanging_spaces`] once parley has broken it.
    pub pre_seams: std::cell::Cell<bool>,
    /// Text whose element collapses its spaces (`normal`, `nowrap`,
    /// `pre-line`), filled only with [`Self::pre_seams`]
    /// ([`LineUnit::collapsible`]).
    pub collapsible: Vec<std::ops::Range<usize>>,
    /// Where a text node whose spaces collapsed away entirely stands, in an
    /// element the text before it closes into, as a sorted flat byte;
    /// filled only with [`Self::pre_candidate`]
    /// ([`RinchDocument::collapsed_after_close`], [`pre_seam`]).
    pub collapsed: Vec<usize>,
    /// The inline boxes among which empty elements stay with the content
    /// before them ([`IfcText::trailing_edges`], [`LineUnit::stays`]).
    pub trailing_edges: Vec<std::ops::Range<usize>>,
}

/// Whether `white-space` allows a soft wrap after each text node and each
/// atomic inline of an inline formatting context, given what follows it
/// (#1238).
///
/// parley 0.11.1 allows a break after every inline box and before one when
/// the character before it wraps, whatever the `white-space` around the
/// box. Chrome 155 (and css-text-3 §5) asks the white space of the element
/// the box or text is in — an inline-block's own `white-space` styles its
/// contents and plays no part — and, at an element's end, that of the
/// element it closes into: Chrome's line breaker computes the opportunity
/// after an item with the `white-space` in effect there, and again at each
/// close tag after it. So the opportunity after a leaf (a text node or a box)
/// is allowed when any element from the leaf's parent up to the nearest one
/// that also contains the next leaf wraps: `aa<span normal>[1][2][3]</span>cc`
/// in a `nowrap` root breaks after `[1]`, `[2]` and `[3]` but not between
/// `aa` and `[1]` (the root holds both). Only the edge of a leaf is decided
/// here; inside a text node the break is its element's, as parley has it.
///
/// A run of spaces is different (review of #1878): Chrome decides the
/// opportunity after it by the spaces' own `white-space`
/// ([`wrap_allowed_after`]), and the one before it by the items between it
/// and the content before it, element starts and ends included
/// (`IfcText::last_wraps`, [`UnhungSpaces::space_breaks`], #2238).
#[derive(Default)]
pub(crate) struct WrapSeams {
    /// The flat byte each text node's run ends at, ascending, and its seam.
    text_ends: Vec<(usize, Seam)>,
    /// Each atomic inline's id, ascending, and its seam.
    boxes: Vec<(u64, Seam)>,
}

/// What [`WrapSeams`] knows about the end of one leaf.
#[derive(Clone, Copy, Default)]
pub(crate) struct Seam {
    /// A soft wrap may follow the leaf.
    pub(super) wraps: bool,
    /// An element closes between this leaf and the next into one that does
    /// not wrap: `<span pre-wrap>aa  </span>` then a `pre` root's spaces.
    /// What makes the break between a wrapping run of spaces and a `pre`
    /// one an ordinary break ([`pre_seam`], #1243).
    pub(super) closes_into_nowrap: bool,
    /// Elements close between this leaf and the next, and none opens: the
    /// next leaf's element is a proper ancestor of this one's
    /// (`<span>dd</span>` then its parent's space; [`pre_seam`]).
    pub(super) closes: bool,
}

impl WrapSeams {
    /// The seams of an IFC whose text runs are `text_ranges` and whose
    /// inline boxes are `layout`'s.
    pub(crate) fn of(
        nodes: &crate::node_slab::NodeSlab,
        root_id: RawNodeId,
        text_ranges: &[crate::node::IfcTextRange],
        layout: &parley::Layout<Brush>,
    ) -> Self {
        // Every leaf in logical order: (flat byte, 0 = box / 1 = text, its
        // index), its node. A box at byte `i` comes before the text at `i`.
        let mut leaves: Vec<((usize, u8, usize), RawNodeId)> = text_ranges
            .iter()
            .enumerate()
            .filter(|(_, r)| r.flat_end > r.flat_start)
            .map(|(i, r)| ((r.flat_start, 1, i), r.node_id))
            .collect();
        for (i, b) in layout.inline_boxes().enumerate() {
            if !is_edge_box(b.id) && b.kind == parley::InlineBoxKind::InFlow {
                leaves.push(((b.index, 0, i), b.id as RawNodeId));
            }
        }
        leaves.sort_unstable_by_key(|(k, _)| *k);
        let mut seams = Self::default();
        for (i, &((_, kind, index), node)) in leaves.iter().enumerate() {
            let next = leaves.get(i + 1).map(|&(_, next)| next);
            let seam = Seam {
                wraps: next.is_none_or(|next| wraps_between(nodes, root_id, node, next)),
                closes_into_nowrap: next
                    .is_some_and(|next| closes_into_nowrap(nodes, root_id, node, next)),
                closes: next.is_some_and(|next| only_closes(nodes, root_id, node, next)),
            };
            if kind == 0 {
                seams.boxes.push((node, seam));
            } else {
                seams.text_ends.push((text_ranges[index].flat_end, seam));
            }
        }
        seams.boxes.sort_unstable_by_key(|&(id, _)| id);
        seams
    }

    /// The seam after the text run that ends at `byte`; `None` when no run
    /// ends there.
    pub(super) fn after_text(&self, byte: usize) -> Option<Seam> {
        let i = self.text_ends.partition_point(|&(b, _)| b < byte);
        self.text_ends
            .get(i)
            .filter(|&&(b, _)| b == byte)
            .map(|&(_, w)| w)
    }

    /// The seam after the atomic inline `id`.
    pub(super) fn after_box(&self, id: u64) -> Option<Seam> {
        let i = self.boxes.partition_point(|&(b, _)| b < id);
        self.boxes
            .get(i)
            .filter(|&&(b, _)| b == id)
            .map(|&(_, w)| w)
    }
}

/// Whether `next`'s parent element is a proper ancestor of `leaf`'s: elements
/// close between them and none opens ([`Seam::closes`]).
fn only_closes(
    nodes: &crate::node_slab::NodeSlab,
    root_id: RawNodeId,
    leaf: RawNodeId,
    next: RawNodeId,
) -> bool {
    let Some(target) = nodes.get_live(next).and_then(|n| n.parent) else {
        return false;
    };
    let mut el = nodes.get(leaf).and_then(|n| n.parent);
    if el == Some(target) {
        return false;
    }
    while let Some(id) = el {
        if id == target {
            return true;
        }
        if id == root_id {
            return false;
        }
        el = nodes.get(id).and_then(|n| n.parent);
    }
    false
}

/// Whether an element that closes between `leaf` and `next` — one from
/// `leaf`'s parent up to, not including, the nearest that also contains
/// `next` — closes into one that does not wrap
/// ([`Seam::closes_into_nowrap`]).
fn closes_into_nowrap(
    nodes: &crate::node_slab::NodeSlab,
    root_id: RawNodeId,
    leaf: RawNodeId,
    next: RawNodeId,
) -> bool {
    let contains_next = |el: RawNodeId| {
        std::iter::successors(Some(next), |&id| {
            (id != root_id)
                .then(|| nodes.get(id).and_then(|n| n.parent))
                .flatten()
        })
        .any(|id| id == el)
    };
    let mut el = nodes.get(leaf).and_then(|n| n.parent);
    while let Some(id) = el {
        if id == root_id || contains_next(id) {
            return false;
        }
        let Some(parent) = nodes.get(id).and_then(|n| n.parent) else {
            return false;
        };
        let Some(into) = nodes.get_live(parent) else {
            return false;
        };
        if RinchDocument::text_wrap_mode(&into.computed_style) != parley::style::TextWrapMode::Wrap
        {
            return true;
        }
        el = Some(parent);
    }
    false
}

/// Whether some element from `leaf`'s parent up to the nearest one that also
/// contains `next` — the IFC root at the most — wraps ([`WrapSeams`]).
pub(super) fn wraps_between(
    nodes: &crate::node_slab::NodeSlab,
    root_id: RawNodeId,
    leaf: RawNodeId,
    next: RawNodeId,
) -> bool {
    let contains_next = |el: RawNodeId| {
        let mut n = Some(next);
        while let Some(id) = n {
            if id == el {
                return true;
            }
            if id == root_id {
                return false;
            }
            n = nodes.get(id).and_then(|x| x.parent);
        }
        false
    };
    // A `display: contents` element has no box, and its `white-space` is
    // not the one in effect at an element's end there (Chrome 156, review of
    // #2258: `aa<span contents normal><span nowrap>dddd[1]</span></span>
    // ccc` in a `nowrap` root has no break after `[1]`).
    let mut el = nodes.get(leaf).and_then(|n| n.parent);
    while let Some(id) = el {
        let Some(node) = nodes.get(id) else {
            return true;
        };
        let contents = id != root_id
            && node.computed_style.display == crate::computed_style::values::DisplayValue::Contents;
        if contents {
            // Passed through: neither its `white-space` nor its holding the
            // next leaf decides (`<span contents nowrap>[1] [2]</span>` in a
            // `normal` root breaks between the boxes).
            el = node.parent;
            continue;
        }
        if RinchDocument::text_wrap_mode(&node.computed_style) == parley::style::TextWrapMode::Wrap
        {
            return true;
        }
        if id == root_id || contains_next(id) {
            return false;
        }
        el = node.parent;
    }
    true
}

impl UnhungSpaces {
    /// The seams in force: [`Self::box_seams`], [`Self::text_seams`], or
    /// [`Self::pre_seams`].
    pub(super) fn active_seams(&self) -> Option<&WrapSeams> {
        self.seams
            .as_ref()
            .filter(|_| self.box_seams || self.text_seams || self.pre_seams.get())
    }
}
