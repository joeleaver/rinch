//! The file drags over the windows, answered on the event thread.
//!
//! A drag's source waits for no interface: it hears whether the drag is
//! accepted with its first position, may drop right after, and a drop nobody
//! has asked the data of is over at once. So the event thread accepts a file
//! drag and asks for its files as the events come, at the moments an app with
//! one thread does ([`OsFileDrag`]), and keeps what it learned until the
//! interface, which handles the same events later, asks
//! ([`HostLoop`](super::HostLoop)).
//!
//! [`OsFileDrag`]: crate::shell::os_file_drag::OsFileDrag

use winit::data_transfer::{DataTransferId, TypeHint};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, AsyncRequestSerial};
use winit::window::WindowId;

use crate::shell::os_file_drag::ACCEPTED_ACTIONS;

/// One `DragEntered`. The id alone does not say which: macOS gives a drag that
/// leaves a window and comes back, or goes on to another of the app's, the id
/// it had. Both threads see every one, in the same order, and count them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Entry {
    pub(super) id: DataTransferId,
    pub(super) nth: u64,
}

/// The drag the interface asks about.
#[derive(Clone, Copy, Debug)]
pub(super) enum Asked {
    /// The one whose events it handles.
    Entry(Entry),
    /// Another, by its id.
    Id(DataTransferId),
}

impl Asked {
    fn is(self, drag: &FileDrag) -> bool {
        match self {
            Self::Entry(entry) => entry == drag.entry,
            Self::Id(id) => id == drag.entry.id,
        }
    }
}

/// A file drag the interface has not asked the files of yet.
struct FileDrag {
    window: WindowId,
    entry: Entry,
    types: Vec<TypeHint>,
    request: Request,
}

/// The request for a drag's files.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Request {
    NotMade,
    Made(AsyncRequestSerial),
    /// It is made again at the drop.
    Failed,
}

#[derive(Default)]
pub(super) struct FileDrags {
    drags: Vec<FileDrag>,
    entered: u64,
}

impl FileDrags {
    /// `event` came for `window`: do what a file drag's source waits for.
    pub(super) fn window_event(
        &mut self,
        event_loop: &dyn ActiveEventLoop,
        window: WindowId,
        event: &WindowEvent,
    ) {
        match event {
            WindowEvent::DragEntered { id, position } => {
                self.entered(event_loop, window, *id);
                if position.is_some() {
                    self.request(event_loop, *id, false);
                }
            }
            WindowEvent::DragPosition { id, .. } => self.request(event_loop, *id, false),
            WindowEvent::DragDropped { id, .. } => self.request(event_loop, *id, true),
            _ => {}
        }
    }

    /// A new drag ends the one before it. That one stays while the interface
    /// has files to take for it, which it does when it gets to its events.
    fn entered(&mut self, event_loop: &dyn ActiveEventLoop, window: WindowId, id: DataTransferId) {
        self.entered += 1;
        self.drags
            .retain(|d| d.window != window || matches!(d.request, Request::Made(_)));
        let Ok(types) = types_of(event_loop, id) else {
            return;
        };
        if !types.contains(&TypeHint::UriList) {
            return;
        }
        if let Err(e) = event_loop.set_valid_dnd_actions(id, &ACCEPTED_ACTIONS) {
            tracing::warn!("could not accept a file drag: {e}");
        }
        self.drags.push(FileDrag {
            window,
            entry: Entry {
                id,
                nth: self.entered,
            },
            types,
            request: Request::NotMade,
        });
    }

    /// Ask for the files of drag `id`, the last that entered with it, unless that was done, or failed: then
    /// they are asked for again if the drag was `dropped`.
    fn request(&mut self, event_loop: &dyn ActiveEventLoop, id: DataTransferId, dropped: bool) {
        let Some(drag) = self.drags.iter_mut().rfind(|d| d.entry.id == id) else {
            return;
        };
        if drag.request == Request::NotMade || (dropped && drag.request == Request::Failed) {
            // Why it failed the interface hears when it asks itself.
            drag.request = event_loop
                .fetch_data_transfer(id, &TypeHint::UriList)
                .map_or(Request::Failed, Request::Made);
        }
    }

    /// `window` is gone, and with it whoever would ask.
    pub(super) fn window_gone(&mut self, window: WindowId) {
        self.drags.retain(|d| d.window != window);
    }

    /// The types a drag offers, if it is a file drag kept here. It may be
    /// over for winit.
    pub(super) fn types(&self, asked: Asked) -> Option<Vec<TypeHint>> {
        let drag = self.drags.iter().find(|d| asked.is(d))?;
        Some(drag.types.clone())
    }

    /// Whether a drag was accepted here.
    pub(super) fn accepted(&self, asked: Asked) -> bool {
        self.drags.iter().any(|d| asked.is(d))
    }

    /// The request made for a drag's files, for the interface, which asks for
    /// them once.
    pub(super) fn take_request(&mut self, asked: Asked) -> Option<AsyncRequestSerial> {
        let at = self.drags.iter().position(|d| asked.is(d))?;
        let Request::Made(serial) = self.drags[at].request else {
            return None;
        };
        self.drags.remove(at);
        Some(serial)
    }
}

/// The types transfer `id` offers, by their cross-platform hints.
pub(super) fn types_of(
    event_loop: &dyn ActiveEventLoop,
    id: DataTransferId,
) -> Result<Vec<TypeHint>, winit::error::TransferError> {
    let transfer = event_loop.data_transfer(id)?;
    let types = transfer.available_types();
    Ok(types.iter().filter_map(|t| t.hint()).collect())
}
