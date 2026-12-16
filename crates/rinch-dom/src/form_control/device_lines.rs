//! Where paint puts a text control's lines off device scale 1 (#3789,
//! #3800).
//!
//! Paint shapes a control's text at the device scale, for its glyphs, but
//! every other reader of the field's geometry (the caret rect, the press
//! map, the IME area, the scroll) reads the text shaped at 1x. parley
//! quantizes a layout's line metrics in its own units, so the two do not
//! agree: the device-scale layout rounds its lines at the device scale, and
//! a `line-height` that is a fraction of a device px (or a `normal` line,
//! whose rounded metrics are not the 1x ones scaled) drifts line by line.
//!
//! Chrome 159 lays a control's text out in CSS px and scales it: each
//! line's baseline is its 1x baseline (a whole CSS px) times the scale,
//! put on a device row half up. Measured through Playwright with
//! `deviceScaleFactor`, a `<textarea>` of 15px Inter, `padding: 0; border:
//! 0`, the last ink row (exclusive) of an `E` on each line below the
//! field's top:
//!
//! | `line-height` | 1x | 1.5 | 2 |
//! |---|---|---|---|
//! | `22.5px` | 16 39 61 84 106 | 24 59 92 126 159 | 32 78 122 168 212 |
//! | `normal` (19) | 15 34 53 72 91 | 23 51 80 108 137 | 30 68 106 144 182 |
//!
//! The device-scale layout put them on 25 59 93 126 160 and 22 49 76 103
//! 130 at 1.5. So paint draws each device-scale line with its baseline on
//! the 1x line's, scaled ([`DeviceLines`]): the glyphs are shaped at the
//! device size, as before, and only their lines move. The 1x lines are kept
//! on the node ([`field_lines`], `FormCaches::field_lines`) under the same
//! hash `displayed_metrics` keys its 1x shape by, which records them when it
//! shapes, so a repaint off scale 1 (a caret blink on a HiDPI display)
//! shapes the text once, at the device scale (#3801).
//!
//! The lines are the 1x lines too: Chrome breaks the text once, in CSS px,
//! and the device-scale layout is broken again where its own breaking
//! disagrees ([`break_at_field_lines`], #3816), so device line `i` stands
//! on 1x line `i`.

use std::rc::Rc;

use super::*;

/// A control's text as shaped at 1x ([`field_text_layout`] at scale 1):
/// its height and, per line, the byte it starts at, its baseline and its
/// box, in CSS px from the layout's top.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FieldLines {
    /// The layout's height ([`parley::layout::Layout::height`]).
    pub(crate) height: f32,
    /// `(first byte, baseline, line top, line bottom)` per line.
    pub(crate) lines: Vec<(usize, f32, f32, f32)>,
}

impl FieldLines {
    /// The lines of `layout`, a 1x [`field_text_layout`].
    pub(crate) fn of(layout: &parley::layout::Layout<peniko::Brush>) -> Self {
        Self {
            height: layout.height(),
            lines: layout
                .lines()
                .map(|line| {
                    let m = line.metrics();
                    (
                        line.text_range().start,
                        m.baseline,
                        m.block_min_coord,
                        m.block_max_coord,
                    )
                })
                .collect(),
        }
    }

    /// Whether `layout`'s lines start where these do: the same lines, so
    /// device line `i` is 1x line `i`.
    fn agree(&self, layout: &parley::layout::Layout<peniko::Brush>) -> bool {
        layout.len() == self.lines.len()
            && layout
                .lines()
                .zip(&self.lines)
                .all(|(line, css)| line.text_range().start == css.0)
    }

    /// Where 1x line `i` ends: where the next one starts, or the text's end
    /// (`len` bytes).
    fn end_of(&self, i: usize, len: usize) -> usize {
        self.lines.get(i + 1).map_or(len, |l| l.0)
    }
}

/// The hash of everything a control's `text` is shaped from at 1x: the
/// text, the wrap width, the font generation and every style input of the
/// builder. `displayed_metrics` keys its kept layout by it and
/// [`field_lines`] the lines.
pub(crate) fn field_text_key(node: &Node, text: &str, tree: &NodeTree) -> u64 {
    use std::hash::{Hash, Hasher};
    let style = &node.computed_style;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    tree.font_generation.hash(&mut h);
    text.hash(&mut h);
    wrap_width(node, 1.0).map(f32::to_bits).hash(&mut h);
    // Everything `field_text_layout` reads (#320), and what places its line
    // (#2939).
    style.hash_text_layout_inputs(&mut h);
    (field_base_direction(node) as u8).hash(&mut h);
    (style.text_align as u8).hash(&mut h);
    // Whether the line is held at `normal` (#3779) turns on the type too.
    node.attributes().get("type").hash(&mut h);
    text_column(node).1.to_bits().hash(&mut h);
    h.finish()
}

/// Keep `layout`'s lines (a 1x [`field_text_layout`] of the text `key`
/// hashes) on `node` for [`field_lines`], unless they are kept already.
pub(crate) fn keep_field_lines(
    node: &Node,
    key: u64,
    layout: &parley::layout::Layout<peniko::Brush>,
) -> Rc<FieldLines> {
    let caches = node.form_caches_or_init();
    let mut kept = caches.field_lines.borrow_mut();
    match &*kept {
        Some((k, lines)) if *k == key => lines.clone(),
        _ => {
            let lines = Rc::new(FieldLines::of(layout));
            *kept = Some((key, lines.clone()));
            lines
        }
    }
}

/// `text`'s lines as a control at `node` shapes it at 1x: the kept ones
/// when nothing they are shaped from changed (`displayed_metrics` keeps
/// them for a focused field and a `<textarea>`, and paint at scale 1 for any
/// field), else shaped now, counted as
/// [`Counter::ShapePaint`](crate::perf::Counter::ShapePaint), and kept.
pub(crate) fn field_lines(
    node: &Node,
    text: &str,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<peniko::Brush>,
    tree: &NodeTree,
) -> Rc<FieldLines> {
    let key = field_text_key(node, text, tree);
    if let Some(caches) = node.form_caches()
        && let Some((k, lines)) = &*caches.field_lines.borrow()
        && *k == key
    {
        return lines.clone();
    }
    tree.perf.bump(crate::perf::Counter::ShapePaint);
    let layout = field_text_layout(node, text, 1.0, None, font_cx, layout_cx);
    keep_field_lines(node, key, &layout)
}

/// Where paint draws a control's device-scale layout: the y of the 1x
/// layout's origin, scaled, and how far each device line moves from there so
/// that its baseline lands on its 1x line's, scaled (module docs). All in
/// device px, in `f64`: a baseline on a half device px is drawn on the row
/// below it (`glyph_atlas::place` rounds half up, as Chrome does), and the
/// `f32` arithmetic this replaced put 17 × 1.5 on 25.4999 (#3800).
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceLines {
    /// The 1x layout's top, from the border box's top, in device px.
    pub origin_y: f64,
    /// Per device line, `(dy, top, bottom)`: how far it moves from where the
    /// device layout puts it, and its 1x line's box scaled, from
    /// [`Self::origin_y`].
    lines: Vec<(f64, f64, f64)>,
}

impl DeviceLines {
    /// The placement of `layout` (a [`field_text_layout`] of `node`'s text
    /// at `scale`) against `css`, the same text's lines at 1x, through the
    /// field's `scroll`.
    pub(crate) fn place(
        node: &Node,
        layout: &parley::layout::Layout<peniko::Brush>,
        css: &FieldLines,
        scale: f64,
        scroll: (f32, f32),
    ) -> Self {
        let origin_y = origin_at(node, 0.0, css.height, scroll).1 as f64 * scale;
        Self {
            origin_y,
            lines: line_places(layout, css, scale),
        }
    }

    /// Each device line's move, by line index, for the text painter.
    pub fn line_dys(&self) -> Vec<f64> {
        self.lines.iter().map(|l| l.0).collect()
    }

    /// How far device line `index` moves.
    pub fn dy(&self, index: usize) -> f64 {
        self.lines.get(index).map_or(0.0, |l| l.0)
    }

    /// Device line `index`'s box, `(top, bottom)` from [`Self::origin_y`]:
    /// its 1x line's, scaled, so neighbouring lines' boxes meet as at 1x.
    pub fn line_box(&self, index: usize) -> Option<(f64, f64)> {
        self.lines.get(index).map(|l| (l.1, l.2))
    }
}

/// Per device line of `layout`, `(dy, top, bottom)` ([`DeviceLines`]'s),
/// against `css`, the same text's lines at 1x, at `scale`.
///
/// Line by line: device line `i` stands on 1x line `i` when it starts where
/// that one does, which [`break_at_field_lines`] sees to for every line it
/// can. A line it could not match (none within reach of the wrap ends it
/// there) and the lines after it keep the device layout's own place, and a
/// later line that starts where its 1x line does again (after a hard break)
/// is put back on it: a matched line keeps its 1x place, where the 1x
/// hit-test and IME rect read it, whatever another line did (#3831; this
/// once dropped every line to the device layout's place). Matching by index
/// as well as start is what keeps two lines from standing on one: device
/// line `i` either stands on 1x line `i` or where the device layout puts
/// its own line `i`, so each 1x line has at most one device line on it
/// (#3816 drew two over each other).
fn line_places(
    layout: &parley::layout::Layout<peniko::Brush>,
    css: &FieldLines,
    scale: f64,
) -> Vec<(f64, f64, f64)> {
    layout
        .lines()
        .enumerate()
        .map(|(i, line)| {
            let m = line.metrics();
            let start = line.text_range().start;
            match css.lines.get(i).filter(|css| css.0 == start) {
                Some(&(_, baseline, top, bottom)) => (
                    baseline as f64 * scale - m.baseline as f64,
                    top as f64 * scale,
                    bottom as f64 * scale,
                ),
                None => (0.0, m.block_min_coord as f64, m.block_max_coord as f64),
            }
        })
        .collect()
}

/// Break `layout`, a `<textarea>`'s `text` shaped at `scale` by
/// [`field_text_layout`], where `css`, the same text's lines at 1x, break,
/// and align it again (#3816).
///
/// Chrome 159 breaks a control's lines once, in CSS px, and scales them: a
/// textarea exactly as wide as its first line's text (15px Inter under
/// `font-size-adjust: 0.55`, its width the text's own, 98.28125px) holds
/// the same three lines at device scale 1, 1.5 and 2, on baselines 16 39
/// 61, 24 59 92 and 32 78 122. parley's device-scale layout breaks at the
/// wrap width scaled, and a line whose slack is within the two layouts'
/// drift of it (float error, or the adjustment's 1/64 px floor flipping
/// between the scales, `text_layout_drift`) broke a word early or late: its
/// two device lines then stood on one 1x line, drawn over each other, and
/// the last 1x line was left empty.
///
/// So where the device layout's lines start elsewhere than the 1x ones, it
/// is broken again, each line at the max advance nearest the wrap at which
/// it ends where its 1x line does (the breaker's decisions only move later
/// as the max advance grows), with the line's alignment width put back to
/// the wrap. A line no such advance ends there, and every line after it,
/// is broken at the wrap.
///
/// A line committed past the wrap fits its 1x column and is wider here only
/// by the drift, so it is aligned to the wrap as one that fits (#3831):
/// parley start-aligns a line wider than its width, which put such a line
/// off its `text-align: right` or `center` place by its overflow and left a
/// `justify` line unjustified.
pub(crate) fn break_at_field_lines(
    node: &Node,
    layout: &mut parley::layout::Layout<peniko::Brush>,
    css: &FieldLines,
    text: &str,
    scale: f32,
) {
    let Some(wrap) = wrap_width(node, scale) else {
        return;
    };
    if css.agree(layout) {
        return;
    }
    rebreak(layout, css, text.len(), wrap);
    layout.align(
        node.computed_style.text_align.to_parley(),
        parley::layout::AlignmentOptions::default(),
    );
}

/// Break `layout` (shaped from `len` bytes) again, line by line where `css`
/// breaks, at `wrap` ([`break_at_field_lines`]); whether every line was
/// matched.
fn rebreak(
    layout: &mut parley::layout::Layout<peniko::Brush>,
    css: &FieldLines,
    len: usize,
    wrap: f32,
) -> bool {
    let mut breaker = layout.break_lines();
    let mut all = true;
    for i in 0..css.lines.len() {
        if !break_line_at(&mut breaker, css.end_of(i, len), wrap) {
            all = false;
            break;
        }
    }
    breaker.break_remaining(wrap);
    all
}

/// How far from the wrap [`break_line_at`] looks for a max advance, in
/// device px: past the drift between two scales' layouts of one line, a
/// small fraction of it.
fn reach(wrap: f32) -> f32 {
    1.0 + wrap / 64.0
}

/// Commit `breaker`'s next line ending at byte `end`: broken at `wrap`, or
/// else at the max advance nearest it that ends the line there, and aligned
/// within the wrap. `false`, with nothing committed, when none does.
fn break_line_at(
    breaker: &mut parley::layout::BreakLines<'_, peniko::Brush>,
    end: usize,
    wrap: f32,
) -> bool {
    let saved = breaker.state().clone();
    // `f(max)`: where the line ends broken at `max`, the breaker left with
    // it committed. It never falls as `max` grows.
    let mut f = |max: f32| end_at(breaker, &saved, max);
    // The max advance the line is committed at, the breaker's last `f`.
    let committed = match f(wrap) {
        Some(at) if at == end => Some(wrap),
        None => None,
        // Too early: the least advance past the wrap at which it reaches
        // `end`, `f(lo) < end <= f(hi)`.
        Some(at) if at < end => {
            let (mut lo, mut hi) = (wrap, wrap + reach(wrap));
            let found = f(hi).is_some_and(|at| at >= end) && {
                bisect(&mut lo, &mut hi, |m| f(m).is_some_and(|at| at < end));
                f(hi) == Some(end)
            };
            found.then_some(hi)
        }
        // Too late: the greatest advance short of it at which it stops
        // there, `f(lo) <= end < f(hi)`.
        Some(_) => {
            let (mut lo, mut hi) = ((wrap - reach(wrap)).max(0.0), wrap);
            let found = f(lo).is_some_and(|at| at <= end) && {
                bisect(&mut lo, &mut hi, |m| f(m).is_some_and(|at| at <= end));
                f(lo) == Some(end)
            };
            found.then_some(lo)
        }
    };
    match committed {
        // Past the wrap: wider than it by the drift alone, and aligned to it
        // as a line that fits, as its 1x line fits the column (#3831).
        Some(max) if max > wrap => breaker.set_prior_line_fit_width(wrap),
        // Aligned within the wrap, as its 1x line is within the column.
        Some(_) => breaker.set_prior_line_width(wrap),
        None => breaker.revert_to(saved),
    }
    committed.is_some()
}

/// Break `breaker`'s next line from `saved` at `max`, and say where it
/// ends.
fn end_at(
    breaker: &mut parley::layout::BreakLines<'_, peniko::Brush>,
    saved: &parley::layout::BreakerState,
    max: f32,
) -> Option<usize> {
    breaker.revert_to(saved.clone());
    let state = breaker.state_mut();
    state.set_layout_max_advance(max);
    state.set_line_max_advance(max);
    breaker.break_next()?;
    breaker.prior_line_text_range().map(|r| r.end)
}

/// Narrow `lo..hi` to adjacent `f32`s, `below(lo)` true and `below(hi)`
/// false throughout.
fn bisect(lo: &mut f32, hi: &mut f32, mut below: impl FnMut(f32) -> bool) {
    loop {
        let mid = *lo + (*hi - *lo) / 2.0;
        if mid <= *lo || mid >= *hi {
            return;
        }
        if below(mid) {
            *lo = mid;
        } else {
            *hi = mid;
        }
    }
}

/// The index of `layout`'s line whose box holds `y` (layout units), else the
/// nearest: the line a selection rect or a caret at `y` is on.
pub fn line_index_at(layout: &parley::layout::Layout<peniko::Brush>, y: f32) -> usize {
    let mut last = 0;
    for (i, line) in layout.lines().enumerate() {
        let m = line.metrics();
        if y < m.block_max_coord {
            return i;
        }
        last = i;
    }
    last
}

#[cfg(test)]
#[path = "device_lines_tests.rs"]
mod tests;
