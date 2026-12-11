//! Copying only what changed into a softbuffer buffer (#3312).
//!
//! A software present used to convert and copy every pixel of the frame and
//! damage the whole surface, whatever the painter repainted. softbuffer says
//! how many presents ago a buffer was last shown (`Buffer::age`: 0 is a
//! buffer of unknown contents, 1 the frame on screen, 2 the one before on a
//! double-buffered surface), and the painter logs what each frame of pixels
//! changed ([`PixelsLog`]). A buffer that holds frame `g` then needs only
//! what changed after `g`: [`rects_to_copy`].

use std::collections::VecDeque;

use crate::app::pixels_log::{PixelRect, PixelsLog};

/// What a present's frame changed, for the target to copy no more than that.
#[derive(Clone, Copy)]
pub(crate) enum Changes<'a> {
    /// Not known: the whole frame is copied. A present outside the painter's
    /// generations (`present_pixels`), or a test's.
    Unknown,
    /// The painter's frame `generation`; `log` holds what each recent frame
    /// changed.
    Frame { generation: u64, log: &'a PixelsLog },
}

impl Changes<'_> {
    /// The frame's generation, if it has one.
    pub(crate) fn generation(&self) -> Option<u64> {
        match self {
            Changes::Unknown => None,
            Changes::Frame { generation, .. } => Some(*generation),
        }
    }
}

/// How many of a target's past presents it remembers: past any buffer age
/// softbuffer gives (2 at most, on Wayland).
pub(crate) const PRESENT_HISTORY: usize = 4;

/// The rects of the frame to copy into a buffer of `age` (softbuffer's),
/// given the generations of the target's past presents, the latest first
/// (`None` for one that had none): `None` when it is the whole frame (a new
/// buffer, one older than the history, one whose frame is unknown, or a
/// frame with no known changes).
pub(crate) fn rects_to_copy(
    age: u8,
    presented: &VecDeque<Option<u64>>,
    changes: &Changes<'_>,
) -> Option<Vec<PixelRect>> {
    let Changes::Frame { generation, log } = changes else {
        return None;
    };
    let shown = (*presented.get(usize::from(age).checked_sub(1)?)?)?;
    log.since(shown, *generation)
}

/// Record a present of `changes`' frame in `presented` ([`rects_to_copy`]).
pub(crate) fn note_presented(presented: &mut VecDeque<Option<u64>>, changes: &Changes<'_>) {
    presented.push_front(changes.generation());
    presented.truncate(PRESENT_HISTORY);
}

/// Write the RGBA8 `pixels` (`width` x `height`, tightly packed) into a
/// buffer of `stride` pixels a row: inside `rects` only, or (`None`) all of
/// it, padding included (`write_padding`).
pub(crate) fn copy_into(
    buffer: &mut [softbuffer::Pixel],
    stride: usize,
    pixels: &[u8],
    (width, height): (u32, u32),
    rects: Option<&[PixelRect]>,
    premultiplied: bool,
) {
    let (w, h) = (width as usize, height as usize);
    let convert = |x: usize, y: usize| {
        let base = (y * w + x) * 4;
        match pixels.get(base..base + 4) {
            Some(p) => softbuffer::Pixel::new_rgba(
                p[0],
                p[1],
                p[2],
                if premultiplied { p[3] } else { 0xFF },
            ),
            None => padding(premultiplied),
        }
    };
    match rects {
        None => {
            for (y, row) in buffer.chunks_exact_mut(stride).take(h).enumerate() {
                for (x, pixel) in row.iter_mut().enumerate() {
                    *pixel = if x < w {
                        convert(x, y)
                    } else {
                        padding(premultiplied)
                    };
                }
            }
        }
        Some(rects) => {
            for r in rects {
                let (x1, y1) = ((r.x1 as usize).min(w), (r.y1 as usize).min(h));
                for y in r.y0 as usize..y1 {
                    let row = &mut buffer[y * stride..y * stride + x1];
                    for (x, pixel) in row.iter_mut().enumerate().skip(r.x0 as usize) {
                        *pixel = convert(x, y);
                    }
                }
            }
        }
    }
}

/// A pixel outside the frame (a row's padding past its width): clear under
/// premultiplied alpha, opaque black on an opaque surface, which softbuffer
/// requires of every pixel (`present` asserts it).
fn padding(premultiplied: bool) -> softbuffer::Pixel {
    if premultiplied {
        softbuffer::Pixel::new_rgba(0, 0, 0, 0)
    } else {
        softbuffer::Pixel::new_rgba(0, 0, 0, 0xFF)
    }
}

/// `rects` as softbuffer's damage rects.
pub(crate) fn damage_rects(rects: &[PixelRect]) -> Vec<softbuffer::Rect> {
    rects
        .iter()
        .filter_map(|r| {
            Some(softbuffer::Rect {
                x: r.x0,
                y: r.y0,
                width: std::num::NonZeroU32::new(r.x1 - r.x0)?,
                height: std::num::NonZeroU32::new(r.y1 - r.y0)?,
            })
        })
        .collect()
}

#[cfg(test)]
#[path = "softbuffer_damage_tests.rs"]
mod tests;
