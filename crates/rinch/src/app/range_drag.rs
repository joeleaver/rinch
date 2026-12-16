//! A pointer on a native `<input type=range>`, as Chrome's slider takes it
//! (#3730; measured in Chrome 159):
//!
//! - A **primary press** on an enabled range moves its thumb's centre under
//!   the pointer and fires `oninput` (before the press's focus, as Chrome
//!   orders them), unless it lands on the thumb itself, which it grabs where
//!   it is. Either way it holds the pointer: the drag is the input's
//!   wherever the pointer goes, outside the input and the window included,
//!   and hover and `mouseleave` wait for the release, as for a scrollbar
//!   drag (`RinchApp::pointer_captured`).
//! - Each **move** sets the value under the pointer (the thumb's centre
//!   follows it, a grab's offset is not kept) and fires `oninput` when that
//!   changes the value.
//! - The **release** fires `onchange` once, when the value differs from the
//!   one before the press, or from the one a key committed during the drag
//!   (a step's own `onchange` moves the baseline): a drag that comes back to
//!   where it started fires none.
//! - Any button's press focuses the range (`resolve_click_focus`); only the
//!   primary one moves it. A disabled range takes neither.
//!
//! The geometry is rinch-dom's [`RangeTrack`]: the track is the content
//! box, the thumb Chrome's 16px square.

use rinch_dom::form_control::range_track::RangeTrack;
use rinch_dom::form_control::step::{StepRange, format_number, is_range_input};

use super::hit_testing::pointer_in_node;
use super::*;

/// A pointer drag on a range input: the input, and its value before the
/// press, which the release's `onchange` compares against.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RangeDrag {
    pub(crate) node: u64,
    pub(crate) start: f64,
}

/// What a pointer at `(x, y)` does to the range input `id`: its numbers, its
/// value now, and the value under the pointer (`None` on the thumb, when
/// `grab` asks). `None` when `id` is no live, enabled range input.
fn range_under(
    tree: &rinch_dom::NodeTree,
    id: u64,
    x: f32,
    y: f32,
    grab: bool,
) -> Option<(f64, Option<f64>)> {
    let node = tree.get(id).filter(|n| is_range_input(n))?;
    if RinchApp::node_is_disabled_in_tree(tree, id) {
        return None;
    }
    let range = StepRange::of(node)?;
    let current = range.range_value(node.attributes().get("value"));
    let track = RangeTrack::of(tree, node);
    let (lx, ly) = pointer_in_node(tree, id, x, y);
    if grab && track.thumb_contains(&range, current, lx, ly) {
        return Some((current, None));
    }
    Some((current, Some(track.value_at(&range, lx))))
}

impl RinchApp {
    /// A primary press at `(x, y)`: when it lands on an enabled range input,
    /// set the value under it (not on the thumb) and hold the pointer for the
    /// drag. Answers whether it did.
    pub(super) fn press_range_input(&mut self, x: f32, y: f32) -> bool {
        let Some(doc) = self.doc.clone() else {
            return false;
        };
        let (id, current, next) = {
            let d = doc.borrow();
            let Some(id) = self.shared_target(&d, x, y) else {
                return false;
            };
            let Some((current, next)) = range_under(&d.tree, id, x, y, true) else {
                return false;
            };
            (id, current, next)
        };
        self.range_drag = Some(RangeDrag {
            node: id,
            start: current,
        });
        if let Some(v) = next.filter(|&v| v != current) {
            self.write_range_value(id, v, false);
        }
        true
    }

    /// A pointer move while a range drag holds the pointer: set the value
    /// under it. Answers whether a drag held it. A drag whose input has gone
    /// (removed, disabled, no longer a range) ends here, with no `onchange`.
    pub(super) fn drag_range_to(&mut self, x: f32, y: f32) -> bool {
        let Some(id) = self.range_drag.as_ref().map(|r| r.node) else {
            return false;
        };
        let Some(doc) = self.doc.clone() else {
            return false;
        };
        let under = range_under(&doc.borrow().tree, id, x, y, false);
        match under {
            Some((current, Some(v))) => {
                if v != current {
                    self.write_range_value(id, v, false);
                }
            }
            _ => self.range_drag = None,
        }
        true
    }

    /// The release (or the cancel) of a range drag: `onchange` when the
    /// value moved since the press. Answers whether a drag was held.
    pub(super) fn release_range_drag(&mut self) -> bool {
        let Some(RangeDrag { node, start }) = self.range_drag.take() else {
            return false;
        };
        let Some(doc) = self.doc.clone() else {
            return true;
        };
        let change = {
            let d = doc.borrow();
            d.tree
                .get(node)
                .filter(|n| is_range_input(n))
                .and_then(|n| {
                    let value = StepRange::of(n)?.range_value(n.attributes().get("value"));
                    (value != start)
                        .then(|| Self::input_attr_handler_up(&d.tree, node, "data-onchange"))
                        .flatten()
                        .map(|hid| (hid, format_number(value)))
                })
        };
        if let Some((hid, value)) = change {
            events::dispatch_input_event(events::EventHandlerId(hid), value);
        }
        true
    }
}
