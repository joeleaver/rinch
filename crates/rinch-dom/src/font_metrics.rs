//! The font metrics Stylo resolves `ex`, `ch`, `cap` and `ic` against (#2422),
//! and `line-height: normal` (#3695).
//!
//! CSS resolves those units against the element's [first available font]:
//! `ex` is its x-height, `cap` its cap height, `ch` the advance of its `0`, `ic`
//! the advance of its `水` (U+6C34). Stylo asks the [`Device`]'s
//! `FontMetricsProvider` for them, and for anything the provider leaves `None`
//! falls back to `0.5em` (`ex`, `ch`), the font's ascent (`cap`) and `1em`
//! (`ic`). Before #2422 rinch's provider answered `FontMetrics::default()`, so
//! `ex` and `ch` were `0.5em` and `cap` was 0 (the default ascent): Gmail's
//! quoted replies (`margin-left: 0.8ex; padding-left: 1ex`, one level per
//! reply) inset each level about 1px less than Chrome at 13px Inter (12.7px
//! against 13.77px), so text quoted ten deep was about 10px wider. Every query now carries the
//! face's ascent too, so a face without a cap height falls back to it as the
//! spec says (and as Chrome 159 does: a scratch variant of the axis face
//! with a `USE_TYPO_METRICS` ascent of 750 units measured a `10cap` of 7.5em).
//!
//! # The face, and the numbers
//!
//! The face is fontique's first available font for the element's computed
//! `font-family` (rewritten by [`fonts::parley_font_family`] exactly as for its
//! text), weight, width (`font-stretch`, #3687) and style: the first family in
//! the stack with a face, which is what CSS and Chrome use. It is read at
//! the sizes Chrome 159 makes the font at ([`scale`]): its heights at the
//! **effective** size, the size in whole hundredths of a CSS px, and its
//! advances as FreeType's linear advances at that in whole 1/64 px, the
//! size FreeType is set to (#3833, #3847). Under a `font-size-adjust` that
//! size is the used size the adjustment gives ([`size_adjust`], #3687),
//! otherwise the computed one. From it, as Chrome on Linux (Skia over
//! FreeType) reads them:
//!
//! - **x-height and cap height** from the OS/2 table (`sxHeight`,
//!   `sCapHeight`, version 2 and later), unrounded. A table without them (older
//!   than version 2, or a zero) is measured instead: the top of the `x` and `H`
//!   glyphs **hinted at the used size** (in device pixels) by skrifa's
//!   autohinter in its light mode, which is what Chrome's FreeType `slight`
//!   hinting measures ([`MeasuredFace`]). That lands on whole pixels, and not
//!   always on the rounded unhinted top: DejaVu Serif's `x` is 8.31px at 16px
//!   unhinted, 9px hinted, and Chrome's `10ex` is 90px. No `x` glyph: the
//!   ascent, as Skia reads a missing glyph; an `x` with no ink: `None`,
//!   Stylo's half em of the computed size, as Blink. No `H`: `None`, which
//!   Stylo takes as the ascent (#3717).
//! - **`0` advance** from the `hmtx` advance of the face's `0` glyph, as
//!   FreeType's linear advance (16.16, its scale and the advance rounded as
//!   FreeType rounds them; Inter's `10ch` at 10.11px is 63.671875 so, in
//!   Chrome 159, where the fraction of 10.11px gives 63.78); no `0` in the
//!   face, half an em of the effective size, which is Chrome 159's with or
//!   without a `font-size-adjust` (#3717, #3847). Horizontal only: rinch
//!   lays out no vertical writing mode, so a vertical query gets `None`.
//! - **`水` advance** the same way; most Latin faces have none.
//! - **`line-height: normal`**, which `lh` and `rlh` read (#3695), from the
//!   ascent, descent and line gap, each rounded to whole pixels at the used
//!   size ([`FontMetricsCache::normal_line`]); a font with no face yet, `1.2em`.
//!   Every other `normal` reads the same line (#3731,
//!   `ComputedStyle::normal_line`).
//!
//! Variable faces are read at the location the element's text is shaped at
//! (#3449): fontique's synthesis (its `wght` for a bold, ...), then the
//! optical size (`opsz` set to the font size in CSS px, clamped to the axis,
//! under `font-optical-sizing: auto`, the initial value, #3380), then
//! `font-variation-settings`, which overrides either for an axis it names.
//! Chrome 159 reads its metrics there too. An OS/2 height moved by the face's
//! `MVAR` is rounded to whole font units, as FreeType rounds the delta: the
//! generated axis face's x-height is 537.5 units at `opsz` 20, and Chrome's
//! `10ex` at 20px is 107.6px (538 units), not 107.5. So is the **ascent**,
//! which `cap` falls back to, moved by `MVAR`'s `hasc` (the typo ascender's
//! delta) whichever ascender the face uses, as FreeType applies it: the axis
//! face's hhea ascender is 800 units and its `hasc` delta 34.375 at `opsz` 30,
//! and Chrome's `10cap` at 30px is 250.2px (834 units), not 250.3 (#3466).
//! skrifa's `Metrics` does both as FreeType does: read-fonts'
//! `ItemVariationStore::compute_delta`, which it reads `MVAR` through, rounds
//! the delta to whole units, half up, and skrifa
//! adds `hasc` to whichever ascender it chose. rinch adds no rounding of its
//! own; the axis face's tests against Chrome fail if either stops.
//!
//! # Where the face comes from, and the cache
//!
//! Stylo calls the provider from inside a cascade, through `&Device`, and the
//! provider must be `Sync`; the font collection is the document's
//! `font_cx`, borrowed mutably everywhere else and never shared. So the
//! provider does not resolve anything itself. It answers from a cache of
//! faces keyed by the computed `font-family`, `font-weight`, `font-width` and
//! `font-style`
//! ([`FontMetricsCache`], one per document, carried across Device rebuilds in
//! `DeviceParams`), each with its per-em metrics at the synthesis' location.
//! A face with variation axes also keeps its metrics at each other location
//! a query asks for ([`ResolvedFace::at`]); those need only the face's bytes,
//! so the provider reads them itself, once per location. A key it does not
//! have yet is **recorded** and answered with Stylo's fallbacks; the
//! document's cascade call sites then resolve every recorded key against
//! `font_cx` ([`FontMetricsCache::resolve_pending`]) and cascade that element
//! again, which now hits. A key is resolved once per document (a key whose stack
//! finds no face is cached as having none), so a second cascade happens only
//! for the first element of each new font, and never on a page that uses none
//! of these units: Stylo queries the provider only to resolve one.
//!
//! A font registered later can change a key's face:
//! `RinchDocument::note_fonts_registered` drops the cache and restyles the
//! elements whose style Stylo flagged as depending on font metrics
//! (`DEPENDS_ON_SELF_FONT_METRICS`, `DEPENDS_ON_INHERITED_FONT_METRICS`), with
//! their subtrees.
//!
//! [first available font]: https://drafts.csswg.org/css-fonts-4/#first-available-font
//! [`Device`]: style::device::Device
//! [`fonts::parley_font_family`]: crate::fonts::parley_font_family

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use style::font_metrics::FontMetrics;
use style::properties::style_structs::Font as StyloFont;
use style::values::computed::font::{FontFamily, FontStyle, GenericFontFamily};
use style::values::computed::{CSSPixelLength, Length};
use style::values::specified::font::QueryFontMetricsFlags;

use skrifa::raw::types::Tag;

mod lru;
mod measured;
mod normal_line;
mod size_adjust;
use lru::Lru;
use measured::{MeasuredFace, TOPS_PER_FACE};

/// What a face's choice depends on in a computed style: the family list, the
/// weight, the width and the style, which fontique matches a family's faces
/// on as it does for the element's text.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct MetricsKey {
    family: FontFamily,
    /// `font-weight`'s number, as bits (`FontWeight` is not `Eq`).
    weight: u32,
    /// `font-width`'s ratio (`0.75` for `75%`), as bits (#3687).
    width: u32,
    style: FontStyle,
}

impl MetricsKey {
    fn of(font: &StyloFont) -> Self {
        Self {
            family: font.font_family.clone(),
            weight: font.font_weight.value().to_bits(),
            width: crate::computed_style::font_width(font).ratio().to_bits(),
            style: font.font_style,
        }
    }
}

/// A key's first available font, and its metrics.
#[derive(Debug)]
struct ResolvedFace {
    blob: parley::fontique::Blob<u8>,
    index: u32,
    /// fontique's synthesis (its `wght` for a bold, ...), whose variations
    /// every location starts with ([`Self::synthesis`]); a
    /// `font-size-adjust`'s used size is found at it ([`size_adjust`]).
    font_synthesis: parley::fontique::Synthesis,
    /// The face's variation axes: tag, minimum and maximum. Empty for a face
    /// that is not variable.
    axes: Vec<(Tag, f32, f32)>,
    /// The metrics at the synthesis' location.
    default: EmMetrics,
    /// The metrics at the other locations asked for, keyed by the settings
    /// [`ResolvedFace::location`] adds to the synthesis', as bits (the
    /// synthesis is the face's own, the same in every key). The least
    /// recently used goes first once [`LOCATIONS_PER_FACE`] are kept, so a
    /// page using more sizes of an `opsz` face than that keeps those it uses
    /// most rather than rebuilding all of them in turn (#3466).
    at: Mutex<Lru<Vec<(u32, u32)>, EmMetrics>>,
    /// The used sizes `font-size-adjust` gave, by what each was found from
    /// ([`size_adjust::UsedKey`], #3781): each search reads the face's
    /// metrics three times, and every element of a page in one font at one
    /// size asks the same question.
    used: Mutex<Lru<size_adjust::UsedKey, parley::style::UsedSize>>,
}

/// Locations one face keeps.
const LOCATIONS_PER_FACE: usize = 64;
/// `font-size-adjust` used sizes one face keeps.
const USED_SIZES_PER_FACE: usize = 64;

impl ResolvedFace {
    /// fontique's synthesis variations (its `wght` for a bold, ...).
    fn synthesis(&self) -> &[(Tag, f32)] {
        self.font_synthesis.variation_settings()
    }

    /// The face's axis `tag`'s range, if it has one.
    fn axis(&self, tag: Tag) -> Option<(f32, f32)> {
        self.axes
            .iter()
            .find(|(t, ..)| *t == tag)
            .map(|&(_, min, max)| (min, max))
    }

    /// The variation settings `font`'s text at `size` CSS px is shaped with,
    /// in the order they apply (a later setting for an axis wins), each
    /// clamped to its axis; `None` when they are only the synthesis'.
    fn location(&self, font: &StyloFont, size: f32) -> Option<Vec<(Tag, f32)>> {
        use style::properties::longhands::font_optical_sizing::computed_value::T;
        if self.axes.is_empty() {
            return None;
        }
        const OPSZ: Tag = Tag::new(b"opsz");
        let optical = match font.font_optical_sizing {
            T::Auto if size.is_finite() => self.axis(OPSZ).map(|range| (OPSZ, range)),
            _ => None,
        };
        let named = font
            .font_variation_settings
            .0
            .iter()
            .filter_map(|v| {
                let tag = Tag::from_be_bytes(v.tag.0.to_be_bytes());
                Some((tag, v.value, self.axis(tag)?))
            })
            .filter(|(_, value, _)| value.is_finite());
        if optical.is_none() && named.clone().next().is_none() {
            return None;
        }
        let mut settings = self.synthesis().to_vec();
        if let Some((tag, (min, max))) = optical {
            settings.push((tag, size.clamp(min, max)));
        }
        settings.extend(named.map(|(tag, value, (min, max))| (tag, value.clamp(min, max))));
        Some(settings)
    }

    /// The face's metrics for `font` at `size` CSS px, and the size they
    /// apply at: `size`, or under a `font-size-adjust` the used size it
    /// gives ([`size_adjust::used_metrics`], #3687); a search for that size
    /// adds one to `searches`.
    fn metrics(
        &self,
        font: &StyloFont,
        size: f32,
        dpr: f32,
        searches: &AtomicU64,
    ) -> (EmMetrics, size_adjust::Used) {
        match crate::computed_style::font_size_adjust(font) {
            Some(adjust) => size_adjust::used_metrics(self, font, size, dpr, adjust, searches),
            None => (
                self.metrics_located(font, size),
                size_adjust::Used::Computed(size),
            ),
        }
    }

    /// The face's metrics at [`ResolvedFace::location`].
    fn metrics_located(&self, font: &StyloFont, size: f32) -> EmMetrics {
        match self.location(font, size) {
            Some(settings) => self.metrics_at(&settings),
            None => self.default.clone(),
        }
    }

    /// The face's metrics at `settings`, the synthesis' first
    /// ([`ResolvedFace::location`]).
    fn metrics_at(&self, settings: &[(Tag, f32)]) -> EmMetrics {
        debug_assert!(settings.starts_with(self.synthesis()));
        let key: Vec<(u32, u32)> = settings[self.synthesis().len()..]
            .iter()
            .map(|(tag, value)| (u32::from_be_bytes(tag.to_be_bytes()), value.to_bits()))
            .collect();
        if let Some(found) = self.at.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
            return found;
        }
        let found =
            face_metrics(&self.blob, self.index, settings).unwrap_or_else(|| self.default.clone());
        self.at
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, found.clone());
        found
    }
}

/// One face's metrics, in ems.
#[derive(Clone, Debug, Default)]
pub(crate) struct EmMetrics {
    /// x-height from the OS/2 table.
    x_height: Option<f32>,
    /// Cap height from the OS/2 table.
    cap_height: Option<f32>,
    /// Whether the face has an `x` glyph: with none, and no OS/2 x-height,
    /// the x-height is the ascent (Chrome 159, #3717).
    has_x: bool,
    /// The face, when either height is not in its OS/2 table and has to be
    /// measured from a hinted glyph at each size.
    measured: Option<Arc<MeasuredFace>>,
    /// Advance of `0`.
    zero_advance: Option<f32>,
    /// Advance of `水` (U+6C34).
    ic_width: Option<f32>,
    /// Ascent (Stylo always wants one).
    ascent: f32,
    /// Units per em, which an advance under a `font-size-adjust` is read
    /// in (`scale`).
    units_per_em: u16,
    /// Descent, positive below the baseline, and line gap: with the ascent,
    /// what `line-height: normal` is (`FontMetricsCache::normal_line`).
    descent: f32,
    line_gap: f32,
}

#[derive(Debug, Default)]
struct State {
    /// Resolved keys; `None` when the stack found no face.
    resolved: HashMap<MetricsKey, Option<Arc<ResolvedFace>>>,
    /// Keys queried since the last [`FontMetricsCache::resolve_pending`],
    /// not yet resolved.
    pending: Vec<MetricsKey>,
    /// How many times [`FontMetricsCache::clear`] has run: an answer read
    /// before a clear is not kept as [`Self::last_line`] after it.
    clears: u64,
    /// The last normal line answered, for the next element of the same font
    /// ([`normal_line::LastLine`]).
    last_line: Option<normal_line::LastLine>,
}

/// One document's font metrics, shared by every [`Device`] built for it.
///
/// [`Device`]: style::device::Device
#[derive(Debug, Default)]
pub(crate) struct FontMetricsCache {
    state: Mutex<State>,
    /// The `font-size-adjust` used sizes searched for since
    /// [`Self::take_size_adjust_searches`] (#3781).
    searches: AtomicU64,
}

impl FontMetricsCache {
    /// `font`'s metrics at `size` CSS px, and the size they apply at
    /// ([`ResolvedFace::metrics`]); `None` when its key is not resolved yet
    /// (it is recorded) or found no face.
    fn lookup(
        &self,
        font: &StyloFont,
        size: f32,
        dpr: f32,
    ) -> Option<(EmMetrics, size_adjust::Used)> {
        let key = MetricsKey::of(font);
        let face = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            match state.resolved.get(&key) {
                Some(found) => found.clone()?,
                None => {
                    if !state.pending.contains(&key) {
                        state.pending.push(key);
                    }
                    return None;
                }
            }
        };
        Some(face.metrics(font, size, dpr, &self.searches))
    }

    /// The `font-size-adjust` used sizes searched for since the last call:
    /// the questions no face's memo answered (`perf::Counter::SizeAdjustSearches`).
    pub(crate) fn take_size_adjust_searches(&self) -> u64 {
        self.searches.swap(0, Ordering::Relaxed)
    }

    /// Resolve every key queried since the last call against `font_cx`.
    /// `true` when there was one: the cascade that queried it answered with
    /// Stylo's fallbacks and has to run again.
    pub(crate) fn resolve_pending(&self, font_cx: &mut parley::FontContext) -> bool {
        let pending = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if state.pending.is_empty() {
                return false;
            }
            std::mem::take(&mut state.pending)
        };
        let resolved: Vec<_> = pending
            .into_iter()
            .map(|key| {
                let metrics = resolve(font_cx, &key);
                (key, metrics)
            })
            .collect();
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.resolved.extend(resolved);
        true
    }

    /// Resolve `font`'s key now if it is not yet; `true` when it was not.
    /// For the Device's default font, which media queries resolve their
    /// font-relative units against (#3710): no cascade follows a media
    /// evaluation to resolve what it recorded.
    pub(crate) fn resolve_font(&self, font: &StyloFont, font_cx: &mut parley::FontContext) -> bool {
        let key = MetricsKey::of(font);
        if self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .resolved
            .contains_key(&key)
        {
            return false;
        }
        let face = resolve(font_cx, &key);
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.pending.retain(|k| *k != key);
        state.resolved.insert(key, face);
        true
    }

    /// Whether `font`'s key is resolved (for tests of who resolves it).
    #[cfg(test)]
    pub(crate) fn is_resolved(&self, font: &StyloFont) -> bool {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.resolved.contains_key(&MetricsKey::of(font))
    }

    /// Forget every resolved key (fonts were registered). `true` when there
    /// was one, i.e. some style may have resolved against a face that is no
    /// longer the first available one.
    pub(crate) fn clear(&self) -> bool {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let had = !state.resolved.is_empty();
        state.resolved.clear();
        state.pending.clear();
        state.last_line = None;
        state.clears += 1;
        had
    }
}

/// The Device's provider: [`FontMetricsCache`]'s answers, scaled.
#[derive(Debug)]
pub(crate) struct RinchFontMetricsProvider {
    pub(crate) cache: Arc<FontMetricsCache>,
    /// Device pixels per CSS pixel: a glyph-measured height is whole device
    /// pixels.
    pub(crate) device_pixel_ratio: f32,
}

impl style::device::servo::FontMetricsProvider for RinchFontMetricsProvider {
    fn query_font_metrics(
        &self,
        vertical: bool,
        font: &StyloFont,
        base_size: CSSPixelLength,
        _flags: QueryFontMetricsFlags,
    ) -> FontMetrics {
        let dpr = self.device_pixel_ratio;
        let Some((m, used)) = self.cache.lookup(font, base_size.px(), dpr) else {
            return FontMetrics::default();
        };
        scale(&m, used, dpr, vertical)
    }

    fn base_size_for_generic(&self, _generic: GenericFontFamily) -> Length {
        // Default base font size (16px for most generics)
        Length::new(16.0)
    }

    fn query_normal_line_height(
        &self,
        _vertical: bool,
        font: &StyloFont,
        base_size: CSSPixelLength,
    ) -> CSSPixelLength {
        // The line every other `normal` reads too (`ComputedStyle::
        // line_height_px`), so `1lh` is that line (#3695, #3731).
        let size = base_size.px();
        CSSPixelLength::new(
            match self.cache.normal_line(font, size, self.device_pixel_ratio) {
                Some(line) => line.line_px(size),
                None => size * normal_line::FALLBACK,
            },
        )
    }
}

/// `m` at the size it is used at, as Chrome 159 reads its font there
/// (#3833, #3847, Parley Fork items 32 and 33), with or without a
/// `font-size-adjust` ([`size_adjust::Used::units`]): the heights (and the
/// ascent `cap` falls back to) at the effective size, whole hundredths of a
/// CSS px, each its font units times Skia's scale (the size over the units
/// per em, in `f32`: the axis face's `10cap` under an adjustment is
/// Chrome's in 1763 of 1764 cases so, 1744 as the em fraction times the
/// size); the `0` and `水` advances as `FreeType`'s linear advances at the
/// size it is set to, the effective size in whole 1/64 px; a measured glyph
/// hinted at that size; a missing `0` half an em of the effective size.
/// Unadjusted, Chrome's `10ch` of Inter at 10.11px is 63.671875 (the
/// effective 10.10px, set at 10.09375px), where the hmtx fraction of
/// 10.11px gives 63.78.
fn scale(m: &EmMetrics, used: size_adjust::Used, dpr: f32, vertical: bool) -> FontMetrics {
    let dpr = if dpr.is_finite() && dpr > 0.0 {
        dpr
    } else {
        1.0
    };
    let upem = f32::from(m.units_per_em);
    let used = used.units();
    // A height in ems at the effective size, in whole font units: an OS/2
    // height and an ascent are (`MVAR`'s deltas are rounded, module docs).
    let at = |em: f32| (em * upem).round() * (used.effective / upem);
    // `freetype_advance` sets the face at the effective size in whole
    // 1/64 px, `used.size`.
    let advance =
        |em: f32| parley::style::freetype_advance(em * upem, m.units_per_em, used.effective);
    let size = used.size;
    let tops = match &m.measured {
        Some(face) if m.x_height.is_none() || m.cap_height.is_none() => face.tops(size * dpr),
        _ => (None, None),
    };
    let height = |os2: Option<f32>, top: Option<f32>| match os2 {
        Some(em) => Some(Length::new(at(em))),
        None => top.map(|device_px| Length::new(device_px / dpr)),
    };
    // Chrome 159's fallbacks (#3717): a face with no `x` reads the ascent
    // (Skia's height for a missing glyph); an `x` with no ink is `None`, the
    // half em of the *computed* size Stylo gives it, as Blink does. A face
    // with no `0` is half an em of the effective size (#3847: 5.05px at
    // 10.11px in Chrome 159, 3.85 under `font-size-adjust: 0.61`, whose
    // drawn size is 7.6875), where Stylo's default would read the computed
    // size.
    let x_height = match height(m.x_height, tops.0) {
        None if !m.has_x => Some(Length::new(at(m.ascent))),
        found => found,
    };
    FontMetrics {
        x_height,
        cap_height: height(m.cap_height, tops.1),
        zero_advance_measure: if vertical {
            None
        } else {
            Some(Length::new(
                m.zero_advance.map_or(0.5 * used.effective, advance),
            ))
        },
        ic_width: if vertical {
            None
        } else {
            m.ic_width.map(|em| Length::new(advance(em)))
        },
        ascent: Length::new(at(m.ascent)),
        script_percent_scale_down: None,
        script_script_percent_scale_down: None,
    }
}

/// The first available font of `key` in `font_cx`, and its metrics.
fn resolve(font_cx: &mut parley::FontContext, key: &MetricsKey) -> Option<Arc<ResolvedFace>> {
    use parley::fontique::{Attributes, QueryFamily};
    use parley::style::{FontFamily as ParleyFamily, FontFamilyName};
    let stack = crate::computed_style::font_family_css(&key.family);
    let ParleyFamily::Source(stack) = crate::fonts::parley_font_family(font_cx, &stack) else {
        return None;
    };
    let names: Vec<FontFamilyName<'_>> = FontFamilyName::parse_css_list(&stack)
        .map_while(Result::ok)
        .collect();
    let style = crate::computed_style::font_style_css(&key.style).to_parley();
    let font = {
        let mut query = font_cx.collection.query(&mut font_cx.source_cache);
        query.set_families(names.iter().map(|name| match name {
            FontFamilyName::Named(name) => QueryFamily::Named(name),
            FontFamilyName::Generic(generic) => QueryFamily::Generic(*generic),
        }));
        query.set_attributes(Attributes {
            weight: parley::style::FontWeight::new(f32::from_bits(key.weight)),
            width: parley::style::FontWidth::from_ratio(f32::from_bits(key.width)),
            style,
        });
        query.first_available_font()?
    };
    let default = face_metrics(&font.blob, font.index, font.synthesis.variation_settings())?;
    let axes = {
        use skrifa::MetadataProvider;
        let face = skrifa::FontRef::from_index(font.blob.as_ref(), font.index).ok()?;
        face.axes()
            .iter()
            .map(|axis| (axis.tag(), axis.min_value(), axis.max_value()))
            .collect()
    };
    Some(Arc::new(ResolvedFace {
        blob: font.blob,
        index: font.index,
        font_synthesis: font.synthesis,
        axes,
        default,
        at: Mutex::new(Lru::new(LOCATIONS_PER_FACE)),
        used: Mutex::new(Lru::new(USED_SIZES_PER_FACE)),
    }))
}

/// A face's metrics in ems, read the way Chrome reads them (module docs).
pub(crate) fn face_metrics(
    blob: &parley::fontique::Blob<u8>,
    index: u32,
    variations: &[(Tag, f32)],
) -> Option<EmMetrics> {
    use skrifa::MetadataProvider;
    use skrifa::instance::Size;
    let face = skrifa::FontRef::from_index(blob.as_ref(), index).ok()?;
    let location = face.axes().location(variations.iter().copied());
    let metrics = skrifa::metrics::Metrics::new(&face, Size::unscaled(), &location);
    let upem = f32::from(metrics.units_per_em);
    if upem <= 0.0 {
        return None;
    }
    let glyphs = face.glyph_metrics(Size::unscaled(), &location);
    let charmap = face.charmap();
    let advance = |c: char| {
        charmap
            .map(c)
            .and_then(|gid| glyphs.advance_width(gid))
            .map(|w| w / upem)
    };
    // A zero (or absent) OS/2 height is measured from the glyph, as Skia does.
    // One `MVAR` moved is whole units already, as are the ascent's: skrifa
    // rounds the delta as FreeType does (module docs).
    let os2 = |h: Option<f32>| h.filter(|h| *h > 0.0).map(|h| h / upem);
    let (x_height, cap_height) = (os2(metrics.x_height), os2(metrics.cap_height));
    let measured = (x_height.is_none() || cap_height.is_none()).then(|| {
        Arc::new(MeasuredFace {
            blob: blob.clone(),
            index,
            variations: variations.to_vec(),
            tops: Mutex::new(Lru::new(TOPS_PER_FACE)),
        })
    });
    Some(EmMetrics {
        x_height,
        cap_height,
        has_x: charmap.map('x').is_some(),
        measured,
        zero_advance: advance('0'),
        ic_width: advance('\u{6C34}'),
        ascent: metrics.ascent / upem,
        units_per_em: metrics.units_per_em,
        descent: -metrics.descent / upem,
        line_gap: metrics.leading / upem,
    })
}

#[cfg(test)]
mod tests;
