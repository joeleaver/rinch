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

/// Hold `child`, an entry of `root`'s sequence, for its highlight owner to
/// paint, if it has one that will: a live node the editor has not collapsed
/// (a collapsed block draws nothing, #2624). A `position: fixed` box is
/// painted in its place. `true` when held.
///
/// The owner is an id stored from outside the walk, so it is looked up with
/// its generation checked: an owner freed since (a block an edit replaced)
/// names nothing, and the box is painted in its place, never held for
/// whichever node took the slot (review of #2670).
pub(super) fn hold_highlight(
    tree: &NodeTree,
    root: RawNodeId,
    entry: &crate::stacking::PaintEntry,
    child: &Node,
    scale: f64,
    transform: Affine,
) -> bool {
    let Some(owner) = child.highlight_owner() else {
        return false;
    };
    if child.box_position() == PositionValue::Fixed
        || tree.get(owner).is_none_or(|o| o.estimated_height.is_some())
    {
        return false;
    }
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

/// Paint the highlights held for `pick`, taken out of the list first (paint
/// is reentrant: a highlight's own paint walks its subtree).
fn paint_held(
    tree: &NodeTree,
    pick: impl Fn(&HeldHighlight) -> bool,
    painter: &mut dyn Painter,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<Brush>,
) {
    let taken: Vec<HeldHighlight> = HELD_HIGHLIGHTS.with(|h| {
        let mut held = h.borrow_mut();
        if held.is_empty() {
            return Vec::new();
        }
        let mut taken = Vec::new();
        held.retain_mut(|e| {
            if pick(e) {
                taken.push(*e);
                false
            } else {
                true
            }
        });
        taken
    });
    if !taken.is_empty() {
        PAINTED_HIGHLIGHTS.with(|p| p.borrow_mut().extend_from_slice(&taken));
    }
    for e in taken {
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

/// Paint the highlights held for `owner`'s content: called after its
/// backgrounds (an IFC root's inline ones too) and before its text.
pub(super) fn paint_held_highlights(
    tree: &NodeTree,
    owner: RawNodeId,
    painter: &mut dyn Painter,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<Brush>,
) {
    paint_held(tree, |e| e.owner == owner, painter, font_cx, layout_cx);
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
    paint_held(tree, |e| e.root == root, painter, font_cx, layout_cx);
}
