//! The file dialogs an app under test opens, for the test to answer (#3146).
//!
//! A [`TestApp`] never opens a real dialog. What the app's code asks for
//! (`FilePicker::open`, `pick_file_async`, …) is taken here as the desktop
//! runtime would take it, with the window it was asked from ignoring input
//! until the test answers, and its event loop running meanwhile, as the
//! shell's does.

use std::path::{Path, PathBuf};

use super::{Sink, TestApp};
use crate::dialogs::FileDialogKind;
use crate::dialogs::pending::{Ticket, modal};
use crate::dialogs::request::{Answer, Request};

/// A file dialog the app under test opened, from
/// [`TestApp::take_file_dialogs`].
///
/// It is open until [`answer`](Self::answer)ed or
/// [`cancel`](Self::cancel)led; one dropped unanswered is cancelled. While it
/// is open, the window it was opened from ignores presses, moves, wheels, keys
/// going down and typed text, as a real one does. The answer reaches the app's
/// code in its next turn (the main-thread callback the shell would run): a
/// [`TestApp::settle`] (or any input) after answering delivers it.
#[derive(Debug)]
pub struct FileDialog {
    ticket: Ticket,
    request: Request,
    /// The document whose window it is modal to.
    doc: u64,
    open: bool,
}

impl FileDialog {
    /// A dialog for `ticket`, modal to `doc`'s window from now on.
    fn open(ticket: Ticket, doc: u64) -> Option<Self> {
        let request = ticket.request()?;
        modal::begin(doc);
        Some(Self {
            ticket,
            request,
            doc,
            open: true,
        })
    }

    /// Which dialog it is.
    pub fn kind(&self) -> FileDialogKind {
        self.request.kind
    }

    /// Its title, if the app gave one.
    pub fn title(&self) -> Option<&str> {
        self.request.title.as_deref()
    }

    /// The folder it opens in, if the app gave one.
    pub fn directory(&self) -> Option<&Path> {
        self.request.directory.as_deref()
    }

    /// The file name it suggests (a save dialog's), if the app gave one.
    pub fn file_name(&self) -> Option<&str> {
        self.request.file_name.as_deref()
    }

    /// Its filters, `(name, extensions)`, extensions without the dot.
    pub fn filters(&self) -> &[(String, Vec<String>)] {
        &self.request.filters
    }

    /// Close it with `paths` chosen (give one for a single-choice dialog).
    pub fn answer<P: Into<PathBuf>>(mut self, paths: impl IntoIterator<Item = P>) {
        self.close(Some(paths.into_iter().map(Into::into).collect()));
    }

    /// Close it with nothing chosen, as the user cancelling it.
    pub fn cancel(mut self) {
        self.close(None);
    }

    fn close(&mut self, answer: Answer) {
        if std::mem::take(&mut self.open) {
            self.ticket.answer(answer);
            modal::end(self.doc);
        }
    }
}

impl Drop for FileDialog {
    fn drop(&mut self) {
        self.close(None);
    }
}

/// Take a file dialog sent for document `doc` (`None`: the app's own window)
/// into `sink`, open.
pub(super) fn capture(sink: &Sink, doc: Option<u64>, ticket: Ticket) {
    let doc = doc.unwrap_or_else(|| sink.doc.get());
    if let Some(dialog) = FileDialog::open(ticket, doc) {
        sink.dialogs.borrow_mut().push(dialog);
    }
}

/// Whether `doc`'s window ignores `event` now: one of its file dialogs is
/// open, as the shell's `dispatch_event` decides.
pub(super) fn drops(doc: u64, event: &rinch_platform::PlatformEvent) -> bool {
    modal::drops(doc, event)
}

/// Whether `doc`'s window ignores a key going down now.
pub(super) fn holds_keys(doc: u64) -> bool {
    modal::is_open(doc)
}

impl TestApp {
    /// The file dialogs the app opened since this last ran, oldest first,
    /// each still open for the test to [answer](FileDialog::answer) or
    /// [cancel](FileDialog::cancel) (see [`FileDialog`]). Dialogs opened
    /// from a window the component opened are here too.
    pub fn take_file_dialogs(&mut self) -> Vec<FileDialog> {
        std::mem::take(&mut *self.sink.dialogs.borrow_mut())
    }
}
