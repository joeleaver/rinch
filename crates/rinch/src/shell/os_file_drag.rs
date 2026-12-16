//! An OS file drag over the window, translated from winit's data transfer API
//! into rinch's file-drag events (#1962).
//!
//! Since winit 0.31.0-beta.3 a drag is a *data transfer*: `DragEntered` names
//! a transfer id and maybe a position, `DragPosition` moves it, `DragDropped`
//! and `DragLeft` end it, and the dragged data is fetched asynchronously
//! (`fetch_data_transfer`, answered by `DataTransferReceived`). The drag is
//! rejected unless the app accepts an action (`set_valid_dnd_actions`). rinch
//! wants file paths, so a drag counts only when it offers a URI list; it is
//! accepted as a copy, or a move when the source offers only that
//! ([`ACCEPTED_ACTIONS`]), and its URI list is fetched once a position is
//! known (X11 names the position only with the first `XdndPosition`, and asks
//! for the data with that position's timestamp).
//!
//! What the app is handed is unchanged from winit beta.2's path-carrying
//! events: a [`PlatformEvent::FileDragMoved`] at every position, a
//! [`PlatformEvent::FileHoverEnter`] per path once the paths are known, a
//! [`PlatformEvent::FileDropped`] with every path at the last position, and a
//! [`PlatformEvent::FileHoverCancelled`] for a drag that leaves, or that a new
//! drag replaces before it ended. A drop whose paths have not arrived yet is
//! handed over when they do; one whose paths do not arrive within
//! [`DROP_TIMEOUT`] (X11 logs a failed selection read and sends nothing), or
//! that a new drag's entry finds still waiting, ends as cancelled: the app
//! holds one drag's state, so the two never overlap.
//!
//! [`OsFileDrag`] is the state machine with no winit event loop in it: the
//! runtime feeds it the events (positions already logical) and carries out the
//! [`DragStep`]s it answers through a [`DragHost`] ([`run_steps`]).

use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use rinch_platform::PlatformEvent;
use winit::data_transfer::DataTransferId;
use winit::event_loop::{AsyncRequestSerial, DndAction};

/// The actions a file drag is accepted with, by preference: a copy, or a move
/// for a source that offers only that. The winit fork's Wayland drag and drop
/// accepted the same pair (`Copy | Move`, preferring `Copy`).
pub(crate) const ACCEPTED_ACTIONS: [DndAction; 2] = [DndAction::Copy, DndAction::Move];

/// How long a drop waits for its paths before it ends as cancelled.
pub(crate) const DROP_TIMEOUT: Duration = Duration::from_secs(3);

/// What the runtime does for an [`OsFileDrag`] answer, in order.
#[derive(Debug)]
pub(crate) enum DragStep {
    /// Accept the drag ([`ACCEPTED_ACTIONS`]).
    Accept(DataTransferId),
    /// Ask for the drag's URI list and report how it went with
    /// [`OsFileDrag::fetch_started`].
    Fetch(DataTransferId),
    /// Hand the app this event.
    Emit(PlatformEvent),
    /// Log this (once per drag at most).
    Warn(String),
}

/// The fetch of a drag's URI list.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Fetch {
    /// Not asked for yet: no position known.
    NotStarted,
    /// The request failed; not asked again until the drop.
    Failed,
    /// Asked for; the answer carries this serial.
    Pending(AsyncRequestSerial),
    /// Answered.
    Done,
}

/// One OS file drag: the one hovering, or a drop waiting for its paths.
#[derive(Debug)]
struct Drag {
    id: DataTransferId,
    /// The last position, logical px.
    position: Option<(f64, f64)>,
    fetch: Fetch,
    /// The paths, once the URI list has been read.
    paths: Option<Vec<PathBuf>>,
    /// When a dropped drag stops waiting for its paths.
    deadline: Option<Instant>,
    /// A warning has been logged for this drag.
    warned: bool,
}

impl Drag {
    fn new(id: DataTransferId) -> Self {
        Self {
            id,
            position: None,
            fetch: Fetch::NotStarted,
            paths: None,
            deadline: None,
            warned: false,
        }
    }

    fn position(&self) -> (f64, f64) {
        self.position.unwrap_or_default()
    }

    /// A warning, if this drag has had none yet.
    fn warn(&mut self, message: String) -> Option<DragStep> {
        (!std::mem::replace(&mut self.warned, true)).then_some(DragStep::Warn(message))
    }
}

/// The OS file drags over the window: at most one hovering, and the drops
/// still waiting for their paths.
#[derive(Debug, Default)]
pub(crate) struct OsFileDrag {
    hover: Option<Drag>,
    drops: Vec<Drag>,
}

impl OsFileDrag {
    /// `DragEntered`. `has_uri_list`: the transfer offers a URI list. A drag
    /// without one (text, an image's bytes) is not a file drag and is left
    /// rejected; its later events are ignored. Either way it ends, with one
    /// `FileHoverCancelled`, the drag the app still holds: the one hovering
    /// (whose end never came), and any drop still waiting for its paths,
    /// which is discarded with a warning. The app has one file-drag slot
    /// (its drop caret, hover target, picture claim): a drop handed over
    /// while the new drag hovers would land at the new drag's caret and end
    /// it, and the new drag would start with the old one's state.
    pub(crate) fn entered(
        &mut self,
        id: DataTransferId,
        position: Option<(f64, f64)>,
        has_uri_list: bool,
    ) -> Vec<DragStep> {
        let mut steps = Vec::new();
        let hovering = self.hover.take().is_some();
        if !self.drops.is_empty() {
            let n = self.drops.len();
            self.drops.clear();
            steps.push(DragStep::Warn(format!(
                "a new drag entered before {n} file drop(s) had their paths; the drop is \
                 cancelled"
            )));
        }
        if hovering || !steps.is_empty() {
            steps.push(DragStep::Emit(PlatformEvent::FileHoverCancelled));
        }
        if !has_uri_list {
            return steps;
        }
        self.hover = Some(Drag::new(id));
        steps.push(DragStep::Accept(id));
        if let Some(position) = position {
            steps.extend(self.moved(id, position));
        }
        steps
    }

    /// `DragPosition`.
    pub(crate) fn moved(&mut self, id: DataTransferId, position: (f64, f64)) -> Vec<DragStep> {
        let Some(drag) = self.hover.as_mut().filter(|d| d.id == id) else {
            return Vec::new();
        };
        drag.position = Some(position);
        let mut steps = Vec::new();
        if drag.fetch == Fetch::NotStarted {
            steps.push(DragStep::Fetch(id));
        }
        steps.push(DragStep::Emit(PlatformEvent::FileDragMoved { position }));
        steps
    }

    /// The runtime asked for the URI list ([`DragStep::Fetch`]): the request's
    /// serial, or why it failed. A hovering drag whose request failed hovers on
    /// path-less and asks again at its drop; a drop whose request failed ends
    /// with no paths.
    pub(crate) fn fetch_started(
        &mut self,
        id: DataTransferId,
        serial: Result<AsyncRequestSerial, String>,
    ) -> Vec<DragStep> {
        if let Some(drag) = self.hover.as_mut().filter(|d| d.id == id) {
            return match serial {
                Ok(serial) => {
                    drag.fetch = Fetch::Pending(serial);
                    Vec::new()
                }
                Err(e) => {
                    drag.fetch = Fetch::Failed;
                    drag.warn(format!("could not read a file drag's paths: {e}"))
                        .into_iter()
                        .collect()
                }
            };
        }
        let Some(at) = self.drops.iter().position(|d| d.id == id) else {
            return Vec::new();
        };
        match serial {
            Ok(serial) => {
                self.drops[at].fetch = Fetch::Pending(serial);
                Vec::new()
            }
            Err(e) => {
                let mut drag = self.drops.remove(at);
                let mut steps: Vec<DragStep> = drag
                    .warn(format!("could not read a file drop's paths: {e}"))
                    .into_iter()
                    .collect();
                steps.push(DragStep::Emit(PlatformEvent::FileDropped {
                    paths: Vec::new(),
                    position: drag.position(),
                }));
                steps
            }
        }
    }

    /// `DataTransferReceived` for request `serial` of transfer `id`: `uris` is
    /// the URI list read (`None` while it would block; it comes again with the
    /// next `DataTransferReceived`), or an empty list when it cannot be read
    /// ([`uris_from`]).
    pub(crate) fn received(
        &mut self,
        id: DataTransferId,
        serial: AsyncRequestSerial,
        uris: Option<Vec<String>>,
    ) -> Vec<DragStep> {
        let answers = |d: &Drag| d.id == id && d.fetch == Fetch::Pending(serial);
        let Some(uris) = uris else {
            return Vec::new();
        };
        let paths: Vec<PathBuf> = uris
            .iter()
            .filter_map(|uri| file_uri_to_path(uri))
            .collect();
        if let Some(drag) = self.hover.as_mut().filter(|d| answers(d)) {
            drag.fetch = Fetch::Done;
            let position = drag.position();
            let steps = paths
                .iter()
                .map(|path| {
                    DragStep::Emit(PlatformEvent::FileHoverEnter {
                        path: path.clone(),
                        position,
                    })
                })
                .collect();
            drag.paths = Some(paths);
            return steps;
        }
        let Some(at) = self.drops.iter().position(answers) else {
            return Vec::new();
        };
        let drag = self.drops.remove(at);
        vec![DragStep::Emit(PlatformEvent::FileDropped {
            paths,
            position: drag.position(),
        })]
    }

    /// `DragDropped` at `now`: the drop, at once if the paths are known, else
    /// when they arrive (asking for them now if nothing is asking), within
    /// [`DROP_TIMEOUT`].
    pub(crate) fn dropped(&mut self, id: DataTransferId, now: Instant) -> Vec<DragStep> {
        if self.hover.as_ref().is_none_or(|d| d.id != id) {
            return Vec::new();
        }
        let mut drag = self.hover.take().expect("checked above");
        if let Some(paths) = drag.paths.take() {
            return vec![DragStep::Emit(PlatformEvent::FileDropped {
                paths,
                position: drag.position(),
            })];
        }
        drag.deadline = Some(now + DROP_TIMEOUT);
        let ask = matches!(drag.fetch, Fetch::NotStarted | Fetch::Failed);
        self.drops.push(drag);
        if ask {
            vec![DragStep::Fetch(id)]
        } else {
            Vec::new()
        }
    }

    /// `DragLeft` for transfer `id`: the hovering drag left the window, or was
    /// cancelled. A leave naming another transfer, or a drop waiting for its
    /// paths, changes nothing.
    pub(crate) fn left(&mut self, id: DataTransferId) -> Vec<DragStep> {
        if self.hover.as_ref().is_some_and(|d| d.id == id) {
            self.hover = None;
            return vec![DragStep::Emit(PlatformEvent::FileHoverCancelled)];
        }
        Vec::new()
    }

    /// When the next waiting drop gives up ([`Self::expire`]).
    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        self.drops.iter().filter_map(|d| d.deadline).min()
    }

    /// End every drop whose paths have not come by `now`: it is cancelled
    /// (the drop caret and the hover target go). No drag hovers while a drop
    /// waits: a new drag's entry ends the waiting drops ([`Self::entered`]).
    pub(crate) fn expire(&mut self, now: Instant) -> Vec<DragStep> {
        let mut steps = Vec::new();
        let mut i = 0;
        while i < self.drops.len() {
            if self.drops[i].deadline.is_some_and(|at| at <= now) {
                let mut drag = self.drops.remove(i);
                steps.extend(drag.warn(format!(
                    "a file drop's paths did not come within {DROP_TIMEOUT:?}; the drop is \
                     cancelled"
                )));
                steps.push(DragStep::Emit(PlatformEvent::FileHoverCancelled));
            } else {
                i += 1;
            }
        }
        steps
    }
}

/// The URI list a `DataTransferReceived` value read as (`TypedData::try_as_uris`):
/// `None` when the read would block or deadlock on the event loop (winit says
/// to retry on the next `DataTransferReceived`), an empty list when it cannot
/// be read at all.
pub(crate) fn uris_from(read: io::Result<Vec<String>>) -> Option<Vec<String>> {
    match read {
        Ok(uris) => Some(uris),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::Deadlock
            ) =>
        {
            None
        }
        Err(_) => Some(Vec::new()),
    }
}

/// What the runtime does for a [`DragStep`]: winit's event loop, or a fake.
pub(crate) trait DragHost {
    /// `set_valid_dnd_actions(id, actions)`.
    fn accept(&mut self, id: DataTransferId, actions: &[DndAction]) -> Result<(), String>;
    /// `fetch_data_transfer(id, TypeHint::UriList)`.
    fn fetch_uri_list(&mut self, id: DataTransferId) -> Result<AsyncRequestSerial, String>;
    /// Hand the app an event.
    fn emit(&mut self, event: PlatformEvent);
    /// Log a warning.
    fn warn(&mut self, message: String);
}

/// Carry out `steps` through `host`, feeding back what a fetch answers.
pub(crate) fn run_steps(drag: &mut OsFileDrag, steps: Vec<DragStep>, host: &mut dyn DragHost) {
    let mut queue: std::collections::VecDeque<DragStep> = steps.into();
    while let Some(step) = queue.pop_front() {
        match step {
            DragStep::Accept(id) => {
                if let Err(e) = host.accept(id, &ACCEPTED_ACTIONS) {
                    host.warn(format!("could not accept a file drag: {e}"));
                }
            }
            DragStep::Fetch(id) => {
                let serial = host.fetch_uri_list(id);
                queue.extend(drag.fetch_started(id, serial));
            }
            DragStep::Emit(event) => host.emit(event),
            DragStep::Warn(message) => host.warn(message),
        }
    }
}

/// The local path a `file:` URI names, or `None` for any other URI (a web
/// link in the list) and a URI that is no path here.
pub(crate) fn file_uri_to_path(uri: &str) -> Option<PathBuf> {
    let url = url::Url::parse(uri.trim()).ok()?;
    if url.scheme() != "file" {
        return None;
    }
    url.to_file_path().ok()
}

#[cfg(test)]
mod tests;
