//! Thread tags: which are in use, and the generation counter each one's next
//! thread continues (#2778).
//!
//! Lock-free, because a thread takes its tag at its first signal, which may
//! be on a browser page's main thread, where a contended lock may not wait
//! (#3895).

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use super::MAX_THREAD_TAG;

/// Set in a tag's state while a live thread holds the tag. The low 32 bits
/// are the generation counter the next thread to take it starts from (`0`:
/// never used, which starts at 1).
const IN_USE: u64 = 1 << 32;

pub(super) struct TagPool {
    /// Each tag's state, by tag. Entry `0` ("no tag") is not used.
    tags: [AtomicU64; MAX_THREAD_TAG as usize + 1],
    /// Where the next search starts: one past the tag last given out, so a
    /// tag that was just given back is the last to be taken again.
    next: AtomicU32,
}

static TAG_POOL: TagPool = TagPool::new();

/// Take a thread tag and the counter to start from: `(0, 1)` when every tag is
/// in use (that thread's signals then name no thread, and are written as
/// before #2778).
pub(in crate::reactive) fn claim_thread_tag() -> (u32, u32) {
    TAG_POOL.claim()
}

/// Give an ended thread's tag back to the pool, with where its generation
/// counter stopped. Called by [`release_thread_tag`](super::release_thread_tag)
/// once the thread's queued entries are gone.
pub(super) fn give_back(tag: u32, counter: u32) {
    TAG_POOL.release(tag, counter);
}

impl TagPool {
    pub(super) const fn new() -> Self {
        Self {
            tags: [const { AtomicU64::new(0) }; MAX_THREAD_TAG as usize + 1],
            next: AtomicU32::new(1),
        }
    }

    /// See [`claim_thread_tag`].
    pub(super) fn claim(&self) -> (u32, u32) {
        let start = self.next.load(Ordering::Relaxed);
        for step in 0..MAX_THREAD_TAG {
            // Tags are 1..=MAX_THREAD_TAG.
            let tag = (start - 1 + step) % MAX_THREAD_TAG + 1;
            let state = &self.tags[tag as usize];
            let seen = state.load(Ordering::Relaxed);
            if seen & IN_USE != 0
                || state
                    .compare_exchange(seen, seen | IN_USE, Ordering::Acquire, Ordering::Relaxed)
                    .is_err()
            {
                // Held, or taken by another thread just now: try the next.
                continue;
            }
            self.next.store(tag % MAX_THREAD_TAG + 1, Ordering::Relaxed);
            return (tag, (seen as u32).max(1));
        }
        (0, 1)
    }

    /// See [`give_back`].
    pub(super) fn release(&self, tag: u32, counter: u32) {
        if tag != 0 {
            self.tags[tag as usize].store(u64::from(counter), Ordering::Release);
        }
    }
}
