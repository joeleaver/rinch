//! A press delivered again (`rinch_core::events::repeat_press`, #2170).
//!
//! A right press outside an open `ContextMenu` lands on its overlay, whose
//! handler closes the menu and asks for the press again, so that it reaches
//! what the overlay covered: Chrome re-opens a context menu at the new point,
//! on the new target. `RinchApp::handle_event` lays the document out without
//! the overlay and delivers the whole press once more.

use super::RinchApp;
use rinch_core::dom::DomTree;

impl RinchApp {
    /// Lay out what a press's handlers changed, before the press is delivered
    /// again: the layout pass of a frame, without its paint. Only a secondary
    /// (right or middle) press is repeated; a primary one twice would be a
    /// double click.
    pub(super) fn lay_out_for_repeated_press(&mut self, viewport_width: f32, viewport_height: f32) {
        let Some(doc) = self.doc.clone() else { return };
        {
            let mut d = doc.borrow_mut();
            let _ = d.take_dirty_nodes();
            d.resolve_layout(viewport_width, viewport_height);
        }
        self.after_layout(&doc, viewport_width, viewport_height);
        self.refresh_bounds_signals();
        // What a bounds subscriber wrote is laid out too, so the second hit
        // test sees the frame the user will see.
        self.settle_bounds_writes(viewport_width, viewport_height);
        // The layout emptied the dirty set the next frame would have painted
        // from.
        self.scene_dirty = true;
        // The press's hit was memoised against the tree as it was.
        self.hit_memo.set(None);
    }
}
