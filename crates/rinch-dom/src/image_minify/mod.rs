//! Minified copies of decoded images (#2456, #2534): a raster image drawn
//! at half its natural size or less is drawn from a mipmap level of it, as Chrome
//! draws it, not sampled straight from its full pixels.
//!
//! Both painters sample an `<img>` from its own pixels: the software painter
//! nearest-neighbour, Vello bilinearly, neither with mipmaps. Drawn at 0.4x,
//! the samples are 2.5 source pixels apart, so a 1px line falls between two
//! of them and is dropped. Thin strokes of small text baked into a picture —
//! the bars of an E, the tail of a $ — go with it.
//!
//! Chrome 157 draws a minified picture from a mipmap level, on its software
//! and GPU rasters alike, as its image decode cache (cc's `MipMapUtil`)
//! makes one: level `L` is `ceil(side / 2^L)` on each side, the deepest
//! level still no smaller than the drawn size on *both* axes (so the less
//! reduced axis picks it), and it is filled by Skia scaling the picture to
//! that size, which itself samples Skia's `SkMipmap` (each level half the
//! one above rounding down, each pixel the 2x2 sum of the four above it
//! premultiplied and truncated, 1-2-1 across an odd side) bilinearly. When
//! every side halves exactly the two agree and the level is the `SkMipmap`
//! level itself. The draw then samples the level bilinearly. Measured
//! against Chrome's screenshots (#2534, `rinch/tests/it/image_filter_2534.rs`)
//! that model is exact at 1/2 and 1/8 and within about 1.4 a channel on
//! average everywhere else measured, odd sides included. A box filter to the
//! drawn size, and Mitchell or Lanczos-3 resampling, are 6 to 7 a channel
//! off at 1/3: they blur what Chrome's level-then-bilinear keeps sharp. #2456
//! first box-filtered to the drawn scale rounded up to a quarter octave;
//! that was softer than Chrome (#2534). Halving an odd side down to the
//! level instead of scaling to `ceil` was 13 a channel off (#2629 review).
//!
//! So [`minified`] makes the level ([`mip_level`], [`level_size`],
//! [`mip_downscale`]) of a draw scaled to about 1/2 or less on both axes,
//! and the painter draws it the rest of the way bilinearly
//! (`ImageSampling::Smooth`
//! (crate::paint::painter::ImageSampling::Smooth), the software painter
//! included). A draw at level 0 samples the image itself, bilinearly when
//! some axis is below 1x ([`MINIFY_BELOW`], [`smooth`]): the software
//! painter's own `Auto` is nearest, which at 0.6x drops a 1px line in three.
//! A picture whose scale moves continuously (a zoom, a
//! `transform` transition) makes a new copy only every octave.
//! `image-rendering: pixelated`/`crisp-edges` asks for nearest-neighbour and
//! is never minified.
//!
//! The copies live in a per-thread cache like the SVG rasters'
//! ([`crate::svg_image`]): keyed by the image's identity and the copy's size,
//! held within [`MINIFY_BUDGET_BYTES`], let go after [`MINIFY_IDLE_FRAMES`]
//! painted frames unused. Each copy is a [`DecodedImage`] of its own, so the
//! software painter keeps its premultiplied form and Vello one atlas image
//! for it across frames. A frame makes copies of at most
//! [`MAX_MINIFY_WORK_PER_FRAME`] source pixels; an image past that is drawn
//! from its full pixels this frame, counted in [`refusals`], and the paint
//! asks for it to be painted again on the next frame (`NodeTree`'s
//! `minify_deferred`), so a page of large pictures is filtered over a few
//! frames rather than left aliased until something else repaints.
//!
//! An image larger than the whole budget (#2747: a 4200x4200 picture is
//! 17.6M pixels) could never be afforded in one frame, and was refused on
//! every frame: the paint asked for it again each time, so the app never went
//! idle and the picture was never filtered. Its level is made across frames
//! instead (`Job`): each frame makes as many rows of the level in progress as
//! the budget left affords (at least one on a frame that has made nothing
//! else), byte for byte what [`mip_downscale`] makes in one go.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;

use peniko::kurbo::Affine;

use crate::image_cache::DecodedImage;

/// A draw that scales the image below this on either axis samples it
/// bilinearly ([`smooth`]), from its mipmap level when it has one. 0.75
/// before the #2629 review, which left 0.75x to 1x nearest on the software
/// painter where Chrome is bilinear.
pub const MINIFY_BELOW: f64 = 1.0;

/// The bytes every minified copy on one thread may hold together: 64 MB,
/// charged at 8 bytes a pixel (the copy, and the painter's premultiplied copy
/// or GPU blob of it), as the SVG rasters are.
pub const MINIFY_BUDGET_BYTES: usize = 64 << 20;

/// Painted frames a copy may go unused before it is let go.
pub const MINIFY_IDLE_FRAMES: u64 = 60;

/// Painted frames a level made across frames ([`Job`]) may go without being
/// drawn before the rows made so far are let go (#2747).
const JOB_IDLE_FRAMES: u64 = 4;

/// The most source pixels one painted frame filters into new copies: 16M.
/// An opaque picture's level costs about 17 instructions a source pixel
/// (`rinch-bench`'s `full_paint::minified_picture_first` less
/// `minified_picture_cached`, #2534), under half of #2456's box filter. An
/// image that would pass it is drawn from its full pixels this frame.
pub const MAX_MINIFY_WORK_PER_FRAME: u64 = 16 << 20;

struct Entry {
    image: Arc<DecodedImage>,
    bytes: usize,
    last_frame: u64,
}

/// A copy of an image larger than a whole frame's budget, being made a band
/// of rows at a time over several frames (#2747). Each pass makes one level
/// from the one above it: Skia's halvings, and before them, when there are
/// none (a level-1 draw of an odd side), the premultiplied picture itself.
/// The source rows are read from the image each call, so the job holds only
/// what it made.
struct Job {
    /// The last level made, premultiplied; `None` while it is the source.
    level: Option<Vec<u8>>,
    /// Its size.
    w: usize,
    h: usize,
    /// Halvings still to make after `level`.
    halvings_left: u32,
    /// The rows of the next level made so far.
    next: Vec<u8>,
    next_rows: usize,
    /// Whether every source row read so far was opaque.
    opaque: bool,
    /// The premultiply pass found every row opaque: the level is the source
    /// itself, borrowed as [`mip_downscale`] borrows it, and nothing was kept.
    scanned: bool,
    last_frame: u64,
}

struct Cache {
    entries: HashMap<(u64, u32, u32), Entry>,
    /// Copies of images over the frame budget, in progress (#2747).
    jobs: HashMap<(u64, u32, u32), Job>,
    bytes: usize,
    frame: u64,
    /// Source pixels filtered this frame.
    work: u64,
}

thread_local! {
    static CACHE: RefCell<Cache> = RefCell::new(Cache {
        entries: HashMap::new(),
        jobs: HashMap::new(),
        bytes: 0,
        frame: 0,
        work: 0,
    });
    /// How many copies this thread has made (a test's count).
    static MADE: Cell<u64> = const { Cell::new(0) };
    /// How many draws the frame budget refused.
    static REFUSALS: Cell<u64> = const { Cell::new(0) };
    static WORK_BUDGET: Cell<u64> = const { Cell::new(MAX_MINIFY_WORK_PER_FRAME) };
}

/// How many draws on this thread the per-frame budget has refused a copy
/// (each drawn from the full image instead). A paint that sees it move asks
/// for the node again ([`crate::node::NodeTree`]'s `minify_deferred`), and a
/// background tile drawn while it moved is not cached.
pub fn refusals() -> u64 {
    REFUSALS.with(Cell::get)
}

/// The guard [`test_work_budget`] returns.
#[doc(hidden)]
pub struct WorkBudgetGuard(u64);

impl Drop for WorkBudgetGuard {
    fn drop(&mut self) {
        WORK_BUDGET.with(|b| b.set(self.0));
    }
}

/// Set this thread's per-frame work budget (a test's), restored when the
/// guard drops.
#[doc(hidden)]
pub fn test_work_budget(px: u64) -> WorkBudgetGuard {
    WorkBudgetGuard(WORK_BUDGET.with(|b| b.replace(px)))
}

/// One painted frame on the cache's clock: copies not drawn for
/// [`MINIFY_IDLE_FRAMES`] frames are let go, and the frame's work budget
/// starts again.
pub fn begin_frame() {
    CACHE.with_borrow_mut(|c| {
        c.frame += 1;
        c.work = 0;
        let frame = c.frame;
        let mut freed = 0;
        c.entries.retain(|_, e| {
            let keep = frame - e.last_frame <= MINIFY_IDLE_FRAMES;
            if !keep {
                freed += e.bytes;
            }
            keep
        });
        c.bytes -= freed;
        c.jobs
            .retain(|_, j| frame - j.last_frame <= JOB_IDLE_FRAMES);
    });
}

/// The copy of `image` at `w` x `h` this thread holds, if a draw has made it
/// ([`minified`]): what a cache entry takes in `image`'s place when every
/// draw of it is at that level or smaller (#3234). Counts as a use, so it is
/// not let go before it is drawn again.
pub(crate) fn cached_copy(image: &DecodedImage, w: u32, h: u32) -> Option<Arc<DecodedImage>> {
    CACHE.with_borrow_mut(|c| {
        let frame = c.frame;
        c.entries.get_mut(&(image.id(), w, h)).map(|e| {
            e.last_frame = frame;
            e.image.clone()
        })
    })
}

/// How many minified copies this thread has made.
#[doc(hidden)]
pub fn made() -> u64 {
    MADE.with(Cell::get)
}

/// The bytes this thread's copies are charged.
#[doc(hidden)]
pub fn held_bytes() -> usize {
    CACHE.with_borrow(|c| c.bytes)
}

/// The scale of each axis of `transform` (image pixels to device): the
/// lengths of its columns, so a rotation or skew does not change them.
fn axis_scales(transform: Affine) -> (f64, f64) {
    let [a, b, c, d, _, _] = transform.as_coeffs();
    (a.hypot(b), c.hypot(d))
}

/// `n / 2^level` rounded up, at least 1: a side of mipmap level `level`.
fn ceil_shift(n: u32, level: u32) -> u32 {
    (((u64::from(n) + (1u64 << level) - 1) >> level) as u32).max(1)
}

/// The mipmap level a draw of a `w` x `h` image under `transform` samples,
/// as Chrome's image decode cache picks it (cc's `MipMapUtil`): the deepest
/// level whose size ([`level_size`]) is still no smaller than the drawn
/// size on both axes, so it is chosen by the less reduced axis (a draw at
/// exactly 1/2 of an even side is level 1 at 1:1). 0 (the image itself)
/// for a draw above about 1/2 on some axis, or an unusable one.
pub fn mip_level(w: u32, h: u32, transform: Affine) -> u32 {
    let (sx, sy) = axis_scales(transform);
    if !(sx.is_finite() && sy.is_finite()) || w == 0 || h == 0 {
        return 0;
    }
    // The drawn size, less a hair so a scale computed as 299/599 still
    // counts 299 as reached.
    let (dw, dh) = (f64::from(w) * sx - 1e-6, f64::from(h) * sy - 1e-6);
    let mut level = 0;
    while level < 31
        && (ceil_shift(w, level) > 1 || ceil_shift(h, level) > 1)
        && f64::from(ceil_shift(w, level + 1)) >= dw
        && f64::from(ceil_shift(h, level + 1)) >= dh
    {
        level += 1;
    }
    level
}

/// The size of mipmap level `level` of a `w` x `h` image, as Chrome sizes
/// it: each side `side / 2^level` rounded **up**, at least 1. (Skia's own
/// `SkMipmap` rounds down; Chrome scales the picture to this size with it,
/// [`mip_downscale`].)
pub fn level_size(w: u32, h: u32, level: u32) -> (u32, u32) {
    (ceil_shift(w, level), ceil_shift(h, level))
}

/// The size of the copy a draw of `image` under `transform` (image pixels to
/// device) is drawn from: its [`mip_level`]'s size, or `None` when it is
/// drawn from the image itself: a vector image, an empty one, a draw at
/// level 0.
pub fn target_size(image: &DecodedImage, transform: Affine) -> Option<(u32, u32)> {
    if image.vector().is_some() || image.width == 0 || image.height == 0 {
        return None;
    }
    let level = mip_level(image.width, image.height, transform);
    let size = level_size(image.width, image.height, level);
    (size != (image.width, image.height)).then_some(size)
}

/// Whether a draw of a raster image under `transform` should sample it
/// bilinearly: it scales some axis below [`MINIFY_BELOW`] (1x, less a
/// hair). Chrome samples a minified picture bilinearly, from its level or
/// from the picture itself; the software painter's own `Auto` is nearest,
/// which drops whole source pixels there (11.6 a channel off Chrome on
/// average at 0.76x, #2629 review).
pub fn smooth(transform: Affine) -> bool {
    let (sx, sy) = axis_scales(transform);
    sx < MINIFY_BELOW - 1e-6 || sy < MINIFY_BELOW - 1e-6
}

/// The copy of `image` to draw under `transform`, when the draw is
/// minified ([`target_size`]): made on its first draw at that size and kept.
/// `None` draws `image` itself.
pub fn minified(image: &DecodedImage, transform: Affine) -> Option<Arc<DecodedImage>> {
    let (w, h) = target_size(image, transform)?;
    let steps = mip_level(image.width, image.height, transform);
    level_copy(image, w, h, steps)
}

/// The copy of `image` at `w` x `h`, `steps` mipmap levels below it, made
/// now if this thread holds none: what a document's cache takes in
/// `image`'s place when a regrow's floor keeps it at a level no draw made
/// (#3234). The same copy a draw at that size takes, made under the same
/// per-frame budget: `None` when the budget refused it (counted in
/// [`refusals`]), or while a copy larger than a whole frame's budget is
/// still being made.
pub(crate) fn level_copy(
    image: &DecodedImage,
    w: u32,
    h: u32,
    steps: u32,
) -> Option<Arc<DecodedImage>> {
    let key = (image.id(), w, h);
    let src_px = u64::from(image.width) * u64::from(image.height);
    let budget = WORK_BUDGET.with(Cell::get);
    let hit = CACHE.with_borrow_mut(|c| {
        let frame = c.frame;
        if let Some(e) = c.entries.get_mut(&key) {
            e.last_frame = frame;
            return Some(Some(e.image.clone()));
        }
        // Larger than a whole frame's budget: made across frames (#2747).
        if src_px > budget {
            return None;
        }
        if c.work + src_px > budget {
            REFUSALS.with(|r| r.set(r.get() + 1));
            return Some(None);
        }
        c.work += src_px;
        None
    });
    if let Some(hit) = hit {
        return hit;
    }
    let pixels = if src_px > budget {
        let Some(pixels) = advance_job(key, image, w, h, budget) else {
            REFUSALS.with(|r| r.set(r.get() + 1));
            return None;
        };
        pixels
    } else {
        mip_downscale(&image.data, image.width, image.height, w, h)
    };
    // A level of the same file (#3234): a cache entry may hold it in place of
    // `image`, the pixels shared.
    let copy = Arc::new(DecodedImage::reduced_from(image, pixels, w, h, steps));
    MADE.with(|m| m.set(m.get() + 1));
    let bytes = w as usize * h as usize * 8;
    CACHE.with_borrow_mut(|c| {
        // Least recently used first, never one this frame has drawn.
        let frame = c.frame;
        while c.bytes + bytes > MINIFY_BUDGET_BYTES {
            let Some(oldest) = c
                .entries
                .iter()
                .filter(|(_, e)| e.last_frame < frame)
                .min_by_key(|(_, e)| e.last_frame)
                .map(|(k, _)| *k)
            else {
                break;
            };
            if let Some(e) = c.entries.remove(&oldest) {
                c.bytes -= e.bytes;
            }
        }
        c.bytes += bytes;
        c.entries.insert(
            key,
            Entry {
                image: copy.clone(),
                bytes,
                last_frame: frame,
            },
        );
    });
    Some(copy)
}

mod filter;
mod job;
#[cfg(test)]
mod tests;

pub use filter::mip_downscale;
use job::advance_job;
