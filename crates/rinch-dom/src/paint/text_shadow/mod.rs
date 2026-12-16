//! Drawing one `text-shadow` (#980, #981).
//!
//! A shadow with no blur is one copy of the text — glyphs, straight
//! decorations and wavy underlines — in the shadow's colour, drawn straight
//! into the painter.
//!
//! A blurred shadow is a **mask**: wherever the software rasteriser is
//! compiled in (`software-renderer`, which every desktop and Android build
//! carries), the shadow's copy is rasterised **once**, opaque, into a scratch
//! pixmap covering the part of it that can be seen, its coverage is blurred by
//! a separable Gaussian of standard deviation `blur / 2`, and the result is
//! drawn as one image in the shadow's colour. Both painters are handed the same
//! image, so Vello and tiny-skia draw the same pixels; Vello has no general
//! blur of its own.
//!
//! The Vello-only build (`embed` without `software-renderer`) has no CPU
//! rasteriser, and falls back to a small **kernel of copies**
//! ([`draw_tapped`]): at most 13 copies, each in a [`BlendMode::Plus`](super::painter::BlendMode::Plus) layer at
//! its weight inside one isolated layer; a shadow whose glyphs × taps would
//! pass [`TAP_GLYPHS_PER_SHADOW`] gets a 5-tap cross or no blur, decided by
//! the shadow alone, and [`TAP_GLYPH_BUDGET`] guards a whole paint. The first
//! cut of #980 drew every blurred shadow that way with up to 113 copies; a page
//! of text then cost 50–170 times as much per software frame and overflowed
//! wgpu's buffer-binding limit on the GPU (review of PR #1020).
//!
//! The shadow reaches [`REACH_PER_BLUR`] times the blur radius past its
//! offset copy — three standard deviations, where Skia stops — which is what
//! `layer_bounds::text_shadow_reach` and the damage ink allow for.

use std::cell::Cell;

use peniko::Brush;
use peniko::color::{AlphaColor, Srgb};
use peniko::kurbo::Affine;

use super::painter::Painter;
use super::text::{PaintText, TextMask, draw_shadow_copy};

#[cfg(feature = "software-renderer")]
mod call_hasher;
mod extent;
#[cfg(feature = "software-renderer")]
mod mask_cache;
#[cfg(feature = "software-renderer")]
mod masked;
mod tapped;

pub(crate) use extent::{ORDER_TOLERANCE_LEVELS, visible_reach};
#[cfg(feature = "software-renderer")]
use mask_cache::MaskCache;
#[cfg(feature = "software-renderer")]
use masked::draw_masked;
use tapped::draw_tapped;

/// How far a blurred `text-shadow` reaches past its offset copy, as a
/// multiple of its blur radius: three standard deviations of a Gaussian whose
/// standard deviation is half the radius.
pub(crate) const REACH_PER_BLUR: f64 = 1.5;

/// The most glyph copies the kernel-of-copies fallback draws for **one**
/// shadow (its glyphs × taps). A shadow of up to 153 glyphs gets the 13-tap
/// kernel, one of up to 400 a 5-tap cross, a longer one is drawn unblurred —
/// a decision about the element alone, so its blur does not change as other
/// text scrolls on or off screen (review of #1020, round 2, F3).
pub const TAP_GLYPHS_PER_SHADOW: usize = 2_000;

/// The most glyph copies the kernel-of-copies fallback draws in one paint,
/// summed over every blurred shadow; past it a shadow is drawn unblurred. A
/// crash guard, not a style decision — it depends on paint order — and far
/// past what a screen of text reaches under [`TAP_GLYPHS_PER_SHADOW`]: the
/// uncapped kernel overflowed wgpu's buffer-binding limit at 687 000 glyph
/// copies (review of #1020).
pub const TAP_GLYPH_BUDGET: usize = 150_000;

/// The largest mask, in pixels, the software rasteriser blurs; a bigger one
/// (a huge transformed text block — a translate-only one is cropped to what
/// can be seen) falls back to the kernel of copies.
#[cfg(feature = "software-renderer")]
const MAX_MASK_PX: usize = 16 << 20;

/// The longest side of a mask: the image goes to Vello's image atlas, whose
/// textures are bounded by wgpu's default 8192 limit.
#[cfg(feature = "software-renderer")]
const MAX_MASK_SIDE: usize = 4096;

thread_local! {
    /// Draw blurred shadows as a kernel of copies even where the software
    /// rasteriser is compiled in — tests pin the Vello-only fallback with it.
    static FORCE_TAPS: Cell<bool> = const { Cell::new(false) };
    /// Glyph copies the kernel-of-copies fallback has drawn this paint.
    static TAP_GLYPHS: Cell<usize> = const { Cell::new(0) };
    /// How many paints are running on this thread (a paint may nest another);
    /// the per-paint state resets only at the outermost.
    static PAINT_DEPTH: Cell<usize> = const { Cell::new(0) };
    /// Blurred masks rasterised this paint, for `text_shadow_masks_rasterised`.
    static RASTERISED: Cell<u64> = const { Cell::new(0) };
    #[cfg(feature = "software-renderer")]
    static MASK_CACHE: std::cell::RefCell<MaskCache> = std::cell::RefCell::new(MaskCache::default());
    /// The pixmap blurred shadows are rasterised into, kept across paints so
    /// its glyph cache stays warm, and trimmed to the largest mask the last
    /// [`SCRATCH_WINDOW`] paints needed ([`end_paint`]).
    #[cfg(feature = "software-renderer")]
    static SCRATCH: std::cell::RefCell<Option<super::skia_painter::TinySkiaPainter>> =
        const { std::cell::RefCell::new(None) };
    /// The largest mask side each of the last [`SCRATCH_WINDOW`] paints
    /// rasterised, newest last; and this paint's so far.
    #[cfg(feature = "software-renderer")]
    static SCRATCH_USE: std::cell::RefCell<ScratchUse> =
        const { std::cell::RefCell::new((Vec::new(), (0, 0))) };
}

/// The largest mask size each of the last paints needed, newest last, and
/// this paint's so far.
#[cfg(feature = "software-renderer")]
type ScratchUse = (Vec<(u32, u32)>, (u32, u32));

/// How many paints the scratch pixmap's size answers to.
#[cfg(feature = "software-renderer")]
const SCRATCH_WINDOW: usize = 8;

/// Draw blurred `text-shadow`s as a kernel of copies (the Vello-only build's
/// way) even where the software rasteriser is compiled in, on this thread,
/// until set back. Returns the previous setting. For tests.
#[doc(hidden)]
pub fn force_tapped_text_shadows(on: bool) -> bool {
    FORCE_TAPS.with(|f| f.replace(on))
}

/// Forget every blurred shadow mask kept between paints, so the next paint
/// rasterises and blurs each one again. For benchmarks and tests.
#[doc(hidden)]
pub fn clear_text_shadow_cache() {
    #[cfg(feature = "software-renderer")]
    MASK_CACHE.with(|c| *c.borrow_mut() = MaskCache::default());
}

/// Start a paint: the kernel-of-copies crash guard and the rasterised count
/// are per paint, and a paint nested in another continues the outer one's.
pub(super) fn begin_paint() {
    let depth = PAINT_DEPTH.with(|d| d.replace(d.get() + 1));
    if depth == 0 {
        TAP_GLYPHS.with(|t| t.set(0));
        RASTERISED.with(|r| r.set(0));
    }
}

/// End a paint begun by [`begin_paint`]. At the outermost, returns how many
/// blurred masks it rasterised (the rest were served from the cache), and
/// trims the scratch pixmap to what the last [`SCRATCH_WINDOW`] paints needed
/// — dropping it when none of them needed one.
pub(super) fn end_paint() -> u64 {
    let depth = PAINT_DEPTH.with(|d| {
        let v = d.get().saturating_sub(1);
        d.set(v);
        v
    });
    if depth != 0 {
        return 0;
    }
    #[cfg(feature = "software-renderer")]
    {
        let need = SCRATCH_USE.with(|u| {
            let mut u = u.borrow_mut();
            let this = std::mem::take(&mut u.1);
            u.0.push(this);
            if u.0.len() > SCRATCH_WINDOW {
                u.0.remove(0);
            }
            u.0.iter()
                .fold((0, 0), |a, &(w, h)| (a.0.max(w), a.1.max(h)))
        });
        SCRATCH.with(|s| {
            let mut s = s.borrow_mut();
            if need == (0, 0) {
                *s = None;
            } else if let Some(sp) = s.as_mut()
                && (sp.width() > need.0 || sp.height() > need.1)
            {
                sp.resize(need.0, need.1);
            }
        });
    }
    RASTERISED.with(|r| r.replace(0))
}

/// The scratch pixmap's size, if there is one. For tests.
#[doc(hidden)]
pub fn text_shadow_scratch_size() -> Option<(u32, u32)> {
    #[cfg(feature = "software-renderer")]
    {
        SCRATCH.with(|s| s.borrow().as_ref().map(|p| (p.width(), p.height())))
    }
    #[cfg(not(feature = "software-renderer"))]
    None
}

/// Draw one shadow pass of `layout`: glyphs, straight decorations and — given
/// the IFC's `wavy` spans — its wavy underlines, in `color`, blurred by `blur`
/// physical px. `x`/`y` are the (already offset) physical origin; `mask` hides
/// what a `visibility: hidden` element holds (#829).
#[allow(clippy::too_many_arguments)]
pub(super) fn render_text_shadow_pass(
    painter: &mut dyn Painter,
    text: &PaintText<'_>,
    x: f64,
    y: f64,
    color: AlphaColor<Srgb>,
    blur: f64,
    css_transform: Affine,
    scale: f64,
    mask: Option<&TextMask>,
    wavy: Option<&crate::node::InlineLayout>,
) {
    let sigma = blur / 2.0;
    // `sigma` may be NaN; that is no blur too.
    if sigma.is_nan() || sigma < 0.25 {
        let brush = Brush::Solid(color);
        draw_shadow_copy(
            painter,
            text,
            x,
            y,
            &brush,
            css_transform,
            scale,
            mask,
            wavy,
        );
        return;
    }
    #[cfg(feature = "software-renderer")]
    if !FORCE_TAPS.with(Cell::get)
        && draw_masked(
            painter,
            text,
            x,
            y,
            color,
            sigma,
            css_transform,
            scale,
            mask,
            wavy,
        )
    {
        return;
    }
    draw_tapped(
        painter,
        text,
        x,
        y,
        color,
        sigma,
        css_transform,
        scale,
        mask,
        wavy,
    );
}
