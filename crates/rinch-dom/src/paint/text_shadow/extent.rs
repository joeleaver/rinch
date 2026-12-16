//! How far a shadow's text reaches: the extent its mask must cover, and how far
//! a blurred shadow can still be seen.

use peniko::kurbo::Rect;

use super::REACH_PER_BLUR;
use crate::paint::text::{PaintText, TextMask};

/// The text's own extent relative to its origin, in physical px: each line
/// `mask` may show ([`TextMask::may_show`]), from its first shown glyph's
/// start to its last one's end and from its top to its bottom (ascent and
/// descent, or the line box when that is taller; a glyph `vertical-align`
/// moved is inside it, #1357), moved by any relative inline element's offset
/// (#1425), grown by how far glyph ink may reach past them.
///
/// With a mask, only what the mask shows counts: a text fragment's mask
/// (#1060) shows one fragment of a line, and measured by the whole line every
/// fragment's blurred mask was as wide as its line (review of #1673: a line
/// of 12 spans rasterised and filled 24 line-wide masks per paint). A glyph
/// run the mask shows whole is measured by its own extent; one it shows part
/// of, cluster by cluster.
pub(super) fn text_extent(
    text: &PaintText<'_>,
    scale: f64,
    mask: Option<&TextMask>,
    valign: Option<&crate::node::InlineLayout>,
) -> Rect {
    let valign = valign.filter(|l| !l.relative_spans.is_empty());
    let mut r: Option<Rect> = None;
    let mut size = 0.0_f32;
    let mut add = |rect: Rect| r = Some(r.map_or(rect, |r| r.union(rect)));
    let line_box = |m: &parley::layout::LineMetrics| {
        (
            m.block_min_coord.min(m.content_block_min_coord) as f64,
            m.block_max_coord.max(m.content_block_max_coord) as f64,
        )
    };
    if mask.is_none() && valign.is_none() {
        for (index, line) in text.layout().lines().enumerate() {
            let (top, bottom) = line_box(line.metrics());
            let dy = text.line_dy(index);
            let (top, bottom) = (top + dy, bottom + dy);
            // All of the line: its glyph runs' extent.
            let (mut x0, mut x1) = (f32::INFINITY, f32::NEG_INFINITY);
            for item in line.items() {
                if let parley::layout::PositionedLayoutItem::GlyphRun(run) = item {
                    x0 = x0.min(run.offset());
                    x1 = x1.max(run.offset() + run.advance());
                    size = size.max(run.run().font_size());
                }
            }
            if x0 <= x1 {
                add(Rect::new(x0 as f64, top, x1 as f64, bottom));
            }
        }
    } else {
        // A shadow group's lines only (#1048): a span's mask covers its
        // text, and `for_each_line` skips the lines it cannot show. Each
        // glyph is looked up by its cluster's byte (`glyph_bytes`, one walk
        // of the line shared by every pass); what an ellipsis cut hides was
        // never collected.
        text.for_each_line(mask, |line| {
            let (top, bottom) = line_box(line.line.metrics());
            let dy = text.line_dy(line.index);
            let (top, bottom) = (top + dy, bottom + dy);
            let bytes = line.glyph_bytes();
            for (glyph_run, glyphs, range) in line.glyph_runs_at() {
                let run = glyph_run.run();
                let text_range = run.text_range();
                if mask.is_some_and(|m| !m.may_show(text_range.clone())) {
                    continue;
                }
                let x0 = glyph_run.offset();
                let whole = valign.is_none() && mask.is_none_or(|m| m.shows_all(text_range));
                let mut shown = false;
                if whole {
                    if !glyphs.is_empty() {
                        add(Rect::new(
                            x0 as f64,
                            top,
                            (x0 + glyph_run.advance()) as f64,
                            bottom,
                        ));
                        shown = true;
                    }
                } else {
                    let mut x = x0;
                    for (glyph, &byte) in glyphs.iter().zip(&bytes[range]) {
                        if mask.is_none_or(|m| !m.hidden_at(byte)) {
                            let (dx, dy) = valign.map_or((0.0, 0.0), |l| l.glyph_offset_at(byte));
                            let (dx, dy) = (dx as f64, dy as f64);
                            add(Rect::new(
                                x as f64 + dx,
                                top + dy,
                                (x + glyph.advance) as f64 + dx,
                                bottom + dy,
                            ));
                            shown = true;
                        }
                        x += glyph.advance;
                    }
                }
                if shown {
                    size = size.max(run.font_size());
                }
            }
        });
    }
    // An italic's overhang, a tall accent, a wavy underline below the
    // descent: a quarter of the largest font size.
    let ink = size as f64 * 0.25;
    let r = r.unwrap_or(Rect::ZERO).inflate(ink, ink);
    Rect::new(r.x0 * scale, r.y0 * scale, r.x1 * scale, r.y1 * scale)
}

/// How many 8-bit levels a pixel may differ by between the one-pass
/// `text-shadow` order and the per-fragment order for the one-pass order to
/// be kept (#1060). Drawing a later fragment's shadow over earlier ink or
/// under it changes a pixel by at most the shadow's coverage × alpha × the
/// colours' channel difference; at 2 levels, a line of differently coloured
/// spans under a soft dark shadow keeps one pass (review of #1673: the
/// per-fragment path cost 3× the paint there for differences of 1–5 levels).
pub(crate) const ORDER_TOLERANCE_LEVELS: f64 = 2.0;

/// How far past its box a blurred `text-shadow` of `blur` px and alpha
/// `alpha` can still change an 8-bit pixel by more than
/// [`ORDER_TOLERANCE_LEVELS`] (#1060): the distance at which the coverage of a
/// Gaussian of standard deviation `blur / 2` over a half-plane — which bounds
/// any ink inside the box — times `alpha` drops to that many levels. Never more than [`REACH_PER_BLUR`] × `blur`, the reach the mask is
/// rasterised to. A shadow with no blur reaches no further than its box.
pub(crate) fn visible_reach(blur: f64, alpha: f32) -> f64 {
    let sigma = blur / 2.0;
    if sigma.is_nan() || sigma < 0.25 {
        return 0.0;
    }
    let limit = blur * REACH_PER_BLUR;
    // The half-plane coverage at `d`: the Gaussian tail past d / sigma.
    let tail = |z: f64| 0.5 * erfc(z / std::f64::consts::SQRT_2);
    let threshold = ORDER_TOLERANCE_LEVELS / (255.0 * alpha.clamp(0.0, 1.0) as f64);
    if threshold >= 0.5 {
        return 0.0;
    }
    let (mut lo, mut hi) = (0.0_f64, limit / sigma);
    if tail(hi) >= threshold {
        return limit;
    }
    for _ in 0..40 {
        let mid = 0.5 * (lo + hi);
        if tail(mid) >= threshold {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    hi * sigma
}

/// The complementary error function, to about 1e-7 (Abramowitz and Stegun
/// 7.1.26), for `x >= 0`.
fn erfc(x: f64) -> f64 {
    let t = 1.0 / (1.0 + 0.327_591_1 * x);
    let poly = t
        * (0.254_829_592
            + t * (-0.284_496_736
                + t * (1.421_413_741 + t * (-1.453_152_027 + t * 1.061_405_429))));
    poly * (-x * x).exp()
}
