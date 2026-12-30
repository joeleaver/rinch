//! Items' boxes along a list's axis: the spacing beside an item, and which
//! way a list runs (#3065, #3084).

use super::*;

/// A box in a list's padding-box frame, along its axis and across it.
#[derive(Clone, Copy)]
pub(super) struct AxisBox {
    pub(super) at: f32,
    pub(super) len: f32,
    pub(super) cross: f32,
    pub(super) cross_len: f32,
}

impl AxisBox {
    pub(super) fn of(b: &ElementBounds, axis: SortAxis) -> Self {
        match axis {
            SortAxis::Vertical => AxisBox {
                at: b.y,
                len: b.height,
                cross: b.x,
                cross_len: b.width,
            },
            SortAxis::Horizontal => AxisBox {
                at: b.x,
                len: b.width,
                cross: b.y,
                cross_len: b.height,
            },
        }
    }

    pub(super) fn place(self, axis: SortAxis) -> SlotPlace {
        match axis {
            SortAxis::Vertical => SlotPlace::At {
                x: self.cross,
                y: self.at,
                w: self.cross_len,
                h: self.len,
            },
            SortAxis::Horizontal => SlotPlace::At {
                x: self.at,
                y: self.cross,
                w: self.len,
                h: self.cross_len,
            },
        }
    }

    pub(super) fn same_line(&self, other: &AxisBox) -> bool {
        self.cross < other.cross + other.cross_len && other.cross < self.cross + self.cross_len
    }

    /// The room between this box's and `other`'s facing edges along the
    /// axis, whichever comes first: a right-to-left or reversed row has its
    /// next item at smaller coordinates, and measured one way only its
    /// spacing came out negative, so zero (#3065).
    pub(super) fn between(&self, other: &AxisBox) -> f32 {
        (other.at - (self.at + self.len)).max(self.at - (other.at + other.len))
    }
}

/// The list's spacing along its axis beside item `i` of `boxes` (`None` for
/// an item with no box): the room between its facing edges and a
/// neighbour's **on its line**, the next item's, else the previous one's. In
/// a wrapping row or a grid the next item in order can start the next line,
/// and measured against it the spacing took in the line's length (#3065).
/// An item alone on its line takes the first two neighbours that share one
/// anywhere in the list. Zero when none do, or `i` has no box.
pub(super) fn spacing_beside(boxes: &[Option<AxisBox>], i: usize) -> f32 {
    let Some(here) = boxes.get(i).copied().flatten() else {
        return 0.0;
    };
    let beside = |j: Option<usize>| {
        let other = boxes.get(j?).copied().flatten()?;
        here.same_line(&other).then(|| here.between(&other))
    };
    beside(Some(i + 1))
        .or_else(|| beside(i.checked_sub(1)))
        .or_else(|| {
            boxes.windows(2).find_map(|w| match (w[0], w[1]) {
                (Some(a), Some(b)) if a.same_line(&b) => Some(a.between(&b)),
                _ => None,
            })
        })
        .unwrap_or(0.0)
        .max(0.0)
}

/// The element that lays `cfg`'s items out: the nearest one holding the first
/// two. That is the list, or an element of the app's inside it. One item does
/// not tell its own wrapper from the items', so there it is the nearest flex
/// container from the item up to the list, else the list.
fn container_of(cfg: &ListConfig) -> NodeHandle {
    let list = cfg.node.node_id();
    let up = |node: &NodeHandle| {
        std::iter::successors(node.parent_node(), |n| n.parent_node())
            .take_while(|n| n.node_id() != list)
            .collect::<Vec<_>>()
    };
    let items = items_of(&cfg.node);
    let holds_items: Box<dyn Fn(&NodeHandle) -> bool> = match items.get(1) {
        Some((second, _)) => {
            let above = up(second);
            Box::new(move |n| above.iter().any(|a| a.node_id() == n.node_id()))
        }
        None => Box::new(|n| n.computed_flex_direction().is_some()),
    };
    items
        .first()
        .and_then(|(first, _)| up(first).into_iter().find(|n| holds_items(n)))
        .unwrap_or_else(|| cfg.node.clone())
}

/// Whether `cfg`'s items run toward larger coordinates along its axis: the
/// one answer for shifts, the slot, the pointer, the caret and the arrows.
///
/// From the computed style of what lays the items out, never from their
/// boxes: those are as of the last layout, and items that changed places
/// since (another person's edit during the drag) read as running the other
/// way. A column runs backward under `column-reverse`; a row under
/// `direction: rtl` or `row-reverse`, not both. A block, a grid or a line of
/// inline items has only `direction`, and a wrapped row's lines all run alike.
///
/// An element no style pass has reached (drawn since the last) answers as the
/// nearest styled one above it, whose `direction` it inherits. Forward where
/// the host reads no computed style.
pub(super) fn runs_forward(cfg: &ListConfig) -> bool {
    let mut in_list = true;
    let mut at = Some(container_of(cfg));
    while let Some(n) = at {
        if let Some(rtl) = n.computed_rtl() {
            // Above the list, a flex direction lays out the list, not items.
            let flex = n.computed_flex_direction().filter(|_| in_list);
            return match cfg.axis {
                SortAxis::Vertical => flex.as_deref() != Some("column-reverse"),
                SortAxis::Horizontal => rtl == (flex.as_deref() == Some("row-reverse")),
            };
        }
        in_list &= n.node_id() != cfg.node.node_id();
        at = n.parent_node();
    }
    true
}
