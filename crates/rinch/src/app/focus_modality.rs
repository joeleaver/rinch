//! `:focus-visible` on a focus a script moves (#2170).
//!
//! Chrome's rule: a script's `focus()` matches `:focus-visible` when the user
//! has pressed a key since the pointer last moved the focus, or when the last
//! focus the user moved was not the pointer's (below). So a menu whose arrow
//! keys move the focus from item to item shows the selection, and a button's
//! click handler that focuses something shows no ring. A key that counts
//! also rings the element that already has the focus
//! (`ring_focus_after_key`, #3749), since Blink evaluates the predicate below
//! live. Tab and the pointer path set the ring their own way
//! (`focus_element`, `PressFocus`; a press drops it only by moving the
//! focus, #3750); this
//! covers the requests a handler parks (`NodeHandle::focus`, `focus_into`, a
//! restore), applied by `apply_focus_request`, and the moves the runtime makes
//! for the app's code (`focus_element_by_script`: `focus_into`, `autofocus`,
//! a restore).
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
//! **The kind of the last focus the user moved counts too** (#3440). Blink's
//! `SelectorChecker::MatchesFocusVisiblePseudoClass`
//! (`third_party/blink/renderer/core/css/selector_checker.cc`) matches when
//! `!last_focus_from_mouse || had_keyboard_event` (besides text inputs, the
//! `focusVisible` option and the "always show focus" setting), where
//! `last_focus_from_mouse` is `Document::LastFocusType() == kMouse`.
//! `Document::SetFocusedElement` (`core/dom/document.cc`) sets that type only
//! when an element *gains* the focus, and only for a focus the user moved:
//! "Keep track of last focus from user interaction, ignoring focus from code
//! and other non-user internal interventions" skips `kNone` and `kScript`.
//! It starts as `kNone`. So a script focus shows the ring before the user
//! has moved the focus at all, and after Tab even when a later click only
//! blurred (a blur sets no type). rinch keeps it as [`LastUserFocus`]: the
//! pointer's settle (below) records `Pointer` when the pointer gives an
//! element the focus, and Tab (`handle_tab`) records `Keyboard`. Measured in
//! Chrome 159 on Linux, a script `focus()` on a button with no interaction,
//! after a click on a plain `<div>` only, or after Tab and then a click on
//! the `<div>`, shows the ring; after a click on a button and then on the
//! `<div>`, it does not.
//!
//! **`App::startup_focus_ring(false)`** is the escape hatch for an app that
//! focuses something as it starts and does not want that focus ringed: until
//! the user first moves the focus, a script focus then counts as though the
//! pointer had moved the last one, so only a key press lights the ring.
//!
//! **Text fields, `<select>` and editable content match on any focus**
//! (#3758): Blink's `MayTriggerVirtualKeyboard` term. rinch-dom answers it
//! from the focused element itself (`rinch_dom::node::matches_focus_visible`),
//! so nothing here sets the ring for them.
//!
//! Not modelled: a focus that leaves inside a press's dispatch by neither the
//! pointer nor a parked script focus (a handler removing the focused node,
//! which Chrome blurs with `kNone`): it is taken for the pointer's. Nor
//! Chrome's `focus({ focusVisible })` option, which rinch's `focus()` lacks.

use super::{FocusTarget, RinchApp};
use rinch_platform::{Modifiers, PlatformEvent};

/// What gave an element the focus the last time the user moved it: Blink's
/// `Document::LastFocusType`, which a script's focus and a blur leave alone
/// (#3440).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum LastUserFocus {
    /// The user has not moved the focus yet (Blink's initial `kNone`).
    #[default]
    None,
    /// A pointer press gave an element the focus (Blink's `kMouse`).
    Pointer,
    /// Tab gave an element the focus (Blink's `kForward` / `kBackward`).
    Keyboard,
}

thread_local! {
    /// The default for a new [`RinchApp`] on this thread:
    /// `App::startup_focus_ring` (`run` creates the window's app on the
    /// thread it is called on).
    static STARTUP_FOCUS_RING_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether a `RinchApp` created from now on, on this thread, rings a script's
/// focus made before the user first moves the focus
/// ([`App::startup_focus_ring`](crate::App::startup_focus_ring) calls this
/// before the window's app is created). On by default, as in Chrome.
pub fn set_startup_focus_ring_default(enabled: bool) {
    STARTUP_FOCUS_RING_OFF.set(!enabled);
}

/// The thread's default for a new app's `startup_focus_ring`.
pub(super) fn startup_focus_ring_default() -> bool {
    !STARTUP_FOCUS_RING_OFF.get()
}

impl RinchApp {
    /// Record a key press that counts as the keyboard, and ring the element
    /// that has the focus. The pointer ends the keyboard modality only by
    /// moving the focus, which the press's dispatch settles
    /// (`begin_pointer_press` and the rest below).
    pub(super) fn note_input_modality(&mut self, event: &PlatformEvent) {
        if let PlatformEvent::KeyDown {
            logical_key,
            modifiers,
            ..
        } = event
            && counts_as_keyboard(logical_key.as_deref(), *modifiers)
        {
            self.keyboard_modality = true;
            self.ring_focus_after_key();
        }
    }

    /// A key that counts as the keyboard rings the element that already has
    /// the focus (#3749). Blink evaluates `:focus-visible` live, and with
    /// `had_keyboard_event` set the focused element matches however it got
    /// the focus. Measured in Chrome 159 with trusted input: a clicked
    /// checkbox matches after Shift (its keydown alone), Space, an arrow, a
    /// letter, Escape or CapsLock, and not after Control, Alt or Meta alone
    /// or a chord with one; a clicked button matches after Shift, and keeps
    /// it through another press on it.
    ///
    /// Only an element the arbiter holds as a generic node or a `<select>`
    /// (`FocusTarget::Node` / `Select`) is ringed, and only while it is the
    /// DOM's focused node too. A text field needs nothing: Chrome matches it
    /// on any focus (`MayTriggerVirtualKeyboard`), which rinch-dom answers
    /// from the element itself (`rinch_dom::node::rings_on_any_focus`,
    /// #3758). The editor's container takes no `:focus` (#1126), and a press
    /// with nothing focusable on its chain leaves `:focus` on the plain node
    /// it hit, which takes no ring.
    fn ring_focus_after_key(&mut self) {
        let id = match self.focus_target {
            FocusTarget::Node(id) | FocusTarget::Select(id) => id,
            _ => return,
        };
        let Some(doc) = &self.doc else { return };
        let mut d = doc.borrow_mut();
        if d.tree.interaction.focused_node == Some(id) && d.set_focus_visible(id, true) {
            self.scene_dirty = true;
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
                // Blink records the type only when an element gains the
                // focus: a blur by the pointer leaves the last one standing.
                if now != FocusTarget::None {
                    self.last_user_focus = LastUserFocus::Pointer;
                }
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

    /// Tab gave `node` the keyboard focus (`handle_tab`): the last focus the
    /// user moved is the keyboard's. A Tab the arbiter refused changes
    /// nothing. Read from the arbiter, not the DOM's focused node, which an
    /// editor's claim does not set.
    pub(super) fn note_keyboard_focus(&mut self, node: u64) {
        let holds = match self.focus_target {
            FocusTarget::Input(id) | FocusTarget::Node(id) | FocusTarget::Select(id) => id == node,
            #[cfg(feature = "windowing")]
            FocusTarget::Editor(id) => id == node,
            FocusTarget::None | FocusTarget::Surface(_) => false,
        };
        if holds {
            self.last_user_focus = LastUserFocus::Keyboard;
        }
    }

    /// Whether a script's focus made now shows the ring: Blink's
    /// `!last_focus_from_mouse || had_keyboard_event`, with the app's
    /// [`startup_focus_ring`](Self::set_startup_focus_ring) choice for the
    /// time before the user first moves the focus.
    pub(crate) fn script_focus_shows_ring(&self) -> bool {
        self.keyboard_modality
            || match self.last_user_focus {
                LastUserFocus::Pointer => false,
                LastUserFocus::Keyboard => true,
                LastUserFocus::None => self.startup_focus_ring,
            }
    }

    /// Whether a script's focus made before the user first moves the focus
    /// shows the `:focus-visible` ring (on by default, as in Chrome; #3440).
    /// `false` treats that time as though the pointer had moved the last
    /// focus, so only a key press lights the ring until the user moves the
    /// focus. `App::startup_focus_ring` sets it for the app's windows; an
    /// embedder calls this through `app_mut()` before its first focus.
    pub fn set_startup_focus_ring(&mut self, enabled: bool) {
        self.startup_focus_ring = enabled;
    }

    /// Whether a script focus before the user's first focus move is ringed.
    /// See [`set_startup_focus_ring`](Self::set_startup_focus_ring).
    pub fn startup_focus_ring(&self) -> bool {
        self.startup_focus_ring
    }

    /// A focus request's [`FocusOptions`](rinch_core::dom::FocusOptions)
    /// (#3767), once the request has moved the focus. Chrome's
    /// `focus({ focusVisible })` forces `:focus-visible` for that focus only
    /// (`Interaction::focus_visible_forced`), and only when it moved the focus onto
    /// `node_id`: on the element that already had it, the call changes
    /// nothing (measured in Chrome 159). It leaves `keyboard_modality` and
    /// `last_user_focus` alone, so the next plain focus rings as before.
    pub(super) fn apply_focus_options(
        &mut self,
        before: Option<u64>,
        node_id: u64,
        options: rinch_core::dom::FocusOptions,
    ) {
        let Some(forced) = options.focus_visible_override() else {
            return;
        };
        let Some(doc) = &self.doc else { return };
        let mut d = doc.borrow_mut();
        if before == Some(node_id) || d.tree.interaction.focused_node != Some(node_id) {
            return;
        }
        if d.force_focus_visible(node_id, Some(forced)) {
            self.scene_dirty = true;
        }
    }

    /// The focused node, before a script's focus request is applied.
    pub(super) fn focused_node(&self) -> Option<u64> {
        let doc = self.doc.as_ref()?;
        doc.borrow().tree.interaction.focused_node
    }

    /// After a script's focus request: a node it moved the focus to shows
    /// the keyboard ring when [`Self::script_focus_shows_ring`] says so. A
    /// request that left the focus where it was changes nothing (Chrome: a
    /// `focus()` on the focused element does nothing).
    pub(super) fn show_ring_after_script_focus(&mut self, before: Option<u64>) {
        if !self.script_focus_shows_ring() {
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

    /// The pointer records its focus only when it gives an element the
    /// focus (#3440, Blink's `SetLastFocusType` inside the gain branch of
    /// `SetFocusedElement`): a blur by the pointer, a press that moves no
    /// focus, and a script's focus inside the dispatch leave the last one.
    #[test]
    fn the_pointer_records_its_focus_only_on_a_gain() {
        let mut app = RinchApp::new(|scope: &mut RenderScope| scope.create_element("div"));
        let press = |app: &mut RinchApp, from: FocusTarget, to: FocusTarget| {
            app.last_user_focus = LastUserFocus::Keyboard;
            app.focus_target = from;
            app.begin_pointer_press();
            app.focus_target = to;
            app.end_pointer_press();
            app.last_user_focus
        };
        let (none, five, six) = (
            FocusTarget::None,
            FocusTarget::Node(5),
            FocusTarget::Node(6),
        );
        assert_eq!(press(&mut app, none, five), LastUserFocus::Pointer);
        assert_eq!(press(&mut app, five, six), LastUserFocus::Pointer);
        assert_eq!(press(&mut app, five, none), LastUserFocus::Keyboard);
        assert_eq!(press(&mut app, five, five), LastUserFocus::Keyboard);

        app.last_user_focus = LastUserFocus::Keyboard;
        app.focus_target = FocusTarget::None;
        app.begin_pointer_press();
        app.settle_pointer_focus();
        app.focus_target = FocusTarget::Node(2);
        app.remark_pointer_focus();
        app.end_pointer_press();
        assert_eq!(
            app.last_user_focus,
            LastUserFocus::Keyboard,
            "a script's move"
        );
    }

    /// Tab records the keyboard's focus when the arbiter holds its target,
    /// whatever kind of claim it is: an editor's sets no DOM focus.
    #[test]
    fn tab_records_its_focus_when_the_arbiter_holds_it() {
        let mut app = RinchApp::new(|scope: &mut RenderScope| scope.create_element("div"));
        #[allow(unused_mut)]
        let mut targets = vec![
            FocusTarget::Node(5),
            FocusTarget::Input(5),
            FocusTarget::Select(5),
        ];
        #[cfg(feature = "windowing")]
        targets.push(FocusTarget::Editor(5));
        for target in targets {
            app.last_user_focus = LastUserFocus::Pointer;
            app.focus_target = target;
            app.note_keyboard_focus(5);
            assert_eq!(app.last_user_focus, LastUserFocus::Keyboard, "{target:?}");
        }
        for target in [FocusTarget::None, FocusTarget::Node(6)] {
            app.last_user_focus = LastUserFocus::Pointer;
            app.focus_target = target;
            app.note_keyboard_focus(5);
            assert_eq!(app.last_user_focus, LastUserFocus::Pointer, "{target:?}");
        }
    }
}
