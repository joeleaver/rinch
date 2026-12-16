//! The per-thread raster cache: its budget, frame-based eviction, and the
//! counters tests read.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;

use super::{RASTER_BUDGET_BYTES, RASTER_IDLE_FRAMES};
use crate::image_cache::DecodedImage;

/// The SVG rasters of one thread (the painting one): see the `svg_image`
/// module doc.
pub(super) struct RasterCache {
    pub(super) entries: HashMap<(u64, u64, u64), RasterEntry>,
    pub(super) bytes: usize,
    pub(super) frame: u64,
}

pub(super) struct RasterEntry {
    pub(super) raster: Arc<DecodedImage>,
    /// The drawn size the raster's pixels hold (its pixel grid may be a
    /// fraction of a pixel larger).
    pub(super) drawn: (f64, f64),
    pub(super) bytes: usize,
    pub(super) last_frame: u64,
}

thread_local! {
    pub(super) static RASTERS: RefCell<RasterCache> = RefCell::new(RasterCache {
        entries: HashMap::new(),
        bytes: 0,
        frame: 0,
    });
    pub(super) static BUDGET: Cell<usize> = const { Cell::new(RASTER_BUDGET_BYTES) };
    /// How many times this thread gave usvg a document, and resvg a tree to
    /// draw (tests' counts: a refusal must come before either).
    pub(super) static USVG_PARSES: Cell<u64> = const { Cell::new(0) };
    pub(super) static RESVG_RENDERS: Cell<u64> = const { Cell::new(0) };
}

/// How many documents this thread has handed usvg to parse. A test's count:
/// an input [`decode_svg`] refuses by its own checks must not reach usvg,
/// where the attacks this module stops spend their time.
#[doc(hidden)]
pub fn usvg_parses() -> u64 {
    USVG_PARSES.with(Cell::get)
}

/// How many rasters this thread has asked resvg to draw, refused or not. A
/// test's count: a raster refused by its estimate must not reach resvg.
#[doc(hidden)]
pub fn resvg_renders() -> u64 {
    RESVG_RENDERS.with(Cell::get)
}

/// A new painted frame on this thread (`paint::paint_document` calls it):
/// the rasters the last one used may now be evicted, and those no frame has
/// used for [`RASTER_IDLE_FRAMES`] frames are let go.
pub fn begin_frame() {
    RASTERS.with_borrow_mut(|c| {
        c.frame += 1;
        let frame = c.frame;
        let mut freed = 0;
        c.entries.retain(|_, e| {
            let keep = frame - e.last_frame <= RASTER_IDLE_FRAMES;
            if !keep {
                freed += e.bytes;
            }
            keep
        });
        c.bytes -= freed;
    });
}

/// The bytes this thread's SVG rasters hold, as charged (a test's count).
#[doc(hidden)]
pub fn raster_bytes() -> usize {
    RASTERS.with_borrow(|c| c.bytes)
}

/// The guard [`test_budget`] returns.
#[doc(hidden)]
pub struct BudgetGuard(usize);

impl Drop for BudgetGuard {
    fn drop(&mut self) {
        BUDGET.with(|b| b.set(self.0));
    }
}

/// Set this thread's raster budget until the guard drops (a test's knob).
#[doc(hidden)]
pub fn test_budget(bytes: usize) -> BudgetGuard {
    BudgetGuard(BUDGET.with(|b| b.replace(bytes)))
}
