//! The window gaining or losing the keyboard. Routed here from
//! `handle_event_inner`.

use super::event_dispatch::EventCx;
use super::*;

impl RinchApp {
    /// The window gained or lost the keyboard (`PlatformEvent::WindowFocus`).
    pub(super) fn on_window_focus(
        &mut self,
        focused: bool,
        cx: EventCx,
        actions: &mut Vec<AppAction>,
    ) {
        let EventCx { vp_w, vp_h, .. } = cx;
        // Modifiers a debug `mouse_down` is holding are released with
        // the keyboard, as a physical key would be: a window that lost
        // focus holds no key down, and the matching debug `mouse_up`
        // may never come.
        #[cfg(feature = "debug")]
        if !focused {
            if let Some(m) = self.debug_modifiers_to_restore.take() {
                self.modifiers = m;
            }
        }
        // Notify-and-retain (issue #147, decision 1): the in-document
        // claim survives an alt-tab — releasing it would fire
        // `data-onchange` on every window switch, a straight #226
        // regression — but a registered target is told, and told again
        // when the window comes back, so it can hide its caret and idle
        // its blink timer. `ime_state()` reports disabled meanwhile.
        // A window that lost focus may not be sent the release of a
        // drag in progress (issues #381, #1028: every gesture
        // `heal_missed_release` ends) — on Windows it goes to the
        // window that took focus. On X11/Wayland the implicit pointer
        // grab still delivers it, and a blur can be a transient
        // keyboard grab (a global hotkey, Alt+Tab) mid-drag: that
        // healthy drag is cancelled too. Accepted — a cancel, never a
        // wrong commit.
        if !focused && self.heal_missed_release(vp_w, vp_h, None) {
            actions.push(AppAction::RequestRedraw);
        }
        if self.window_focused != focused {
            self.window_focused = focused;
            if !focused {
                // A native menu closes when its window loses the
                // keyboard; so does the built-in text menu (#813). The
                // field's claim itself is kept, as below.
                self.close_text_context_menu();
                // So does a native `<select>`'s popup, in a browser as
                // on every desktop toolkit; the control keeps the
                // keyboard, as a closed one would (#1171). And a popup
                // built on a key entry (the `Select` component's list):
                // the claim is kept, so `notify_focus_moved` would see
                // focus still inside it and close nothing.
                if self.is_select_open() {
                    self.close_select_popup_returning_focus();
                }
                rinch_core::notify_window_blurred(self.doc_key());
                // The app-wide key listeners forget nothing here: the
                // release of a key held across the blur may come in
                // another of the app's windows, and goes to the
                // listeners that heard its press (#3062).
                // The matching `KeyUp` of anything held across the blur
                // goes to the window that took the keyboard, so the
                // Enter/Space activation latch (issue #228) would stay
                // armed and swallow the first press after we come back.
                // A window that lost focus holds no key down.
                //
                // Still load-bearing after #463, and only for a backend
                // that answers `KeyRepeat::Unknown` — one that reports
                // repeat needs no clearing at all, which is the point:
                // this heal is itself a second event, and a second
                // event can be swallowed too (a WM grab need not blur).
                self.node_activation_held = None;
            }
            if let FocusTarget::Node(id) = self.focus_target {
                let doc_key = self.doc_key();
                if focused {
                    crate::focus_registry::notify_focus_gained(doc_key, id);
                } else {
                    crate::focus_registry::notify_focus_lost(doc_key, id);
                }
            }
            self.scene_dirty = true;
            actions.push(AppAction::RequestRedraw);
        }
        // The element's own `blur` / `focus` (#2731), before the
        // window's state is published, so a reader of
        // `window_focused()` sees them done.
        self.fire_focus_events();
        // Last, so a reader of `window_focused` (#1770) runs after the
        // app's own blur handling above: keys released, menus closed,
        // the drag healed, key entries told.
        self.publish_window_state(crate::window::WindowFacts {
            focused: Some(focused),
            ..Default::default()
        });
    }
}
