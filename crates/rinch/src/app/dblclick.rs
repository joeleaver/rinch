//! `ondblclick` (issue #3341): the `dblclick` a browser fires after the second
//! `click` of a double click.
//!
//! winit reports presses and releases one at a time, with no click count, so
//! the count is rinch's own: the press arm of `handle_event` counts a press
//! within 500 ms and 5 px of the last one as the next of a run (the same count
//! that selects a word on a double press in text). A press whose count is 2
//! **arms** a double click with the element it pressed; that press's release
//! fires `data-ondblclick`, after the press's own `click` (which rinch runs on
//! the press, or on the release for a draggable whose drag never started), so
//! a handler sees `click`, `click`, `dblclick` in Chrome's order.
//!
//! The release fires it at the click's target, which in the DOM is the nearest
//! element containing both the pressed and the released element, then walks up
//! from there to the nearest live `data-ondblclick`, as `onclick`'s walk does.
//! If the pressed element has left the tree meanwhile (the first click's
//! handler discarded it, or detached it and kept the node), the released
//! element stands for both. A press of another button ends the run, so left,
//! right, left is no double click, and disarms an armed press: a right or
//! middle press made while the second left press is held means its release
//! fires nothing (#3362), as in Chrome (Firefox fires it; it counts each
//! button apart).
//!
//! A press that turned into a gesture is no click, so no double click either:
//! an element drag that started, a scrollbar-thumb drag, and a press the shell
//! cancelled or whose release it missed (`release_press_gestures` disarms).
//! The third press of a run counts 3 and arms nothing; the count then starts
//! over, so a fifth press is a double click again.

use super::*;

impl RinchApp {
    /// Arm (or disarm) a double click for a left press at `(x, y)`, once the
    /// press's click count is known.
    pub(super) fn arm_dblclick(&mut self, x: f32, y: f32) {
        self.dblclick_press = if self.click_count == 2 {
            self.move_target(x, y)
        } else {
            None
        };
    }

    /// Whether a left release now ends a press armed for a double click that
    /// is still a click: no element or scrollbar drag is running. Read before
    /// the release ends those gestures; disarms either way.
    pub(super) fn take_dblclick_press(&mut self) -> Option<u64> {
        let press = self.dblclick_press.take()?;
        if self.active_dnd.is_some() || self.scrollbar_drag.is_some() {
            return None;
        }
        Some(press)
    }

    /// Fire `data-ondblclick` for the left release at `(x, y)` that ended the
    /// armed press on `pressed` (from [`Self::take_dblclick_press`]).
    pub(super) fn dispatch_dblclick(
        &mut self,
        pressed: u64,
        (x, y): (f32, f32),
        (vp_w, vp_h): (f32, f32),
    ) {
        let Some(doc) = self.doc.clone() else {
            return;
        };
        let target = {
            let d = doc.borrow();
            let released = self.shared_target(&d, x, y);
            match released {
                // A pressed element the first click detached (`remove`, a
                // captured handle's branch) is still live but shares no
                // ancestor with the release: the released element stands in.
                Some(released) if d.tree.get(pressed).is_some() => {
                    common_inclusive_ancestor(&d.tree, pressed, released).or(Some(released))
                }
                Some(released) => Some(released),
                None => d.tree.get(pressed).map(|_| pressed),
            }
        };
        let Some(target) = target else {
            return;
        };
        self.dispatch_mouse_attr_at(
            "data-ondblclick",
            Some(target),
            x,
            y,
            events::MouseButton::Left,
            vp_w,
            vp_h,
        );
        // A handler may focus a field or select its text, as a click's may.
        self.drain_focus_requests(false);
        self.drain_pending_text_selection();
    }
}

/// The nearest node that is `a` or an ancestor of it and also `b` or an
/// ancestor of `b`, or `None` when they share no ancestor (two documents'
/// worth of overlay roots).
pub(super) fn common_inclusive_ancestor(tree: &rinch_dom::NodeTree, a: u64, b: u64) -> Option<u64> {
    let mut chain_a = Vec::new();
    let mut cur = Some(a);
    while let Some(id) = cur {
        chain_a.push(id);
        cur = tree.get(id).and_then(|n| n.parent);
    }
    let mut cur = Some(b);
    while let Some(id) = cur {
        if chain_a.contains(&id) {
            return Some(id);
        }
        cur = tree.get(id).and_then(|n| n.parent);
    }
    None
}
