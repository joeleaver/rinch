//! Content widths of an inline layout: the measured (max-content) width that
//! keeps a trailing NBSP, the fit-content width, and the unbroken min-content
//! floor.

use peniko::Brush;

use super::InlineLayout;

impl InlineLayout {
    /// The width this inline content asks for: what the IFC root's measure
    /// reports to Taffy.
    ///
    /// Parley's [`Layout::width`](parley::Layout::width) leaves out every
    /// line's trailing white space. That is right for collapsible spaces and
    /// for spaces hanging at a soft wrap, but a preserved space at the end of
    /// the text (or before a forced break) is content: Chrome's max-content
    /// width of a `pre-wrap` `"bullet text "` is the text *and* its space
    /// (78.91px on the bundled Inter at 16px, against 74.41px without). A box
    /// sized to the narrower width then had to fit the space too, and it
    /// wrapped onto a line of its own. So here a line that ends at a soft wrap
    /// drops its trailing spaces (they hang) and any other line keeps them,
    /// but only as far as the available width reaches: past it they hang
    /// (CSS Text 4 §4.3, "conditionally hang"), so a width the text fits in is
    /// never exceeded because of its spaces.
    ///
    /// Collapsible spaces at a line's end hang, but an NBSP there does not
    /// (#1154): parley counts U+00A0 in a line's `trailing_whitespace`, and
    /// so leaves it out of `Layout::width`, where CSS Text 3 §4.1.3 hangs
    /// only spaces and tabs. `x&nbsp;` is as wide as `x` and its NBSP in
    /// Chrome. See `width_keeping_nbsp`.
    ///
    /// An empty element that hangs past a line's end (#3983) is not counted
    /// past the room either: see `RinchDocument::edges_hang_width`.
    pub fn measured_width(&self) -> f32 {
        if let Some(width) = self.edges_hang_width {
            return width;
        }
        if let Some(kept) = self.layout.kept_summary() {
            return kept.measured_width;
        }
        measured_width_of(
            &self.layout,
            &self.text_content,
            self.preserves_spaces,
            self.max_width,
            &self.break_spaces,
        )
    }

    /// The width a box sized fit-content takes for these lines, broken at
    /// [`Self::max_width`] (#2330): CSS's `min(max-content, max(min-content,
    /// available))`. Lines that wrapped softly (a line ended `Regular` or
    /// `Emergency`) say the max-content width is more than the room, so the
    /// answer is the room, or the widest line when a piece that cannot break
    /// is wider still; lines that did not wrap are the max-content width,
    /// [`Self::measured_width`]. The width of the widest line alone is no
    /// CSS width: a float holding `alpha beta … kappa` in 300px was 277 wide
    /// where Chrome 156 makes it 300.
    pub(crate) fn fit_content_width(&self) -> f32 {
        let measured = self.measured_width();
        if !self.max_width.is_finite() {
            return measured;
        }
        use parley::layout::BreakReason;
        let (wrapped, unbroken) = match self.layout.kept_summary() {
            Some(kept) => (kept.wrapped, kept.unbroken_min_content),
            None => (
                self.layout.lines().any(|line| {
                    matches!(
                        line.break_reason(),
                        BreakReason::Regular | BreakReason::Emergency
                    )
                }),
                unbroken_min_content(&self.layout),
            ),
        };
        if wrapped {
            measured.max(self.max_width).max(unbroken)
        } else {
            measured
        }
    }
}

/// The min-content width of `layout` when its lines took an emergency break,
/// else 0: what a measure that broke them must not report less than (#2363).
///
/// `overflow-wrap: break-word` lets the line breaker split a word too wide
/// for its line (a `BreakReason::Emergency` line), but CSS Text 3 §5.2 keeps
/// those breaks out of the min-content width: "soft wrap opportunities
/// introduced by the break are not considered when calculating min-content
/// intrinsic sizes". `overflow-wrap: anywhere` and `word-break: break-all`
/// add real soft wrap opportunities. So a measure that laid the text out at
/// a room (or at 0, for a min-content width) and broke a word there had
/// answered a width narrower than the word, and a float, an inline-block, a
/// flex or grid item or a table cell was sized to it. Chrome 157: a float
/// holding `Supercalifragilistic` (139.70 wide) in 100px is 139.70 x 20
/// under `break-word`, 100 x 40 under `anywhere`.
///
/// Parley's own content widths ([`parley::Layout::calculate_content_widths`])
/// count `anywhere` and its soft wrap opportunities but not `break-word`'s
/// emergency breaks, so their `min` is that width. Only a layout with an
/// emergency line asks for it: other lines were broken at real
/// opportunities, which the measure's own width already counts.
///
/// Parley also ends a line `Emergency` after an inline box too wide for
/// an empty line, which splits nothing: such a line holds only that box,
/// and is not asked about. Parley's content widths do not see every
/// opportunity rinch's own lines take (a `normal` span's boxes inside a
/// `nowrap` root, `atomic_inline_soft_wrap_1238_tests.rs` k34), so they
/// are read only when a word was split.
///
/// Or when a line ends inside a ligature (#2381): its lines draw both sides
/// shaped on their own, and Chrome's min-content width does not reshape, it
/// counts the ligature whole with the text after the break, as parley's
/// content widths do (Chrome 157: Inter's `a->b` broken in no room is `a-`,
/// 16.34, and `>b`, 20.39, and its min-content width is 25.06, the arrow and
/// `b`). Known gap: in a paragraph that also holds one of the opportunities
/// parley's content widths miss (k34 above), the floor can be too wide.
pub(crate) fn unbroken_min_content(layout: &parley::Layout<Brush>) -> f32 {
    use parley::layout::{BreakReason, PositionedLayoutItem};
    if layout.breaks_inside_ligature() {
        return layout.calculate_content_widths().min;
    }
    let emergency = layout.lines().any(|line| {
        line.break_reason() == BreakReason::Emergency
            && line
                .items()
                .any(|item| matches!(item, PositionedLayoutItem::GlyphRun(g) if g.advance() > 0.0))
    });
    if emergency {
        layout.calculate_content_widths().min
    } else {
        0.0
    }
}

/// [`InlineLayout::measured_width`] for any laid-out text: `layout` built
/// from `text`, broken at `max_width` (`f32::INFINITY` for none), with
/// `preserves_spaces` and the `break-spaces` ranges `break_spaces` as the
/// layout was built with. A text leaf (a flex or grid item's own text) is
/// measured by it too (#1279).
pub(crate) fn measured_width_of(
    layout: &parley::Layout<Brush>,
    text: &str,
    preserves_spaces: bool,
    max_width: f32,
    break_spaces: &[std::ops::Range<usize>],
) -> f32 {
    let width = indented_width(layout);
    if !preserves_spaces {
        return width_keeping_nbsp(layout, text, break_spaces, width);
    }
    use parley::layout::BreakReason;
    let mut extent = width;
    for line in layout.lines() {
        if matches!(
            line.break_reason(),
            BreakReason::Regular | BreakReason::Emergency
        ) {
            continue;
        }
        let m = line.metrics();
        extent = extent.max(m.inline_min_coord + m.indent + m.advance);
    }
    // An NBSP never hangs, not even conditionally (#1154).
    extent
        .min(max_width.max(width))
        .max(width_keeping_nbsp(layout, text, break_spaces, width))
}

/// [`parley::Layout::width`], with a negative `text-indent` taken off the
/// lines it indents (#2628). parley counts a positive indent in a line's
/// extent and a negative one as 0; Chrome 157 takes a negative one off the
/// max-content width (a `-17px` float holding `alpha beta`, 79.03, is 62.03
/// wide). Not below 0.
fn indented_width(layout: &parley::Layout<Brush>) -> f32 {
    let width = layout.width();
    if !layout.lines().any(|line| line.metrics().indent < 0.0) {
        return width;
    }
    layout
        .lines()
        .map(|line| {
            let m = line.metrics();
            m.inline_min_coord + m.indent + m.advance - m.hanging_advance
        })
        .fold(0.0, f32::max)
}

/// `width` (parley's, which drops every line's trailing white space)
/// widened to the lines whose trailing white space holds an NBSP: such a
/// line keeps everything up to and including its last NBSP, and drops
/// only the spaces, tabs and newline after it. Not clamped to the
/// available width: an NBSP never hangs, not even conditionally, so a
/// min-content measure must count it. A `break-spaces` space or tab is
/// kept like an NBSP: it never hangs either (#1043). A text with no NBSP
/// and no `break-spaces` text (every ordinary one) returns `width` after
/// one scan of its bytes.
fn width_keeping_nbsp(
    layout: &parley::Layout<Brush>,
    text_content: &str,
    break_spaces: &[std::ops::Range<usize>],
    width: f32,
) -> f32 {
    if !text_content.contains('\u{a0}') && break_spaces.is_empty() {
        return width;
    }
    let in_break_spaces = |byte: usize| {
        let i = break_spaces.partition_point(|r| r.end <= byte);
        break_spaces.get(i).is_some_and(|r| r.contains(&byte))
    };
    let mut extent = width;
    for line in layout.lines() {
        let m = line.metrics();
        if m.hanging_advance <= 0.0 {
            continue;
        }
        // The line's clusters in logical order, last first: the trailing
        // end is logical whatever the direction.
        let mut clusters: Vec<(usize, f32, bool)> = Vec::new();
        for run in line.runs() {
            for c in run.clusters() {
                let range = c.text_range();
                // A `break-spaces` space or tab is kept the same way: it
                // never hangs either (#1043).
                let nbsp = text_content.get(range.clone()) == Some("\u{a0}")
                    || (!break_spaces.is_empty()
                        && matches!(text_content.get(range.clone()), Some(" " | "\t"))
                        && in_break_spaces(range.start));
                clusters.push((range.start, c.advance(), nbsp));
            }
        }
        clusters.sort_by_key(|&(start, _, _)| start);
        let mut hung = 0.0;
        let mut kept_nbsp = false;
        for &(start, advance, nbsp) in clusters.iter().rev() {
            if nbsp {
                kept_nbsp = true;
                break;
            }
            let t = text_content.get(start..).unwrap_or("");
            if !t.starts_with([' ', '\t', '\n', '\r']) {
                break;
            }
            hung += advance;
        }
        if kept_nbsp {
            extent = extent.max(m.inline_min_coord + m.indent + m.advance - hung);
        }
    }
    // Unlike a preserved space, an NBSP never hangs, so no clamp to the
    // available width: a min-content measure (width 0) must keep it.
    extent
}
