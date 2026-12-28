//! The interface thread's stand-in for winit's `ActiveEventLoop`.

use std::cell::{Cell, RefCell};
use std::ops::ControlFlow as Walk;

use winit::cursor::{CustomCursor, CustomCursorSource};
use winit::data_transfer::{DataTransfer, DataTransferId, TransferType, TypeHint};
use winit::error::{
    CreateWindowError, CustomCursorError, NotSupportedError, OsError, TransferError,
};
use winit::event_loop::{
    ActiveEventLoop, AsyncRequestSerial, ControlFlow, DeviceEvents, DndAction, EventLoopProxy,
    OwnedDisplayHandle,
};
use winit::monitor::MonitorHandle;
use winit::raw_window_handle::HasDisplayHandle;
use winit::window::{Theme, Window, WindowAttributes, WindowId};

use super::facts::{LoopFacts, Redraws, SharedMonitors, real_fullscreen};
use super::file_drags::{Asked, Entry, types_of};
use super::window::Parts;
use super::{EventHost, EventSide, HostWindow, LoopGone, Queue, platform};
use crate::shell::os_file_drag::ACCEPTED_ACTIONS;
use crate::shell::overlay_window::Backend;

/// The event loop, as the interface thread's turns are handed it.
///
/// It answers from [`LoopFacts`]. Making a window is a round trip, and so are
/// the two questions about a file drag; the control flow and `exit` are the
/// interface's own loop's, so they stay here for that loop to read.
#[derive(Debug)]
pub(crate) struct HostLoop {
    queue: &'static Queue,
    facts: RefCell<LoopFacts>,
    monitors: SharedMonitors,
    redraws: Redraws,
    display: OwnedDisplayHandle,
    control_flow: Cell<ControlFlow>,
    exiting: Cell<bool>,
    /// The file drag whose events are handled now.
    drag: Cell<Option<Entry>>,
    drags_entered: Cell<u64>,
}

impl HostLoop {
    pub(crate) fn new(queue: &'static Queue, facts: LoopFacts) -> Self {
        let monitors = SharedMonitors::default();
        monitors.set(facts.monitors.clone());
        Self {
            queue,
            display: facts.display.clone(),
            facts: RefCell::new(facts),
            monitors,
            redraws: Redraws::default(),
            control_flow: Cell::new(ControlFlow::Wait),
            exiting: Cell::new(false),
            drag: Cell::new(None),
            drags_entered: Cell::new(0),
        }
    }

    /// The redraws the windows made here ask for.
    pub(crate) fn redraws(&self) -> &Redraws {
        &self.redraws
    }

    /// The interface is about to handle a `DragEntered`: what it asks about
    /// drag `id` from here on is about this one, though the platform may have
    /// used the id before, or since ([`Entry`]). Called for each.
    pub(crate) fn drag_entered(&self, id: DataTransferId) {
        let nth = self.drags_entered.get() + 1;
        self.drags_entered.set(nth);
        self.drag.set(Some(Entry { id, nth }));
    }

    /// Which drag a question about `id` is about.
    fn asked(&self, id: DataTransferId) -> Asked {
        match self.drag.get() {
            Some(entry) if entry.id == id => Asked::Entry(entry),
            _ => Asked::Id(id),
        }
    }

    /// New facts from the event thread: a monitor came or went, or the
    /// desktop's theme changed. Every window made here sees the monitors.
    pub(crate) fn update(&self, facts: LoopFacts) {
        self.monitors.set(facts.monitors.clone());
        *self.facts.borrow_mut() = facts;
    }
}

impl HostLoop {
    pub(super) fn backend(&self) -> Backend {
        self.facts.borrow().backend
    }

    pub(super) fn wayland_interfaces(&self) -> Vec<String> {
        self.facts.borrow().wayland_interfaces.clone()
    }

    /// Make a window on the event thread, on the window `parent` if one is
    /// given, and stand in for it.
    pub(super) fn create(
        &self,
        parent: Option<WindowId>,
        attrs: WindowAttributes,
    ) -> Result<Box<dyn Window>, CreateWindowError> {
        let parts = self
            .queue
            .ask(move |side| create_here(side, parent, attrs))
            .unwrap_or_else(|gone| Err(no_window(gone)))?;
        Ok(Box::new(HostWindow::new(
            self.queue,
            parts,
            self.monitors.clone(),
            self.redraws.clone(),
        )))
    }

    /// Ask the real event loop, and what the event thread keeps beside it.
    fn ask_side<R: Send + 'static>(
        &self,
        f: impl FnOnce(&mut EventHost, &dyn ActiveEventLoop) -> R + Send + 'static,
    ) -> Result<R, LoopGone> {
        self.queue
            .ask(move |side| Some(f(side.host, side.event_loop?)))?
            .ok_or(LoopGone)
    }

    /// Ask the real event loop.
    fn ask<R: Send + 'static>(
        &self,
        f: impl FnOnce(&dyn ActiveEventLoop) -> R + Send + 'static,
    ) -> Result<R, LoopGone> {
        self.ask_side(move |_, l| f(l))
    }
}

fn no_window(why: impl std::fmt::Display) -> CreateWindowError {
    CreateWindowError::Os(OsError::new(line!(), file!(), why.to_string()))
}

/// [`HostLoop::create`]'s half on the event thread, which keeps the window.
fn create_here(
    side: &mut EventSide<'_>,
    parent: Option<WindowId>,
    mut attrs: WindowAttributes,
) -> Result<Parts, CreateWindowError> {
    let event_loop = side.event_loop.ok_or_else(|| no_window(LoopGone))?;
    attrs.fullscreen = attrs
        .fullscreen
        .and_then(|f| real_fullscreen(f, event_loop.available_monitors()));
    let window = match parent {
        None => event_loop.create_window(attrs)?,
        Some(id) => {
            let parent = side
                .host
                .windows
                .get(&id)
                .ok_or_else(|| no_window("the parent window is gone"))?;
            platform::create_child_window(event_loop, &**parent, attrs)?
        }
    };
    let parts = Parts::read(&*window);
    side.host.windows.insert(window.id(), window);
    Ok(parts)
}

// winit's own drags, clipboard and primary selection (`start_drag`,
// `clipboard`, `set_clipboard`, `primary_selection_ext`) keep their default
// bodies, which say "not supported": rinch uses none of them, and
// `loop_tests` lists them.
impl ActiveEventLoop for HostLoop {
    fn create_proxy(&self) -> EventLoopProxy {
        self.facts.borrow().proxy.clone()
    }
    fn create_window(
        &self,
        window_attributes: WindowAttributes,
    ) -> Result<Box<dyn Window>, CreateWindowError> {
        self.create(None, window_attributes)
    }
    fn create_custom_cursor(
        &self,
        custom_cursor: CustomCursorSource,
    ) -> Result<CustomCursor, CustomCursorError> {
        self.ask(move |l| l.create_custom_cursor(custom_cursor))
            .unwrap_or(Err(CustomCursorError::NotSupported))
    }
    fn available_monitors(&self) -> Box<dyn Iterator<Item = MonitorHandle>> {
        Box::new(self.monitors.get().all.into_iter())
    }
    fn primary_monitor(&self) -> Option<MonitorHandle> {
        self.monitors.get().primary
    }
    fn listen_device_events(&self, allowed: DeviceEvents) {
        self.queue.post(move |side| {
            if let Some(event_loop) = side.event_loop {
                event_loop.listen_device_events(allowed);
            }
        });
    }
    fn system_theme(&self) -> Option<Theme> {
        self.facts.borrow().system_theme
    }
    fn set_control_flow(&self, control_flow: ControlFlow) {
        self.control_flow.set(control_flow);
    }
    fn control_flow(&self) -> ControlFlow {
        self.control_flow.get()
    }
    fn exit(&self) {
        self.exiting.set(true);
    }
    fn exiting(&self) -> bool {
        self.exiting.get()
    }
    fn owned_display_handle(&self) -> OwnedDisplayHandle {
        self.display.clone()
    }
    fn rwh_06_handle(&self) -> &dyn HasDisplayHandle {
        &self.display
    }
    /// By the type's cross-platform hint, which is what can cross threads;
    /// rinch asks for nothing else. A file drag's files were asked for as its
    /// events came ([`FileDrags`](super::file_drags::FileDrags)): the answer
    /// is that request.
    fn fetch_data_transfer(
        &self,
        id: DataTransferId,
        type_: &dyn TransferType,
    ) -> Result<AsyncRequestSerial, TransferError> {
        let hint = type_
            .hint()
            .ok_or(TransferError::NotSupported(NotSupportedError::new(
                "a platform's own transfer type cannot be asked for here",
            )))?;
        let asked = self.asked(id);
        self.ask_side(move |side, l| {
            let made = (hint == TypeHint::UriList).then(|| side.file_drags.take_request(asked));
            match made.flatten() {
                Some(serial) => Ok(serial),
                None => l.fetch_data_transfer(id, &hint),
            }
        })
        .unwrap_or(Err(TransferError::UnknownTransfer(id)))
    }
    /// A file drag is known here though the drag is over.
    fn data_transfer(&self, id: DataTransferId) -> Result<Box<dyn DataTransfer>, TransferError> {
        let asked = self.asked(id);
        let hints = self
            .ask_side(move |side, l| match side.file_drags.types(asked) {
                Some(types) => Ok(types),
                None => types_of(l, id),
            })
            .unwrap_or(Err(TransferError::UnknownTransfer(id)))?;
        Ok(Box::new(HostTransfer { hints }))
    }
    /// Posted, so the answer is `Ok`: a refusal is logged on the event
    /// thread. A file drag was accepted there when it came.
    fn set_valid_dnd_actions(
        &self,
        id: DataTransferId,
        actions: &[DndAction],
    ) -> Result<(), TransferError> {
        let actions = actions.to_vec();
        let asked = self.asked(id);
        self.queue.post(move |side| {
            let Some(event_loop) = side.event_loop else {
                return;
            };
            if actions == ACCEPTED_ACTIONS && side.host.file_drags.accepted(asked) {
                return;
            }
            if let Err(e) = event_loop.set_valid_dnd_actions(id, &actions) {
                tracing::debug!("the file drag's actions were refused: {e}");
            }
        });
        Ok(())
    }
}

/// The types a transfer offers, by their cross-platform hints.
#[derive(Debug)]
struct HostTransfer {
    hints: Vec<TypeHint>,
}

impl DataTransfer for HostTransfer {
    fn for_each_available_type<'this>(
        &'this self,
        func: &'_ mut dyn FnMut(&'this dyn TransferType) -> Walk<()>,
    ) {
        for hint in &self.hints {
            if func(hint).is_break() {
                return;
            }
        }
    }
}
