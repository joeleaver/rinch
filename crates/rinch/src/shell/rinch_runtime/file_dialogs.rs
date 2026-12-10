//! Showing a file dialog for the window whose code asked (#3146).

use super::*;
use crate::dialogs::pending::{Parent, Ticket, WinitParent};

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
    }
}

#[cfg(test)]
#[path = "file_dialogs_tests.rs"]
mod tests;
