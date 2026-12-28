//! A window's software surface kept on the event thread, for a platform whose
//! views only the process's main thread may touch (macOS), when the interface
//! has a thread of its own (#3893).
//!
//! The interface hands over a copy of each frame and goes on; the event thread
//! presents the newest one it finds, so a slow event thread skips frames
//! rather than queueing them. The surface lives in the
//! [`EventHost`](crate::shell::event_host::EventHost), which drops it before
//! its window.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use winit::window::Window;

use super::PresentTarget;
use super::damage::Changes;
use crate::shell::event_host::{EventSide, on_event_thread};

/// The interface's half of a surface the event thread keeps.
pub(crate) struct HostedSurface {
    key: u64,
    hand_over: Arc<HandOver>,
    /// The stand-in for the window drawn on. Its drop takes the window down,
    /// so it goes after the surface.
    _window: Arc<dyn Window>,
}

#[derive(Default)]
struct HandOver(Mutex<Slot>);

#[derive(Default)]
struct Slot {
    next: Option<Frame>,
    /// The event thread was asked to present and has not looked yet.
    asked: bool,
    /// A presented frame's memory, for the next copy.
    spare: Option<Vec<u8>>,
}

struct Frame {
    pixels: Vec<u8>,
    width: u32,
    height: u32,
}

impl HandOver {
    fn lock(&self) -> MutexGuard<'_, Slot> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Hand over a copy of the frame. Answers whether the event thread must be
    /// asked to present it: not when it is still to look at the one before.
    fn put(&self, pixels: &[u8], width: u32, height: u32) -> bool {
        let mut copy = self.lock().spare.take().unwrap_or_default();
        copy.clear();
        copy.extend_from_slice(pixels);
        let mut slot = self.lock();
        let unseen = slot.next.replace(Frame {
            pixels: copy,
            width,
            height,
        });
        if let Some(unseen) = unseen {
            slot.spare = Some(unseen.pixels);
        }
        !std::mem::replace(&mut slot.asked, true)
    }

    fn take(&self) -> Option<Frame> {
        let mut slot = self.lock();
        slot.asked = false;
        slot.next.take()
    }
}

impl HostedSurface {
    /// Have the event thread `make` a surface on `window`, and present on it.
    pub(super) fn new<T: PresentTarget + 'static>(
        window: Arc<dyn Window>,
        make: impl FnOnce(&dyn Window) -> T + Send + 'static,
    ) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let key = NEXT.fetch_add(1, Ordering::Relaxed);
        let id = window.id();
        on_event_thread(move |side| {
            side.host_soft_surface(id, key, |window| Box::new(make(window)));
        });
        Self {
            key,
            hand_over: Arc::default(),
            _window: window,
        }
    }
}

/// Present the newest frame on surface `key`, on the event thread.
fn present_newest(side: &mut EventSide<'_>, key: u64, hand_over: &HandOver) {
    let Some(frame) = hand_over.take() else {
        return;
    };
    if let Some(surface) = side.soft_surface(key) {
        // Frames may have been skipped since the last, so what this one
        // changed says nothing about what the surface lacks.
        surface.present(&frame.pixels, frame.width, frame.height, Changes::Unknown);
    }
    hand_over.lock().spare.get_or_insert(frame.pixels);
}

impl PresentTarget for HostedSurface {
    fn present(&mut self, pixels: &[u8], width: u32, height: u32, _changes: Changes<'_>) {
        if self.hand_over.put(pixels, width, height) {
            let (key, hand_over) = (self.key, self.hand_over.clone());
            on_event_thread(move |side| present_newest(side, key, &hand_over));
        }
    }

    /// The surface takes the size of the frame it presents.
    fn resize(&mut self, _width: u32, _height: u32) {}
}

impl Drop for HostedSurface {
    fn drop(&mut self) {
        let key = self.key;
        on_event_thread(move |side| side.drop_soft_surface(key));
    }
}

#[cfg(test)]
#[path = "softbuffer_hosted_tests.rs"]
mod tests;
