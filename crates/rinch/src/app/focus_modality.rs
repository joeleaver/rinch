//! `:focus-visible` on a focus a script moves (#2170).
//!
//! Chrome's rule: a script's `focus()` matches `:focus-visible` when the user
//! has pressed a key since the pointer last moved the focus. So a menu whose
//! arrow keys move the focus from item to item shows the selection, and a
//! button's click handler that focuses something shows no ring. Tab and the
//! other focus moves rinch makes itself set the ring their own way
//! (`focus_element`, the pointer path); this covers the requests a handler
//! parks (`NodeHandle::focus`, `focus_into`, a restore), applied by
//! `apply_focus_request`.
//!
//! **Only a press that moves the focus ends the keyboard modality** (#3429).
//! Blink clears `Document::HadKeyboardEvent` in `Element::SetFocused` when an
//! element's focus changes with `FocusType::kMouse`
//! (`third_party/blink/renderer/core/dom/element.cc`): a mouse press that
//! focuses an element, or blurs the focused one by landing on something that
//! takes no focus (`MouseEventManager::HandleMouseFocus` then sets the focus
//! to nothing, with `kMouse`). A press on the element that already has the
//! focus, on a non-focusable area while nothing is focused, or one whose
//! `mousedown` is prevented (`data-nofocus` here) changes no focus, and the
//! keyboard modality stands. Measured in Chrome 159 on Linux, a script
//! `focus()` on a button afterwards: a key, then a click on a plain `<div>`
//! with nothing focused, shows the ring; a click on a button, a key, then a
//! click on that button again, shows it; a click on a button, a key, then a
//! click on the `<div>` (which blurs the button) does not.
//!
//! The keyboard focus here is [`FocusTarget`], the element it puts the focus
//! on (a `<select>` whose popup is open or not is the same one), the arbiter's one owner of the
//! keyboard. A press or a release marks it as the dispatch begins
//! (`begin_pointer_press`); a script focus applied inside that dispatch (a
//! click handler's `focus()`) first settles what the pointer moved, then
//! marks the focus it set itself, so a handler's own move is never taken for
//! the pointer's; the dispatch settles once more as it ends.
//!
//! Not modelled: Chrome also shows the ring for a script focus when the last
//! focus the user moved was not the pointer's (`Document::LastFocusType`),
//! such as before any interaction or after Tab and a click that only blurred
//! (#3440). Nor a focus that leaves inside a press's dispatch by neither the
//! pointer nor a parked script focus (a handler removing the focused node,
//! which Chrome blurs with `kNone`): it is taken for the pointer's.

use super::{FocusTarget, RinchApp};
use rinch_platform::{Modifiers, PlatformEvent};

impl RinchApp {
    /// Record a key press that counts as the keyboard. The pointer ends the
    /// keyboard modality only by moving the focus, which the press's
    /// dispatch settles (`begin_pointer_press` and the rest below).
    pub(super) fn note_input_modality(&mut self, event: &PlatformEvent) {
        if let PlatformEvent::KeyDown {
            logical_key,
            modifiers,
            ..
        } = event
            && counts_as_keyboard(logical_key.as_deref(), *modifiers)
        {
            self.keyboard_modality = true;
        }
    }

    /// A pointer press or release is about to be dispatched: mark the
    /// keyboard focus it starts from.
    pub(super) fn begin_pointer_press(&mut self) {
        self.pointer_focus_mark = Some(focused_element(self.focus_target));
    }

    /// If the pointer moved the keyboard focus since the mark, the keyboard
    /// modality ends (Blink's `SetFocused` with `kMouse`). Outside a press's
    /// dispatch there is no mark, and nothing happens.
    pub(super) fn settle_pointer_focus(&mut self) {
        if let Some(mark) = self.pointer_focus_mark {
            let now = focused_element(self.focus_target);
            if mark != now {
                self.keyboard_modality = false;
            }
            self.pointer_focus_mark = Some(now);
        }
    }

    /// After a script focus inside a press's dispatch: the focus it set is
    /// the script's, so the mark moves to it.
    pub(super) fn remark_pointer_focus(&mut self) {
        if self.pointer_focus_mark.is_some() {
            self.pointer_focus_mark = Some(focused_element(self.focus_target));
        }
    }

    /// The press's dispatch is over: settle it, and drop the mark.
    pub(super) fn end_pointer_press(&mut self) {
        self.settle_pointer_focus();
        self.pointer_focus_mark = None;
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

/// The element a focus target puts the focus on: a `<select>` keeps it
/// whether its popup is open (`Select`) or not (`Node`), so opening or
/// closing the popup with the pointer moves no focus.
fn focused_element(target: FocusTarget) -> FocusTarget {
    match target {
        FocusTarget::Select(id) => FocusTarget::Node(id),
        other => other,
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
    use rinch_platform::{KeyCode, KeyRepeat};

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
    /// Control, Alt or Meta alone, or a chord with one, is not. The single
    /// keys are Chrome 159's measured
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

    /// A press's dispatch ends the keyboard modality only when the focus
    /// moved and the pointer moved it (#3429): opening or closing a
    /// focused `<select>`'s popup moves none, and a script focus inside
    /// the dispatch is the script's.
    #[test]
    fn what_a_press_dispatch_counts_as_the_pointer_moving_the_focus() {
        let mut app = RinchApp::new(|scope: &mut RenderScope| scope.create_element("div"));
        let press = |app: &mut RinchApp, from: FocusTarget, to: FocusTarget| {
            app.keyboard_modality = true;
            app.focus_target = from;
            app.begin_pointer_press();
            app.focus_target = to;
            app.end_pointer_press();
            assert_eq!(app.pointer_focus_mark, None);
            app.keyboard_modality
        };
        assert!(press(&mut app, FocusTarget::None, FocusTarget::None));
        assert!(press(&mut app, FocusTarget::Node(5), FocusTarget::Node(5)));
        assert!(press(
            &mut app,
            FocusTarget::Node(5),
            FocusTarget::Select(5)
        ));
        assert!(press(
            &mut app,
            FocusTarget::Select(5),
            FocusTarget::Node(5)
        ));
        assert!(!press(&mut app, FocusTarget::None, FocusTarget::Select(5)));
        assert!(!press(&mut app, FocusTarget::Node(5), FocusTarget::Node(6)));
        assert!(!press(&mut app, FocusTarget::Node(5), FocusTarget::None));

        // A script focus inside the dispatch (`apply_focus_request`'s
        // settle and re-mark around it) is not the pointer's.
        app.keyboard_modality = true;
        app.focus_target = FocusTarget::None;
        app.begin_pointer_press();
        app.settle_pointer_focus();
        app.focus_target = FocusTarget::Node(2);
        app.remark_pointer_focus();
        app.end_pointer_press();
        assert!(app.keyboard_modality, "a script's own move");
        // Outside a dispatch there is no mark, and a script focus is never
        // the pointer's.
        app.focus_target = FocusTarget::Node(3);
        app.settle_pointer_focus();
        app.remark_pointer_focus();
        assert!(app.keyboard_modality);
        assert_eq!(app.pointer_focus_mark, None);
    }
}
