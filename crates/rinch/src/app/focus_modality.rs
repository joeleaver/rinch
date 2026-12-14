//! `:focus-visible` on a focus a script moves (#2170).
//!
//! Chrome's rule: a script's `focus()` matches `:focus-visible` when the last
//! user interaction was the keyboard, and not after a pointer press. So a
//! menu whose arrow keys move the focus from item to item shows the
//! selection, and a button's click handler that focuses something shows no
//! ring. Tab and the other focus moves rinch makes itself set the ring their
//! own way (`focus_element`, the pointer path); this covers the requests a
//! handler parks (`NodeHandle::focus`, `focus_into`, a restore), applied by
//! `apply_focus_request`.

use super::RinchApp;
use rinch_platform::PlatformEvent;

impl RinchApp {
    /// Record whether the user last interacted through the keyboard (a key
    /// press) or the pointer (a button press). Other events change nothing.
    pub(super) fn note_input_modality(&mut self, event: &PlatformEvent) {
        match event {
            PlatformEvent::KeyDown { .. } => self.keyboard_modality = true,
            PlatformEvent::MouseDown { .. } => self.keyboard_modality = false,
            _ => {}
        }
    }

    /// After a script's focus move: the focused node shows the keyboard ring
    /// when the last interaction was the keyboard.
    pub(super) fn show_ring_after_script_focus(&mut self) {
        if !self.keyboard_modality {
            return;
        }
        let Some(doc) = &self.doc else { return };
        let mut d = doc.borrow_mut();
        if let Some(id) = d.tree.interaction.focused_node
            && d.set_focus_visible(id, true)
        {
            self.scene_dirty = true;
        }
    }
}
