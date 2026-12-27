//! A presenter thread's own frame callbacks and commits on its window's
//! Wayland surface.
//!
//! In line, winit asks for the frame callback that keeps a `Fifo` present
//! from waiting in the driver, and tells its answer with a `RedrawRequested`
//! ([`frame_pacing`](crate::shell::frame_pacing), #2669). A stuck interface
//! hears neither, so the presenter asks itself, on an event queue of its own
//! on winit's connection.

use std::io::{PipeReader, PipeWriter, Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use wayland_client::backend::{Backend, ObjectId};
use wayland_client::protocol::wl_callback::{self, WlCallback};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle};

use super::mailbox::Mailbox;
use crate::shell::event_host::platform::WaylandSurface;

/// The callback asked for last, until it is answered.
#[derive(Default)]
struct Awaited(Option<WlCallback>);

impl Dispatch<WlCallback, ()> for Awaited {
    fn event(
        awaited: &mut Self,
        callback: &WlCallback,
        event: wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, wl_callback::Event::Done { .. }) && awaited.0.as_ref() == Some(callback)
        {
            awaited.0 = None;
        }
    }
}

/// The surface, as the presenter thread uses it.
pub(super) struct SurfaceQueue {
    connection: Connection,
    surface: WlSurface,
    queue: EventQueue<Awaited>,
    awaited: Awaited,
    /// The callback in `awaited` is in no commit yet.
    staged: bool,
    /// One byte is in the pipe while a message waits.
    woken: Arc<AtomicBool>,
    wakes: PipeReader,
}

impl SurfaceQueue {
    /// Use `raw` from this thread, and wake for `mailbox`'s messages.
    ///
    /// # Safety
    ///
    /// The window whose surface `raw` is outlives the answer.
    pub(super) unsafe fn new(raw: WaylandSurface, mailbox: &Mailbox) -> Result<Self, String> {
        // SAFETY: winit's display is open while the window lives.
        let backend = unsafe { Backend::from_foreign_display(raw.display.as_ptr().cast()) };
        let connection = Connection::from_backend(backend);
        // SAFETY: it is a `wl_surface` of this display, alive with the window.
        let id = unsafe { ObjectId::from_ptr(WlSurface::interface(), raw.surface.as_ptr().cast()) }
            .map_err(|e| e.to_string())?;
        let surface = WlSurface::from_id(&connection, id).map_err(|e| e.to_string())?;
        let queue = connection.new_event_queue();
        let (wakes, wake) = std::io::pipe().map_err(|e| e.to_string())?;
        let woken = Arc::new(AtomicBool::new(false));
        mailbox.set_waker(waker(woken.clone(), wake));
        Ok(Self {
            connection,
            surface,
            queue,
            awaited: Awaited::default(),
            staged: false,
            woken,
            wakes,
        })
    }

    /// Ask for a frame callback, which goes in the surface's next commit. One
    /// asked for by a present that then failed is still to go in it.
    pub(super) fn ask_callback(&mut self) {
        if !std::mem::replace(&mut self.staged, true) {
            self.awaited.0 = Some(self.surface.frame(&self.queue.handle(), ()));
        }
    }

    /// A present has committed the surface.
    pub(super) fn committed(&mut self) {
        self.staged = false;
    }

    /// Whether the callback asked for has not come.
    pub(super) fn awaits(&mut self) -> bool {
        if self.awaited.0.is_some() && self.queue.dispatch_pending(&mut self.awaited).is_err() {
            // The connection is gone, and with it every window: the next
            // present says so.
            self.awaited.0 = None;
        }
        self.awaited.0.is_some()
    }

    /// Commit what is staged on the surface.
    pub(super) fn commit(&mut self) {
        self.surface.commit();
        self.committed();
        let _ = self.connection.flush();
    }

    /// Wait for the callback, a message, or `until`; it may return early.
    pub(super) fn wait(&mut self, until: Option<Instant>) {
        let _ = self.connection.flush();
        // `None`: another thread's read brought events, dispatched next.
        let Some(events) = self.queue.prepare_read() else {
            return;
        };
        let timeout = until.map(|until| {
            let left = until.saturating_duration_since(Instant::now());
            Timespec {
                tv_sec: left.as_secs().try_into().unwrap_or(i64::MAX),
                tv_nsec: left.subsec_nanos().into(),
            }
        });
        let (came, told) = {
            let fd = events.connection_fd();
            let mut fds = [
                PollFd::new(&fd, PollFlags::IN),
                PollFd::new(&self.wakes, PollFlags::IN),
            ];
            // A signal ends it early, which is allowed.
            let _ = poll(&mut fds, timeout.as_ref());
            (!fds[0].revents().is_empty(), !fds[1].revents().is_empty())
        };
        if came {
            // An error is kept by the connection: `awaits` finds it.
            let _ = events.read();
        }
        if told {
            let _ = self.wakes.read(&mut [0]);
            // After the read: a message from here on writes again.
            self.woken.store(false, Ordering::Release);
        }
    }
}

/// Puts one byte in the pipe, unless there is one: it never blocks.
fn waker(woken: Arc<AtomicBool>, wake: PipeWriter) -> super::mailbox::Wake {
    Box::new(move || {
        if !woken.swap(true, Ordering::AcqRel) {
            let _ = (&wake).write(&[0]);
        }
    })
}
