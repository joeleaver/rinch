//! `dashed` and `dotted` borders and outlines, laid out the way Chrome lays
//! them out (#2371, #2372).
//!
//! This is a port of Blink's geometry. The dash and gap lengths are
//! `DashEffectFromStrokeStyle` and `SelectBestDashGap` in
//! `platform/graphics/styled_stroke_data.cc`. A straight side is
//! `DrawLineWithStyle` and `EnforceDotsAtEndpoints` in
//! `core/paint/box_border_painter.cc`, and a rounded border is
//! `DrawCurvedDashedDottedBoxSide` there. Everything is in device pixels, as
//! Blink's is.
//!
//! - **Dashed:** a dash is `3w` long and a gap `2w` when the width `w` is
//!   under 3 device px, and `2w` and `w` from 3 px up. A straight side is an
//!   open line from one outer corner to the other. Its gap is stretched or
//!   shrunk (`SelectBestDashGap`) so that whole dashes start and end the
//!   side, which makes every corner solid. A side too short for two dashes
//!   and a gap gets two dashes scaled to fit, and one too short for two
//!   dashes is solid.
//! - **Dotted, `w <= 3`:** square dots `w` long with `w` gaps, from the
//!   side's start. The end dots are made whole by drawing the first and last
//!   dots on their own and moving the dashed run between them, by the
//!   length's remainder modulo `2w` (`EnforceDotsAtEndpoints`).
//! - **Dotted, `w > 3`:** round dots of diameter `w`, spaced by the same
//!   best-fit gap, with the first and last dot touching the side's ends.
//! - **Corners:** two sides of the same style and colour overlap in the
//!   corner square, and both put a whole dash or dot there. Where the colour
//!   or the style changes, a side is cut on the diagonal from the outer
//!   corner to the inner one (Blink's miter clip, `ComputeMiter`). The
//!   caller paints in Blink's order (dashed and dotted first) and mitres a
//!   solid neighbour too, so each side keeps its half of the corner.
//! - **Rounded:** a side whose inner edge has no arc (a radius no larger
//!   than the width) is straight, as above, under the outer clip. A side
//!   whose inner edge arcs is part of one closed centre line, starting at
//!   the left end of the top edge and running clockwise (measured against
//!   Chrome; see [`centre_line`]), measured as Skia measures it (see
//!   `Measure`). The dashes are fitted to its perimeter, `n` dashes and `n`
//!   gaps. A thin pattern is stroked `2.2 * w` wide and clipped to the
//!   border's ring; round dots are filled.
//!
//! No dash pattern reaches a painter. The straight sides are filled
//! rectangles and circles, and the rounded path is dashed here and stroked
//! plain. So tiny-skia never draws a dash as a hairline (a 1px dotted border
//! used to come out as a near-solid line, #2371), and both painters draw the
//! same geometry.

use crate::computed_style::BorderStyleValue;

mod rounded;
mod sides;
#[cfg(test)]
mod tests;

pub(super) use rounded::{centre_line, paint_rounded};
pub(super) use sides::{BoxEdges, Cut, Side, paint_square_uniform, solid_side, straight_side};

/// Tolerance for flattening circles and arcs, in device px.
const TOLERANCE: f64 = 0.05;

/// The two styles laid out here.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Dash {
    Dashed,
    Dotted,
}

impl Dash {
    pub(super) fn of(style: BorderStyleValue) -> Option<Self> {
        match style {
            BorderStyleValue::Dashed => Some(Dash::Dashed),
            BorderStyleValue::Dotted => Some(Dash::Dotted),
            _ => None,
        }
    }

    /// Blink's `StrokeIsDashed`: drawn as butt-capped dashes, so square
    /// dots for a thin dotted line, rather than as round dots.
    fn is_dashed(self, width: f64) -> bool {
        self == Dash::Dashed || width <= 3.0
    }
}

/// A dash pattern: `on`, then `off`, repeated from the path's start. `round`
/// means zero-length dashes with round caps, which draw dots.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Pattern {
    pub(super) on: f64,
    pub(super) off: f64,
    pub(super) round: bool,
}

/// Blink's `SelectBestDashGap`: the gap, near `gap`, that fits a whole
/// number of `dash`es into `length`. An open path starts and ends with a
/// dash (`n` dashes, `n - 1` gaps), and a closed one has as many gaps as
/// dashes.
fn best_gap(length: f64, dash: f64, gap: f64, closed: bool) -> f64 {
    let available = if closed { length } else { length + gap };
    let min_dashes = (available / (dash + gap)).floor();
    let max_dashes = min_dashes + 1.0;
    let (min_gaps, max_gaps) = if closed {
        (min_dashes, max_dashes)
    } else {
        (min_dashes - 1.0, max_dashes - 1.0)
    };
    let min_gap = (length - min_dashes * dash) / min_gaps;
    let max_gap = (length - max_dashes * dash) / max_gaps;
    if max_gap <= 0.0 || (min_gap - gap).abs() < (max_gap - gap).abs() {
        min_gap
    } else {
        max_gap
    }
}

/// Blink's `DashEffectFromStrokeStyle`: the pattern for a path `length` long
/// of a border `width` wide, or `None` for a solid line.
pub(super) fn pattern(dash: Dash, length: f64, width: f64, closed: bool) -> Option<Pattern> {
    if dash.is_dashed(width) {
        let (mut on, mut off) = (width, width);
        if dash == Dash::Dashed {
            let (on_ratio, off_ratio) = if width >= 3.0 { (2.0, 1.0) } else { (3.0, 2.0) };
            on *= on_ratio;
            off *= off_ratio;
        }
        if length <= on * 2.0 {
            // No room for dashes.
            return None;
        }
        let mut two = 2.0 * on + off;
        if closed {
            two += off;
        }
        if length <= two {
            // Exactly two dashes, sized in proportion.
            let k = length / two;
            return Some(Pattern {
                on: on * k,
                off: off * k,
                round: false,
            });
        }
        if dash == Dash::Dashed {
            off = best_gap(length, on, off, closed);
        }
        return Some(Pattern {
            on,
            off,
            round: false,
        });
    }
    let per_dot = width * 2.0;
    if length < per_dot {
        // Room for one dot only: a gap longer than the line.
        return Some(Pattern {
            on: 0.0,
            off: per_dot,
            round: true,
        });
    }
    // Blink's epsilon keeps the last dot from falling off the end to rounding.
    const EPSILON: f64 = 1.0e-2;
    let gap = best_gap(length, width, width, closed);
    Some(Pattern {
        on: 0.0,
        off: gap + width - EPSILON,
        round: true,
    })
}

/// The marks along one straight run, in its own coordinate from its start.
#[derive(Default, Debug, PartialEq)]
pub(super) struct Marks {
    /// Butt-capped spans `[from, to)`, the full width of the band.
    pub(super) spans: Vec<(f64, f64)>,
    /// Round dots, by their centre.
    pub(super) dots: Vec<f64>,
}

/// The marks of a straight side `length` long and `width` thick
/// (`DrawLineWithStyle`).
pub(super) fn straight_marks(dash: Dash, length: f64, width: f64) -> Marks {
    let mut marks = Marks::default();
    if length <= 0.0 || width <= 0.0 {
        return marks;
    }
    let pattern = pattern(dash, length, width, false);
    let (mut p1, mut p2) = (0.0, length);
    if dash == Dash::Dotted {
        if dash.is_dashed(width) {
            enforce_dots_at_endpoints(&mut marks, &mut p1, &mut p2, length, width);
        } else {
            // Round dots: the caps reach half a width past each end.
            p1 += width / 2.0;
            p2 -= width / 2.0;
        }
    }
    let Some(pattern) = pattern else {
        marks.spans.push((p1, p2));
        return marks;
    };
    let period = pattern.on + pattern.off;
    let mut at = p1;
    if pattern.round {
        // Skia draws a zero-length dash at the line's start even when the
        // line is shorter than nothing (a dot wider than its side).
        loop {
            marks.dots.push(at);
            at += period;
            if at > p2 + 1e-9 {
                break;
            }
        }
        return marks;
    }
    while at < p2 - 1e-9 {
        marks.spans.push((at, (at + pattern.on).min(p2)));
        at += period;
    }
    marks
}

/// Blink's `EnforceDotsAtEndpoints`, for square dots: draw the first and
/// last dots on their own, grown or moved by a pixel where the length does
/// not divide evenly, and move the run between them. Only defined for whole
/// pixel widths 1 to 3 and a whole length, as Blink's are; anything else is
/// left to the plain pattern.
fn enforce_dots_at_endpoints(marks: &mut Marks, p1: &mut f64, p2: &mut f64, length: f64, w: f64) {
    let wi = w.round();
    let li = length.round();
    if (w - wi).abs() > 1e-3 || (length - li).abs() > 1e-3 || !(1.0..=3.0).contains(&wi) {
        return;
    }
    let (width, path_length) = (wi as i64, li as i64);
    let mod_4 = path_length % 4;
    let mod_6 = path_length % 6;
    let mut use_start_dot = false;
    let mut start_dot_growth = 0;
    let mut start_line_offset = 0;
    let mut use_end_dot = false;
    let mut end_dot_growth = 0;
    if (width == 1 && path_length % 2 == 0) || (width == 3 && mod_6 == 0) {
        use_start_dot = true;
        start_dot_growth = 1;
        start_line_offset = 1;
    }
    if (width == 2 && (mod_4 == 0 || mod_4 == 1)) || (width == 3 && (mod_6 == 1 || mod_6 == 2)) {
        use_start_dot = true;
        start_line_offset = -1;
    }
    if (width == 2 && mod_4 == 0) || (width == 3 && mod_6 == 1) {
        use_end_dot = true;
    }
    if (width == 2 && mod_4 == 3) || (width == 3 && (mod_6 == 4 || mod_6 == 5)) {
        use_start_dot = true;
        start_line_offset = 1;
    }
    if width == 3 && mod_6 == 5 {
        use_end_dot = true;
    } else if width == 3 && mod_6 == 0 {
        use_end_dot = true;
        end_dot_growth = 1;
    }
    if use_start_dot {
        marks
            .spans
            .push((*p1, *p1 + (width + start_dot_growth) as f64));
        *p1 += (2 * width + start_line_offset) as f64;
    }
    if use_end_dot {
        marks
            .spans
            .push((*p2 - (width + end_dot_growth) as f64, *p2));
        *p2 -= (width + end_dot_growth + 1) as f64;
    }
}
