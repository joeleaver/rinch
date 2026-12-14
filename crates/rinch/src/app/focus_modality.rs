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
    /// press) or the pointer (a button press). As in Chromium, a chord with
    /// Ctrl, Alt or Meta, and a modifier key alone, are not keyboard
    /// interaction. Other events change nothing.
    pub(super) fn note_input_modality(&mut self, event: &PlatformEvent) {
        match event {
            PlatformEvent::KeyDown {
                logical_key,
                modifiers,
                ..
            } => {
                let chord = modifiers.ctrl || modifiers.alt || modifiers.meta;
                let modifier_alone = matches!(
                    logical_key.as_deref(),
                    Some("Shift" | "Control" | "Alt" | "Meta" | "AltGraph" | "CapsLock")
                );
                if !chord && !modifier_alone {
                    self.keyboard_modality = true;
                }
            }
            PlatformEvent::MouseDown { .. } => self.keyboard_modality = false,
            _ => {}
        }
    }

    /// The focused node, before a script's focus request is applied.
    pub(super) fn focused_node(&self) -> Option<u64> {
        let doc = self.doc.as_ref()?;
        doc.borrow().tree.interaction.focused_node
    }

    /// After a script's focus request: a node it moved the focus to shows
    /// the keyboard ring when the last interaction was the keyboard. A
    /// request that left the focus where it was changes nothing (Chrome: a
    /// `focus()` on the focused element does nothing).
    pub(super) fn show_ring_after_script_focus(&mut self, before: Option<u64>) {
        if !self.keyboard_modality {
            return;
        }
        let Some(doc) = &self.doc else { return };
        let mut d = doc.borrow_mut();
        let Some(id) = d.tree.interaction.focused_node else {
            return;
        };
        if before == Some(id) {
            return;
        }
        if d.set_focus_visible(id, true) {
            self.scene_dirty = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rinch_core::dom::RenderScope;
    use rinch_platform::{KeyCode, KeyRepeat, Modifiers, MouseButton};

    fn key(key: KeyCode, logical: &str, modifiers: Modifiers) -> PlatformEvent {
        PlatformEvent::KeyDown {
            key,
            logical_key: Some(logical.to_string()),
            text: None,
            modifiers,
            repeat: KeyRepeat::Fresh,
        }
    }

    /// A key press is the keyboard; a modifier alone or a Ctrl/Alt/Meta chord
    /// is not; a button press is the pointer.
    #[test]
    fn which_presses_count_as_the_keyboard() {
        let mut app = RinchApp::new(|scope: &mut RenderScope| scope.create_element("div"));
        let none = Modifiers::default();
        for (event, after) in [
            (key(KeyCode::ShiftLeft, "Shift", none), false),
            (key(KeyCode::ControlLeft, "Control", none), false),
            (
                key(KeyCode::KeyC, "c", Modifiers { ctrl: true, ..none }),
                false,
            ),
            (
                key(KeyCode::KeyC, "c", Modifiers { alt: true, ..none }),
                false,
            ),
            (key(KeyCode::KeyC, "c", none), true),
            // Shift with a key is still the keyboard.
            (
                key(
                    KeyCode::KeyC,
                    "C",
                    Modifiers {
                        shift: true,
                        ..none
                    },
                ),
                true,
            ),
            (
                PlatformEvent::MouseDown {
                    x: 1.0,
                    y: 1.0,
                    button: MouseButton::Left,
                },
                false,
            ),
        ] {
            app.keyboard_modality = false;
            let before = format!("{event:?}");
            app.note_input_modality(&event);
            assert_eq!(app.keyboard_modality, after, "{before}");
        }
        // A modifier alone leaves a keyboard interaction standing.
        app.keyboard_modality = true;
        app.note_input_modality(&key(KeyCode::ShiftLeft, "Shift", none));
        assert!(app.keyboard_modality);
    }
}
