//! `on_frame_composited_on_presenter` (#3894): handlers that run wherever a
//! frame is composited, on a presenter thread too, before it is presented.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use super::{CompositedFrame, FrameAlpha, FrameSubscription, next_handler_id, run_on_frame};

type SendHandler = dyn FnMut(&mut CompositedFrame<'_>) + Send;

/// One registered handler. Its lock is held while it runs, and by nothing of
/// rinch's else.
pub(super) struct Entry {
    pub(super) id: u64,
    removed: AtomicBool,
    handler: Mutex<Box<SendHandler>>,
}

thread_local! {
    /// The handlers this (interface) thread registered.
    static SENT: Arc<SentHandlers> = Arc::default();
    /// This thread is running one: a frame presented from inside runs none.
    static RUNNING: Cell<bool> = const { Cell::new(false) };
}

/// The handlers of an interface thread, which its main window's presenter
/// thread shares.
#[derive(Default)]
pub(crate) struct SentHandlers {
    entries: Mutex<Vec<Arc<Entry>>>,
    /// Whether there are any: all that a frame costs without one.
    any: AtomicBool,
}

impl SentHandlers {
    fn lock(&self) -> MutexGuard<'_, Vec<Arc<Entry>>> {
        // Nothing of an app's runs under it.
        self.entries.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn add(&self, entry: Entry) {
        self.lock().push(Arc::new(entry));
        self.any.store(true, Ordering::Release);
    }

    pub(super) fn remove(&self, id: u64) {
        let mut entries = self.lock();
        let removed = entries
            .iter()
            .position(|e| e.id == id)
            .map(|at| entries.remove(at));
        self.any.store(!entries.is_empty(), Ordering::Release);
        drop(entries);
        if let Some(entry) = &removed {
            entry.removed.store(true, Ordering::Release);
        }
        // Its captures are dropped here, or by the thread that runs it once
        // it has returned.
        drop(removed);
    }

    pub(super) fn entries(&self) -> Vec<Arc<Entry>> {
        if !self.any.load(Ordering::Acquire) {
            return Vec::new();
        }
        self.lock().clone()
    }

    /// Hand `texture`, the frame this presenter thread is about to present,
    /// to every handler, and submit what they recorded.
    pub(crate) fn hand_over(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
        alpha: FrameAlpha,
    ) {
        let entries = self.entries();
        if entries.is_empty() {
            return;
        }
        run_on_frame(device, queue, texture, alpha, |frame| {
            for entry in &entries {
                entry.run(frame);
            }
        });
    }
}

impl Entry {
    /// Waits for a run on another thread: a window hidden and shown again has
    /// two presenter threads for a moment.
    pub(super) fn run(&self, frame: &mut CompositedFrame<'_>) {
        /// Also after a panic.
        struct Running;
        impl Drop for Running {
            fn drop(&mut self) {
                RUNNING.set(false);
            }
        }
        if RUNNING.replace(true) {
            return;
        }
        let _running = Running;
        let mut handler = self.handler.lock().unwrap_or_else(|e| e.into_inner());
        if self.removed.load(Ordering::Acquire) {
            return;
        }
        // What it submits, no surface is configured under (#3891).
        let _guard = crate::gpu_submit_guard();
        handler(frame);
    }
}

/// This thread's handlers, for its main window's presenter thread.
pub(super) fn shared() -> Arc<SentHandlers> {
    SENT.with(Arc::clone)
}

/// This thread's handlers now, for a frame presented in line.
pub(super) fn here() -> Vec<Arc<Entry>> {
    SENT.try_with(|s| s.entries()).unwrap_or_default()
}

/// [`on_frame_composited`](super::on_frame_composited) for a handler that can
/// run on another thread: with
/// [`App::presenter_thread`](crate::App::presenter_thread) it is called on the
/// window's presenter thread, after the frame is composited and its commands
/// submitted, and before it is presented. So it gets every frame the window
/// shows, also while the interface is busy, and no copy is made for it.
///
/// Without a presenter thread it runs where the other form does, in the order
/// both were registered. It is the same in all else: the
/// [`CompositedFrame`], which window, when it is never called, and who owns
/// it. Register it on the interface thread, as the other; the
/// [`FrameSubscription`] can go to any thread and be cancelled there, also by
/// the handler itself.
///
/// - **Every surface frame counts.** The presenter shows a surface's new frame
///   without the interface, and calls the handler for each.
/// - **Be quick.** The window presents nothing while the handler runs. It must
///   not wait for the interface thread, which waits for the presenter when a
///   window closes. [`Signal::send`](rinch_core::Signal) tells the interface
///   something without a wait; reading a signal there does not work.
/// - **Cancelling** it from another thread does not wait for a call that has
///   begun; none begins afterwards.
/// - **A panic** in it ends the app as one on the interface thread does.
///
/// ```ignore
/// let (frames, encoder) = std::sync::mpsc::sync_channel(3);
/// let recording = rinch_core::unowned(|| {
///     on_frame_composited_on_presenter(move |frame| {
///         let copy = my_next_free_texture(frame.size, frame.format);
///         frame.encoder.copy_texture_to_texture(
///             frame.texture.as_image_copy(), copy.as_image_copy(), frame.texture.size());
///         let _ = frames.try_send(copy);
///     })
/// });
/// ```
pub fn on_frame_composited_on_presenter(
    handler: impl FnMut(&mut CompositedFrame<'_>) + Send + 'static,
) -> FrameSubscription {
    let id = next_handler_id();
    let handlers = shared();
    handlers.add(Entry {
        id,
        removed: AtomicBool::new(false),
        handler: Mutex::new(Box::new(handler)),
    });
    let sent = Arc::downgrade(&handlers);
    let owned = rinch_core::reactive::on_cleanup({
        let sent = sent.clone();
        move || remove(&sent, id)
    });
    FrameSubscription {
        id,
        owned,
        sent: Some(Sent(sent)),
    }
}

/// Where a [`FrameSubscription`]'s handler is, when it is not a thread's own.
pub(super) struct Sent(pub(super) Weak<SentHandlers>);

impl std::fmt::Debug for Sent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OnPresenter")
    }
}

pub(super) fn remove(handlers: &Weak<SentHandlers>, id: u64) {
    if let Some(handlers) = handlers.upgrade() {
        handlers.remove(id);
    }
}

#[cfg(test)]
#[path = "on_presenter_tests.rs"]
mod tests;
