//! The glyph-mask atlas both painters draw text from (#2286, stage 2).
//!
//! Each glyph is rasterised once by swash — the rasteriser the software
//! painter has always used, FreeType-grade on the design's coverage metric —
//! per **(font, size, hinting, emboldening, synthesis, variation instance,
//! glyph, x bucket)**, and kept as a one-byte-a-pixel coverage mask. The x bucket is the
//! glyph's horizontal sub-pixel position, quantised to [`SUBPIXEL_BUCKETS`]
//! steps, as upstream Vello's `glifo` does: a glyph at `x = 10.3` is the bucket
//! `0.25` mask drawn at whole pixel 10. Vertically a glyph sits on a whole
//! device pixel (the baseline is rounded), which is what hinting assumes.
//!
//! - **tiny-skia** blits the mask in the text colour
//!   ([`TinySkiaPainter::draw_glyphs`](super::skia_painter::TinySkiaPainter)).
//! - **Vello** draws the same mask, as an RGBA image with the coverage in
//!   every channel, through the fork's tinted alpha-mask image
//!   (`Scene::draw_image_mask`): the fine shader reads the coverage and paints
//!   the colour in it, so one mask serves every colour a glyph is drawn in
//!   (a `text-shadow`, a selection's recolouring, a hover). The image is one
//!   `Blob` for the mask's life, and Vello keys its GPU atlas on the blob's id,
//!   so a mask is uploaded once and stays resident while it is drawn.
//!
//! So the two painters draw identical glyph pixels wherever both use the
//! atlas. Why a tint, not a colour baked into each image (which works with
//! no fork change): subpixel masks need a per-channel composite against the
//! destination, which only the fine shader can do, and the tint word and
//! mask mode are where that goes (mode 2).
//!
//! **Subpixel (LCD) masks** (stage 3): a run with [`RunSpec::lcd`] is
//! rasterised at three times the resolution across the subpixels and
//! filtered with FreeType's LCD filter ([`MaskKind::Subpixel`]); both
//! painters composite it per channel over an opaque pixel and as grey
//! coverage elsewhere. See `docs/internals/paint-and-damage.md`
//! "Glyph-mask atlas" and "Subpixel (LCD) text".
//!
//! **What the atlas does not draw** (each painter's own path does): a glyph
//! under a rotation, skew or non-uniform scale (a uniform scale is
//! rasterised again at the device size, so HiDPI and `scale()` stay crisp), a
//! non-solid brush, on Vello a synthetic italic (Vello's glyph transform), and on
//! Vello a colour glyph (COLR, bitmap strikes: Vello draws those itself) and a
//! device size over [`ATLAS_MAX_FONT_PX`] (an outline is cheaper than its mask
//! there, and as sharp).
//!
//! **Eviction.** Every entry remembers the last generation it was drawn in
//! ([`GlyphAtlas::begin_frame`] starts one). Past [`GlyphAtlas::budget`]
//! accounted bytes, the entries drawn longest ago go first, down to three
//! quarters of the budget; if what one frame draws is bigger than the
//! budget, entries it drew go too (a frame never fails for it, the next one
//! rasterises again). Evicting is always safe: a Vello scene holds its own
//! reference to every mask it draws, and tiny-skia has already blitted.
//!
//! **GPU lifetime.** rinch holds no GPU resource here: the masks are CPU
//! blobs, and the texture they live in on the GPU is Vello's image atlas,
//! owned by the `Renderer`. A renderer made again after a device loss starts
//! with an empty atlas and uploads each mask the first time a scene draws it.

use std::collections::HashMap;

use peniko::{Blob, FontData};

mod colour_bitmap;

mod eviction;
mod mask;
mod placement;
mod rasterise;
mod size_churn;

pub use mask::{GlyphMask, LcdMode, MaskKind, grey_of};
pub use placement::{Placement, atlas_scale, place};
use rasterise::{Kept, Raster, rasterise};
pub use size_churn::{SIZE_MEMORY_FRAMES, SizeChurn};

#[cfg(test)]
mod tests;

/// Horizontal sub-pixel positions a glyph is rasterised at: `0`, `0.25`,
/// `0.5`, `0.75` of a pixel (upstream glifo's `SUBPIXEL_BUCKETS`).
pub const SUBPIXEL_BUCKETS: u8 = 4;

/// The largest device font size (px) the Vello painter draws through the
/// atlas; larger glyphs are drawn as outlines. A 64px glyph's mask is about
/// 64x64 coverage bytes (16 KiB on the GPU); an outline costs the same
/// whatever its size, and at this size it is as sharp as the mask.
pub const ATLAS_MAX_FONT_PX: f32 = 64.0;

/// Accounted bytes the atlas keeps by default before it evicts.
pub const DEFAULT_BUDGET: usize = 32 * 1024 * 1024;

/// Per-entry bookkeeping charged on top of the image bytes: the map slot, the
/// entry and the allocations' rounding (measured on the software painter's
/// former glyph cache: about 118 bytes; see the history of `GlyphCache`).
pub const ENTRY_OVERHEAD: usize = 128;

/// Distinct (font, size, hinting, emboldening, instance) runs kept at most:
/// past it, the runs drawn longest ago are dropped whole.
pub const MAX_RUNS: usize = 512;

/// What the atlas did, for the perf counters (`glyph_atlas_*`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AtlasStats {
    /// Glyphs drawn from a mask already in the atlas.
    pub hits: u64,
    /// Glyphs rasterised (then kept).
    pub misses: u64,
    /// Masks handed to the GPU for the first time: the RGBA image a Vello
    /// scene draws a mask through, made the first time one does. Vello uploads
    /// it when it first renders it, and again only if its own atlas dropped
    /// it (a renderer made again, or space it needed); those re-uploads are
    /// Vello's and are not counted.
    pub uploads: u64,
    /// Masks evicted to stay within the budget.
    pub evictions: u64,
}

impl AtlasStats {
    /// Add these counts to the current frame of `perf`.
    pub fn add_to(&self, perf: &crate::perf::PerfCounters) {
        use crate::perf::Counter;
        perf.add(Counter::GlyphAtlasHits, self.hits);
        perf.add(Counter::GlyphAtlasMisses, self.misses);
        perf.add(Counter::GlyphAtlasUploads, self.uploads);
        perf.add(Counter::GlyphAtlasEvictions, self.evictions);
    }

    /// The sum of two counts.
    pub fn merged(self, o: AtlasStats) -> AtlasStats {
        AtlasStats {
            hits: self.hits + o.hits,
            misses: self.misses + o.misses,
            uploads: self.uploads + o.uploads,
            evictions: self.evictions + o.evictions,
        }
    }
}

/// Everything about a glyph run that changes a glyph's pixels, except the
/// glyph and its bucket.
#[derive(Clone, PartialEq)]
struct RunKey {
    /// `Blob::id()` of the font file's bytes: unique per blob for the life
    /// of the process, so a font dropped and another loaded never alias.
    font_id: u64,
    font_index: u32,
    /// `f32::to_bits` of the device font size. Exact: real documents use a
    /// handful of sizes, and two sizes an ulp apart can rasterise differently.
    size_bits: u32,
    hint: bool,
    /// `f32::to_bits` of swash's emboldening strength (0 for none).
    embolden_bits: u32,
    /// `f32::to_bits` of the faux bold and of the faux italic's shear (#2296):
    /// a faux-bold mask is never a regular one, nor one only darkened.
    synthetic_bold_bits: u32,
    skew_bits: u32,
    coords: Box<[i16]>,
    /// Subpixel (LCD) masks in this mode, or grey ones.
    lcd: Option<LcdMode>,
    /// The face has COLR glyphs (#3151), whose foreground layers are drawn
    /// in `foreground`, the text colour: keyed by it. Other faces ignore it.
    colr: bool,
    foreground: [u8; 3],
}

impl RunKey {
    /// Whether this run holds `spec`'s masks.
    fn matches(&self, spec: &RunSpec<'_>) -> bool {
        self.font_id == spec.font.data.id()
            && self.font_index == spec.font.index
            && self.size_bits == spec.size.to_bits()
            && self.hint == spec.hint
            && self.embolden_bits == spec.embolden.to_bits()
            && self.synthetic_bold_bits == spec.synthetic_bold.to_bits()
            && self.skew_bits == spec.skew.to_bits()
            && *self.coords == *spec.coords
            && self.lcd == spec.lcd
            && (!self.colr || self.foreground == spec.foreground)
    }
}

/// One cached glyph: its mask (`None` for a glyph with no pixels, a space)
/// and the generation it was last drawn in.
struct Entry {
    mask: Option<GlyphMask>,
    /// swash produced no image for a glyph (as opposed to an empty one): the
    /// GPU painter draws it as an outline.
    failed: bool,
    used: u64,
}

impl Entry {
    fn bytes(&self) -> usize {
        self.mask.as_ref().map_or(0, GlyphMask::bytes) + ENTRY_OVERHEAD
    }
}

/// What [`GlyphAtlas::lookup`] hands `draw` for one glyph.
#[derive(Clone, Copy)]
pub enum Looked<'a> {
    /// The glyph's mask.
    Mask(&'a GlyphMask),
    /// The glyph has no pixels (a space).
    Empty,
    /// swash could not rasterise it, or it is a COLR glyph past the COLR
    /// painter's limits (`colr::MAX_PIXELS`, `colr::MAX_LIVE_BYTES`): a
    /// painter with another way to draw it (Vello's outlines) should. Never
    /// a statement that the glyph has no ink: that is [`Looked::Empty`].
    Failed,
}

impl<'a> Looked<'a> {
    /// The mask, if the glyph has one.
    pub fn mask(self) -> Option<&'a GlyphMask> {
        match self {
            Looked::Mask(m) => Some(m),
            Looked::Empty | Looked::Failed => None,
        }
    }
}

struct Run {
    key: RunKey,
    /// The font file `key.font_id` names, held while the run is: the shared
    /// source cache (`fonts::shared_source_cache`) hands a file it loaded back
    /// as the same blob while anything holds it, so a layout made after every
    /// earlier layout of this face was dropped (a view torn down and built
    /// again) still finds these masks. Without it the file came back under a
    /// new id and the run was rasterised again from nothing. Bytes an app
    /// owns are released with the app ([`forget_thread_font_bytes`]).
    font: Blob<u8>,
    /// Keyed by `glyph_id << 2 | bucket`. Fx-hashed: a lookup a glyph a frame
    /// is on the hottest draw path.
    glyphs: rustc_hash::FxHashMap<u32, Entry>,
    /// Each glyph's hinted outline, kept so another sub-pixel bucket of it
    /// costs a rasterisation, not the TrueType hinting program again (about
    /// 360k instructions a glyph for Inter at 14px, against ~20k for the
    /// rasterisation). `None`: no outline. Only for faces with no colour
    /// glyphs.
    outlines: rustc_hash::FxHashMap<u16, Option<swash::scale::outline::Outline>>,
    /// The accounted bytes of `outlines`.
    outline_bytes: usize,
    used: u64,
}

impl Run {
    /// Every accounted byte this run holds.
    fn bytes(&self) -> usize {
        self.glyphs.values().map(Entry::bytes).sum::<usize>() + self.outline_bytes
    }
}

/// What a kept outline is charged: its points and verbs, and the map slot.
fn outline_bytes(o: &Option<swash::scale::outline::Outline>) -> usize {
    ENTRY_OVERHEAD
        + o.as_ref().map_or(0, |o| {
            std::mem::size_of_val(o.points()) + std::mem::size_of_val(o.verbs())
        })
}

/// The glyph-mask cache. One per thread by default ([`thread_atlas`]), shared
/// by every painter on it, so a Vello window, its snapshots and slices and a
/// software window all draw one set of masks.
pub struct GlyphAtlas {
    runs: Vec<Run>,
    last: usize,
    bytes: usize,
    budget: usize,
    generation: u64,
    scale: swash::scale::ScaleContext,
    /// A second context for colour bitmap strikes (#804), read at their own
    /// ppem by a scaler built while the run's scaler is alive.
    bitmap_scale: swash::scale::ScaleContext,
    /// One swash cache key per font file, so swash's own scaler cache is hit
    /// across calls (`FontRef::from_index` mints a fresh key every time).
    font_keys: HashMap<(u64, u32), swash::CacheKey>,
    /// Per font file: does the face hold colour glyphs (COLR, CBDT, sbix)?
    color_faces: HashMap<(u64, u32), bool>,
    /// Per painter drawing from this atlas: the generations its last
    /// finished frame and its current frame started at. What any painter's
    /// last frame or current frame drew is protected from eviction
    /// ([`Self::protected_from`]).
    painters: HashMap<u32, PainterFrames>,
    next_painter: u32,
}

/// See [`GlyphAtlas::painters`].
#[derive(Clone, Copy)]
struct PainterFrames {
    last: u64,
    current: u64,
}

/// A painter whose frames started longer ago than this many generations no
/// longer protects anything (a hidden window, a snapshot painter kept but
/// idle, the text-shadow scratch painter).
const PAINTER_STALE_GENERATIONS: u64 = 64;

/// The painter id [`GlyphAtlas::begin_frame`] stands for.
const ANONYMOUS_PAINTER: u32 = 0;

impl Default for GlyphAtlas {
    fn default() -> Self {
        Self::with_budget(DEFAULT_BUDGET)
    }
}

/// The glyph run a lookup is for.
pub struct RunSpec<'a> {
    /// The font.
    pub font: &'a FontData,
    /// Device font size in px.
    pub size: f32,
    /// Hinted (the text painter always asks for hinting).
    pub hint: bool,
    /// The stem darkening of light text, swash emboldening strength in px
    /// per side (0 for none).
    pub embolden: f32,
    /// Faux bold (#2296), in px per side like `embolden`, which it adds to:
    /// the outline is expanded by the sum. Keyed apart from it.
    pub synthetic_bold: f32,
    /// Faux italic (#2296): the horizontal shear `tan(angle)` applied to the
    /// outline after emboldening (`x + skew * y`, y up); 0 for none.
    pub skew: f32,
    /// Variation coordinates.
    pub coords: &'a [i16],
    /// Rasterise subpixel (LCD) masks in this mode (#2286 stage 3); `None`
    /// for grey ones. A colour glyph is the same either way.
    pub lcd: Option<LcdMode>,
    /// The text colour, opaque: a COLR glyph's foreground layers (palette
    /// index 0xFFFF) are drawn in it (#3151). The text colour's alpha is
    /// the blit's, over the whole glyph.
    pub foreground: [u8; 3],
}

impl GlyphAtlas {
    /// An atlas that evicts past `budget` accounted bytes.
    pub fn with_budget(budget: usize) -> Self {
        Self {
            runs: Vec::new(),
            last: 0,
            bytes: 0,
            budget,
            generation: 1,
            scale: swash::scale::ScaleContext::new(),
            bitmap_scale: swash::scale::ScaleContext::new(),
            font_keys: HashMap::new(),
            color_faces: HashMap::new(),
            painters: HashMap::new(),
            next_painter: ANONYMOUS_PAINTER + 1,
        }
    }

    /// The accounted bytes held: mask bytes, GPU copies and
    /// [`ENTRY_OVERHEAD`] an entry.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// The byte budget.
    pub fn budget(&self) -> usize {
        self.budget
    }

    /// Change the budget; the next lookup evicts down to it.
    pub fn set_budget(&mut self, budget: usize) {
        self.budget = budget;
    }

    /// Masks held, empty glyphs included.
    pub fn len(&self) -> usize {
        self.runs.iter().map(|r| r.glyphs.len()).sum()
    }

    /// No mask is held.
    pub fn is_empty(&self) -> bool {
        self.runs.iter().all(|r| r.glyphs.is_empty())
    }

    /// Whether the mask for `id` at `bucket` in the run `spec` is held, with
    /// no lookup (nothing counted, nothing rasterised).
    pub fn holds(&self, spec: &RunSpec<'_>, id: u32, bucket: u8) -> bool {
        self.runs
            .iter()
            .any(|r| r.key.matches(spec) && r.glyphs.contains_key(&key(id, bucket)))
    }

    /// The runs held, in the order they were first drawn: `(device size,
    /// hinted, emboldening)` each. For tests that pin what a painter keyed.
    #[doc(hidden)]
    pub fn run_keys(&self) -> Vec<(f32, bool, f32)> {
        self.runs
            .iter()
            .map(|r| {
                (
                    f32::from_bits(r.key.size_bits),
                    r.key.hint,
                    f32::from_bits(r.key.embolden_bits),
                )
            })
            .collect()
    }

    /// The faux bold and the faux italic's shear of each run held, in the
    /// order of [`Self::run_keys`] (#2296).
    #[doc(hidden)]
    pub fn run_synthesis(&self) -> Vec<(f32, f32)> {
        self.runs
            .iter()
            .map(|r| {
                (
                    f32::from_bits(r.key.synthetic_bold_bits),
                    f32::from_bits(r.key.skew_bits),
                )
            })
            .collect()
    }

    /// The LCD mode of each run held, in the order of [`Self::run_keys`].
    #[doc(hidden)]
    pub fn run_lcd_modes(&self) -> Vec<Option<LcdMode>> {
        self.runs.iter().map(|r| r.key.lcd).collect()
    }

    /// Drop every mask.
    pub fn clear(&mut self) {
        self.runs.clear();
        self.last = 0;
        self.bytes = 0;
        self.font_keys.clear();
        self.color_faces.clear();
    }

    /// Whether the face of `font` holds colour glyphs (a COLR, CBDT or sbix
    /// table), read once per font file. The GPU painter draws such a run as
    /// Vello does (its COLR and bitmap paths), without rasterising it here.
    pub fn face_has_color(&mut self, font: &FontData) -> bool {
        *self
            .color_faces
            .entry((font.data.id(), font.index))
            .or_insert_with(|| {
                let data: &[u8] = font.data.as_ref();
                swash::FontRef::from_index(data, font.index as usize).is_some_and(|f| {
                    [*b"COLR", *b"CBDT", *b"sbix"]
                        .iter()
                        .any(|t| f.table(u32::from_be_bytes(*t)).is_some())
                })
            })
    }

    fn run_index(&mut self, spec: &RunSpec<'_>) -> usize {
        let matches = |k: &RunKey| k.matches(spec);
        let generation = self.generation;
        if let Some(r) = self.runs.get_mut(self.last).filter(|r| matches(&r.key)) {
            r.used = generation;
            return self.last;
        }
        if let Some(i) = self.runs.iter().position(|r| matches(&r.key)) {
            self.last = i;
            self.runs[i].used = generation;
            return i;
        }
        self.runs.push(Run {
            key: RunKey {
                font_id: spec.font.data.id(),
                font_index: spec.font.index,
                size_bits: spec.size.to_bits(),
                hint: spec.hint,
                embolden_bits: spec.embolden.to_bits(),
                synthetic_bold_bits: spec.synthetic_bold.to_bits(),
                skew_bits: spec.skew.to_bits(),
                coords: spec.coords.into(),
                lcd: spec.lcd,
                colr: super::colr::face_has_colr(spec.font.data.as_ref(), spec.font.index),
                foreground: spec.foreground,
            },
            font: spec.font.data.clone(),
            glyphs: Default::default(),
            outlines: Default::default(),
            outline_bytes: 0,
            used: generation,
        });
        self.last = self.runs.len() - 1;
        self.last
    }

    /// Look up (rasterising on a miss) each glyph of `glyphs` — `(id,
    /// bucket)` pairs — in the run `spec`, calling `draw` with its index in
    /// `glyphs` and what the atlas has for it ([`Looked`]). With `want_gpu`, a
    /// coverage mask's GPU image is made before `draw` sees it.
    ///
    /// `false` (and no `draw`): swash cannot read the font at all; the GPU
    /// painter draws the run as outlines.
    ///
    /// Counts into `stats`. Evicts (after the last `draw`) when the budget is
    /// exceeded, never what the current generation has drawn.
    pub fn lookup(
        &mut self,
        spec: &RunSpec<'_>,
        glyphs: &[(u32, u8)],
        want_gpu: bool,
        stats: &mut AtlasStats,
        mut draw: impl FnMut(usize, Looked<'_>),
    ) -> bool {
        let font_data: &[u8] = spec.font.data.as_ref();
        let Some(mut font_ref) = swash::FontRef::from_index(font_data, spec.font.index as usize)
        else {
            return false;
        };
        if glyphs.is_empty() {
            return true;
        }
        if self.runs.len() >= MAX_RUNS {
            self.evict_runs(stats);
        }
        font_ref.key = *self
            .font_keys
            .entry((spec.font.data.id(), spec.font.index))
            .or_insert(font_ref.key);
        let run = self.run_index(spec);
        let generation = self.generation;

        let Self {
            runs,
            bytes,
            scale,
            bitmap_scale,
            ..
        } = self;
        let Run {
            glyphs: cached,
            outlines,
            outline_bytes: run_outline_bytes,
            ..
        } = &mut runs[run];
        // Built on the first miss: a fully cached run never pays for a scaler
        // (which is where swash sets up hinting state).
        let mut scaler: Option<swash::scale::Scaler<'_>> = None;
        let mut context = Some(scale);
        for (i, &(id, bucket)) in glyphs.iter().enumerate() {
            let entry = match cached.entry(key(id, bucket)) {
                std::collections::hash_map::Entry::Occupied(o) => {
                    stats.hits += 1;
                    o.into_mut()
                }
                std::collections::hash_map::Entry::Vacant(v) => {
                    stats.misses += 1;
                    if scaler.is_none()
                        && let Some(cx) = context.take()
                    {
                        scaler = Some(
                            cx.builder(font_ref)
                                .size(spec.size)
                                .hint(spec.hint)
                                .normalized_coords(spec.coords)
                                .build(),
                        );
                    }
                    let Some(s) = scaler.as_mut() else {
                        unreachable!("the scaler is built on the first miss")
                    };
                    let mut kept = Kept {
                        outlines: &mut *outlines,
                        bytes: &mut *run_outline_bytes,
                        total: &mut *bytes,
                    };
                    let (mask, failed) = match rasterise(
                        s,
                        bitmap_scale,
                        Some(&mut kept),
                        font_ref,
                        spec,
                        id,
                        bucket,
                    ) {
                        Raster::Mask(m) => (Some(m), false),
                        Raster::Empty => (None, false),
                        Raster::Failed => (None, true),
                    };
                    let e = Entry {
                        mask,
                        failed,
                        used: 0,
                    };
                    *bytes += e.bytes();
                    v.insert(e)
                }
            };
            entry.used = generation;
            if want_gpu
                && let Some(m) = entry.mask.as_mut()
                && matches!(m.kind, MaskKind::Coverage | MaskKind::Subpixel)
                && m.gpu.is_none()
            {
                *bytes += m.make_gpu();
                stats.uploads += 1;
            }
            draw(
                i,
                match (&entry.mask, entry.failed) {
                    (Some(m), _) => Looked::Mask(m),
                    (None, true) => Looked::Failed,
                    (None, false) => Looked::Empty,
                },
            );
        }
        if self.bytes > self.budget {
            self.evict(stats);
        }
        true
    }

    /// Rasterise one glyph without keeping it (the software painter's
    /// reference mode, which paints as if there were no cache).
    pub fn rasterise_uncached(
        &mut self,
        spec: &RunSpec<'_>,
        id: u32,
        bucket: u8,
    ) -> Option<GlyphMask> {
        let font_data: &[u8] = spec.font.data.as_ref();
        let font_ref = swash::FontRef::from_index(font_data, spec.font.index as usize)?;
        let mut scaler = self
            .scale
            .builder(font_ref)
            .size(spec.size)
            .hint(spec.hint)
            .normalized_coords(spec.coords)
            .build();
        match rasterise(
            &mut scaler,
            &mut self.bitmap_scale,
            None,
            font_ref,
            spec,
            id,
            bucket,
        ) {
            Raster::Mask(m) => Some(m),
            Raster::Empty | Raster::Failed => None,
        }
    }
}

thread_local! {
    static THREAD_ATLAS: SharedAtlas = SharedAtlas::default();
}

/// A handle on an atlas a painter draws from. Painters share the thread's
/// ([`thread_atlas`]) unless given their own.
pub type SharedAtlas = std::rc::Rc<std::cell::RefCell<GlyphAtlas>>;

/// This thread's atlas, which every painter made on the thread draws from.
pub fn thread_atlas() -> SharedAtlas {
    THREAD_ATLAS.with(|a| a.clone())
}

/// Drop this thread's atlas's runs drawn in the font file at `bytes`
/// ([`GlyphAtlas::forget_font_bytes`]): the owner of in-memory font bytes is
/// going away (`rinch_dom::fonts::release_font_bytes`).
///
/// Does nothing while the thread's locals are being torn down (the atlas is
/// gone with them) or while the atlas is borrowed: only a paint in progress
/// borrows it, and that paint drew with the bytes, so nothing owning them is
/// being dropped under it.
pub fn forget_thread_font_bytes(bytes: &[u8]) {
    let _ = THREAD_ATLAS.try_with(|atlas| {
        if let Ok(mut atlas) = atlas.try_borrow_mut() {
            atlas.forget_font_bytes(bytes);
        }
    });
}

fn key(id: u32, bucket: u8) -> u32 {
    (id << 2) | (bucket as u32 & 3)
}
