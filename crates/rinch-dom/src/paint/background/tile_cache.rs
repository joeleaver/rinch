//! The background tile cache (#1157): rasterised tiles kept across frames,
//! bounded by a byte budget.

use super::*;

#[cfg(feature = "software-renderer")]
/// Rasterised tiles, keyed by what decides their pixels: the image (the
/// gradient's angle and stops, or the url and the decoded image's identity)
/// and the raster size. One per document (`PaintDamage::background_tiles`), so it
/// goes with the document (#1157).
///
/// Bounded by [`TILE_CACHE_BUDGET`] bytes. A new tile that would pass it evicts
/// the least recently used entries, but never one the frame being painted has
/// used: if it still does not fit, it is kept for the rest of the frame only,
/// in `overflow` (cleared by the next `begin_frame`, bounded by the same
/// budget), so every other box of the frame that paints it hits (#1156,
/// review of #1758). The cache
/// was cleared whole there, so a working set just over the budget rasterised
/// every tile on every frame. Each painted frame ([`TileCache::begin_frame`],
/// from `paint_document`) also forgets the tiles no frame has used for
/// [`TILE_CACHE_IDLE_FRAMES`] frames (#1157), so the memory of a page that no
/// longer shows them is given back.
#[derive(Default)]
pub(crate) struct TileCache {
    entries: HashMap<(u64, u32, u32), TileEntry>,
    bytes: usize,
    /// Tiles that did not fit, kept for the frame that drew them.
    overflow: HashMap<(u64, u32, u32), Blob<u8>>,
    overflow_bytes: usize,
    /// The painted-frame clock: moved by every `begin_frame`.
    frame: u64,
}

#[cfg(feature = "software-renderer")]
pub(super) struct TileEntry {
    pixels: Blob<u8>,
    /// The `frame` that last used it.
    last_used: u64,
}

#[cfg(feature = "software-renderer")]
pub(super) const TILE_CACHE_BUDGET: usize = 32 * 1024 * 1024;

#[cfg(feature = "software-renderer")]
/// How many painted frames a tile may go unused before it is forgotten. A
/// partial repaint that does not reach the box counts as a frame that did not
/// use it, so this is generous: a caret blinking twice a second over a page
/// with a tiled background evicts its tile after 30 s, and the next paint of
/// the box rasterises it once again.
pub(crate) const TILE_CACHE_IDLE_FRAMES: u64 = 60;

#[cfg(feature = "software-renderer")]
impl TileCache {
    /// Start a painted frame: move the clock and forget every tile not used
    /// in the last [`TILE_CACHE_IDLE_FRAMES`] frames.
    pub(crate) fn begin_frame(&mut self) {
        self.frame += 1;
        self.overflow.clear();
        self.overflow_bytes = 0;
        let frame = self.frame;
        let mut freed = 0;
        self.entries.retain(|_, e| {
            let keep = frame - e.last_used <= TILE_CACHE_IDLE_FRAMES;
            if !keep {
                freed += e.pixels.len();
            }
            keep
        });
        self.bytes -= freed;
    }

    /// The bytes of tile pixels held, the frame's overflow included.
    pub(crate) fn bytes(&self) -> usize {
        self.bytes + self.overflow_bytes
    }

    pub(super) fn get(&mut self, key: &(u64, u32, u32)) -> Option<Blob<u8>> {
        let frame = self.frame;
        if let Some(e) = self.entries.get_mut(key) {
            e.last_used = frame;
            return Some(e.pixels.clone());
        }
        self.overflow.get(key).cloned()
    }

    /// Keep `pixels` under `key` if it fits the budget once the least recently
    /// used tiles not used this frame are evicted; otherwise evict nothing and
    /// keep it in the frame's overflow.
    pub(super) fn insert(&mut self, key: (u64, u32, u32), pixels: Blob<u8>) {
        let n = pixels.len();
        if self.bytes + n > TILE_CACHE_BUDGET {
            let frame = self.frame;
            let mut idle: Vec<(u64, (u64, u32, u32), usize)> = self
                .entries
                .iter()
                .filter(|(_, e)| e.last_used < frame)
                .map(|(k, e)| (e.last_used, *k, e.pixels.len()))
                .collect();
            let reclaimable: usize = idle.iter().map(|e| e.2).sum();
            if self.bytes - reclaimable + n > TILE_CACHE_BUDGET {
                // Bounded too: past the budget, the frame's earlier overflow
                // tiles make room (n alone never passes it: a tile is at most
                // `MAX_PATTERN_TILE_PX` * 4 bytes).
                if self.overflow_bytes + n > TILE_CACHE_BUDGET {
                    self.overflow.clear();
                    self.overflow_bytes = 0;
                }
                self.overflow_bytes += n;
                if let Some(old) = self.overflow.insert(key, pixels) {
                    self.overflow_bytes -= old.len();
                }
                return;
            }
            idle.sort_unstable_by_key(|e| e.0);
            for (_, k, len) in idle {
                if self.bytes + n <= TILE_CACHE_BUDGET {
                    break;
                }
                self.entries.remove(&k);
                self.bytes -= len;
            }
        }
        self.bytes += n;
        let last_used = self.frame;
        if let Some(old) = self.entries.insert(key, TileEntry { pixels, last_used }) {
            self.bytes -= old.pixels.len();
        }
    }
}

#[cfg(feature = "software-renderer")]
/// What decides a rasterised tile's pixels, besides its size.
pub(super) fn image_key(tree: &NodeTree, image: &BackgroundValue) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let lp_hash = |h: &mut std::collections::hash_map::DefaultHasher, v: LengthPercentageValue| {
        let (tag, a, b) = match v {
            LengthPercentageValue::Zero => (0u8, 0.0, 0.0),
            LengthPercentageValue::Length(px) => (1, px, 0.0),
            LengthPercentageValue::Percent(p) => (2, p, 0.0),
            LengthPercentageValue::Calc { px, pct } => (3, px, pct),
        };
        tag.hash(h);
        a.to_bits().hash(h);
        b.to_bits().hash(h);
    };
    let stops_hash = |h: &mut std::collections::hash_map::DefaultHasher,
                      stops: &[crate::computed_style::GradientStop]| {
        for s in stops {
            match s.position {
                Some(p) => lp_hash(h, p),
                None => 9u8.hash(h),
            }
            match s.color {
                Some(c) => {
                    for v in c.components {
                        v.to_bits().hash(h);
                    }
                }
                None => 0u8.hash(h),
            }
        }
    };
    match image {
        BackgroundValue::LinearGradient {
            angle_degrees,
            stops,
            repeating,
        } => {
            1u8.hash(&mut h);
            angle_degrees.to_bits().hash(&mut h);
            repeating.hash(&mut h);
            stops_hash(&mut h, stops);
        }
        BackgroundValue::RadialGradient {
            stops,
            shape,
            position_x,
            position_y,
            repeating,
        } => {
            2u8.hash(&mut h);
            repeating.hash(&mut h);
            lp_hash(&mut h, *position_x);
            lp_hash(&mut h, *position_y);
            match *shape {
                crate::computed_style::RadialShape::Circle(r) => {
                    0u8.hash(&mut h);
                    r.to_bits().hash(&mut h);
                }
                crate::computed_style::RadialShape::Ellipse(rx, ry) => {
                    1u8.hash(&mut h);
                    lp_hash(&mut h, rx);
                    lp_hash(&mut h, ry);
                }
                crate::computed_style::RadialShape::Extent { circle, extent } => {
                    2u8.hash(&mut h);
                    circle.hash(&mut h);
                    extent.hash(&mut h);
                }
            }
            stops_hash(&mut h, stops);
        }
        BackgroundValue::ConicGradient {
            from_degrees,
            stops,
            position_x,
            position_y,
            repeating,
        } => {
            4u8.hash(&mut h);
            from_degrees.to_bits().hash(&mut h);
            repeating.hash(&mut h);
            lp_hash(&mut h, *position_x);
            lp_hash(&mut h, *position_y);
            stops_hash(&mut h, stops);
        }
        BackgroundValue::Image { url } => {
            3u8.hash(&mut h);
            url.hash(&mut h);
            if let Some(d) = tree.image_cache.get(url) {
                d.id().hash(&mut h);
            }
        }
        BackgroundValue::None | BackgroundValue::Color(_) => 0u8.hash(&mut h),
    }
    h.finish()
}
