//! Where a [`TestApp`]'s window requests arrive: the native events its app's
//! code sends, taken on the test's thread for the app whose window they are
//! for.

use super::*;

/// Where a [`TestApp`] takes the native events its app's code sends: the
/// requests for its window.
pub(super) struct Sink {
    /// The key of the app's document, once it is mounted (`0` before).
    pub(super) doc: Cell<u64>,
    /// Each event with the window it is for.
    pub(super) events: RefCell<Vec<(EventFor, RinchNativeEvent)>>,
    /// Every window this app's component opened, open or closed: its id and
    /// its document's key (`0` until it is made), so a request for one, or
    /// from its document's code, reaches this app and not another on the
    /// thread. A closed one's stays: a request for it is still this app's to
    /// record, and what its document's cleanups send as it closes is this
    /// app's (for its main window, as the shell takes a sender it no longer
    /// knows).
    pub(super) opened: RefCell<Vec<(u64, u64)>>,
    /// Mounting a child now: what the child's mount sends from its document
    /// (whose key `opened` has not got yet) is this app's.
    pub(super) opening: Cell<bool>,
    /// The file dialogs its code opened, open, since the test last took
    /// them.
    #[cfg(feature = "file-dialogs")]
    pub(super) dialogs: RefCell<Vec<file_dialogs::FileDialog>>,
}

impl Sink {
    /// Whether `doc` is this app's document or one of its children's.
    pub(super) fn has_doc(&self, doc: u64) -> bool {
        self.doc.get() == doc || self.opened.borrow().iter().any(|&(_, d)| d == doc)
    }

    /// Whether this app opened window `id`.
    pub(super) fn opened(&self, id: u64) -> bool {
        self.opened.borrow().iter().any(|&(i, _)| i == id)
    }
}

/// Whether a [`TestApp`] on this thread takes the window requests, for the
/// ones the desktop sends only while its event loop runs (a stored title's
/// `ApplyWindowTitle`).
pub(crate) fn captures() -> bool {
    SINKS
        .try_with(|sinks| !sinks.borrow().is_empty())
        .unwrap_or(false)
}

/// Whether a [`TestApp`] on this thread drives the windows, standing in a
/// Wayland compositor with layer shell (see
/// [Windows a component opens](self#windows-a-component-opens)): the shell's
/// own decisions that ask whether the layer shell is offered (a child's
/// largest size, from its layer surface and the output that names) take it
/// as offered here (#2836).
pub(crate) fn stands_in_layer_shell() -> bool {
    captures()
}

thread_local! {
    /// The live `TestApp`s of this thread, newest last.
    pub(super) static SINKS: RefCell<Vec<Rc<Sink>>> = const { RefCell::new(Vec::new()) };
}

/// Whether a [`TestApp`] is live on this thread: it then takes every native
/// event sent here ([`capture_native_event`]).
pub(crate) fn has_test_app() -> bool {
    SINKS
        .try_with(|sinks| !sinks.borrow().is_empty())
        .unwrap_or(false)
}

/// Take `event` for a [`TestApp`] on this thread, if one is live: the one
/// whose window it is for, else the newest. Answers the event back when there
/// is none, for the shell's queue. Called by `send_native_event_for`.
///
/// Whose window it is for: a sender's document is an app's own or one of its
/// children's (open or closed); a window named by id is one an app opened
/// (open or closed). Failing that, the app whose code is running: the
/// opener, for a window not made yet (its `OpenWindow`, or a request through
/// its handle before it is made), and the app whose code sent an event that
/// names no window (`rinch::exit`). Then the app mounting a child now (what
/// the child's mount sends before its document's key is known).
pub(crate) fn capture_native_event(
    to: EventFor,
    event: RinchNativeEvent,
) -> Option<RinchNativeEvent> {
    let running = rinch_core::current_dispatching_doc();
    let sink = SINKS
        .try_with(|sinks| {
            let sinks = sinks.borrow();
            let by_doc = |doc: u64| sinks.iter().rev().find(|s| s.has_doc(doc));
            let owner = match to {
                EventFor::Sender(Some(doc)) => by_doc(doc),
                EventFor::Window(id) => sinks.iter().rev().find(|s| s.opened(id)),
                EventFor::Sender(None) => None,
            };
            owner
                .or_else(|| running.and_then(by_doc))
                .or_else(|| sinks.iter().rev().find(|s| s.opening.get()))
                .or(sinks.last())
                .cloned()
        })
        .ok()
        .flatten();
    let Some(sink) = sink else {
        return Some(event);
    };
    match event {
        // A file dialog is the test's to answer, at once: it is never
        // shown.
        #[cfg(feature = "file-dialogs")]
        RinchNativeEvent::ShowFileDialog(ticket) => {
            let doc = match to {
                EventFor::Sender(doc) => doc,
                EventFor::Window(_) => None,
            };
            file_dialogs::capture(&sink, doc, ticket);
        }
        event => sink.events.borrow_mut().push((to, event)),
    }
    None
}
