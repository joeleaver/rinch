//! The windows that a thread of their own presents (#3894): starting it,
//! what it answers, and what waits for it.

use std::time::Instant;

use super::closing::{self, Closing};
use super::*;
use crate::shell::event_host::presenters;
use crate::shell::presenter::{PRESENTER_LIMIT, StoppingPresenter, resume_panic};
use crate::shell::presenter_choice::{InLine, note_in_line, presenter_threads_wanted};

/// How many composited frames the app's handlers are given in one turn of
/// the event loop: a slow handler leaves the rest of the app its turns.
const COPIES_A_TURN: usize = 3;

/// What a window keeps for its presenter thread.
#[derive(Default)]
pub(super) struct Presenting {
    /// A redraw came while the presenter had not taken the last frame: it is
    /// asked for again once it has.
    paint_owed: bool,
    /// The input region of the frame with this number, given to the window
    /// once the presenter has taken that frame.
    region: Option<(u64, input_region::NextRegion)>,
    /// The presenter of a lost device, and when it was told to stop: the
    /// window's next surface waits for its end.
    replaced: Option<(StoppingPresenter, Instant)>,
    /// The window is made again once its old OS window is gone.
    show_when_closed: bool,
}

impl Presenting {
    /// Keep the input region of frame `serial`, just given to the presenter
    /// thread, until it takes that frame. `None`: the window has that region
    /// already.
    pub(super) fn keep_region(&mut self, serial: u64, region: Option<input_region::NextRegion>) {
        self.region = region.map(|region| (serial, region));
    }
}

impl ShellWindow {
    /// Have the window's new renderer present from a thread of its own, when
    /// the app asked for that and the window can. After [`Self::window`] and
    /// the renderer are there, before the first paint.
    pub(super) fn start_presenting(&mut self) {
        if !presenter_threads_wanted() {
            return;
        }
        let Some(window) = &self.window else {
            return;
        };
        let Some(renderer) = &mut self.renderer else {
            if !self.awaits_gpu {
                note_in_line(InLine::Software);
            }
            return;
        };
        if self.layer.is_some() {
            note_in_line(InLine::LayerSurface);
            return;
        }
        // Only the main window hands its frames over (#2215).
        let handlers =
            (!self.app.own_window_facts).then(crate::composited_frame::presenter_handlers);
        let wake = Box::new(|| {
            if let Some(proxy) = GLOBAL_PROXY.get() {
                proxy.wake_up();
            }
        });
        renderer.start_presenter(Some(&*window.window), handlers, wake);
        if let Some(thread) = &renderer.thread {
            if self.app.is_hidden() && !presenters::event_thread_tells_presenters() {
                thread.mailbox().set_visible(false);
            }
            presenters::presenter_started(&*window.window, thread);
        }
        let mailbox = renderer.thread.as_ref().map(|t| t.mailbox().clone());
        crate::render_surface::set_presenter(self.facts_key, mailbox);
    }

    /// Tell the window's presenter thread to stop. What is answered says when
    /// it has let go of the window's surface.
    pub(super) fn stop_presenting(&mut self) -> Option<StoppingPresenter> {
        crate::render_surface::set_presenter(self.facts_key, None);
        self.presenting.paint_owed = false;
        self.presenting.region = None;
        if let (Some(window), Some(thread)) = (
            &self.window,
            self.renderer.as_ref().and_then(|r| r.thread.as_ref()),
        ) {
            presenters::presenter_stopped(&*window.window, thread.mailbox());
        }
        let stopping = self
            .renderer
            .as_mut()
            .and_then(WgpuRenderer::stop_presenter);
        stopping.or_else(|| self.presenting.replaced.take().map(|(old, _)| old))
    }

    /// Part with the OS window, if a presenter thread has its surface, or that
    /// of a popup which has to go first: it is off the screen where the system
    /// can do that, and dropped by [`closing`] in its turn. Any other window
    /// stays.
    pub(super) fn let_window_go(&mut self) {
        let since = self.presenting.replaced.as_ref().map(|(_, since)| *since);
        let popup_of = crate::window_handle::with_popup(self.handle, |p| p.parent);
        let presenter = self.stop_presenting();
        if presenter.is_none() {
            if !closing::popups_go_before(self.handle, popup_of.is_some()) {
                return;
            }
            // Its surface is this thread's, and goes before it.
            if let Some(renderer) = &mut self.renderer {
                renderer.detach_surface();
            }
            drop(self.soft_renderer.take());
        }
        let Some(window) = self.window.take() else {
            // It ends before the renderer it came from is used again.
            if let Some(presenter) = presenter {
                presenter.wait_ended(PRESENTER_LIMIT);
            }
            return;
        };
        window.raw().set_visible(false);
        closing::add(Closing {
            handle: self.handle,
            popup_of,
            window,
            presenter,
            since: since.unwrap_or_else(Instant::now),
            given_up: false,
            device: self
                .renderer
                .as_ref()
                .map(|r| ((*r.device).clone(), (*r.queue).clone(), r.life.clone())),
        });
    }

    /// Whether the presenter thread has yet to take the last frame: another
    /// is painted once it has, or the interface would paint frames nobody
    /// sees.
    pub(super) fn defers_paint(&mut self) -> bool {
        let waits = self
            .renderer
            .as_ref()
            .and_then(|r| r.thread.as_ref())
            .is_some_and(|t| t.mailbox().frame_waits());
        self.presenting.paint_owed |= waits;
        waits
    }

    /// The system says whether the window can be seen. Nothing where the event
    /// thread has told the presenter itself.
    pub(super) fn tell_presenter_visible(&self, visible: bool) {
        if !presenters::event_thread_tells_presenters()
            && let Some(thread) = self.renderer.as_ref().and_then(|r| r.thread.as_ref())
        {
            thread.mailbox().set_visible(visible);
        }
    }

    /// Do what waited for the presenter thread's answers.
    fn hear_presenter(&mut self) {
        let Some(thread) = self.renderer.as_ref().and_then(|r| r.thread.as_ref()) else {
            return;
        };
        let (mailbox, reports) = (thread.mailbox().clone(), thread.reports().clone());
        // It ends by itself only with a panic.
        resume_panic(&reports);
        if let Some((_, region)) = self
            .presenting
            .region
            .take_if(|(serial, _)| *serial <= reports.taken())
        {
            self.give_region(region);
        }
        if self.presenting.paint_owed && !mailbox.frame_waits() {
            self.presenting.paint_owed = false;
            if let Some(window) = &self.window {
                window.request_redraw();
            }
        }
        self.app.perf_add(
            rinch_dom::perf::Counter::CompositedFramesDropped,
            reports.take_copies_dropped(),
        );
        let Some(renderer) = &self.renderer else {
            return;
        };
        if closing::has_window_of(self.handle) {
            // The last frames of the window before a hide come first.
            return;
        }
        for _ in 0..COPIES_A_TURN {
            if renderer.life.is_lost() {
                return;
            }
            let Some(copy) = reports.next_copy() else {
                return;
            };
            crate::composited_frame::hand_over_copy(
                &renderer.device,
                &renderer.queue,
                &copy.texture,
                copy.alpha,
            );
        }
        // There may be more.
        if let Some(proxy) = GLOBAL_PROXY.get() {
            proxy.wake_up();
        }
    }

    /// Keep the presenter of a renderer whose device is lost until it ends.
    pub(super) fn presenter_lost_its_device(&mut self, now: Instant) {
        let since = self.presenting.replaced.as_ref().map(|(_, since)| *since);
        self.presenting.replaced = self
            .stop_presenting()
            .map(|old| (old, since.unwrap_or(now)));
    }

    /// Whether a new surface can be made on the window, after a device loss:
    /// the old presenter's is gone.
    pub(super) fn surface_is_free(&mut self, now: Instant) -> SurfaceIs {
        let Some((old, since)) = &self.presenting.replaced else {
            return SurfaceIs::Free;
        };
        if !old.has_ended() {
            return if now.saturating_duration_since(*since) < PRESENTER_LIMIT {
                SurfaceIs::Held
            } else {
                SurfaceIs::Stuck
            };
        }
        if let Some((old, _)) = self.presenting.replaced.take() {
            old.resume_panic();
        }
        SurfaceIs::Free
    }

    /// Make the window again once the OS window it had is gone (a hide in the
    /// meantime cancels that).
    pub(super) fn show_when_closed(&mut self) {
        self.presenting.show_when_closed = true;
    }

    /// Nothing is to make the window again by itself.
    pub(super) fn forget_show_when_closed(&mut self) {
        self.presenting.show_when_closed = false;
    }

    /// Whether the window waits for its old OS window to go.
    pub(super) fn waits_for_old_window(&self) -> bool {
        self.presenting.show_when_closed && closing::has_window_of(self.handle)
    }

    /// Have the presenter thread commit what was set on the window's surface.
    pub(super) fn commit_by_presenter(&self) {
        if let Some(thread) = self.renderer.as_ref().and_then(|r| r.thread.as_ref()) {
            thread.mailbox().commit();
        }
    }

    pub(super) fn is_presented_by_a_thread(&self) -> bool {
        self.renderer.as_ref().is_some_and(|r| r.thread.is_some())
    }
}

/// What an old presenter does with a window's surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SurfaceIs {
    Free,
    Held,
    /// Held for longer than anything is waited for.
    Stuck,
}

impl RinchRuntime {
    /// Hear every presenter thread, and let the closed windows go whose
    /// thread has ended.
    pub(super) fn service_presenters(&mut self, event_loop: &dyn ActiveEventLoop) {
        for role in self.settle_presenters() {
            self.show_role(role, event_loop);
        }
    }

    /// [`Self::service_presenters`] without the event loop: answers the
    /// windows to make again now.
    pub(super) fn settle_presenters(&mut self) -> Vec<WindowRole> {
        if closing::settle(Instant::now()) {
            // The next one is made a turn later, as after any popup's close.
            self.note_popup_window_gone();
        }
        for role in self.roles() {
            self.w(role).hear_presenter();
        }
        self.roles()
            .filter(|&role| {
                let w = self.w(role);
                let due = w.presenting.show_when_closed && !closing::has_window_of(w.handle);
                if due {
                    w.presenting.show_when_closed = false;
                }
                due
            })
            .collect()
    }
}

/// The app's handlers get the frames `presenter` left, unless their device is
/// lost.
pub(super) fn deliver_last_copies(
    presenter: &StoppingPresenter,
    device: &Option<(wgpu::Device, wgpu::Queue, crate::device_life::DeviceLife)>,
) {
    let Some((device, queue, life)) = device else {
        return;
    };
    while !life.is_lost()
        && let Some(copy) = presenter.reports().next_copy()
    {
        crate::composited_frame::hand_over_copy(device, queue, &copy.texture, copy.alpha);
    }
}

#[cfg(test)]
#[path = "presenting_tests.rs"]
mod tests;
