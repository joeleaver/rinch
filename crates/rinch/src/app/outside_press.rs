//! Light dismiss on the desktop (`rinch_core::events::dispatch_outside_press`,
//! #2168): every press that reaches the document tells the overlays it landed
//! outside, before it is delivered.

use super::*;

impl RinchApp {
    /// Tell every overlay registered for an outside press whether the press
    /// at `(x, y)` landed outside its root; answers whether any acted on it
    /// (closed).
    ///
    /// An overlay that closes here gives the keyboard back to its opener on
    /// the way (`restore_focus`), which waits for a layout. That is applied
    /// now, before the press is delivered, so the press moves the focus last
    /// — onto what it landed on, or nowhere — as in a browser, where the
    /// popover's hide (and its focus restore) runs before the press's own
    /// focus move. Applied after the press, the restore would take the focus
    /// back to the dismissed popover's trigger from the field just clicked.
    pub(super) fn dispatch_outside_press(&mut self, x: f32, y: f32, vp_w: f32, vp_h: f32) -> bool {
        if rinch_core::events::outside_press_handler_count() == 0 {
            return false;
        }
        let target = self.doc.as_ref().and_then(|doc| {
            let d = doc.borrow();
            self.shared_target(&d, x, y)
        });
        let acted = rinch_core::events::dispatch_outside_press(
            self.doc_key(),
            target.map(rinch_core::dom::NodeId),
        );
        if acted == 0 {
            return false;
        }
        self.drain_focus_before_input(vp_w, vp_h);
        true
    }
}
