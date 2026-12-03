use super::{
    ANONYMOUS_PAINTER, AtlasStats, GlyphAtlas, PAINTER_STALE_GENERATIONS, PainterFrames,
    outline_bytes,
};

impl GlyphAtlas {
    /// A new painter drawing from this atlas: the id it starts its frames with
    /// ([`Self::begin_painter_frame`]) and gives back when dropped
    /// ([`Self::forget_painter`]).
    pub fn register_painter(&mut self) -> u32 {
        let id = self.next_painter;
        self.next_painter = self.next_painter.wrapping_add(1).max(ANONYMOUS_PAINTER + 1);
        id
    }

    /// The painter `id` is gone: its frames protect nothing any more.
    pub fn forget_painter(&mut self, id: u32) {
        self.painters.remove(&id);
    }

    /// Start a new generation for a frame of the painter `id` (each painter's
    /// `reset`). What it drew in its last frame stays protected while this
    /// one runs, as does what every other painter drew in its own last and
    /// current frames: two windows sharing the atlas never evict each other's
    /// screens (#2301 review). Then trims what nothing protects down to the
    /// budget, so the overshoot of a frame bigger than the budget is given
    /// back on the frames after it, whether or not they draw text.
    ///
    /// Answers the masks that trim evicted, for the painter's counters.
    pub fn begin_painter_frame(&mut self, id: u32) -> u64 {
        self.generation += 1;
        let generation = self.generation;
        let f = self.painters.entry(id).or_insert(PainterFrames {
            last: generation,
            current: generation,
        });
        f.last = f.current;
        f.current = generation;
        let mut stats = AtlasStats::default();
        if self.bytes > self.budget {
            self.evict(&mut stats);
        }
        stats.evictions
    }

    /// [`Self::begin_painter_frame`] for an anonymous painter (tests, and any
    /// caller with one painter and no id).
    pub fn begin_frame(&mut self) -> u64 {
        self.begin_painter_frame(ANONYMOUS_PAINTER)
    }

    /// The oldest generation eviction must keep: the start of the last
    /// finished frame of every painter that has started a frame recently.
    /// With no such painter, the current generation.
    fn protected_from(&self) -> u64 {
        let generation = self.generation;
        self.painters
            .values()
            .filter(|f| generation - f.current <= PAINTER_STALE_GENERATIONS)
            .map(|f| f.last)
            .min()
            .unwrap_or(generation)
            .min(generation)
    }

    /// Evict, oldest generation first, down to three quarters of the budget,
    /// never what [`Self::protected_from`] keeps.
    pub(super) fn evict(&mut self, stats: &mut AtlasStats) {
        let target = self.budget / 4 * 3;
        let keep_from = self.protected_from();
        let mut all: Vec<(u64, usize, u32)> = Vec::new();
        for (ri, run) in self.runs.iter().enumerate() {
            for (&k, e) in &run.glyphs {
                all.push((e.used, ri, k));
            }
        }
        all.sort_unstable();
        for (used, ri, k) in all {
            // Never what a painter's last or current frame drew: the frame
            // still draws it, and dropping it would rasterise it again the
            // next time that painter repaints the same screen.
            if self.bytes <= target || used >= keep_from {
                break;
            }
            let run = &mut self.runs[ri];
            if let Some(e) = run.glyphs.remove(&k) {
                self.bytes -= e.bytes();
                stats.evictions += 1;
                // The glyph's kept outline goes with any of its masks: another
                // bucket of it hints it again.
                if let Some(o) = run.outlines.remove(&((k >> 2) as u16)) {
                    let n = outline_bytes(&o);
                    self.bytes -= n;
                    run.outline_bytes -= n;
                }
            }
        }
        let bytes = &mut self.bytes;
        self.runs.retain(|r| {
            let keep = !r.glyphs.is_empty();
            if !keep {
                *bytes -= r.outline_bytes;
            }
            keep
        });
        self.last = 0;
    }

    /// Drop the quarter of the runs drawn longest ago, whole.
    pub(super) fn evict_runs(&mut self, stats: &mut AtlasStats) {
        let mut order: Vec<(u64, usize)> = self
            .runs
            .iter()
            .enumerate()
            .map(|(i, r)| (r.used, i))
            .collect();
        order.sort_unstable();
        let keep_from = self.protected_from();
        let drop: std::collections::HashSet<usize> = order
            .iter()
            .take(self.runs.len() / 4 + 1)
            .filter(|&&(used, _)| used < keep_from)
            .map(|&(_, i)| i)
            .collect();
        let mut i = 0;
        let bytes = &mut self.bytes;
        self.runs.retain(|r| {
            let keep = !drop.contains(&i);
            i += 1;
            if !keep {
                *bytes -= r.bytes();
                stats.evictions += r.glyphs.len() as u64;
            }
            keep
        });
        self.last = 0;
        let live: std::collections::HashSet<(u64, u32)> = self
            .runs
            .iter()
            .map(|r| (r.key.font_id, r.key.font_index))
            .collect();
        self.font_keys.retain(|k, _| live.contains(k));
    }

    /// Drop every run drawn in the font file at `bytes` (the same bytes by
    /// address and length, whichever blob wraps them: each font context
    /// registers an app's face under a blob of its own), and with them the
    /// atlas's hold on the file. Returns how many runs went.
    ///
    /// For in-memory bytes whose owner is going away, an app dropped with the
    /// faces it registered (#2101): a run holds its font file
    /// (`Run::font`), so without this the bytes would outlive
    /// the app until eviction reached its runs. Unlike eviction it drops a run
    /// a painter's frame drew: the painter that drew it is the owner's.
    pub fn forget_font_bytes(&mut self, bytes: &[u8]) -> usize {
        let same = |r: &super::Run| {
            let data = r.font.data();
            data.as_ptr() == bytes.as_ptr() && data.len() == bytes.len()
        };
        let before = self.runs.len();
        let total = &mut self.bytes;
        self.runs.retain(|r| {
            let keep = !same(r);
            if !keep {
                *total -= r.bytes();
            }
            keep
        });
        let gone = before - self.runs.len();
        if gone > 0 {
            self.last = 0;
            let live: std::collections::HashSet<(u64, u32)> = self
                .runs
                .iter()
                .map(|r| (r.key.font_id, r.key.font_index))
                .collect();
            self.font_keys.retain(|k, _| live.contains(k));
        }
        gone
    }
}
