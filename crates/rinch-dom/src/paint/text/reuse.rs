//! Buffers the text paint hands on from one text to the next (#3316).
//!
//! A paint draws every text of the page, and each draw used to collect its
//! glyphs into vectors of its own: a page of a hundred texts allocated a few
//! hundred times a frame for buffers of the same few sizes. These pools keep
//! the emptied buffers on the thread for the next text.
//!
//! A buffer is taken out of its pool and given back when its user is done, so
//! a nested draw (an inline-block's text drawn while its line's text is
//! collected) takes a buffer of its own, and a pool never lends one buffer
//! twice. What a pool keeps is bounded twice: [`KEEP`] buffers at most, and
//! none bigger than [`MAX_CAPACITY`] elements, so one huge `<pre>` does not
//! leave megabytes behind it.

use std::cell::RefCell;
use std::thread::LocalKey;

use crate::paint::painter::PaintGlyph;

/// The most buffers a pool keeps: deeper than texts nest in practice.
const KEEP: usize = 8;

/// The largest buffer a pool keeps, in elements. A buffer grown past it
/// (one run or line of thousands of glyphs) is let go rather than kept.
const MAX_CAPACITY: usize = 4096;

/// A pool of emptied buffers.
pub(super) type Pool<T> = LocalKey<RefCell<Vec<Vec<T>>>>;

thread_local! {
    /// The glyphs of a [`PaintLine`](super::paint_text::PaintLine).
    pub(super) static LINE_GLYPHS: RefCell<Vec<Vec<parley::layout::Glyph>>> =
        const { RefCell::new(Vec::new()) };
    /// The glyphs of a stretch of a run `draw_text` draws at once.
    pub(super) static STRETCH_GLYPHS: RefCell<Vec<Vec<PaintGlyph>>> =
        const { RefCell::new(Vec::new()) };
    /// The x extents a stretch's decorations are drawn over.
    pub(super) static STRETCH_SEGMENTS: RefCell<Vec<Vec<(f32, f32)>>> =
        const { RefCell::new(Vec::new()) };
}

/// An empty buffer, the pool's if it has one. `try_with`: a paint while the
/// thread's locals are torn down still gets a buffer, a fresh one.
pub(super) fn take<T>(pool: &'static Pool<T>) -> Vec<T> {
    pool.try_with(|p| p.borrow_mut().pop())
        .ok()
        .flatten()
        .unwrap_or_default()
}

/// Give back a buffer [`take`] lent, emptied, unless the pool is full or the
/// buffer grew too big to keep.
pub(super) fn give<T>(pool: &'static Pool<T>, mut buffer: Vec<T>) {
    if buffer.capacity() == 0 || buffer.capacity() > MAX_CAPACITY {
        return;
    }
    buffer.clear();
    let _ = pool.try_with(|p| {
        let mut p = p.borrow_mut();
        if p.len() < KEEP {
            p.push(buffer);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        static TEST_POOL: RefCell<Vec<Vec<u32>>> = const { RefCell::new(Vec::new()) };
    }

    #[test]
    fn a_buffer_given_back_is_lent_again_emptied() {
        let mut buffer = take(&TEST_POOL);
        buffer.extend([1, 2, 3]);
        let at = buffer.as_ptr();
        give(&TEST_POOL, buffer);
        let again = take(&TEST_POOL);
        assert!(again.is_empty());
        assert_eq!(again.as_ptr(), at, "the same allocation, reused");
        // Two lent at once are two buffers.
        let other = take(&TEST_POOL);
        assert_ne!(other.as_ptr(), again.as_ptr());
    }

    #[test]
    fn a_pool_keeps_neither_too_many_nor_too_big_buffers() {
        TEST_POOL.with(|p| p.borrow_mut().clear());
        give(&TEST_POOL, Vec::with_capacity(MAX_CAPACITY + 1));
        assert_eq!(TEST_POOL.with(|p| p.borrow().len()), 0);
        for _ in 0..KEEP + 3 {
            give(&TEST_POOL, Vec::with_capacity(4));
        }
        assert_eq!(TEST_POOL.with(|p| p.borrow().len()), KEEP);
    }
}
