//! Line breaking with hanging spaces (`break_lines_hanging_spaces`), its statistics (`HangStats`)
//! and the float-placing hook.

use super::*;

/// The width a paragraph that does not wrap is aligned within (#1237): the
/// root's content width, or, for a root sized from its paragraph's own width
/// (`up_to`, the unrounded width its lines are broken at, is that width), the
/// paragraph's own width. A root sized from its text (shrink-to-fit:
/// `inline-block`, an absolute box, `max-content`, `fit-content`) is as wide
/// as its widest line rounded to a whole pixel, and its lines are aligned
/// within the widest line itself, as in Chrome 155 (review of #1868).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AlignWidth {
    /// The content-box width.
    pub width: f32,
    /// The width the paint layout is broken at.
    pub up_to: f32,
}

/// How far past `width`, a box's content width, a line may reach and still
/// fit: the rounding noise in that width, and no more.
///
/// A box sized from its text is as wide as the text plus its padding and
/// border, summed with its siblings, their gaps and its container's own edges,
/// and its content width is what is left when those are taken off again. In
/// `f32` that is not the text's width: `(w + p) - p` can come out a step
/// below `w`, a step being that of the largest number on the way (`6.1e-5`
/// from 512px to 1024px). So the comparison "is the line wider than its box"
/// has to allow for a few such steps, or a label is cut with "…", or wrapped,
/// in a box made to hold it.
///
/// 1/1024px is 16 steps in a row of boxes under 1024px wide and two under
/// 8192px; past that it is two steps of `width` itself, up to 1/256px. It
/// stays below 1/64px, the unit Chrome lays out in and so the least overflow
/// it can cut at: a declared width that much too narrow still cuts and still
/// wraps.
pub(crate) fn fit_noise(width: f32) -> f32 {
    (width.abs() * 2.0 * f32::EPSILON).clamp(1.0 / 1024.0, 1.0 / 256.0)
}

/// How far a line may pass its box, `width` wide, before `text-overflow:
/// ellipsis` cuts it: twice [`fit_noise`]. The breaker may fill a line to
/// `fit_noise` past the box, with spaces that hang from there, and the line's
/// own width, summed again, can then be a step more. At most 1/128px, half
/// Chrome's layout unit.
pub(super) fn cut_noise(width: f32) -> f32 {
    2.0 * fit_noise(width)
}

/// Break `layout` at `max` as `break_all_lines` does, and return the width it
/// is broken at: `max`, unless a piece did not fit there by no more than the
/// noise in it ([`fit_noise`]). Then it is that much more, so that a box
/// sized from these lines holds them.
///
/// The breaker's own record of what it turned away says when
/// ([`parley::Layout::break_fit_range`]), so no other paragraph is broken
/// twice, with one exception. White space that hangs in part ends that record
/// at `max` itself, whatever else was turned away, and so can a piece whose
/// width with the line's `text-indent` rounds to `max`. There the wider break
/// is tried, and undone when it moved no line's end: a line of hanging spaces
/// is as wide as it is broken at.
fn break_with_noise(layout: &mut parley::Layout<Brush>, max: f32) -> f32 {
    layout.break_all_lines(Some(max));
    let room = max + fit_noise(max);
    let next = layout.break_fit_range().1;
    if next > room {
        return max;
    }
    let ends = |layout: &parley::Layout<Brush>| -> Vec<(usize, usize)> {
        let lines = layout.lines();
        lines
            .map(|l| (l.text_range().end, l.items().count()))
            .collect()
    };
    let before = (next <= max).then(|| ends(layout));
    layout.break_all_lines(Some(room));
    if before.is_some_and(|before| before == ends(layout)) {
        layout.break_all_lines(Some(max));
        return max;
    }
    room
}

/// What `break_lines_hanging_spaces` had to do to one layout, for the
/// `ifc_hang_*` perf counters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HangStats {
    /// Whole-paragraph re-breaks: 0 when no line needed its spaces hung or
    /// a hung NBSP undone (#1218), else exactly 1 however many lines did.
    pub passes: u32,
    /// Lines broken a second time: at a widened width to keep their spaces,
    /// or to undo a hung NBSP (`unglue`).
    pub lines: u32,
    /// Extra breaks of the whole paragraph to drop parley's empty line after
    /// a final forced break (#1172): 0 or 1.
    pub phantom_rebreaks: u32,
    /// Breaks of one line `unglue` made to move a break parley put after
    /// a hung NBSP (#1218): a few per such line, logarithmic in the length
    /// of a glued chain.
    pub unglue_rebreaks: u32,
    /// Builds of a paragraph after the first, made to put its preserved
    /// tabs at their stops (#1122): one for a line of tabs that do not wrap,
    /// at most `MAX_TAB_BUILDS`` - 1`.
    pub tab_rebuilds: u32,
    /// Lines `css_line` was asked about (#1426, #1238, #1243): one scan of
    /// the line's units each, whether or not the line was broken again.
    pub css_scans: u32,
}

impl HangStats {
    /// Sum `other` into these, field by field.
    pub(crate) fn add(&mut self, other: HangStats) {
        self.passes += other.passes;
        self.lines += other.lines;
        self.phantom_rebreaks += other.phantom_rebreaks;
        self.unglue_rebreaks += other.unglue_rebreaks;
        self.tab_rebuilds += other.tab_rebuilds;
        self.css_scans += other.css_scans;
    }

    /// Add these to `perf`'s `ifc_hang_*` counters.
    pub(crate) fn record(&self, perf: &crate::perf::PerfCounters) {
        perf.add(crate::perf::Counter::IfcHangPasses, u64::from(self.passes));
        perf.add(crate::perf::Counter::IfcHangLines, u64::from(self.lines));
        perf.add(
            crate::perf::Counter::IfcPhantomRebreaks,
            u64::from(self.phantom_rebreaks),
        );
        perf.add(
            crate::perf::Counter::IfcUnglueRebreaks,
            u64::from(self.unglue_rebreaks),
        );
        perf.add(
            crate::perf::Counter::IfcTabRebuilds,
            u64::from(self.tab_rebuilds),
        );
        perf.add(
            crate::perf::Counter::IfcCssLineScans,
            u64::from(self.css_scans),
        );
    }
}

/// Break `layout` into lines at `max_width`, then commit again the lines
/// parley ends where CSS does not.
///
/// Since parley 0.12 the white space itself is parley's: preserved spaces at
/// a soft wrap hang, those before a forced break or at the end hang only as
/// far as they overflow, a `break-spaces` space never hangs
/// ([`white_space_hanging`]), an NBSP never does, and a justified line's
/// opportunities are CSS's. rinch's own fix-ups for those in 0.11.1 — a
/// hang pass for preserved spaces, NBSPs hung at a soft wrap, alignment
/// widths narrowed by trailing white space that does not hang (#1042) and
/// justification opportunities recounted (#1056) — are gone.
///
/// What is left is a second break of the paragraph ([`hang_pass`]) when a line
/// may end where CSS does not end it: next to an inline element's edge box
/// (#1426), at a seam between atomic inlines or `pre` spaces (#1238, #1243),
/// right after an inline box parley placed by its emergency branch (#1081),
/// at an overflowing NBSP ([`unglue`], #1218) and in overflowing
/// `break-spaces` spaces (#1043). It follows each line's end through a table
/// of the paragraph's clusters and inline boxes in logical order, advanced by
/// each committed line's advance ([`line_end`]); if that ever disagrees with
/// the breaker, fixing stops for the rest of the paragraph and it is broken
/// exactly as parley breaks it. A paragraph needing none of it costs the one
/// ordinary break and a scan of its lines.
///
/// And whatever the white space, a paragraph that ends in the empty line parley
/// commits after a final forced break ([`phantom_last_line`], #1172) is broken
/// once more, the same way, without it.
///
/// And with `align_width`, a paragraph broken unconstrained (`max_width` is
/// `None`: none of its text may wrap) is aligned within that width ([`AlignWidth`]) rather
/// than within its own widest line, which is what parley does with no width
/// (#1237): it is the line box CSS aligns a line in. Its lines are those of
/// the unconstrained break — nothing wraps, not even after an inline box,
/// where parley would break a `nowrap` paragraph given a width (#1238) — and
/// each line's alignment width is set to `align_width` as it is committed
/// ([`break_unwrapped`]). A line wider than that overflows and parley starts
/// it at the start edge, as CSS does. The caller passes `align_width` only
/// for an alignment that moves a line from the left edge: `right`,
/// `center` and `end` in a left-to-right block, and every alignment in a
/// right-to-left one, whose overflowing line is start-aligned at the right
/// edge (#2546).
///
/// [`set_prior_line_width`]: parley::layout::BreakLines::set_prior_line_width
#[allow(clippy::too_many_arguments)]
pub(crate) fn break_lines_hanging_spaces<'p>(
    layout: &mut parley::Layout<Brush>,
    text: &str,
    max_width: Option<f32>,
    preserves_spaces: bool,
    unhung: &UnhungSpaces,
    align_width: Option<AlignWidth>,
    floats: Option<&FloatBands>,
    placer: Option<&mut (dyn PlaceFloats + 'p)>,
) -> Broken {
    // A paragraph that does not wrap still starts each line beside the
    // floats (`break_unwrapped`).
    let unwrapped_floats = floats.filter(|f| max_width.is_none() && !f.is_empty());
    // #1237: a paragraph that does not wrap, aligned within the box.
    if let Some(align) =
        align_width.filter(|a| max_width.is_none() && a.width.is_finite() && a.width > 0.0)
    {
        return Broken::plain(break_unwrapped_aligned(
            layout,
            text,
            align,
            preserves_spaces,
            unhung,
            unwrapped_floats,
        ));
    }
    if let Some(floats) = unwrapped_floats {
        break_unwrapped(layout, floats.width(), None, Some(floats));
        return Broken::default();
    }
    // A paragraph holding floats' boxes is broken by a loop that consumes
    // them (parley's own `break_all_lines` would get the first one back for
    // ever), and then always again by the line-by-line pass, which places
    // them.
    let float_boxes = has_float_boxes(layout);
    // Lines beside a float are each given their own room, allowance and all
    // (`FloatBands::room_to_break`).
    let beside_floats = floats.is_some_and(|f| !f.is_empty());
    let max_width = if float_boxes {
        break_lines_up_to(layout, max_width, usize::MAX);
        max_width
    } else {
        match max_width.filter(|max| max.is_finite() && !beside_floats) {
            Some(max) => Some(break_with_noise(layout, max)),
            None => {
                layout.break_all_lines(max_width);
                max_width
            }
        }
    };
    let max = max_width.filter(|max| max.is_finite());
    // The widths parley's own break commits these lines at (#3249), while
    // nothing below breaks them otherwise.
    let mut fit = max
        .filter(|_| !float_boxes)
        .map(|_| layout.break_fit_range());
    // Lines beside a float are each given their own room, which only the
    // line-by-line pass does.
    let floats = floats.filter(|f| max.is_some() && !f.is_empty());
    let mut placer = placer.filter(|_| max.is_some() && float_boxes);
    // #1243: whether the seams are in force for `pre` spaces depends on
    // where parley broke the paragraph.
    unhung
        .pre_seams
        .set(unhung.pre_candidate && max.is_some() && pre_seams_needed(layout, text, unhung));
    let fix = max.filter(|_| {
        floats.is_some()
            || float_boxes
            || any_emergency_box_line_before_white_space(layout, text)
            || any_line_split_at_edge(layout)
            || unhung.active_seams().is_some()
    });
    let mut float_drop = 0.0f32;
    let mut stats = match fix {
        Some(max) => hang_pass(
            layout,
            text,
            max,
            None,
            unhung,
            floats,
            placer.as_deref_mut(),
            &mut float_drop,
        ),
        None => HangStats::default(),
    };
    // #1172: parley's trailing empty line after a final forced break. Broken
    // again, the same way, up to the line before it.
    if let Some(keep) = phantom_last_line(layout) {
        match fix {
            Some(max) => {
                stats = hang_pass(
                    layout,
                    text,
                    max,
                    Some(keep),
                    unhung,
                    floats,
                    placer,
                    &mut float_drop,
                )
            }
            None => {
                break_lines_up_to(layout, max_width, keep);
                // The same decisions, up to the empty line, at the same
                // widths: both breaks must come out the same.
                let (lo, hi) = layout.break_fit_range();
                fit = fit.map(|(l, h)| (l.max(lo), h.min(hi)));
            }
        }
        stats.phantom_rebreaks = 1;
    }
    Broken {
        hang: stats,
        float_drop,
        fit: fit.filter(|_| fix.is_none()),
    }
}

/// Places the floats a paragraph holds as its line breaker reaches them
/// (`float_wrap::BlockFloats`, over the block context the paragraph is laid
/// out in). Coordinates are the paragraph's content box's.
pub(crate) trait PlaceFloats {
    /// Float `float`'s margin-box width, while it waits to be placed.
    fn width(&self, float: RawNodeId) -> Option<f32>;
    /// Place float `float` as high as it fits at or below `y`, and return
    /// the room the floats now leave the paragraph's lines, `None` when
    /// nothing changed.
    fn place(&mut self, float: RawNodeId, y: f32) -> Option<FloatBands>;
}

/// What [`break_lines_hanging_spaces`] did to a layout.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Broken {
    /// The work it took.
    pub(crate) hang: HangStats,
    /// How far lines were moved down to clear floats they did not fit beside
    /// ([`place_line_beside_floats`]), in all: parley's `height` sums the
    /// lines' heights and does not count it, so a layout's content height is
    /// its `height` plus this.
    pub(crate) float_drop: f32,
    /// The line widths `lo <= m < hi` at which breaking again commits these
    /// same lines, each in the same place ([`parley::Layout::break_fit_range`],
    /// #3249): `Some` only for a paragraph broken at a finite width by
    /// parley's breaker alone, beside no float, holding none, and needing no
    /// [`hang_pass`] (no edge box or seam at a line's end, no inline box
    /// placed by parley's emergency branch), whose decisions parley does not
    /// record.
    pub(crate) fit: Option<(f32, f32)>,
}

impl Broken {
    fn plain(hang: HangStats) -> Self {
        Self {
            hang,
            float_drop: 0.0,
            fit: None,
        }
    }
}

/// How many times `resolve_layout` runs `resolve_percentage_inline_blocks`
/// and the root compute after it, at most (#1476). A pass is followed by
/// another only when it found a min-content request, so the rounds end when
/// no measure asks any more; the limit is a guard against a cycle, not a
/// budget. A layout that stops at it is not a fixpoint: the next one
/// carries on.
pub(crate) const MAX_INLINE_ROUNDS: u32 = 64;

impl RinchDocument {
    /// The width `layout`, broken at `max_width`, asks for when an empty
    /// element hangs past the end of one of its lines
    /// ([`LineUnit::stays`], #3983): `InlineLayout::measured_width` then.
    /// `None`, nearly always, when none does: the lines' own widths are it.
    ///
    /// What hangs widens no box sized by its content: that is the room, or
    /// the min-content width where a piece that cannot break is wider (Chrome
    /// 159: `one two <i></i>three four`, the `<i>` 34px of padding, is 90 wide
    /// in 90px and 105 in 105). So the lines are broken again at no room, in a
    /// copy, for that width.
    ///
    /// The min-content width counts the element with the word before it and
    /// the space between them, which Chrome drops: 74 in Inter at 20px, where
    /// Chrome has 69.5.
    pub(super) fn edges_hang_width(
        layout: &parley::Layout<Brush>,
        text: &str,
        max_width: Option<f32>,
        preserves_spaces: bool,
        unhung: &UnhungSpaces,
    ) -> Option<f32> {
        if unhung.trailing_edges.is_empty() {
            return None;
        }
        // At no room each line is a piece already.
        let room = max_width.filter(|w| *w > 0.0 && w.is_finite())?;
        let measured = |layout: &parley::Layout<Brush>, room| {
            crate::node::measured_width_of(layout, text, preserves_spaces, room, &unhung.breaking)
        };
        let lines = measured(layout, room);
        if lines <= room {
            return None;
        }
        let mut pieces = layout.clone();
        break_lines_hanging_spaces(
            &mut pieces,
            text,
            Some(0.0),
            preserves_spaces,
            unhung,
            None,
            None,
            None,
        );
        Some(measured(&pieces, 0.0).clamp(room, lines))
    }
}
