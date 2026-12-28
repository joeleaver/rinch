//! Showing a file dialog for the window whose code asked (#3146).

use super::*;
use crate::dialogs::pending::{Parent, Ticket, WinitParent, modal};

impl RinchRuntime {
    /// Show `ticket`'s dialog parented to the window `to` is for, which
    /// ignores input until it closes (`dialogs::pending::modal`). With that
    /// window closed (or none open), unparented and modal to nothing.
    pub(super) fn show_file_dialog(&mut self, to: EventFor, ticket: &Ticket) {
        let Some(role) = self.role_for(to) else {
            ticket.show(None, None);
            return;
        };
        let window = self.w(role);
        let doc = window.app.doc_key();
        let parent = window.window.as_ref().map(|w| WinitParent(w.raw()));
        ticket.show(parent.as_ref().map(|p| p as &dyn Parent), Some(doc));
        // The event thread refuses the raw surfaces' presses from now on too,
        // and not only once this turn ends (#3893).
        self.raw_refuses_more(role);
    }

    /// Whether `role`'s window drops `event`: a file dialog it parented is
    /// open (`dialogs::pending::modal::drops`). Asked wherever the shell hands
    /// the window's app input.
    pub(super) fn file_dialog_holds(&mut self, role: WindowRole, event: &PlatformEvent) -> bool {
        modal::drops(self.w(role).app.doc_key(), event)
    }

    /// Whether `role`'s window drops its input now: asked where the shell
    /// judges an input before it makes the event [`Self::file_dialog_holds`]
    /// would drop (a press before light dismiss and the pressed pointers, a
    /// pinch, a key-down before the menu shortcuts).
    pub(super) fn file_dialog_holds_input(&mut self, role: WindowRole) -> bool {
        modal::is_open(self.w(role).app.doc_key())
    }
}

#[cfg(test)]
#[path = "file_dialogs_tests.rs"]
mod tests;
