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
use rinch_platform::{Modifiers, PlatformEvent};

impl RinchApp {
    /// Record whether the user last interacted through the keyboard (a key
    /// press) or the pointer (a button press). Other events change nothing.
    pub(super) fn note_input_modality(&mut self, event: &PlatformEvent) {
        match event {
            PlatformEvent::KeyDown {
                logical_key,
                modifiers,
                ..
            } => {
                if counts_as_keyboard(logical_key.as_deref(), *modifiers) {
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

/// Whether a key press counts as keyboard interaction for a script focus's
/// ring: Chromium's rule (#3388).
///
/// Blink's `KeyboardEventManager::KeyEvent`
/// (`third_party/blink/renderer/core/input/keyboard_event_manager.cc`) calls
/// `Node::UpdateHadKeyboardEvent` for every keydown with no Ctrl, Alt or Meta
/// held, and `:focus-visible` matches a script's focus after a pointer focus
/// when `Document::HadKeyboardEvent` is set (`SelectorChecker::
/// MatchesFocusVisiblePseudoClass`). There is no list of ignored keys: Shift,
/// CapsLock, NumLock, ScrollLock, AltGraph, Fn and Hyper alone all count.
/// (The modifier-and-lock list there, `IsDomKeyForModifier`, gates user
/// activation, not this.) Control, Alt and Meta alone do not, because Chrome's
/// keydown of a modifier carries its own flag; they are named here as well, so
/// the rule does not depend on whether a backend reports a modifier's own
/// press with its flag set. `Super` (and the old `OS`) is the key Chrome
/// reports as Meta. Measured in Chrome 159 on Linux: after a click focus, a
/// script `focus()` matches `:focus-visible` after Shift, CapsLock, NumLock,
/// ScrollLock, AltGraph, Escape, Tab, F1, an arrow, ContextMenu or a letter
/// alone, and not after Control, Alt or Meta alone.
fn counts_as_keyboard(logical_key: Option<&str>, modifiers: Modifiers) -> bool {
    let chord = modifiers.ctrl || modifiers.alt || modifiers.meta;
    let chord_modifier = matches!(
        logical_key,
        Some("Control" | "Alt" | "Meta" | "Super" | "OS")
    );
    !chord && !chord_modifier
}

#[cfg(test)]
mod tests {
    use super::*;
    use rinch_core::dom::RenderScope;
    use rinch_platform::{KeyCode, KeyRepeat, MouseButton};

    fn key(key: KeyCode, logical: &str, modifiers: Modifiers) -> PlatformEvent {
        PlatformEvent::KeyDown {
            key,
            logical_key: Some(logical.to_string()),
            text: None,
            modifiers,
            repeat: KeyRepeat::Fresh,
        }
    }

    /// A key press is the keyboard, Shift and the lock keys alone included;
    /// Control, Alt or Meta alone, or a chord with one, is not; a button
    /// press is the pointer. The single keys are Chrome 159's measured
    /// answers (see `counts_as_keyboard`).
    #[test]
    fn which_presses_count_as_the_keyboard() {
        let mut app = RinchApp::new(|scope: &mut RenderScope| scope.create_element("div"));
        let none = Modifiers::default();
        let shift = Modifiers {
            shift: true,
            ..none
        };
        let mut cases = vec![
            (key(KeyCode::ControlLeft, "Control", none), false),
            (key(KeyCode::AltLeft, "Alt", none), false),
            (key(KeyCode::Other, "Meta", none), false),
            (key(KeyCode::Other, "Super", none), false),
            // A modifier's own press reported with its flag set.
            (
                key(
                    KeyCode::ControlLeft,
                    "Control",
                    Modifiers { ctrl: true, ..none },
                ),
                false,
            ),
            (
                key(KeyCode::KeyC, "c", Modifiers { ctrl: true, ..none }),
                false,
            ),
            (
                key(KeyCode::KeyC, "c", Modifiers { alt: true, ..none }),
                false,
            ),
            (
                key(KeyCode::KeyC, "c", Modifiers { meta: true, ..none }),
                false,
            ),
            (key(KeyCode::KeyC, "c", none), true),
            (key(KeyCode::KeyC, "C", shift), true),
            (key(KeyCode::ShiftLeft, "Shift", none), true),
            (key(KeyCode::ShiftLeft, "Shift", shift), true),
            (key(KeyCode::Escape, "Escape", none), true),
            (
                PlatformEvent::MouseDown {
                    x: 1.0,
                    y: 1.0,
                    button: MouseButton::Left,
                },
                false,
            ),
        ];
        for lock in [
            "CapsLock",
            "NumLock",
            "ScrollLock",
            "AltGraph",
            "Fn",
            "FnLock",
            "Hyper",
        ] {
            cases.push((key(KeyCode::Other, lock, none), true));
        }
        for (event, after) in cases {
            app.keyboard_modality = false;
            let before = format!("{event:?}");
            app.note_input_modality(&event);
            assert_eq!(app.keyboard_modality, after, "{before}");
        }
        // A chord leaves a keyboard interaction standing: it clears nothing.
        app.keyboard_modality = true;
        app.note_input_modality(&key(KeyCode::ControlLeft, "Control", none));
        assert!(app.keyboard_modality);
    }
}
