//! Thread tags: the pool of tags not in use, each with the generation
//! counter its next thread continues (#2778).

use std::collections::VecDeque;
use std::sync::Mutex;

use super::MAX_THREAD_TAG;

/// Thread tags not in use, each with the generation counter to resume from.
pub(super) struct TagPool {
    /// The next never-used tag.
    pub(super) fresh: u32,
    /// Tags released by threads that ended, oldest first, with where their
    /// generation counter stopped: the next thread to take one continues
    /// from there, so a handle to an ended thread's signal never names a
    /// signal of the new one.
    pub(super) free: VecDeque<(u32, u32)>,
}

static TAG_POOL: Mutex<TagPool> = Mutex::new(TagPool {
    fresh: 1,
    free: VecDeque::new(),
});

/// Take a thread tag and the counter to start from: `(0, 1)` when every tag is
/// in use (that thread's signals then name no thread, and are written as
/// before #2778).
pub(in crate::reactive) fn claim_thread_tag() -> (u32, u32) {
    TAG_POOL.lock().unwrap_or_else(|e| e.into_inner()).claim()
}

impl TagPool {
    /// See [`claim_thread_tag`].
    pub(super) fn claim(&mut self) -> (u32, u32) {
        if let Some(reused) = self.free.pop_front() {
            return reused;
        }
        if self.fresh <= MAX_THREAD_TAG {
            let tag = self.fresh;
            self.fresh += 1;
            return (tag, 1);
        }
        (0, 1)
    }

    /// See [`give_back`].
    pub(super) fn release(&mut self, tag: u32, counter: u32) {
        if tag != 0 {
            self.free.push_back((tag, counter));
        }
    }
}

/// Give an ended thread's tag back to the pool, with where its generation
/// counter stopped. Called by [`release_thread_tag`](super::release_thread_tag)
/// once the thread's queued entries are gone.
pub(super) fn give_back(tag: u32, counter: u32) {
    TAG_POOL
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .release(tag, counter);
}
