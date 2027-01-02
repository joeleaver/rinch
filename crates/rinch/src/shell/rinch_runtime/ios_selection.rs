//! Selecting text with a finger on iOS: when its edit menu opens, where the
//! selection's handles are, and what the app does for either.
//!
//! UIKit's side is `event_host::platform::ios` (`text_input`, `handles`); what
//! a tap or a drag means to the text is `RinchApp`'s (`app::touch_selection`).
//! The menu opens at the end of a turn, with the finger up: the text is laid
//! out then, and a menu opened under a finger goes with it.

use winit::event::{KeyEvent, Modifiers, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{KeyCode, ModifiersState, NamedKey};

use super::ios_typing::press;
use super::{RinchRuntime, ShellWindow, WindowRole};
use crate::app::touch_selection::{SelectionEnds, TextTap};
use crate::app::typing::TypingState;
use crate::app::{RinchApp, TextEditAction};
use crate::shell::event_host::platform::ios::handles::{self, HandleDrag};
use crate::shell::event_host::platform::ios::text_input::{self, Allowed, Ask};
use rinch_platform::{MouseButton, PlatformEvent};

/// A window's part in it.
#[derive(Default)]
pub(super) struct TextTouch {
    /// The menu is to open when the finger is up.
    menu_wanted: bool,
    /// The menu was open when the finger came down, and the same tap again
    /// only closes it.
    menu_was_up: bool,
    /// The text and the selection the open menu is for.
    menu_for: Option<TypingState>,
    /// A handle is being dragged.
    dragging: bool,
    /// How far the finger on the space bar is from the caret, which stands
    /// between letters only.
    ahead: (f32, f32),
}

/// The point of a tap, which the recogniser makes a press and a release.
pub(super) fn tap_in(events: &[PlatformEvent]) -> Option<(f32, f32)> {
    events.iter().find_map(|event| match event {
        PlatformEvent::MouseDown {
            x,
            y,
            button: MouseButton::Left,
        } => Some((*x, *y)),
        _ => None,
    })
}

impl ShellWindow {
    /// A finger came down.
    pub(super) fn note_finger_down(&mut self) {
        self.text_touch.menu_was_up = text_input::menu_is_up();
    }

    /// The tap was dispatched: see what it meant to the text.
    pub(super) fn finish_text_tap(&mut self, tap: Option<TextTap>) {
        let asked = tap.is_some_and(|tap| self.app.after_text_tap(tap));
        // A second tap closes the menu, but the tap that makes a word of a
        // caret opens it for the word.
        let again = self.text_touch.menu_was_up && self.app.taps_in_a_row() < 2;
        if asked && !again {
            self.text_touch.menu_wanted = true;
        }
    }

    /// `AppAction::ShowTextContextMenu`: a long press on text that the app has
    /// no menu of its own for.
    pub(super) fn open_text_menu(&mut self) {
        self.app.select_word_for_touch();
        if self.app.typing_state().is_some() {
            self.text_touch.menu_wanted = true;
            return;
        }
        // Read-only text has no keyboard, so no first responder for the
        // system's menu to be about: rinch's own.
        let Some(state) = self.app.text_edit_state() else {
            return;
        };
        let (x, y, _, height) = state.anchor;
        let (size, scale) = (self.window_size(), self.scale_factor());
        let (width, tall) = RinchApp::layout_viewport(size, scale);
        self.app.open_text_context_menu(x, y + height, width, tall);
    }

    /// Bring the menu and the handles in line with the field being typed
    /// into, or with there being none. Once the turn has laid out.
    pub(super) fn sync_text_touch(&mut self, field: Option<&TypingState>) {
        let Some(field) = field else {
            // `stop_typing` took both away.
            self.stop_handle_drag();
            self.text_touch = TextTouch::default();
            return;
        };
        let zoom = crate::zoom::current() as f32;
        let zoomed = |(x, y, w, h): (f32, f32, f32, f32)| (x * zoom, y * zoom, w, h * zoom);

        let ends = self.app.selection_ends();
        let held = handles::held();
        if !held {
            self.stop_handle_drag();
        }
        text_input::show_handles(ends.map(|ends| SelectionEnds {
            start: ends.start.map(zoomed),
            end: ends.end.map(zoomed),
        }));

        let up = text_input::menu_is_up();
        let wanted = self.text_touch.menu_wanted && !self.touch.is_down() && !held;
        let same = self.text_touch.menu_for.as_ref() == Some(field);
        if !field.knows_text {
            text_input::allow(Allowed::default());
            return;
        }
        // Everything but these is known of a field with nothing selected, and
        // measuring the anchor is not free.
        let state = (ends.is_some() || !field.selection.is_empty() || wanted || up)
            .then(|| self.app.text_edit_state())
            .flatten();
        let allowed = match &state {
            Some(state) => Allowed {
                cut: state.can_cut,
                copy: state.can_copy,
                paste: state.can_paste,
                select_all: state.can_select_all && !self.app.field_is_all_selected(),
            },
            None => Allowed {
                cut: false,
                copy: false,
                paste: cfg!(feature = "clipboard"),
                select_all: true,
            },
        };
        text_input::allow(allowed);
        let Some(state) = state else {
            return;
        };
        let anchor = {
            let (x, y, w, h) = state.anchor;
            (x * zoom, y * zoom, w * zoom, h * zoom)
        };
        if wanted {
            self.text_touch.menu_wanted = false;
            if allowed != Allowed::default() {
                self.text_touch.menu_for = Some(field.clone());
                text_input::show_menu(anchor);
            }
        } else if up && (!same || held) {
            text_input::hide_menu();
        } else if up {
            // Scrolled, or lifted clear of the keyboard.
            text_input::move_menu(anchor);
        }
    }

    fn stop_handle_drag(&mut self) {
        if std::mem::take(&mut self.text_touch.dragging) {
            self.app.end_handle_drag();
        }
    }

    fn drag_handle(&mut self, drag: HandleDrag) {
        let zoom = crate::zoom::current();
        let point = |(x, y): (f64, f64)| ((x / zoom) as f32, (y / zoom) as f32);
        match drag {
            HandleDrag::Began { at_start, caret } => {
                let (x, y) = point(caret);
                self.app.begin_handle_drag(at_start, x, y);
                self.text_touch.dragging = true;
            }
            HandleDrag::Moved(x, y) => {
                let (x, y) = point((x, y));
                let (size, scale) = (self.window_size(), self.scale_factor());
                self.app.drag_handle_to(x, y, size, scale);
            }
            HandleDrag::Ended => {
                self.stop_handle_drag();
                self.text_touch.menu_wanted = true;
            }
        }
        self.request_frame();
    }

    fn move_caret(&mut self, by: Option<(f64, f64)>) {
        let Some((x, y)) = by else {
            self.text_touch.ahead = (0.0, 0.0);
            return;
        };
        let zoom = crate::zoom::current() as f32;
        let ahead = self.text_touch.ahead;
        let by = (ahead.0 + x as f32 / zoom, ahead.1 + y as f32 / zoom);
        self.text_touch.ahead = self.app.move_caret_by(by);
        self.request_frame();
    }
}

impl RinchRuntime {
    /// Do what the menu, a handle, the space bar or an arrow asked for.
    pub(super) fn apply_text_ask(
        &mut self,
        role: WindowRole,
        ask: Ask,
        event_loop: &dyn ActiveEventLoop,
    ) {
        match ask {
            // `apply_typing`'s.
            Ask::Type(_) => {}
            Ask::Edit(action) => {
                let w = self.w(role);
                let actions = w.app.perform_text_edit(action);
                // As the system's own text views do: what can be done with
                // all of it comes next.
                w.text_touch.menu_wanted |=
                    action == TextEditAction::SelectAll && w.text_touch.menu_for.take().is_some();
                self.process_actions(role, actions, event_loop);
            }
            #[cfg(feature = "clipboard")]
            Ask::Paste { text, html } => {
                self.w(role).app.paste_given(text, html);
                self.w(role).request_frame();
            }
            Ask::Vertical { down, shift } => {
                let (code, named) = if down {
                    (KeyCode::ArrowDown, NamedKey::ArrowDown)
                } else {
                    (KeyCode::ArrowUp, NamedKey::ArrowUp)
                };
                let held = if shift {
                    ModifiersState::SHIFT
                } else {
                    ModifiersState::empty()
                };
                let modifiers = |state| {
                    WindowEvent::ModifiersChanged(Modifiers::new(state, Default::default()))
                };
                self.window_event_for(role, event_loop, modifiers(held));
                for event in press(code, named, None) {
                    self.key(role, event, event_loop);
                }
                self.window_event_for(role, event_loop, modifiers(ModifiersState::empty()));
            }
            Ask::Caret(by) => self.w(role).move_caret(by),
            Ask::Handle(drag) => self.w(role).drag_handle(drag),
        }
    }

    pub(super) fn key(
        &mut self,
        role: WindowRole,
        event: KeyEvent,
        event_loop: &dyn ActiveEventLoop,
    ) {
        let event = WindowEvent::KeyboardInput {
            device_id: None,
            event,
            is_synthetic: false,
        };
        self.window_event_for(role, event_loop, event);
    }
}
