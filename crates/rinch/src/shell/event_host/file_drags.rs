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

use std::collections::VecDeque;

use winit::data_transfer::{DataTransferId, TypeHint};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, AsyncRequestSerial};

use crate::shell::os_file_drag::ACCEPTED_ACTIONS;

/// How many drags are kept: one the interface never asks about (it left
/// before it had a position) goes when this many came after it.
const KEPT: usize = 8;

/// A file drag the interface has not asked the files of yet.
struct FileDrag {
    id: DataTransferId,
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
    drags: VecDeque<FileDrag>,
}

impl FileDrags {
    /// `event` came for a window: do what a file drag's source waits for.
    pub(super) fn window_event(&mut self, event_loop: &dyn ActiveEventLoop, event: &WindowEvent) {
        match event {
            WindowEvent::DragEntered { id, position } => {
                self.entered(event_loop, *id);
                if position.is_some() {
                    self.request(event_loop, *id, false);
                }
            }
            WindowEvent::DragPosition { id, .. } => self.request(event_loop, *id, false),
            WindowEvent::DragDropped { id, .. } => self.request(event_loop, *id, true),
            _ => {}
        }
    }

    fn entered(&mut self, event_loop: &dyn ActiveEventLoop, id: DataTransferId) {
        let Ok(types) = types_of(event_loop, id) else {
            return;
        };
        if !types.contains(&TypeHint::UriList) {
            return;
        }
        if let Err(e) = event_loop.set_valid_dnd_actions(id, &ACCEPTED_ACTIONS) {
            tracing::warn!("could not accept a file drag: {e}");
        }
        self.drags.push_back(FileDrag {
            id,
            types,
            request: Request::NotMade,
        });
        if self.drags.len() > KEPT {
            self.drags.pop_front();
        }
    }

    /// Ask for the files of drag `id` unless that was done, or failed: then
    /// they are asked for again if the drag was `dropped`.
    fn request(&mut self, event_loop: &dyn ActiveEventLoop, id: DataTransferId, dropped: bool) {
        let Some(drag) = self.drags.iter_mut().find(|d| d.id == id) else {
            return;
        };
        if drag.request == Request::NotMade || (dropped && drag.request == Request::Failed) {
            // Why it failed the interface hears when it asks itself.
            drag.request = event_loop
                .fetch_data_transfer(id, &TypeHint::UriList)
                .map_or(Request::Failed, Request::Made);
        }
    }

    /// The types drag `id` offers, if it is a file drag kept here. It may be
    /// over for winit.
    pub(super) fn types(&self, id: DataTransferId) -> Option<Vec<TypeHint>> {
        let drag = self.drags.iter().find(|d| d.id == id)?;
        Some(drag.types.clone())
    }

    /// Whether drag `id` was accepted here.
    pub(super) fn accepted(&self, id: DataTransferId) -> bool {
        self.drags.iter().any(|d| d.id == id)
    }

    /// The request made for the files of drag `id`, for the interface, which
    /// asks for them once.
    pub(super) fn take_request(&mut self, id: DataTransferId) -> Option<AsyncRequestSerial> {
        let at = self.drags.iter().position(|d| d.id == id)?;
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
