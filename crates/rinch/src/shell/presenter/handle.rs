//! The interface's end of a window's presenter thread.

use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::Duration;

use super::frame_copies::FrameCopier;
use super::mailbox::{End, Mailbox, Reports, Wake};
use super::thread::{Target, run};
use super::window_target::WindowTarget;
use super::{UiFrame, WindowPresenter};
use crate::composited_frame::PresenterHandlers;

/// How long the interface waits for a presenter that has to end, or that a
/// screenshot asks: the driver may hold the thread for good. In tests it is
/// longer than a loaded machine can take for what comes before it.
pub(crate) const PRESENTER_LIMIT: Duration = Duration::from_secs(if cfg!(test) { 60 } else { 2 });

#[cfg(test)]
thread_local! {
    /// Presenter threads started here cannot be made, as if the system had
    /// none left.
    pub(crate) static NO_THREADS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A window's presenter thread. The window goes only after the thread's end:
/// [`Self::stop`] answers what to wait for. One that is dropped instead waits
/// itself, at most [`PRESENTER_LIMIT`].
pub(crate) struct PresenterThread {
    mailbox: Arc<Mailbox>,
    reports: Arc<Reports>,
    serial: u64,
    stopped: bool,
}

impl PresenterThread {
    /// Move `presenter`, whose surface is on `window`, to a
    /// thread of its own. `wake` has the interface look at [`Self::reports`].
    /// The composited frames go to `handlers`. The presenter comes back as it
    /// was when no thread can be made.
    pub(crate) fn start(
        presenter: WindowPresenter,
        window: Option<&dyn winit::window::Window>,
        handlers: Option<PresenterHandlers>,
        wake: Wake,
    ) -> Result<Self, (Box<WindowPresenter>, String)> {
        let mailbox = Arc::new(Mailbox::default());
        let reports = Arc::new(Reports::new(wake));
        #[cfg(freedesktop)]
        let wayland = {
            use crate::shell::event_host::platform::wayland_surface;
            // SAFETY: the window is destroyed once the thread has ended, or
            // leaked (`rinch_runtime::closing`).
            let queue = window
                .and_then(wayland_surface)
                .map(|raw| unsafe { super::wayland::SurfaceQueue::new(raw, &mailbox) });
            match queue.transpose() {
                Ok(queue) => queue,
                Err(e) => return Err((Box::new(presenter), e)),
            }
        };
        let target = WindowTarget {
            presenter,
            failing: false,
            #[cfg(freedesktop)]
            wayland,
        };
        let copies_to = reports.clone();
        Self::start_prepared(target, mailbox, reports, |target| {
            let presenter = &mut target.presenter;
            presenter.pacing.pace_by_own_queue(window);
            presenter.handlers = handlers.as_ref().map(|h| h.sent.clone());
            presenter.copier = handlers.map(|h| FrameCopier::new(h.wants_copies, copies_to));
        })
        .map_err(|(target, e)| (Box::new(target.presenter), e))
    }

    /// [`Self::start`] with any target.
    #[cfg(test)]
    pub(super) fn start_with<T: Target + Send + 'static>(
        target: T,
        mailbox: Arc<Mailbox>,
        reports: Arc<Reports>,
    ) -> Result<Self, (T, String)> {
        Self::start_prepared(target, mailbox, reports, |_| {})
    }

    /// Give `target` to a new thread, after `prepare` has made it ready for
    /// one. It comes back without that when no thread can be made.
    fn start_prepared<T: Target + Send + 'static>(
        mut target: T,
        mailbox: Arc<Mailbox>,
        reports: Arc<Reports>,
        prepare: impl FnOnce(&mut T),
    ) -> Result<Self, (T, String)> {
        #[cfg(test)]
        if NO_THREADS.get() {
            return Err((target, "a test allows none".into()));
        }
        // Sent once the thread runs: a spawn that fails drops its closure.
        let (give, take) = channel::<T>();
        let spawned = std::thread::Builder::new()
            .name("rinch-presenter".into())
            .spawn({
                let (mailbox, reports) = (mailbox.clone(), reports.clone());
                move || run(|| take.recv().expect("sent below"), &mailbox, &reports)
            });
        if let Err(e) = spawned {
            return Err((target, e.to_string()));
        }
        prepare(&mut target);
        // It waits for this: the send cannot fail.
        let _ = give.send(target);
        Ok(Self {
            mailbox,
            reports,
            serial: 0,
            stopped: false,
        })
    }

    pub(crate) fn mailbox(&self) -> &Arc<Mailbox> {
        &self.mailbox
    }

    pub(crate) fn reports(&self) -> &Arc<Reports> {
        &self.reports
    }

    /// Show `frame`, numbered here. Answers the surfaces to paint again for:
    /// see [`Mailbox::put_frame`].
    pub(crate) fn put_frame(&mut self, mut frame: UiFrame) -> Vec<usize> {
        self.serial += 1;
        frame.serial = self.serial;
        self.mailbox.put_frame(frame)
    }

    /// The number of the last frame given to [`Self::put_frame`].
    pub(crate) fn last_serial(&self) -> u64 {
        self.serial
    }

    /// The picture the window shows with the newest frame, waited for at most
    /// [`PRESENTER_LIMIT`].
    #[cfg(any(feature = "debug", test))]
    pub(crate) fn capture(&self) -> Result<super::picture::Picture, String> {
        crate::shell::event_host::assert_may_wait();
        let (to, picture) = channel();
        self.mailbox.capture(to);
        picture
            .recv_timeout(PRESENTER_LIMIT)
            .map_err(|_| "the window's presenter thread has no picture to give".into())
    }

    /// Tell the thread to stop, and keep only what says when it has.
    pub(crate) fn stop(mut self) -> StoppingPresenter {
        self.mailbox.stop();
        self.stopped = true;
        StoppingPresenter(self.reports.clone())
    }
}

impl Drop for PresenterThread {
    fn drop(&mut self) {
        if self.stopped {
            return;
        }
        self.mailbox.stop();
        if !self.reports.wait_ended(PRESENTER_LIMIT) {
            tracing::error!("rinch: a presenter thread did not end; its window goes anyway");
        }
    }
}

/// A presenter thread told to stop.
pub(crate) struct StoppingPresenter(Arc<Reports>);

impl StoppingPresenter {
    /// Whether the thread has let go of the window's surface.
    pub(crate) fn has_ended(&self) -> bool {
        self.0.has_ended()
    }

    pub(crate) fn wait_ended(&self, limit: Duration) -> bool {
        self.0.wait_ended(limit)
    }

    /// The composited frames it had for the app's handlers.
    pub(crate) fn reports(&self) -> &Arc<Reports> {
        &self.0
    }

    /// Go on with the thread's panic, if it ended with one.
    pub(crate) fn resume_panic(&self) {
        resume_panic(&self.0);
    }
}

/// Tests: ends the thread of a [`StoppingPresenter::led`], with a panic's
/// payload if there is one.
#[cfg(test)]
pub(crate) type EndIt = Box<dyn Fn(Option<Box<dyn std::any::Any + Send>>)>;

#[cfg(test)]
impl StoppingPresenter {
    /// One whose thread ends when the test says so.
    pub(crate) fn led() -> (Self, EndIt) {
        let reports = Arc::new(Reports::new(Box::new(|| {})));
        let ended = reports.clone();
        let end = move |panic: Option<_>| {
            ended.note_ended(panic.map_or(End::Stopped, End::Panicked));
        };
        (Self(reports), Box::new(end))
    }
}

/// Go on, on the interface thread, with the panic a presenter ended with.
/// It is rinch's bug or an app's `on_free`, and in line it would have been a
/// panic here.
pub(crate) fn resume_panic(reports: &Reports) {
    if let Some(End::Panicked(payload)) = reports.take_end() {
        std::panic::resume_unwind(payload);
    }
}
