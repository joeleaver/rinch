//! What the event thread tells the presenter threads itself: a window's size
//! and whether it can be seen (#3893, #3894). A window resized while the
//! interface is stuck then still fills, and one that cannot be seen stops.
//!
//! The event thread is their only writer. The interface hears the same events
//! later, and would put an old size in the place of a newer one.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use winit::event::WindowEvent;
use winit::window::{Window, WindowId};

use super::{is_interface_thread, on_event_thread};
use crate::shell::presenter::{Mailbox, PresenterThread, Reports};

/// A window's presenter thread, as the event thread reaches it.
#[derive(Clone)]
struct Presenter {
    mailbox: Arc<Mailbox>,
    reports: Arc<Reports>,
}

#[derive(Default)]
pub(super) struct Presenters {
    running: HashMap<WindowId, Presenter>,
    /// The windows the system last said cannot be seen.
    unseen: HashSet<WindowId>,
}

impl Presenters {
    fn start(&mut self, id: WindowId, window: Option<&dyn Window>, presenter: Presenter) {
        let Some(window) = window else {
            return;
        };
        // What changed between the surface's making and now.
        let size = window.surface_size();
        let mailbox = &presenter.mailbox;
        mailbox.set_size(size.width.max(1), size.height.max(1));
        if self.unseen.contains(&id) {
            mailbox.set_visible(false);
        }
        self.running.insert(id, presenter);
    }

    /// The presenter of `mailbox` is told no more. A newer one's stays.
    fn stop(&mut self, id: WindowId, mailbox: &Arc<Mailbox>) {
        if self
            .running
            .get(&id)
            .is_some_and(|now| Arc::ptr_eq(&now.mailbox, mailbox))
        {
            self.running.remove(&id);
        }
    }

    /// Tell every presenter to stop, without the interface. What is answered
    /// says when each has.
    pub(super) fn stop_all(&mut self) -> Vec<Arc<Reports>> {
        let all = self.running.drain();
        all.map(|(_, presenter)| {
            presenter.mailbox.stop();
            presenter.reports
        })
        .collect()
    }

    pub(super) fn window_gone(&mut self, id: WindowId) {
        self.running.remove(&id);
        self.unseen.remove(&id);
    }

    pub(super) fn window_event(&mut self, id: WindowId, event: &WindowEvent) {
        match event {
            WindowEvent::SurfaceResized(size) => {
                if let Some(presenter) = self.running.get(&id) {
                    presenter
                        .mailbox
                        .set_size(size.width.max(1), size.height.max(1));
                }
            }
            WindowEvent::Occluded(occluded) => {
                if *occluded {
                    self.unseen.insert(id);
                } else {
                    self.unseen.remove(&id);
                }
                if let Some(presenter) = self.running.get(&id) {
                    presenter.mailbox.set_visible(!occluded);
                }
            }
            _ => {}
        }
    }
}

/// Whether the event thread tells the presenters the size and the visibility,
/// so that the calling thread, the interface, must not.
pub(crate) fn event_thread_tells_presenters() -> bool {
    is_interface_thread()
}

/// `window` is presented by `thread` from now on. Nothing where the interface
/// tells it.
pub(crate) fn presenter_started(window: &dyn Window, thread: &PresenterThread) {
    if !event_thread_tells_presenters() {
        return;
    }
    let id = window.id();
    let presenter = Presenter {
        mailbox: thread.mailbox().clone(),
        reports: thread.reports().clone(),
    };
    on_event_thread(move |side| {
        let host = &mut *side.host;
        let window = host.windows.get(&id).map(|w| &**w);
        host.presenters.start(id, window, presenter);
    });
}

/// The presenter of `mailbox` was told to stop.
pub(crate) fn presenter_stopped(window: &dyn Window, mailbox: &Arc<Mailbox>) {
    if !event_thread_tells_presenters() {
        return;
    }
    let (id, mailbox) = (window.id(), mailbox.clone());
    on_event_thread(move |side| side.host.presenters.stop(id, &mailbox));
}
