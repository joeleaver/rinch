//! What a presenter thread is told, and what it answers.
//!
//! Each message has one place, and a newer one replaces it: nothing queues up
//! behind a slow presenter, and nobody waits for room. A lock is held only to
//! swap a value. What a swap throws out is dropped after it, since dropping a
//! frame may call the app (`on_free`).

use std::any::Any;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use super::UiFrame;
use super::picture::Picture;
use crate::render_surface::{
    FrameKind, InSceneReason, NewsSource, SurfaceShared, SurfaceStatus, TextureSlot,
};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Only swaps happen under these locks: a panic leaves no half state.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A callback of any thread's.
pub(crate) type Wake = Box<dyn Fn() + Send + Sync>;

/// The messages a presenter has not taken.
#[derive(Default)]
pub(super) struct Inbox {
    /// The newest interface frame.
    pub(super) frame: Option<UiFrame>,
    /// The surfaces, of those the frames place, that have a new frame.
    pub(super) surfaces: Vec<usize>,
    /// Another surface sets the pace, or none does any more.
    pub(super) pace: bool,
    /// The window's size, as the event thread last heard it.
    pub(super) size: Option<(u32, u32)>,
    /// Whether the window can be seen.
    pub(super) visible: Option<bool>,
    pub(super) vsync: Option<bool>,
    /// Commit what the event thread staged on the Wayland surface.
    pub(super) commit: bool,
    pub(super) captures: Vec<Sender<Picture>>,
    pub(super) stop: bool,
}

impl Inbox {
    fn is_empty(&self, with_frame: bool) -> bool {
        !(with_frame && self.frame.is_some()
            || !self.surfaces.is_empty()
            || self.pace
            || self.size.is_some()
            || self.visible.is_some()
            || self.vsync.is_some()
            || self.commit
            || !self.captures.is_empty()
            || self.stop)
    }
}

/// A surface of the newest frame, as [`Mailbox::surface_frame`] looks for it.
struct Placed {
    id: usize,
    source: NewsSource,
    /// The size of the surface's own frame that this one was painted for.
    size: (u32, u32),
    seen: bool,
    shared: Arc<SurfaceShared>,
}

/// What the newest frame places, and what was said of it.
#[derive(Default)]
struct Places {
    surfaces: Vec<Placed>,
    /// The surfaces that have had news since that frame was given.
    news: Vec<(usize, FrameKind)>,
    /// [`UiFrame::in_scene`].
    in_scene: Vec<(usize, InSceneReason)>,
}

impl Places {
    fn find(&self, surface: usize, kind: FrameKind) -> Option<(NewsSource, (u32, u32))> {
        self.surfaces
            .iter()
            .find(|p| p.id == surface && p.source.kind() == kind)
            .map(|p| (p.source.clone(), p.size))
    }

    /// The surface that sets the pace: of those that would, the one asked last.
    fn pacer(&self) -> Option<usize> {
        self.surfaces
            .iter()
            .filter(|p| p.seen)
            .map(|p| (p.shared.pace(), p.id))
            .filter(|(pace, _)| *pace > 0)
            .max()
            .map(|(_, id)| id)
    }
}

/// The way to one presenter thread.
#[derive(Default)]
pub(crate) struct Mailbox {
    inbox: Mutex<Inbox>,
    changed: Condvar,
    /// Wakes a presenter that waits for something besides this mailbox.
    waker: OnceLock<Wake>,
    placed: Mutex<Places>,
    /// The event thread said the window cannot be seen.
    unseen: AtomicBool,
    /// The presenter shows nothing more: its device is lost, or it has ended.
    done: AtomicBool,
}

impl Mailbox {
    fn tell(&self, message: impl FnOnce(&mut Inbox)) {
        message(&mut lock(&self.inbox));
        self.changed.notify_all();
        if let Some(wake) = self.waker.get() {
            wake();
        }
    }

    /// Call `wake` too for every message. Set once, by the presenter.
    #[cfg(freedesktop)]
    pub(super) fn set_waker(&self, wake: Wake) {
        let _ = self.waker.set(wake);
    }

    /// Show `frame` from now on, in place of one not taken yet.
    ///
    /// Answers the surfaces the interface has to paint again for. One may have
    /// had news while `frame` was painted, after its paint looked at it:
    /// [`Self::surface_frame`] answered that for the frame before, and this one
    /// may not place it, or place it for another size or kind.
    #[must_use]
    pub(crate) fn put_frame(&self, frame: UiFrame) -> Vec<usize> {
        let surfaces = frame
            .surfaces
            .iter()
            .map(|place| Placed {
                id: place.id,
                source: place.source.news(),
                size: place.painted_for,
                seen: place.seen,
                shared: place.shared.clone(),
            })
            .collect();
        let places = Places {
            surfaces,
            news: Vec::new(),
            in_scene: frame.in_scene.clone(),
        };
        let pacer = places.pacer();
        let before = std::mem::replace(&mut *lock(&self.placed), places);
        let pace = before.pacer() != pacer;
        let mut replaced = None;
        self.tell(|inbox| {
            replaced = inbox.frame.replace(frame);
            inbox.pace |= pace;
        });
        // News from here on is answered for `frame`.
        let mut stale: Vec<usize> = before
            .news
            .iter()
            .filter(|(id, kind)| {
                let found = lock(&self.placed).find(*id, *kind);
                found.is_none_or(|(source, size)| source.newest_size() != Some(size))
            })
            .map(|(id, _)| *id)
            .collect();
        stale.sort_unstable();
        stale.dedup();
        drop((before, replaced));
        stale
    }

    /// Whether the presenter has not taken the newest frame yet.
    pub(crate) fn frame_waits(&self) -> bool {
        lock(&self.inbox).frame.is_some()
    }

    /// Take back the frame the presenter has not taken.
    pub(crate) fn withdraw_frame(&self) {
        drop(self.take_frame());
    }

    pub(super) fn take_frame(&self) -> Option<UiFrame> {
        lock(&self.inbox).frame.take()
    }

    /// `surface` has a new frame of its own. `false` when the newest interface
    /// frame does not place it, places it for the other `kind`, or was painted
    /// for one of another size: then the interface has to paint, though the
    /// presenter shows one of another size meanwhile.
    pub(crate) fn surface_frame(&self, surface: usize, kind: FrameKind) -> bool {
        let found = {
            let mut placed = lock(&self.placed);
            let found = placed.find(surface, kind);
            if found.is_some() && !placed.news.contains(&(surface, kind)) {
                placed.news.push((surface, kind));
            }
            found
        };
        let Some((source, painted_for)) = found else {
            return false;
        };
        self.tell(|inbox| {
            if !inbox.surfaces.contains(&surface) {
                inbox.surfaces.push(surface);
            }
        });
        source.newest_size() == Some(painted_for)
    }

    /// The surface of the newest frame that sets the pace.
    pub(crate) fn pacer(&self) -> Option<usize> {
        lock(&self.placed).pacer()
    }

    /// Have the presenter look at [`Self::pacer`] again.
    pub(crate) fn pace_changed(&self) {
        self.tell(|inbox| inbox.pace = true);
    }

    /// How the next frame of `surface`, which this window shows, reaches the
    /// screen.
    pub(crate) fn status(&self, surface: usize) -> SurfaceStatus {
        if !self.is_visible() {
            return SurfaceStatus::Hidden;
        }
        if self.done.load(Ordering::Acquire) {
            return SurfaceStatus::InScene(InSceneReason::NoPresenterThread);
        }
        let places = lock(&self.placed);
        if let Some((_, why)) = places.in_scene.iter().find(|(id, _)| *id == surface) {
            return SurfaceStatus::InScene(*why);
        }
        if places.surfaces.iter().any(|p| p.id == surface && p.seen) {
            SurfaceStatus::Presented
        } else {
            SurfaceStatus::Hidden
        }
    }

    /// The presenter shows nothing more.
    pub(crate) fn note_done(&self) {
        self.done.store(true, Ordering::Release);
    }

    /// The texture slots the newest frame places.
    pub(super) fn placed_slots(&self) -> Vec<Arc<TextureSlot>> {
        lock(&self.placed)
            .surfaces
            .iter()
            .filter_map(|p| p.source.slot().cloned())
            .collect()
    }

    pub(crate) fn set_size(&self, width: u32, height: u32) {
        self.tell(|inbox| inbox.size = Some((width, height)));
    }

    /// The window can be seen, or not (minimised, covered).
    pub(crate) fn set_visible(&self, visible: bool) {
        self.unseen.store(!visible, Ordering::Release);
        self.tell(|inbox| inbox.visible = Some(visible));
    }

    pub(crate) fn is_visible(&self) -> bool {
        !self.unseen.load(Ordering::Acquire)
    }

    pub(crate) fn set_vsync(&self, on: bool) {
        self.tell(|inbox| inbox.vsync = Some(on));
    }

    pub(crate) fn commit(&self) {
        self.tell(|inbox| inbox.commit = true);
    }

    /// Whether the presenter has yet to hear of a [`Self::commit`].
    #[cfg(test)]
    pub(crate) fn commit_waits(&self) -> bool {
        lock(&self.inbox).commit
    }

    /// Send the picture the window shows, with the newest frame, to `to`.
    /// Nothing is sent, and `to` dropped, when there is none.
    #[cfg(any(feature = "debug", test))]
    pub(crate) fn capture(&self, to: Sender<Picture>) {
        self.tell(|inbox| inbox.captures.push(to));
    }

    pub(crate) fn stop(&self) {
        self.tell(|inbox| inbox.stop = true);
    }

    /// Everything said since the last call; the frame only `with_frame`, or
    /// for a capture.
    pub(super) fn take(&self, with_frame: bool) -> Inbox {
        let mut inbox = lock(&self.inbox);
        let mut taken = std::mem::take(&mut *inbox);
        if !with_frame && taken.captures.is_empty() {
            inbox.frame = taken.frame.take();
        }
        taken
    }

    /// Whether [`Self::take`] would answer something.
    pub(super) fn has_mail(&self, with_frame: bool) -> bool {
        !lock(&self.inbox).is_empty(with_frame)
    }

    /// Wait until [`Self::take`] answers something, or `until`.
    pub(super) fn wait(&self, with_frame: bool, until: Option<Instant>) {
        let mut inbox = lock(&self.inbox);
        while inbox.is_empty(with_frame) {
            let Some(until) = until else {
                inbox = self
                    .changed
                    .wait(inbox)
                    .unwrap_or_else(PoisonError::into_inner);
                continue;
            };
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            inbox = self
                .changed
                .wait_timeout(inbox, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

/// How a presenter thread ended.
pub(crate) enum End {
    /// It was told to stop.
    Stopped,
    /// It panicked, with this payload.
    Panicked(Box<dyn Any + Send>),
}

#[derive(Default)]
struct Answers {
    /// The newest frame's serial that the presenter took.
    taken: u64,
    lost: bool,
    /// Composited frames for `on_frame_composited`, oldest first.
    copies: VecDeque<Picture>,
    copies_dropped: u64,
    end: Option<End>,
    ended: bool,
}

/// What a presenter thread answers.
pub(crate) struct Reports {
    answers: Mutex<Answers>,
    changed: Condvar,
    /// Has the interface look here.
    wake: Wake,
}

impl Reports {
    pub(crate) fn new(wake: Wake) -> Self {
        Self {
            answers: Mutex::default(),
            changed: Condvar::new(),
            wake,
        }
    }

    fn answer(&self, f: impl FnOnce(&mut Answers)) {
        f(&mut lock(&self.answers));
        self.changed.notify_all();
        (self.wake)();
    }

    pub(super) fn note_taken(&self, serial: u64) {
        self.answer(|a| a.taken = serial);
    }

    pub(super) fn note_lost(&self) {
        self.answer(|a| a.lost = true);
    }

    pub(super) fn note_ended(&self, end: End) {
        self.answer(|a| {
            a.end = Some(end);
            a.ended = true;
        });
    }

    pub(super) fn add_copy(&self, copy: Picture) {
        self.answer(|a| a.copies.push_back(copy));
    }

    /// Give up the oldest frame the interface has not taken, for its texture.
    pub(super) fn drop_oldest_copy(&self) -> bool {
        let oldest = {
            let mut a = lock(&self.answers);
            let oldest = a.copies.pop_front();
            a.copies_dropped += u64::from(oldest.is_some());
            oldest
        };
        oldest.is_some()
    }

    /// The serial of the newest frame the presenter took; 0 before the first.
    pub(crate) fn taken(&self) -> u64 {
        lock(&self.answers).taken
    }

    #[cfg(test)]
    pub(crate) fn lost(&self) -> bool {
        lock(&self.answers).lost
    }

    pub(crate) fn next_copy(&self) -> Option<Picture> {
        lock(&self.answers).copies.pop_front()
    }

    /// The composited frames dropped since this was last asked.
    pub(crate) fn take_copies_dropped(&self) -> u64 {
        std::mem::take(&mut lock(&self.answers).copies_dropped)
    }

    pub(crate) fn has_ended(&self) -> bool {
        lock(&self.answers).ended
    }

    /// How the thread ended, answered once.
    pub(crate) fn take_end(&self) -> Option<End> {
        lock(&self.answers).end.take()
    }

    /// Wait, at most `limit`, for the thread to end. Never on the event
    /// thread of a program with an interface thread.
    pub(crate) fn wait_ended(&self, limit: Duration) -> bool {
        crate::shell::event_host::assert_may_wait();
        let until = Instant::now() + limit;
        let mut answers = lock(&self.answers);
        while !answers.ended {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            answers = self
                .changed
                .wait_timeout(answers, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        true
    }
}
