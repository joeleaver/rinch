//! Highlight boxes held back from their place in a stacking sequence until
//! the box whose content they highlight is painted (#2666).

use super::*;

/// A highlight box held back from its place in a stacking sequence until the
/// box whose content it highlights is painted (#2666,
/// [`rinch_core::dom::DomContent::set_highlight_owner`]): what
/// [`paint_sequence_entry`] would have drawn it with.
#[derive(Clone, Copy)]
pub(super) struct HeldHighlight {
    /// The stacking context whose sequence it was held from, which paints it
    /// at the end of that sequence if its owner never took it.
    root: RawNodeId,
    pub(super) owner: RawNodeId,
    pub(super) overlay: RawNodeId,
    pub(super) offset_x: f64,
    pub(super) offset_y: f64,
    pub(super) scale: f64,
    pub(super) transform: Affine,
}

thread_local! {
    /// The highlights held by the sequences being painted, in the order they
    /// were met. Almost always empty: one entry per editor selection rect.
    pub(super) static HELD_HIGHLIGHTS: RefCell<Vec<HeldHighlight>> = const { RefCell::new(Vec::new()) };
    /// The highlights painted this frame, kept so that a relative inline
    /// element's entry, painted after its IFC root, draws them again over its
    /// own background (#2819). Cleared with [`HELD_HIGHLIGHTS`].
    pub(super) static PAINTED_HIGHLIGHTS: RefCell<Vec<HeldHighlight>> = const { RefCell::new(Vec::new()) };
}

/// The highlight owner of `child`, an entry of a sequence, that will paint
/// it, if it has one: a live node the editor has not collapsed
/// (a collapsed block draws nothing, #2624). A `position: fixed` box is
/// painted in its place.
///
/// The owner is an id stored from outside the walk, so it is looked up with
/// its generation checked: an owner freed since (a block an edit replaced)
/// names nothing, and the box is painted in its place, never held for
/// whichever node took the slot (review of #2670).
fn owner_to_paint(tree: &NodeTree, child: &Node) -> Option<RawNodeId> {
    let owner = child.highlight_owner()?;
    let paints = child.box_position() != PositionValue::Fixed
        && tree
            .get(owner)
            .is_some_and(|o| o.estimated_height.is_none());
    paints.then_some(owner)
}

/// Hold `child`, an entry of `root`'s sequence, for its owner
/// ([`owner_to_paint`]) to paint. `true` when held.
pub(super) fn hold_highlight(
    tree: &NodeTree,
    root: RawNodeId,
    entry: &crate::stacking::PaintEntry,
    child: &Node,
    scale: f64,
    transform: Affine,
) -> bool {
    let Some(owner) = owner_to_paint(tree, child) else {
        return false;
    };
    HELD_HIGHLIGHTS.with(|h| {
        h.borrow_mut().push(HeldHighlight {
            root,
            owner,
            overlay: entry.node_id,
            offset_x: entry.offset_x,
            offset_y: entry.offset_y,
            scale,
            transform,
        })
    });
    true
}

/// Hold every highlight of `root`'s sequence before any entry is painted,
/// for a sequence with a negative layer: an inline element in that layer
/// paints its part of them (#3982), and may come before the highlight.
/// Whether any was held; those entries are [`is_held_highlight`] then, and are
/// not to be painted again.
#[inline(never)]
pub(super) fn hold_highlights_up_front(
    tree: &NodeTree,
    root: RawNodeId,
    order: &crate::stacking::PaintOrder,
    scale: f64,
    transform: Affine,
) -> bool {
    let mut any = false;
    for entry in order.iter() {
        if let Some(child) = tree.get(entry.node_id) {
            any |= hold_highlight(tree, root, entry, child, scale, transform);
        }
    }
    any
}

/// Whether [`hold_highlights_up_front`] held entry `id`.
pub(super) fn is_held_highlight(tree: &NodeTree, id: RawNodeId) -> bool {
    tree.get(id)
        .is_some_and(|child| owner_to_paint(tree, child).is_some())
}

/// Take the highlights `pick` names out of the held list: they are painted
/// now.
fn take_held_where(pick: impl Fn(&HeldHighlight) -> bool) -> Vec<HeldHighlight> {
    let taken: Vec<HeldHighlight> = HELD_HIGHLIGHTS.with(|h| {
        let mut held = h.borrow_mut();
        if held.is_empty() {
            return Vec::new();
        }
        held.extract_if(.., |e| pick(e)).collect()
    });
    if !taken.is_empty() {
        PAINTED_HIGHLIGHTS.with(|p| p.borrow_mut().extend_from_slice(&taken));
    }
    taken
}

/// The highlights held for `owner`'s content, taken to be painted: after its
/// backgrounds (an IFC root's inline ones too) and before its text.
pub(super) fn take_held(owner: RawNodeId) -> Vec<HeldHighlight> {
    take_held_where(|e| e.owner == owner)
}

/// The highlights held for `owner`'s content or painted with it this frame:
/// what an inline element of it draws in an entry of its own, before or after
/// `owner`'s lines.
pub(super) fn held_or_painted(owner: RawNodeId) -> Vec<HeldHighlight> {
    let mut found: Vec<HeldHighlight> = Vec::new();
    for list in [&PAINTED_HIGHLIGHTS, &HELD_HIGHLIGHTS] {
        list.with(|h| found.extend(h.borrow().iter().filter(|e| e.owner == owner)));
    }
    found
}

/// Paint what `root`'s sequence held and no owner painted (an owner culled,
/// or painted before the highlight was met): at the end of the sequence.
pub(super) fn flush_held_highlights(
    tree: &NodeTree,
    root: RawNodeId,
    painter: &mut dyn Painter,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<Brush>,
) {
    // Taken out of the list first: paint is reentrant.
    for e in take_held_where(|e| e.root == root) {
        paint_node(
            tree,
            e.overlay,
            painter,
            e.scale,
            e.offset_x,
            e.offset_y,
            font_cx,
            layout_cx,
            e.transform,
        );
    }
}
