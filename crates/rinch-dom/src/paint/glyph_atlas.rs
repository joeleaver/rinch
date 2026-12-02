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

use peniko::kurbo::Affine;
use peniko::{Blob, FontData, ImageAlphaType, ImageData, ImageFormat};

use super::text_rasterization::{LcdFilter, SubpixelOrder};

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

/// How a run's glyphs are rasterised for subpixel (LCD) text (#2286 stage 3):
/// the panel's subpixel order and the filter across subpixels. Part of the
/// run's key: a subpixel mask and a grey one are different masks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LcdMode {
    /// The panel's subpixel order. [`SubpixelOrder::None`] is not a mode: a
    /// run with no order is grey ([`RunSpec::lcd`] `None`).
    pub order: SubpixelOrder,
    /// The filter across subpixels.
    pub filter: LcdFilter,
}

/// What a mask holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaskKind {
    /// One coverage byte a pixel, painted in the text colour.
    Coverage,
    /// Three coverage bytes a pixel, red, green and blue: each the coverage
    /// of that channel's subpixel (the panel's order already applied), for
    /// subpixel (LCD) text. Composited per channel over an opaque
    /// destination, and as grey coverage, the three's mean, over any other
    /// ([`GlyphMask::grey`]).
    Subpixel,
    /// RGBA (a COLR glyph or a colour bitmap strike), drawn as it is; the
    /// text colour's alpha still applies. `premultiplied`: a scaled bitmap
    /// strike, premultiplied before it was scaled (#804); otherwise straight.
    Color {
        /// The data is premultiplied already.
        premultiplied: bool,
    },
}

/// One rasterised glyph.
pub struct GlyphMask {
    /// Left edge of the image relative to the glyph's whole-pixel origin.
    pub left: i32,
    /// Top edge above the baseline (swash's placement: positive is up).
    pub top: i32,
    /// Image width in pixels.
    pub width: u32,
    /// Image height in pixels.
    pub height: u32,
    /// What `data` holds.
    pub kind: MaskKind,
    /// The pixels: `width * height` bytes for [`MaskKind::Coverage`], three
    /// times that (red, green, blue) for [`MaskKind::Subpixel`], four times
    /// that for a colour glyph.
    pub data: Vec<u8>,
    /// The GPU's copy of a coverage mask: RGBA, the coverage in every channel
    /// (so premultiplied), made the first time a Vello scene draws the mask.
    /// For a subpixel mask, the three channels' coverage in red, green and
    /// blue, and their mean in alpha (the fork's mask mode 2).
    gpu: Option<ImageData>,
}

/// The grey coverage of a subpixel mask's pixel: the mean of its three
/// channels, rounded. What it paints over a destination that is not opaque.
#[inline]
pub fn grey_of(rgb: [u8; 3]) -> u8 {
    ((rgb[0] as u16 + rgb[1] as u16 + rgb[2] as u16 + 1) / 3) as u8
}

impl GlyphMask {
    /// The image a Vello scene draws this coverage mask through, if one has
    /// been made (the painter asks for it with `want_gpu`).
    pub fn gpu_image(&self) -> Option<&ImageData> {
        self.gpu.as_ref()
    }

    fn bytes(&self) -> usize {
        self.data.len() + self.gpu.as_ref().map_or(0, |g| g.data.len())
    }

    /// The grey coverage of pixel `i` (`y * width + x`): the coverage of a
    /// coverage mask, the mean of a subpixel mask's channels; `0` for a
    /// colour glyph.
    pub fn grey(&self, i: usize) -> u8 {
        match self.kind {
            MaskKind::Coverage => self.data[i],
            MaskKind::Subpixel => {
                grey_of([self.data[i * 3], self.data[i * 3 + 1], self.data[i * 3 + 2]])
            }
            MaskKind::Color { .. } => 0,
        }
    }

    /// Make the GPU copy; returns its size in bytes.
    fn make_gpu(&mut self) -> usize {
        let mut rgba = Vec::with_capacity(self.width as usize * self.height as usize * 4);
        if self.kind == MaskKind::Subpixel {
            for px in self.data.as_chunks::<3>().0 {
                rgba.extend_from_slice(&[px[0], px[1], px[2], grey_of(*px)]);
            }
        } else {
            for &c in &self.data {
                rgba.extend_from_slice(&[c, c, c, c]);
            }
        }
        let n = rgba.len();
        self.gpu = Some(ImageData {
            data: Blob::from(rgba),
            format: ImageFormat::Rgba8,
            alpha_type: ImageAlphaType::AlphaPremultiplied,
            width: self.width,
            height: self.height,
        });
        n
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
    /// swash could not rasterise it: a painter with another way to draw it
    /// (Vello's outlines) should.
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
}

/// Where a glyph lands on the device grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    /// The whole device pixel the glyph's origin is drawn at.
    pub x: i32,
    /// The device row of the baseline.
    pub y: i32,
    /// The sub-pixel bucket, `0..SUBPIXEL_BUCKETS`.
    pub bucket: u8,
}

/// The device position `(x, y)` on the atlas's grid: the bucket nearest the
/// fractional x (a fraction past the last bucket rounds up to the next pixel's
/// bucket 0), and the baseline on the nearest row.
pub fn place(x: f64, y: f64) -> Placement {
    let n = SUBPIXEL_BUCKETS as f64;
    let q = (x * n).round();
    let ix = (q / n).floor();
    let bucket = (q - ix * n) as u8;
    Placement {
        x: ix as i32,
        y: (y + 0.5).floor() as i32,
        bucket: bucket.min(SUBPIXEL_BUCKETS - 1),
    }
}

/// The uniform scale `transform` draws glyphs at, if the atlas can draw under
/// it: no rotation or skew, the same positive scale on both axes, finite. A
/// glyph is then rasterised at `font_size * scale` and placed by mapping its
/// origin. `None` sends the run to the painter's own path.
pub fn atlas_scale(transform: Affine) -> Option<f64> {
    let [a, b, c, d, e, f] = transform.as_coeffs();
    (b == 0.0
        && c == 0.0
        && a > 0.0
        && (a - d).abs() <= a * 1e-6
        && a.is_finite()
        && e.is_finite()
        && f.is_finite())
    .then_some(a)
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
        self.runs.iter().any(|r| {
            r.key.font_id == spec.font.data.id()
                && r.key.font_index == spec.font.index
                && r.key.size_bits == spec.size.to_bits()
                && r.key.hint == spec.hint
                && r.key.embolden_bits == spec.embolden.to_bits()
                && r.key.synthetic_bold_bits == spec.synthetic_bold.to_bits()
                && r.key.skew_bits == spec.skew.to_bits()
                && *r.key.coords == *spec.coords
                && r.key.lcd == spec.lcd
                && r.glyphs.contains_key(&key(id, bucket))
        })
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
        let font_id = spec.font.data.id();
        let size_bits = spec.size.to_bits();
        let embolden_bits = spec.embolden.to_bits();
        let synthetic_bold_bits = spec.synthetic_bold.to_bits();
        let skew_bits = spec.skew.to_bits();
        let matches = |k: &RunKey| {
            k.font_id == font_id
                && k.font_index == spec.font.index
                && k.size_bits == size_bits
                && k.hint == spec.hint
                && k.embolden_bits == embolden_bits
                && k.synthetic_bold_bits == synthetic_bold_bits
                && k.skew_bits == skew_bits
                && *k.coords == *spec.coords
                && k.lcd == spec.lcd
        };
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
                font_id,
                font_index: spec.font.index,
                size_bits,
                hint: spec.hint,
                embolden_bits,
                synthetic_bold_bits,
                skew_bits,
                coords: spec.coords.into(),
                lcd: spec.lcd,
            },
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

    /// Evict, oldest generation first, down to three quarters of the budget,
    /// never what [`Self::protected_from`] keeps.
    fn evict(&mut self, stats: &mut AtlasStats) {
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
    fn evict_runs(&mut self, stats: &mut AtlasStats) {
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
}

/// Which glyph runs are changing size frame after frame (#2301 review): a
/// `font-size` or `scale()` animation, or animated variation coordinates,
/// would make a new set of masks every frame, costing more than outlines. One
/// per painter, whose `reset` starts a frame.
///
/// A run's **family** is its font file; its **size** is the device size, the
/// emboldening, the hinting and the variation coordinates. A size is **new**
/// when the painter has not drawn it in its family in the last
/// [`SIZE_MEMORY_FRAMES`] frames. A new size in a family that also drew a new
/// size in the previous frame is animating, and is drawn as outlines. When the
/// size stops changing it is no longer new, and goes back to the atlas.
///
/// Remembering sizes for several frames, not one, matters for partial frames,
/// which draw only their damage: a caret line and a clock in one face
/// repainted on alternate frames are both "seen recently", and a size that
/// comes back after a frame away (A, B, A) is not new either. A still page
/// draws no new size after its first frame, and a translation changes no
/// size, so neither ever falls back.
#[derive(Default)]
pub struct SizeChurn {
    frame: u64,
    /// `(family, size)` -> the frame it was last drawn in, and the decision
    /// made for it then.
    seen: rustc_hash::FxHashMap<((u64, u32), u64), (u64, bool)>,
    /// family -> the last frame it drew a new size in, and how many frames
    /// running (ending there) did.
    last_new: rustc_hash::FxHashMap<(u64, u32), (u64, u32)>,
}

/// How many frames [`SizeChurn`] remembers a size for.
pub const SIZE_MEMORY_FRAMES: u64 = 8;

impl SizeChurn {
    /// Start a frame.
    pub fn begin_frame(&mut self) {
        self.frame += 1;
        if self.frame.is_multiple_of(SIZE_MEMORY_FRAMES) {
            let horizon = self.frame.saturating_sub(SIZE_MEMORY_FRAMES);
            self.seen.retain(|_, (f, _)| *f >= horizon);
            self.last_new.retain(|_, (f, _)| *f >= horizon);
        }
    }

    /// Whether the run `spec` is animating its size, and should be drawn as
    /// outlines this frame. Records the run's size either way.
    pub fn animating(&mut self, spec: &RunSpec<'_>) -> bool {
        use std::hash::{Hash, Hasher};
        let family = (spec.font.data.id(), spec.font.index);
        let mut h = rustc_hash::FxHasher::default();
        spec.size.to_bits().hash(&mut h);
        spec.embolden.to_bits().hash(&mut h);
        spec.synthetic_bold.to_bits().hash(&mut h);
        spec.skew.to_bits().hash(&mut h);
        spec.hint.hash(&mut h);
        spec.coords.hash(&mut h);
        let size = h.finish();
        let frame = self.frame;
        let slot = self.seen.entry((family, size));
        let last = match &slot {
            std::collections::hash_map::Entry::Occupied(o) => Some(*o.get()),
            std::collections::hash_map::Entry::Vacant(_) => None,
        };
        if let Some((f, outline)) = last
            && f == frame
        {
            return outline;
        }
        let new = last.is_none_or(|(f, _)| frame - f > SIZE_MEMORY_FRAMES);
        // Animating: new now, and new sizes in each of the two frames before.
        // Two first sizes in a row (a page drawn over two partial frames)
        // are not yet an animation.
        let streak = match self.last_new.get(&family) {
            Some(&(f, n)) if f + 1 == frame => n,
            _ => 0,
        };
        let outline = new && streak >= 2;
        match slot {
            std::collections::hash_map::Entry::Occupied(mut o) => {
                *o.get_mut() = (frame, outline);
            }
            std::collections::hash_map::Entry::Vacant(v) => {
                v.insert((frame, outline));
            }
        }
        if new {
            let e = self.last_new.entry(family).or_insert((frame, 0));
            *e = match *e {
                (f, n) if f == frame => (f, n),
                (f, n) if f + 1 == frame => (frame, n + 1),
                _ => (frame, 1),
            };
        }
        outline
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

fn key(id: u32, bucket: u8) -> u32 {
    (id << 2) | (bucket as u32 & 3)
}

/// Rasterise `id` at sub-pixel `bucket`: a colour outline or bitmap strike
/// A run's kept outlines, and the byte counts they are charged to.
struct Kept<'a> {
    outlines: &'a mut rustc_hash::FxHashMap<u16, Option<swash::scale::outline::Outline>>,
    bytes: &'a mut usize,
    total: &'a mut usize,
}

impl Kept<'_> {
    /// The hinted outline of `id`, scaled once per run and kept.
    fn outline(
        &mut self,
        scaler: &mut swash::scale::Scaler<'_>,
        id: u16,
    ) -> Option<&swash::scale::outline::Outline> {
        match self.outlines.entry(id) {
            std::collections::hash_map::Entry::Occupied(o) => o.into_mut(),
            std::collections::hash_map::Entry::Vacant(v) => {
                let o = scaler.scale_outline(id);
                let n = outline_bytes(&o);
                *self.bytes += n;
                *self.total += n;
                v.insert(o)
            }
        }
        .as_ref()
    }
}

/// Rasterise `id` at sub-pixel `bucket`: a colour outline or bitmap strike
/// as colour, else the outline as coverage (subpixel coverage for an LCD
/// run, [`lcd_mask`]). The order is swash's own, as the software painter has
/// always asked (#804).
///
/// `inkless_chars` (#3148) mirrors which source this draws a glyph from
/// (`crate::ink::painters`, "The software painter": COLRv0 only, a colour
/// strike only in PNG or 32-bit, else the outline). Change one, change both.
fn rasterise(
    scaler: &mut swash::scale::Scaler<'_>,
    bitmap_scale: &mut swash::scale::ScaleContext,
    kept: Option<&mut Kept<'_>>,
    font: swash::FontRef<'_>,
    spec: &RunSpec<'_>,
    id: u32,
    bucket: u8,
) -> Raster {
    use swash::scale::{Render, Source};
    // swash's embolden (FreeType's `FT_Outline_EmboldenXY` without its
    // halving) moves each point out by the amount and then by the amount
    // again up and right: a glyph grows by twice it at the right and the top,
    // and none at the left and the bottom (measured on a stem,
    // `faux_bold_2296_tests`). The [`embolden_offset`] moves it back by the
    // amount, which centres it as Vello's `font_embolden` (`expand_path`)
    // and Chrome's faux bold are. The sub-pixel bucket is the offset's x.
    //
    // A faux bold (#2296) is the same expansion, added to the stem darkening;
    // a faux italic shears the emboldened outline about the glyph's origin.
    let em = spec.embolden + spec.synthetic_bold;
    let skew = skew_transform(spec.skew);
    let x = bucket as f32 / SUBPIXEL_BUCKETS as f32;
    if let Some(mode) = spec.lcd {
        return rasterise_lcd(scaler, bitmap_scale, kept, font, spec, id, x, mode);
    }
    let render = |sources: &[Source], s: &mut swash::scale::Scaler<'_>, darken: bool| {
        let mut r = Render::new(sources);
        r.transform(skew);
        if darken && em > 0.0 {
            r.embolden(em).offset(embolden_offset(x, em, spec.skew));
        } else {
            r.offset(swash::zeno::Vector::new(x, 0.0));
        }
        r.render(s, id as u16)
    };
    // A face with no colour glyphs, the common case: the hinted outline is
    // kept per glyph, and each bucket only rasterises it. The same steps as
    // swash's `Render` for `Source::Outline` (embolden, then a bottom-left
    // origin mask at the offset), so the pixels are its pixels.
    if let Some(kept) = kept
        && !scaler.has_color_bitmaps()
        && !scaler.has_color_outlines()
    {
        let Some(outline) = kept.outline(scaler, id as u16) else {
            return Raster::Failed;
        };
        let synthesised;
        let outline = if em > 0.0 || skew.is_some() {
            let mut o = outline.clone();
            if em > 0.0 {
                o.embolden(em, em);
            }
            if let Some(t) = &skew {
                o.transform(t);
            }
            synthesised = o;
            &synthesised
        } else {
            outline
        };
        let offset = if em > 0.0 {
            embolden_offset(x, em, spec.skew)
        } else {
            swash::zeno::Vector::new(x, 0.0)
        };
        // `render_into` with `inspect`, as `Render` calls it: zeno's `render()`
        // leaves the bottom-left origin out of the placement it returns.
        let mut data = Vec::new();
        let placement = swash::zeno::Mask::new(outline.path())
            .format(swash::zeno::Format::Alpha)
            .origin(swash::zeno::Origin::BottomLeft)
            .offset(offset)
            .render_offset(offset)
            .inspect(|fmt, w, h| data.resize(fmt.buffer_size(w, h), 0))
            .render_into(&mut data[..], None);
        if placement.width == 0 || placement.height == 0 {
            return Raster::Empty;
        }
        return Raster::Mask(GlyphMask {
            left: placement.left,
            top: placement.top,
            width: placement.width,
            height: placement.height,
            kind: MaskKind::Coverage,
            data,
            gpu: None,
        });
    }
    // A darkened run on a face with colour outlines asks for the colour glyph
    // on its own first: the re-centring offset is the whole `Render`'s, and a
    // COLR glyph is not emboldened.
    if !scaler.has_color_bitmaps() && (em == 0.0 || !scaler.has_color_outlines()) {
        return Raster::from(render(
            &[Source::ColorOutline(0), Source::Outline],
            scaler,
            true,
        ));
    }
    if let Some(image) = render(&[Source::ColorOutline(0)], scaler, false) {
        return Raster::from(Some(image));
    }
    if scaler.has_color_bitmaps()
        && let Some(g) = color_bitmap_glyph(bitmap_scale, font, spec.size, id as u16)
    {
        return Raster::Mask(g);
    }
    Raster::from(render(&[Source::Outline], scaler, true))
}

/// The offset a mask emboldened by `em` (px per side) at sub-pixel `x` is
/// rendered at: swash's embolden grows a glyph up and to the right only (see
/// [`rasterise`]), so the glyph is moved back by `em` on each axis, as a
/// centred expansion would leave it. Under a faux-italic shear `skew` that
/// move is sheared too: `(-em, -em)` in the outline's y-up space is
/// `(-em * (1 + skew), -em)` after it. `em == 0` is `(x, 0)`.
fn embolden_offset(x: f32, em: f32, skew: f32) -> swash::zeno::Vector {
    swash::zeno::Vector::new(x - em * (1.0 + skew), -em)
}

/// The faux italic's shear as swash takes it: `x + skew * y` in the outline's
/// y-up space, which is Vello's `glyph_transform` of `Affine::skew(skew, 0)`.
fn skew_transform(skew: f32) -> Option<swash::zeno::Transform> {
    (skew != 0.0).then(|| swash::zeno::Transform::new(1.0, 0.0, skew, 1.0, 0.0, 0.0))
}

/// [`rasterise`] for an LCD run: a colour glyph as on a grey run, else the
/// outline at three times the resolution across the subpixels (horizontally,
/// or vertically for a vertical panel), filtered and grouped into pixels by
/// [`lcd_mask`]. The outline is hinted at the real size and only then
/// stretched, as FreeType's LCD rendering does, and emboldened before the
/// stretch, so the stem darkening is the same device amount as on grey text.
#[allow(clippy::too_many_arguments)]
fn rasterise_lcd(
    scaler: &mut swash::scale::Scaler<'_>,
    bitmap_scale: &mut swash::scale::ScaleContext,
    kept: Option<&mut Kept<'_>>,
    font: swash::FontRef<'_>,
    spec: &RunSpec<'_>,
    id: u32,
    x: f32,
    mode: LcdMode,
) -> Raster {
    use swash::scale::{Render, Source};
    if scaler.has_color_outlines()
        && let Some(image) = Render::new(&[Source::ColorOutline(0)])
            .offset(swash::zeno::Vector::new(x, 0.0))
            .render(scaler, id as u16)
    {
        return Raster::from(Some(image));
    }
    if scaler.has_color_bitmaps()
        && let Some(g) = color_bitmap_glyph(bitmap_scale, font, spec.size, id as u16)
    {
        return Raster::Mask(g);
    }
    let vertical = matches!(mode.order, SubpixelOrder::VRgb | SubpixelOrder::VBgr);
    let em = spec.embolden + spec.synthetic_bold;
    // The stretch across the subpixels, after any faux-italic shear (#2296):
    // `(x + skew * y)` then stretched.
    // The centring offset is [`embolden_offset`]'s, stretched with it.
    let k = spec.skew;
    let centre = embolden_offset(x, em, k);
    let (stretch, offset) = if vertical {
        (
            swash::zeno::Transform::new(1.0, 0.0, k, 3.0, 0.0, 0.0),
            swash::zeno::Vector::new(centre.x, 3.0 * centre.y),
        )
    } else {
        (
            swash::zeno::Transform::new(3.0, 0.0, 3.0 * k, 1.0, 0.0, 0.0),
            swash::zeno::Vector::new(3.0 * centre.x, centre.y),
        )
    };
    // A face with no colour glyphs: the kept hinted outline, emboldened and
    // stretched as `Render` would, so the same pixels.
    if let Some(kept) = kept
        && !scaler.has_color_bitmaps()
        && !scaler.has_color_outlines()
    {
        let Some(outline) = kept.outline(scaler, id as u16) else {
            return Raster::Failed;
        };
        let mut o = outline.clone();
        if em > 0.0 {
            o.embolden(em, em);
        }
        o.transform(&stretch);
        let mut data = Vec::new();
        let placement = swash::zeno::Mask::new(o.path())
            .format(swash::zeno::Format::Alpha)
            .origin(swash::zeno::Origin::BottomLeft)
            .offset(offset)
            .render_offset(offset)
            .inspect(|fmt, w, h| data.resize(fmt.buffer_size(w, h), 0))
            .render_into(&mut data[..], None);
        let mut image = swash::scale::image::Image::new();
        image.placement = placement;
        image.data = data;
        if image.placement.width == 0 || image.placement.height == 0 {
            return Raster::Empty;
        }
        return lcd_mask(&image, mode).map_or(Raster::Empty, Raster::Mask);
    }
    let mut r = Render::new(&[Source::Outline]);
    r.transform(Some(stretch)).offset(offset);
    if em > 0.0 {
        r.embolden(em);
    }
    match r.render(scaler, id as u16) {
        None => Raster::Failed,
        Some(image) => {
            if image.placement.width == 0 || image.placement.height == 0 {
                return Raster::Empty;
            }
            lcd_mask(&image, mode).map_or(Raster::Empty, Raster::Mask)
        }
    }
}

/// FreeType's five-tap LCD filters (`FT_LCD_FILTER_DEFAULT`, `_LIGHT`), in
/// 256ths: the weights of the subpixels two before to two after.
const LCD_FIR_DEFAULT: [u32; 5] = [0x08, 0x4D, 0x56, 0x4D, 0x08];
const LCD_FIR_LIGHT: [u32; 5] = [0x00, 0x55, 0x56, 0x55, 0x00];

/// The subpixel mask of a glyph rendered at three times the resolution
/// across the subpixels (`image`, swash coverage, its placement in subpixels
/// along that axis): FreeType's LCD filter for `mode.filter`, then each run
/// of three subpixels grouped into a pixel, in the panel's order. The
/// five-tap filters spread coverage two subpixels each way, so the mask is
/// up to a pixel wider on each side (taller, for a vertical panel) than the
/// grey one. `None` when nothing is inked.
///
/// The arithmetic is FreeType's (`ft_lcd_filter_fir`: weights summing to 256,
/// shifted down and clamped), so the masks match FreeType's
/// `FT_RENDER_MODE_LCD` output for the same coverage. `lcdlegacy` is
/// lcddefault, as in current FreeType, which has no legacy filter.
fn lcd_mask(image: &swash::scale::image::Image, mode: LcdMode) -> Option<GlyphMask> {
    let vertical = matches!(mode.order, SubpixelOrder::VRgb | SubpixelOrder::VBgr);
    let flip = matches!(mode.order, SubpixelOrder::Bgr | SubpixelOrder::VBgr);
    let (w, h) = (image.placement.width as i32, image.placement.height as i32);
    let raw = &image.data;
    // Along the subpixel axis: the image's first subpixel and its length,
    // and the other axis's length. Vertically, the subpixel axis runs down
    // from the image's top, which is `top` subrows above the baseline.
    let (s0, n, across) = if vertical {
        (-image.placement.top, h, w)
    } else {
        (image.placement.left, w, h)
    };
    let pad = match mode.filter {
        LcdFilter::Default | LcdFilter::Light | LcdFilter::Legacy => 2,
        LcdFilter::None => 0,
    };
    let p0 = (s0 - pad).div_euclid(3);
    let p1 = (s0 + n + pad + 2).div_euclid(3);
    let len = (p1 - p0) as usize;
    let sample = |a: i32, s: i32| -> u32 {
        let j = s - s0;
        if j < 0 || j >= n {
            return 0;
        }
        let i = if vertical { j * w + a } else { a * w + j };
        raw[i as usize] as u32
    };
    let mut lines = vec![[0u8; 3]; len * across as usize];
    let mut any = false;
    for a in 0..across {
        for k in 0..len {
            let p = p0 + k as i32;
            let mut v = [0u32; 3];
            match mode.filter {
                // fontconfig's `lcdlegacy` is lcddefault, as in current
                // FreeType (2.14's `FT_Library_SetLcdFilter(LEGACY)` is
                // `Invalid_Argument`).
                LcdFilter::Default | LcdFilter::Light | LcdFilter::Legacy => {
                    let fir = if mode.filter == LcdFilter::Light {
                        &LCD_FIR_LIGHT
                    } else {
                        &LCD_FIR_DEFAULT
                    };
                    for (c, out) in v.iter_mut().enumerate() {
                        let s = 3 * p + c as i32;
                        let sum: u32 = (0..5).map(|t| fir[t] * sample(a, s + t as i32 - 2)).sum();
                        *out = (sum >> 8).min(255);
                    }
                }
                LcdFilter::None => {
                    for (c, out) in v.iter_mut().enumerate() {
                        *out = sample(a, 3 * p + c as i32);
                    }
                }
            }
            let mut rgb = [v[0] as u8, v[1] as u8, v[2] as u8];
            if flip {
                rgb.swap(0, 2);
            }
            any |= rgb != [0, 0, 0];
            lines[a as usize * len + k] = rgb;
        }
    }
    if !any {
        return None;
    }
    // Lay the lines out as rows of pixels.
    let (width, height, left, top) = if vertical {
        (w as u32, len as u32, image.placement.left, -p0)
    } else {
        (len as u32, h as u32, p0, image.placement.top)
    };
    let mut data = Vec::with_capacity(lines.len() * 3);
    for y in 0..height as usize {
        for x in 0..width as usize {
            let px = if vertical {
                lines[x * len + y]
            } else {
                lines[y * len + x]
            };
            data.extend_from_slice(&px);
        }
    }
    Some(GlyphMask {
        left,
        top,
        width,
        height,
        kind: MaskKind::Subpixel,
        data,
        gpu: None,
    })
}

/// What rasterising one glyph gave.
enum Raster {
    Mask(GlyphMask),
    /// An image with no pixels: the glyph is empty (a space).
    Empty,
    /// No image at all: swash could not render the glyph.
    Failed,
}

impl From<Option<swash::scale::image::Image>> for Raster {
    fn from(image: Option<swash::scale::image::Image>) -> Self {
        match image {
            None => Raster::Failed,
            Some(image) => to_mask(image).map_or(Raster::Empty, Raster::Mask),
        }
    }
}

fn to_mask(image: swash::scale::image::Image) -> Option<GlyphMask> {
    if image.placement.width == 0 || image.placement.height == 0 {
        return None;
    }
    let (kind, data) = match image.content {
        swash::scale::image::Content::Mask => (MaskKind::Coverage, image.data),
        swash::scale::image::Content::Color => (
            MaskKind::Color {
                premultiplied: false,
            },
            image.data,
        ),
        swash::scale::image::Content::SubpixelMask => (
            MaskKind::Coverage,
            image
                .data
                .chunks(4)
                .map(|px| px.get(3).copied().unwrap_or(0))
                .collect(),
        ),
    };
    Some(GlyphMask {
        left: image.placement.left,
        top: image.placement.top,
        width: image.placement.width,
        height: image.placement.height,
        kind,
        data,
        gpu: None,
    })
}

/// A colour bitmap glyph (CBDT/CBLC, sbix) at `font_size` (#804), or `None`
/// when the face has no strike holding `glyph`.
///
/// The strike is the smallest whose ppem is at least the font size (shrinking
/// keeps detail), else the largest. It is decoded at its own size — a scaler
/// at exactly the strike's ppem, so swash does not resample it — then
/// premultiplied and only then scaled, by area averaging: swash's own resize
/// filters straight alpha, which drags the colour of the transparent pixels
/// (black, in Noto Color Emoji) into every edge.
///
/// A mask-format strike gives `None` here, and the caller draws the outline:
/// `inkless_chars` (#3148, `crate::ink::painters`) counts on that, and on
/// which tables this reads. Change one, change both.
pub(crate) fn color_bitmap_glyph(
    cx: &mut swash::scale::ScaleContext,
    font: swash::FontRef<'_>,
    font_size: f32,
    glyph: u16,
) -> Option<GlyphMask> {
    let best = pick_strike(
        font.color_strikes()
            .filter(|strike| strike.contains(glyph))
            .map(|strike| strike.ppem()),
        font_size,
    );
    let ppem = best.filter(|&p| p > 0)?;
    let mut scaler = cx.builder(font).size(ppem as f32).build();
    let image = scaler.scale_color_bitmap(glyph, swash::scale::StrikeWith::ExactSize)?;
    let (sw, sh) = (image.placement.width, image.placement.height);
    if sw == 0 || sh == 0 || image.content != swash::scale::image::Content::Color {
        return None;
    }
    let scale = font_size / ppem as f32;
    let dw = ((sw as f32 * scale).round() as u32).max(1);
    let dh = ((sh as f32 * scale).round() as u32).max(1);
    let mut data = image.data;
    data.truncate((sw * sh * 4) as usize);
    let data = scale_strike(data, sw, sh, dw, dh);
    Some(GlyphMask {
        left: (image.placement.left as f32 * scale).round() as i32,
        top: (image.placement.top as f32 * scale).round() as i32,
        width: dw,
        height: dh,
        kind: MaskKind::Color {
            premultiplied: true,
        },
        data,
        gpu: None,
    })
}

#[inline]
fn premultiply_channel(c: u8, alpha: u8) -> u8 {
    ((c as u16 * alpha as u16 + 127) / 255) as u8
}

/// A strike's straight-alpha RGBA, premultiplied and then scaled from
/// `sw`x`sh` to `dw`x`dh` (#804). Premultiplying FIRST is the point: the colour
/// under a transparent pixel is arbitrary, and averaging straight alpha would
/// blend it into the edge.
pub(crate) fn scale_strike(mut rgba: Vec<u8>, sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    for px in rgba.as_chunks_mut::<4>().0 {
        let a = px[3];
        if a < 255 {
            px[0] = premultiply_channel(px[0], a);
            px[1] = premultiply_channel(px[1], a);
            px[2] = premultiply_channel(px[2], a);
        }
    }
    if (dw, dh) == (sw, sh) {
        rgba
    } else {
        resample_area(&rgba, sw, sh, dw, dh)
    }
}

/// The strike a colour bitmap glyph is read from, among the `ppems` of the
/// strikes holding it, for a physical `font_size`: the smallest at least the
/// font size (shrinking keeps detail), else the largest.
pub(crate) fn pick_strike(ppems: impl Iterator<Item = u16>, font_size: f32) -> Option<u16> {
    let mut best: Option<u16> = None;
    for ppem in ppems {
        best = Some(match best {
            None => ppem,
            Some(b) if (b as f32) < font_size => b.max(ppem),
            Some(b) if (ppem as f32) >= font_size => b.min(ppem),
            Some(b) => b,
        });
    }
    best
}

/// Resize premultiplied RGBA from `sw`x`sh` to `dw`x`dh` by area averaging:
/// each output pixel is the mean of the source area it covers (fractional
/// pixels weighted by how much of them it covers). Separable: rows, then
/// columns.
pub(crate) fn resample_area(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    // The source spans `[lo, hi)` of one axis that output pixel `i` covers,
    // as (index, weight) pairs summing to 1.
    fn taps(n_src: u32, n_dst: u32) -> Vec<Vec<(usize, f32)>> {
        let step = n_src as f32 / n_dst as f32;
        (0..n_dst)
            .map(|i| {
                let (lo, hi) = (i as f32 * step, (i as f32 + 1.0) * step);
                let mut out = Vec::new();
                let mut j = lo.floor() as u32;
                while (j as f32) < hi && j < n_src {
                    let w = (hi.min(j as f32 + 1.0) - lo.max(j as f32)).max(0.0);
                    if w > 0.0 {
                        out.push((j as usize, w / step));
                    }
                    j += 1;
                }
                out
            })
            .collect()
    }
    let (sw_u, dw_u) = (sw as usize, dw as usize);
    let xt = taps(sw, dw);
    let yt = taps(sh, dh);
    // Rows: sh x dw, as f32.
    let mut mid = vec![0f32; sh as usize * dw_u * 4];
    for y in 0..sh as usize {
        for (x, t) in xt.iter().enumerate() {
            for &(j, w) in t {
                let s = (y * sw_u + j) * 4;
                let d = (y * dw_u + x) * 4;
                for c in 0..4 {
                    mid[d + c] += src[s + c] as f32 * w;
                }
            }
        }
    }
    let mut out = vec![0u8; dh as usize * dw_u * 4];
    for (y, t) in yt.iter().enumerate() {
        for x in 0..dw_u {
            let mut acc = [0f32; 4];
            for &(j, w) in t {
                let s = (j * dw_u + x) * 4;
                for c in 0..4 {
                    acc[c] += mid[s + c] * w;
                }
            }
            let d = (y * dw_u + x) * 4;
            let a = acc[3].round().clamp(0.0, 255.0);
            out[d + 3] = a as u8;
            for c in 0..3 {
                // A premultiplied channel never exceeds its alpha.
                out[d + c] = acc[c].round().clamp(0.0, a) as u8;
            }
        }
    }
    out
}

/// #804: a colour bitmap strike is premultiplied before it is scaled, so the
/// colour under a transparent pixel never reaches the scaled edge, and the
/// area filter weighs each source pixel by how much of it an output covers.
#[cfg(test)]
mod strike_scale_tests {
    use super::{pick_strike, resample_area, scale_strike};

    /// The smallest strike at least the physical size, else the largest —
    /// in any table order (the bundled face has one strike, so only this
    /// pins the choice).
    #[test]
    fn the_strike_is_the_smallest_at_least_the_size_else_the_largest() {
        let strikes = [64u16, 160, 20, 109, 32];
        let pick = |size: f32| pick_strike(strikes.iter().copied(), size);
        assert_eq!(pick(16.0), Some(20));
        assert_eq!(pick(32.0), Some(32));
        assert_eq!(pick(40.0), Some(64));
        assert_eq!(pick(100.0), Some(109));
        assert_eq!(pick(120.0), Some(160));
        assert_eq!(pick(400.0), Some(160));
        assert_eq!(pick_strike(std::iter::empty(), 16.0), None);
    }

    /// Opaque green beside a transparent pixel whose (arbitrary) straight
    /// colour is red, halved: the result is green at half alpha. Scaled
    /// straight, half the red would bleed in.
    #[test]
    fn transparent_colour_does_not_bleed_into_the_edge() {
        let src = vec![0, 255, 0, 255, 255, 0, 0, 0];
        assert_eq!(scale_strike(src, 2, 1, 1, 1), vec![0, 128, 0, 128]);
    }

    /// A 3-to-2 shrink: the middle source pixel is split half and half
    /// between the two outputs (off the 2:1 fixed point where every source
    /// pixel goes whole to one output).
    #[test]
    fn a_fractional_shrink_splits_the_shared_pixel() {
        let px = |v: u8| [v, v, v, 255];
        let src: Vec<u8> = [px(0), px(150), px(255)].concat();
        // out0 = (0 + 150/2) / 1.5 = 50; out1 = (150/2 + 255) / 1.5 = 220.
        assert_eq!(resample_area(&src, 3, 1, 2, 1), [px(50), px(220)].concat());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use peniko::FontData;

    const INTER: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");
    const EMOJI: &[u8] = include_bytes!("../../assets/fonts/NotoColorEmoji-U1F600.ttf");

    fn font(bytes: &'static [u8]) -> FontData {
        FontData::new(Blob::new(std::sync::Arc::new(bytes)), 0)
    }

    fn glyph_id(bytes: &[u8], ch: char) -> u32 {
        use swash::FontRef;
        FontRef::from_index(bytes, 0).unwrap().charmap().map(ch) as u32
    }

    fn spec(f: &FontData, size: f32) -> RunSpec<'_> {
        RunSpec {
            font: f,
            size,
            hint: true,
            embolden: 0.0,
            synthetic_bold: 0.0,
            skew: 0.0,
            coords: &[],
            lcd: None,
        }
    }

    /// The left edge column of the mask's ink: coverage summed per column,
    /// as an x position in pixels relative to the glyph's whole-pixel origin
    /// (the ink's centroid), so a quarter-pixel shift is visible.
    fn ink_centroid(m: &GlyphMask) -> f64 {
        let (mut sum, mut wsum) = (0.0, 0.0);
        for y in 0..m.height {
            for x in 0..m.width {
                let c = m.data[(y * m.width + x) as usize] as f64;
                sum += c * (x as f64 + m.left as f64 + 0.5);
                wsum += c;
            }
        }
        sum / wsum
    }

    /// Off the grid's fixed points: `x.3` is bucket 1, `x.6` bucket 2, and
    /// `x.9` rounds up to the next pixel's bucket 0 rather than being clamped
    /// to bucket 3. The baseline is rounded half up. Negative positions floor.
    #[test]
    fn placement_buckets_and_rows() {
        assert_eq!(
            place(10.3, 20.4),
            Placement {
                x: 10,
                y: 20,
                bucket: 1
            }
        );
        assert_eq!(
            place(10.6, 20.5),
            Placement {
                x: 10,
                y: 21,
                bucket: 2
            }
        );
        assert_eq!(
            place(10.9, 20.0),
            Placement {
                x: 11,
                y: 20,
                bucket: 0
            }
        );
        assert_eq!(
            place(10.74, 0.0),
            Placement {
                x: 10,
                y: 0,
                bucket: 3
            }
        );
        assert_eq!(
            place(-0.3, -0.6),
            Placement {
                x: -1,
                y: -1,
                bucket: 3
            }
        );
    }

    #[test]
    fn transforms_the_atlas_draws_under() {
        assert_eq!(atlas_scale(Affine::translate((3.5, 7.25))), Some(1.0));
        assert_eq!(atlas_scale(Affine::scale(2.0)), Some(2.0));
        assert_eq!(atlas_scale(Affine::scale_non_uniform(2.0, 1.0)), None);
        assert_eq!(atlas_scale(Affine::rotate(0.1)), None);
        assert_eq!(atlas_scale(Affine::skew(0.2, 0.0)), None);
        assert_eq!(atlas_scale(Affine::scale(-1.0)), None);
    }

    /// A miss rasterises and keeps; the same glyph and bucket again is a hit;
    /// another bucket is another mask, its ink shifted by the bucket's
    /// fraction of a pixel.
    #[test]
    fn buckets_are_separate_masks_shifted_by_their_fraction() {
        let f = font(INTER);
        let l = glyph_id(INTER, 'l');
        let mut atlas = GlyphAtlas::default();
        let mut stats = AtlasStats::default();
        let mut centroids = [0.0; 4];
        for b in 0..4u8 {
            atlas.lookup(&spec(&f, 13.0), &[(l, b)], false, &mut stats, |_, m| {
                centroids[b as usize] = ink_centroid(m.mask().expect("an inked glyph"));
            });
        }
        assert_eq!((stats.misses, stats.hits), (4, 0));
        atlas.lookup(
            &spec(&f, 13.0),
            &[(l, 2), (l, 2)],
            false,
            &mut stats,
            |_, _| {},
        );
        assert_eq!((stats.misses, stats.hits), (4, 2));
        for b in 1..4 {
            let shift = centroids[b] - centroids[0];
            assert!(
                (shift - b as f64 * 0.25).abs() < 0.12,
                "bucket {b}: ink moved {shift} px, not {}",
                b as f64 * 0.25
            );
        }
        // A space has no pixels: cached as empty, a hit the second time.
        let space = glyph_id(INTER, ' ');
        let mut seen = Vec::new();
        atlas.lookup(
            &spec(&f, 13.0),
            &[(space, 0), (space, 0)],
            false,
            &mut stats,
            |_, m| seen.push(m.mask().is_none()),
        );
        assert_eq!(seen, [true, true]);
        assert_eq!((stats.misses, stats.hits), (5, 3));
    }

    /// The GPU copy is made only when asked, once, with the coverage in all
    /// four channels (premultiplied white: the shader reads the alpha), and
    /// counted as an upload; its bytes are accounted.
    #[test]
    fn the_gpu_image_is_the_coverage_in_every_channel() {
        let f = font(INTER);
        let a = glyph_id(INTER, 'a');
        let mut atlas = GlyphAtlas::default();
        let mut stats = AtlasStats::default();
        atlas.lookup(&spec(&f, 13.0), &[(a, 1)], false, &mut stats, |_, m| {
            assert!(m.mask().unwrap().gpu_image().is_none());
        });
        let before = atlas.bytes();
        let mut checked = false;
        atlas.lookup(
            &spec(&f, 13.0),
            &[(a, 1), (a, 1)],
            true,
            &mut stats,
            |_, m| {
                let m = m.mask().unwrap();
                let img = m.gpu_image().expect("made for a GPU draw");
                assert_eq!((img.width, img.height), (m.width, m.height));
                assert_eq!(img.alpha_type, ImageAlphaType::AlphaPremultiplied);
                let px: &[u8] = img.data.as_ref();
                for (i, &c) in m.data.iter().enumerate() {
                    assert_eq!(px[i * 4..i * 4 + 4], [c, c, c, c]);
                }
                checked = true;
            },
        );
        assert!(checked);
        assert_eq!(stats.uploads, 1, "one upload, not one per draw");
        assert_eq!(
            atlas.bytes() - before,
            atlas_mask_len(&mut atlas, &f, a) * 4
        );
    }

    fn atlas_mask_len(atlas: &mut GlyphAtlas, f: &FontData, id: u32) -> usize {
        let mut n = 0;
        atlas.lookup(
            &spec(f, 13.0),
            &[(id, 1)],
            false,
            &mut AtlasStats::default(),
            |_, m| n = m.mask().unwrap().data.len(),
        );
        n
    }

    /// A colour glyph (the bundled emoji face's CBDT strike) is a colour
    /// mask, premultiplied, and gets no GPU copy: Vello draws colour glyphs
    /// itself.
    #[test]
    fn a_colour_glyph_is_kept_as_colour() {
        let f = font(EMOJI);
        let id = glyph_id(EMOJI, '\u{1F600}');
        assert_ne!(id, 0);
        let mut atlas = GlyphAtlas::default();
        let mut stats = AtlasStats::default();
        let mut kind = None;
        atlas.lookup(&spec(&f, 20.0), &[(id, 0)], true, &mut stats, |_, m| {
            let m = m.mask().expect("an emoji has pixels");
            kind = Some(m.kind);
            assert!(m.gpu_image().is_none());
            assert_eq!(m.data.len(), (m.width * m.height * 4) as usize);
        });
        assert_eq!(
            kind,
            Some(MaskKind::Color {
                premultiplied: true
            })
        );
        assert_eq!(stats.uploads, 0);
    }

    // ---- Subpixel (LCD) masks, #2286 stage 3 ----

    fn lcd(order: SubpixelOrder, filter: LcdFilter) -> Option<LcdMode> {
        Some(LcdMode { order, filter })
    }

    /// The mask the atlas has for `id` at `bucket` in `spec` (one lookup).
    fn mask_of(spec: &RunSpec<'_>, id: u32, bucket: u8) -> GlyphMask {
        let mut atlas = GlyphAtlas::default();
        let mut stats = AtlasStats::default();
        let mut out = None;
        atlas.lookup(spec, &[(id, bucket)], false, &mut stats, |_, m| {
            let m = m.mask().expect("inked");
            out = Some(GlyphMask {
                left: m.left,
                top: m.top,
                width: m.width,
                height: m.height,
                kind: m.kind,
                data: m.data.clone(),
                gpu: None,
            });
        });
        out.unwrap()
    }

    fn rgb_at(m: &GlyphMask, x: u32, y: u32) -> [u8; 3] {
        let i = ((y * m.width + x) * 3) as usize;
        [m.data[i], m.data[i + 1], m.data[i + 2]]
    }

    /// An LCD run's glyph is per-channel coverage: on each row through the
    /// stem of an `l` (at bucket 1, off the whole pixel), the first inked
    /// pixel has more blue than red (its blue subpixel is the nearest the
    /// stem) and the last more red than blue, and the three
    /// channels' mean carries the grey mask's ink (the filters sum to 1).
    /// Red against a grey mask copied into three channels.
    #[test]
    fn an_lcd_run_is_per_channel_coverage() {
        let f = font(INTER);
        let l = glyph_id(INTER, 'l');
        let mut s = spec(&f, 13.0);
        let grey = mask_of(&s, l, 1);
        s.lcd = lcd(SubpixelOrder::Rgb, LcdFilter::Default);
        let m = mask_of(&s, l, 1);
        assert_eq!(m.kind, MaskKind::Subpixel);
        assert_eq!(m.data.len(), (m.width * m.height * 3) as usize);
        let mut fringed_rows = 0;
        for y in 0..m.height {
            let row: Vec<[u8; 3]> = (0..m.width).map(|x| rgb_at(&m, x, y)).collect();
            let inked = |p: &[u8; 3]| p.iter().any(|&c| c > 8);
            let (Some(first), Some(last)) =
                (row.iter().position(inked), row.iter().rposition(inked))
            else {
                continue;
            };
            let (left, right) = (row[first], row[last]);
            assert!(left[2] > left[0], "row {y}: the stem's left edge {left:?}");
            assert!(right[0] > right[2], "row {y}: its right edge {right:?}");
            fringed_rows += 1;
        }
        assert!(fringed_rows >= 6, "{fringed_rows} stem rows");
        let ink = |m: &GlyphMask| -> f64 {
            (0..(m.width * m.height) as usize)
                .map(|i| m.grey(i) as f64)
                .sum()
        };
        let (gi, li) = (ink(&grey), ink(&m));
        assert!((li - gi).abs() / gi < 0.06, "grey ink {gi}, LCD ink {li}");
        // The five-tap filter spreads coverage: wider than the grey mask.
        assert!(m.width > grey.width, "{} vs {}", m.width, grey.width);
    }

    /// BGR is RGB with red and blue swapped, pixel for pixel, at the same
    /// place; so is VBGR of VRGB. A vertical panel fringes vertically: above
    /// a horizontal stroke (an unhinted `-`, so the edge falls inside a
    /// pixel) the bottom subpixel, blue on VRGB, is the nearest the stroke.
    #[test]
    fn subpixel_orders() {
        let f = font(INTER);
        let l = glyph_id(INTER, 'l');
        let mut s = spec(&f, 13.0);
        s.lcd = lcd(SubpixelOrder::Rgb, LcdFilter::Default);
        let rgb = mask_of(&s, l, 2);
        s.lcd = lcd(SubpixelOrder::Bgr, LcdFilter::Default);
        let bgr = mask_of(&s, l, 2);
        assert_eq!(
            (rgb.left, rgb.top, rgb.width, rgb.height),
            (bgr.left, bgr.top, bgr.width, bgr.height)
        );
        let swapped: Vec<u8> = rgb
            .data
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[2], p[1], p[0]])
            .collect();
        assert_eq!(bgr.data, swapped);
        assert_ne!(bgr.data, rgb.data, "the swap shows");

        let dash = glyph_id(INTER, '-');
        let mut s = spec(&f, 13.3);
        s.hint = false;
        s.lcd = lcd(SubpixelOrder::VRgb, LcdFilter::Default);
        let v = mask_of(&s, dash, 0);
        s.lcd = lcd(SubpixelOrder::VBgr, LcdFilter::Default);
        let vb = mask_of(&s, dash, 0);
        let swapped: Vec<u8> = v
            .data
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[2], p[1], p[0]])
            .collect();
        assert_eq!(vb.data, swapped);
        // Down the middle column: the first row with ink in any channel is
        // above the stroke, blue (bottom subpixel) over red (top).
        let x = v.width / 2;
        let top = (0..v.height)
            .find(|&y| rgb_at(&v, x, y) != [0, 0, 0])
            .unwrap();
        let px = rgb_at(&v, x, top);
        assert!(px[2] > px[0], "above the stroke: {px:?}");
        let bottom = (0..v.height)
            .rev()
            .find(|&y| rgb_at(&v, x, y) != [0, 0, 0])
            .unwrap();
        let px = rgb_at(&v, x, bottom);
        assert!(px[0] > px[2], "below the stroke: {px:?}");
        // Vertically the mask is taller than the stroke's grey mask, not wider.
        s.lcd = None;
        let g = mask_of(&s, dash, 0);
        assert_eq!(v.width, g.width);
        assert!(v.height > g.height);
    }

    /// An oversampled image of one subpixel inked, at subpixel 4 (pixel 1's
    /// green), placed `left` subpixels from the origin.
    fn one_subpixel(left: i32) -> swash::scale::image::Image {
        let mut image = swash::scale::image::Image::new();
        image.placement = swash::zeno::Placement {
            left,
            top: 1,
            width: 1,
            height: 1,
        };
        image.data = vec![255];
        image
    }

    /// FreeType's arithmetic, exactly: one inked subpixel through each
    /// filter. lcddefault spreads it over five subpixels as
    /// `255 * [8, 77, 86, 77, 8] >> 8`; lcdlight over three; legacy is
    /// lcddefault (below); none leaves it alone. The mask's left edge is the
    /// first pixel any tap reaches.
    #[test]
    fn the_filters_are_freetypes() {
        let image = one_subpixel(4);
        let rows = |filter| {
            let m = lcd_mask(
                &image,
                LcdMode {
                    order: SubpixelOrder::Rgb,
                    filter,
                },
            )
            .unwrap();
            assert_eq!((m.top, m.height), (1, 1));
            (m.left, m.data)
        };
        assert_eq!(
            rows(LcdFilter::Default),
            (0, vec![0, 0, 7, 76, 85, 76, 7, 0, 0])
        );
        assert_eq!(
            rows(LcdFilter::Light),
            (0, vec![0, 0, 0, 84, 85, 84, 0, 0, 0])
        );
        // fontconfig's `lcdlegacy` is lcddefault: current FreeType has no
        // legacy filter (2.14's `FT_Library_SetLcdFilter(LEGACY)` returns
        // `Invalid_Argument`), and 2.9's in-pixel matrix gave one green
        // subpixel `[58, 170, 58]`, which a review caught this transposed.
        assert_eq!(rows(LcdFilter::Legacy), rows(LcdFilter::Default));
        assert_eq!(rows(LcdFilter::None), (1, vec![0, 255, 0]));
        // A negative placement floors to the pixel left of it.
        let m = lcd_mask(
            &one_subpixel(-1),
            LcdMode {
                order: SubpixelOrder::Rgb,
                filter: LcdFilter::None,
            },
        )
        .unwrap();
        assert_eq!((m.left, m.data), (-1, vec![0, 0, 255]));
    }

    /// An LCD run and a grey run of the same glyph are two masks; a colour
    /// glyph is colour whatever the run; the GPU copy of a subpixel mask is
    /// its three channels with their mean in alpha.
    #[test]
    fn lcd_masks_are_keyed_and_uploaded_as_rgb() {
        let f = font(INTER);
        let a = glyph_id(INTER, 'a');
        let mut atlas = GlyphAtlas::default();
        let mut stats = AtlasStats::default();
        let grey = spec(&f, 13.0);
        let mut s = spec(&f, 13.0);
        s.lcd = lcd(SubpixelOrder::Rgb, LcdFilter::Default);
        atlas.lookup(&grey, &[(a, 1)], false, &mut stats, |_, _| {});
        assert!(atlas.holds(&grey, a, 1));
        assert!(!atlas.holds(&s, a, 1), "a grey mask is not an LCD one");
        let mut checked = false;
        atlas.lookup(&s, &[(a, 1)], true, &mut stats, |_, m| {
            let m = m.mask().unwrap();
            assert_eq!(m.kind, MaskKind::Subpixel);
            let img = m.gpu_image().expect("made for a GPU draw");
            assert_eq!((img.width, img.height), (m.width, m.height));
            let px: &[u8] = img.data.as_ref();
            for (i, c) in m.data.as_chunks::<3>().0.iter().enumerate() {
                assert_eq!(px[i * 4..i * 4 + 4], [c[0], c[1], c[2], grey_of(*c)]);
            }
            checked = true;
        });
        assert!(checked);
        assert_eq!(stats.misses, 2);
        assert_eq!(stats.uploads, 1);
        assert_eq!(
            atlas.run_lcd_modes(),
            vec![None, lcd(SubpixelOrder::Rgb, LcdFilter::Default)]
        );
        s.lcd = lcd(SubpixelOrder::Bgr, LcdFilter::Default);
        assert!(!atlas.holds(&s, a, 1), "the order is part of the key");

        let e = font(EMOJI);
        let id = glyph_id(EMOJI, '\u{1F600}');
        let mut es = spec(&e, 20.0);
        es.lcd = lcd(SubpixelOrder::Rgb, LcdFilter::Default);
        let m = mask_of(&es, id, 0);
        assert!(matches!(m.kind, MaskKind::Color { .. }), "{:?}", m.kind);
    }

    /// Stem darkening thickens an LCD glyph as it does a grey one: by the
    /// same device amount, so the ink grows by about the same fraction.
    #[test]
    fn lcd_masks_take_the_stem_darkening() {
        let f = font(INTER);
        let n = glyph_id(INTER, 'n');
        let ink = |embolden: f32, lcd_mode: Option<LcdMode>| -> f64 {
            let mut s = spec(&f, 13.0);
            s.embolden = embolden;
            s.lcd = lcd_mode;
            let m = mask_of(&s, n, 1);
            (0..(m.width * m.height) as usize)
                .map(|i| m.grey(i) as f64)
                .sum()
        };
        let l = lcd(SubpixelOrder::Rgb, LcdFilter::Default);
        let grey = ink(0.25, None) / ink(0.0, None);
        let sub = ink(0.25, l) / ink(0.0, l);
        assert!(grey > 1.05, "{grey}");
        assert!((sub - grey).abs() < 0.03, "grey grows {grey}, LCD {sub}");
    }

    /// Past the budget the entries drawn longest ago go first, down to three
    /// quarters of it: of glyphs drawn in generations 1..=n, the newest stay.
    /// Red against an eviction that drops newest-first or clears everything.
    #[test]
    fn eviction_drops_the_least_recently_drawn() {
        let f = font(INTER);
        let ids: Vec<u32> = "abcdefghijklmnop"
            .chars()
            .map(|c| glyph_id(INTER, c))
            .collect();
        let mut atlas = GlyphAtlas::default();
        let mut stats = AtlasStats::default();
        // One glyph a generation.
        for &id in &ids {
            stats.evictions += atlas.begin_frame();
            atlas.lookup(&spec(&f, 24.0), &[(id, 0)], false, &mut stats, |_, _| {});
        }
        let total = atlas.bytes();
        // Touch the oldest glyph again: it is now the newest.
        stats.evictions += atlas.begin_frame();
        atlas.lookup(
            &spec(&f, 24.0),
            &[(ids[0], 0)],
            false,
            &mut stats,
            |_, _| {},
        );
        assert_eq!(stats.evictions, 0);
        // Shrink the budget so about half must go, and trigger it with a hit.
        atlas.set_budget(total / 2);
        stats.evictions += atlas.begin_frame();
        atlas.lookup(
            &spec(&f, 24.0),
            &[(ids[0], 0)],
            false,
            &mut stats,
            |_, _| {},
        );
        assert!(
            atlas.bytes() <= total / 2 / 4 * 3,
            "{} > 3/4 of the budget",
            atlas.bytes()
        );
        assert!(stats.evictions > 0);
        // Which are left: ids[0] (just drawn) and a suffix of the rest.
        let kept: Vec<usize> = (0..ids.len())
            .filter(|&i| atlas.holds(&spec(&f, 24.0), ids[i], 0))
            .collect();
        assert!(kept.contains(&0), "the glyph drawn last stays: {kept:?}");
        let rest: Vec<usize> = kept.iter().copied().filter(|&i| i != 0).collect();
        assert!(!rest.is_empty(), "something besides ids[0] stays: {kept:?}");
        let first = rest[0];
        assert!(
            rest == (first..ids.len()).collect::<Vec<_>>(),
            "the newest survive, the oldest go: kept {kept:?}"
        );
        assert!(first > 1, "the oldest went: kept {kept:?}");
    }

    /// One frame drawing more than the whole budget still draws every glyph
    /// (each `draw` sees its mask), and the atlas is back under budget after.
    #[test]
    fn a_frame_bigger_than_the_budget_still_draws() {
        let f = font(INTER);
        let ids: Vec<(u32, u8)> = "abcdefghijklmnopqrstuvwxyz"
            .chars()
            .map(|c| (glyph_id(INTER, c), 0))
            .collect();
        let mut atlas = GlyphAtlas::with_budget(4096);
        let mut stats = AtlasStats::default();
        let mut drawn = 0;
        let _ = atlas.lookup(&spec(&f, 40.0), &ids, false, &mut stats, |_, m| {
            drawn += m.mask().is_some() as usize
        });
        assert_eq!(drawn, ids.len());
        // The frame's own masks are kept, over budget (review of #2301): the
        // next frame of the same page draws them again from the atlas.
        let big = atlas.bytes();
        assert!(big > 3 * 4096, "{big}");
        assert_eq!(stats.evictions, 0);
        // Once no recent frame draws them, the next lookup past the budget
        // drops them, down to the working set of what is drawn now.
        let digit = [(glyph_id(INTER, '1'), 0)];
        for _ in 0..5 {
            stats.evictions += atlas.begin_frame();
            let _ = atlas.lookup(&spec(&f, 40.0), &digit, false, &mut stats, |_, _| {});
        }
        assert!(stats.evictions >= 20, "most letters went: {stats:?}");
        assert!(atlas.bytes() <= 4096, "{}", atlas.bytes());
        assert!(atlas.holds(&spec(&f, 40.0), digit[0].0, 0));
    }

    /// A size new two frames running is animating; a still page, and a size
    /// that stops changing, are not.
    #[test]
    fn size_churn_marks_only_changing_sizes() {
        let f = font(INTER);
        let mut churn = SizeChurn::default();
        let run = |size: f32| RunSpec {
            font: &f,
            size,
            hint: true,
            embolden: 0.0,
            synthetic_bold: 0.0,
            skew: 0.0,
            coords: &[],
            lcd: None,
        };
        // A page with two sizes: first frame new, never animating; still.
        for _ in 0..3 {
            churn.begin_frame();
            assert!(!churn.animating(&run(13.0)));
            assert!(!churn.animating(&run(24.0)));
        }
        // 13px starts growing: the first two new sizes are drawn from the
        // atlas (two first sizes in a row are not yet an animation), the
        // next ones as outlines; 24px beside it stays on the atlas.
        let mut seen = Vec::new();
        for i in 1..=5 {
            churn.begin_frame();
            seen.push(churn.animating(&run(13.0 + i as f32 * 0.5)));
            assert!(
                !churn.animating(&run(24.0)),
                "a still size in the same face"
            );
        }
        assert_eq!(seen, [false, false, true, true, true]);
        // It stops at 15.5px: drawn last frame, so back on the atlas at once.
        churn.begin_frame();
        assert!(!churn.animating(&run(15.5)));
        churn.begin_frame();
        assert!(!churn.animating(&run(15.5)));
        // A size seen a few frames ago is not new: 14px -> 24px -> 14px.
        churn.begin_frame();
        assert!(!churn.animating(&run(14.0)));
        churn.begin_frame();
        assert!(!churn.animating(&run(24.0)));
        churn.begin_frame();
        assert!(!churn.animating(&run(14.0)));
        // Asked twice in one frame, the answer is the frame's.
        churn.begin_frame();
        let a = churn.animating(&run(16.0));
        assert_eq!(churn.animating(&run(16.0)), a);
    }

    /// The device size, the emboldening and the hinting are in the key.
    #[test]
    fn size_embolden_and_hinting_are_keys() {
        let f = font(INTER);
        let a = glyph_id(INTER, 'a');
        let mut atlas = GlyphAtlas::default();
        let mut stats = AtlasStats::default();
        let mut widths = Vec::new();
        for (size, embolden, hint) in [
            (13.0, 0.0, true),
            (26.0, 0.0, true),
            (13.0, 0.5, true),
            (13.0, 0.0, false),
        ] {
            let s = RunSpec {
                font: &f,
                size,
                hint,
                embolden,
                synthetic_bold: 0.0,
                skew: 0.0,
                coords: &[],
                lcd: None,
            };
            atlas.lookup(&s, &[(a, 0)], false, &mut stats, |_, m| {
                let m = m.mask().unwrap();
                widths.push((m.width, m.data.iter().map(|&c| c as u64).sum::<u64>()));
            });
        }
        assert_eq!(stats.misses, 4, "four runs, four masks");
        assert!(
            widths[1].0 > widths[0].0 * 3 / 2,
            "twice the size: {widths:?}"
        );
        assert!(
            widths[2].1 > widths[0].1,
            "emboldened has more ink: {widths:?}"
        );
    }

    /// A run's faux bold and faux italic are in the key (#2296): a faux-bold
    /// or slanted mask never serves the regular run, nor a faux bold the run
    /// only darkened by the same amount, though the two expansions are one
    /// and rasterise the same pixels. Each run is looked up twice: a miss and
    /// then a hit of its own.
    #[test]
    fn synthesis_is_in_the_key() {
        let f = font(INTER);
        let a = glyph_id(INTER, 'a');
        let mut atlas = GlyphAtlas::default();
        let runs = [
            // (darkening, faux bold, skew)
            (0.0, 0.0, 0.0),
            (0.0, 0.3, 0.0),
            (0.3, 0.0, 0.0),
            (0.0, 0.0, 0.25),
            (0.1, 0.2, 0.25),
        ];
        let mut masks = Vec::new();
        for (embolden, synthetic_bold, skew) in runs {
            let s = RunSpec {
                font: &f,
                size: 13.0,
                hint: true,
                embolden,
                synthetic_bold,
                skew,
                coords: &[],
                lcd: None,
            };
            for pass in 0..2 {
                let mut stats = AtlasStats::default();
                atlas.lookup(&s, &[(a, 1)], false, &mut stats, |_, m| {
                    if pass == 0 {
                        let m = m.mask().unwrap();
                        masks.push((m.left, m.top, m.data.clone()));
                    }
                });
                assert_eq!(
                    (stats.misses, stats.hits),
                    if pass == 0 { (1, 0) } else { (0, 1) },
                    "{embolden} + {synthetic_bold}, skew {skew}, pass {pass}"
                );
            }
            assert!(atlas.holds(&s, a, 1));
        }
        assert_eq!(atlas.run_keys().len(), runs.len(), "a run each");
        assert_eq!(
            atlas.run_synthesis(),
            runs.iter().map(|r| (r.1, r.2)).collect::<Vec<_>>()
        );
        let ink = |m: &(i32, i32, Vec<u8>)| m.2.iter().map(|&c| c as u64).sum::<u64>();
        assert!(ink(&masks[1]) > ink(&masks[0]), "faux bold has more ink");
        assert_eq!(
            masks[1], masks[2],
            "faux bold and darkening are one expansion"
        );
        assert_ne!(masks[3].2, masks[0].2, "the skew slants the glyph");
    }
}
/// The kept-outline path (hint once per glyph, rasterise each bucket from the
/// outline, review of #2317's Perf job) gives swash `Render`'s masks byte for
/// byte, placement included, at every bucket and with emboldening, grey and
/// subpixel (LCD). Red with
/// zeno's `render()` (which loses the bottom-left origin) or a missing
/// re-centring offset.
#[cfg(test)]
mod kept_outline_tests {
    use super::*;

    #[test]
    fn kept_outline_masks_are_renders_masks() {
        const INTER: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");
        let f = FontData::new(Blob::new(std::sync::Arc::new(INTER)), 0);
        let face = swash::FontRef::from_index(INTER, 0).unwrap();
        let lcd = |order| {
            Some(LcdMode {
                order,
                filter: LcdFilter::Default,
            })
        };
        for (embolden, synthetic_bold, skew, lcd) in [
            (0.0, None),
            (6.0 / 64.0, None),
            // Stage 3: an LCD run stretches the kept outline as `Render`
            // stretches the one it scales.
            (0.0, lcd(SubpixelOrder::Rgb)),
            (6.0 / 64.0, lcd(SubpixelOrder::Rgb)),
            (6.0 / 64.0, lcd(SubpixelOrder::VBgr)),
        ]
        .into_iter()
        .map(|(e, l)| (e, 0.0, 0.0, l))
        // #2296: a faux bold on top of the darkening, and a faux italic's
        // shear, on each mask kind.
        .chain([
            (6.0 / 64.0, 0.27, 0.25, None),
            (0.0, 0.0, 0.25, None),
            (6.0 / 64.0, 0.27, 0.25, lcd(SubpixelOrder::Rgb)),
            (6.0 / 64.0, 0.27, 0.25, lcd(SubpixelOrder::VBgr)),
        ]) {
            let spec = RunSpec {
                font: &f,
                size: 13.0,
                hint: true,
                embolden,
                synthetic_bold,
                skew,
                coords: &[],
                lcd,
            };
            let mut atlas = GlyphAtlas::default();
            let mut n = 0;
            for ch in "aHg1 ".chars() {
                let id = face.charmap().map(ch) as u32;
                for b in 0..SUBPIXEL_BUCKETS {
                    let want = atlas.rasterise_uncached(&spec, id, b);
                    let _ = atlas.lookup(
                        &spec,
                        &[(id, b)],
                        false,
                        &mut AtlasStats::default(),
                        |_, m| {
                            let got = m.mask();
                            assert_eq!(want.is_some(), got.is_some(), "{ch} bucket {b}");
                            if let (Some(w), Some(g)) = (&want, got) {
                                assert_eq!(
                                    (w.left, w.top, w.width, w.height),
                                    (g.left, g.top, g.width, g.height),
                                    "{ch} bucket {b} embolden {embolden}"
                                );
                                assert_eq!(w.data, g.data, "{ch} bucket {b} embolden {embolden}");
                                n += 1;
                            }
                        },
                    );
                }
            }
            assert!(n >= 16, "four inked glyphs at four buckets: {n}");
        }
    }
}
