//! Which pixels each software frame changed (#3312), so that a present
//! copies only those into a buffer that already holds an older frame.
//!
//! Every change to the software painter's pixels moves
//! [`RinchApp::pixels_generation`](super::RinchApp::pixels_generation) on by
//! one and records here what it changed: the damage rects a partial repaint
//! cleared and painted (with the overlays and the surface-edge strips
//! `cover_surface_edges` rewrote), or the whole frame. A softbuffer buffer
//! that last showed generation `g` (its age says how many presents ago that
//! was) needs only the union of what changed after `g`: [`PixelsLog::since`].

use std::collections::VecDeque;

/// A rectangle of device pixels, `x0..x1` by `y0..y1`, non-empty.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PixelRect {
    pub(crate) x0: u32,
    pub(crate) y0: u32,
    pub(crate) x1: u32,
    pub(crate) y1: u32,
}

impl PixelRect {
    /// `x0..x1` by `y0..y1`, or `None` when that is empty.
    pub(crate) fn new(x0: u32, y0: u32, x1: u32, y1: u32) -> Option<Self> {
        (x0 < x1 && y0 < y1).then_some(Self { x0, y0, x1, y1 })
    }

    /// The part of `self` inside a `width` x `height` frame, if any.
    pub(crate) fn clamped(self, width: u32, height: u32) -> Option<Self> {
        Self::new(self.x0, self.y0, self.x1.min(width), self.y1.min(height))
    }
}

/// What one frame of pixels changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PixelsChange {
    /// Every pixel may have changed: a full repaint, a resize.
    Full,
    /// Only the pixels inside these rects changed.
    Rects(Vec<PixelRect>),
}

/// How many frames of changes are kept: as far back as any buffer a present
/// copies into can be. softbuffer keeps at most two buffers on Wayland and
/// one on X11, so a buffer's age is never past 2; a few more frames cover
/// redraws that presented nothing.
const LOG_FRAMES: usize = 8;

/// The changes of the last [`LOG_FRAMES`] generations of the painter's pixels.
#[derive(Debug, Default)]
pub(crate) struct PixelsLog {
    /// `(generation, change)`, oldest first; the generations are consecutive.
    entries: VecDeque<(u64, PixelsChange)>,
}

impl PixelsLog {
    /// Record that `generation` (the one after the last recorded) changed
    /// `change`. A generation that does not follow the last one recorded
    /// starts the log again, since the frames in between are unknown.
    pub(crate) fn record(&mut self, generation: u64, change: PixelsChange) {
        if self
            .entries
            .back()
            .is_some_and(|(last, _)| last.checked_add(1) != Some(generation))
        {
            self.entries.clear();
        }
        if self.entries.len() == LOG_FRAMES {
            self.entries.pop_front();
        }
        self.entries.push_back((generation, change));
    }

    /// The pixels that changed from frame `shown` to frame `current`: `None`
    /// when that is every pixel, or is not known (a frame in between is
    /// past the log, or `shown` is after `current`).
    ///
    /// Read only by the softbuffer presenter (`windowing`). Android's shell
    /// presents whole frames, since its buffers always report age 0.
    #[cfg(any(test, feature = "windowing"))]
    pub(crate) fn since(&self, shown: u64, current: u64) -> Option<Vec<PixelRect>> {
        if shown > current {
            return None;
        }
        let mut rects = Vec::new();
        let mut want = shown;
        for (generation, change) in &self.entries {
            if *generation <= shown {
                continue;
            }
            if *generation > current {
                break;
            }
            if *generation != want + 1 {
                return None;
            }
            match change {
                PixelsChange::Full => return None,
                PixelsChange::Rects(r) => rects.extend_from_slice(r),
            }
            want = *generation;
        }
        (want == current).then_some(rects)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x0: u32, y0: u32, x1: u32, y1: u32) -> PixelRect {
        PixelRect::new(x0, y0, x1, y1).unwrap()
    }

    #[test]
    fn since_unions_the_frames_after_the_shown_one() {
        let mut log = PixelsLog::default();
        log.record(1, PixelsChange::Full);
        log.record(2, PixelsChange::Rects(vec![r(0, 0, 4, 4)]));
        log.record(3, PixelsChange::Rects(vec![r(8, 8, 9, 9)]));
        assert_eq!(log.since(3, 3), Some(vec![]));
        assert_eq!(log.since(2, 3), Some(vec![r(8, 8, 9, 9)]));
        assert_eq!(log.since(1, 3), Some(vec![r(0, 0, 4, 4), r(8, 8, 9, 9)]));
        // Frame 1 was a full repaint: a buffer from before it is all stale.
        assert_eq!(log.since(0, 3), None);
        assert_eq!(log.since(4, 3), None);
    }

    #[test]
    fn a_frame_past_the_log_is_unknown() {
        let mut log = PixelsLog::default();
        for g in 1..=(LOG_FRAMES as u64 + 2) {
            log.record(g, PixelsChange::Rects(vec![r(0, 0, 1, 1)]));
        }
        let last = LOG_FRAMES as u64 + 2;
        assert!(log.since(last - LOG_FRAMES as u64, last).is_some());
        assert_eq!(log.since(1, last), None);
    }

    #[test]
    fn a_gap_in_generations_starts_the_log_again() {
        let mut log = PixelsLog::default();
        log.record(1, PixelsChange::Rects(vec![r(0, 0, 1, 1)]));
        log.record(3, PixelsChange::Rects(vec![r(0, 0, 1, 1)]));
        assert_eq!(log.since(1, 3), None);
        assert_eq!(log.since(2, 3), Some(vec![r(0, 0, 1, 1)]));
    }

    #[test]
    fn clamped_keeps_the_part_inside_the_frame() {
        assert_eq!(r(5, 5, 20, 20).clamped(10, 8), Some(r(5, 5, 10, 8)));
        assert_eq!(r(12, 0, 20, 4).clamped(10, 8), None);
    }
}
