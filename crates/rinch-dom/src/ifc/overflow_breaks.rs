//! Lines beside floats and lines that overflow: folding after an overflowing box, ungluing, and
//! breaking at overflowing spaces.

use super::*;

/// Put the breaker's next line beside the floats (`floats`) of a paragraph
/// `full` wide, and return the width it has there and how far it was moved
/// down to get it.
///
/// The room a line has depends on its height, which is known only once it is
/// broken, so it is broken once on trial with the room where it starts: if
/// its whole height overlaps a float that leaves less, it gets that. A line
/// whose content does not fit even its first piece in the room beside a float
/// (parley's emergency break) is moved down to where the room changes, until
/// it fits or no float is beside it (CSS 2.2 §9.5).
pub(super) fn place_line_beside_floats(
    breaker: &mut parley::layout::BreakLines<'_, Brush>,
    floats: &FloatBands,
    full: f32,
) -> (f32, f32) {
    use parley::layout::YieldData;
    let from = breaker.committed_y() as f32;
    let mut top = from;
    // One move per band boundary at most; the guard is against a band that
    // does not end.
    for _ in 0..1024 {
        let (x, width) = floats.room_to_break(top, top, full);
        let state = breaker.state_mut();
        state.set_line_y(top as f64);
        state.set_line_x(x);
        state.set_layout_max_advance(full);
        state.set_line_max_advance(width);
        let start = breaker.state().clone();
        // The end of the paragraph: nothing to place. Not reverted, which
        // would clear the breaker's "done" and have it yield empty lines for
        // ever.
        let Some(trial) = skip_float_boxes(breaker) else {
            return (width, top - from);
        };
        breaker.revert_to(start);
        let YieldData::LineBreak(line) = trial else {
            return (width, top - from);
        };
        let mut bottom = top + (line.line_y_end - line.line_y_start) as f32;
        let (mut x, mut room) = floats.room_to_break(top, bottom, full);
        // A band that starts partway down the line leaves it less room than
        // the trial had, where the line starts. Content that wrapped to that
        // trial width is not judged against the narrower room: the line is
        // broken again at it first, and its room read again for the height
        // it then has, until the room stops narrowing (review of #2374: a
        // 100x40 float mid-paragraph moved the line below it, Chrome breaks
        // it beside the float).
        let mut line = line;
        for _ in 0..4 {
            if room >= width - 0.01
                || !line_overflows_room(line.reason, &line.metrics, room - line.metrics.indent)
            {
                break;
            }
            let state = breaker.state_mut();
            state.set_line_x(x);
            state.set_line_max_advance(room);
            let start = breaker.state().clone();
            let Some(again) = skip_float_boxes(breaker) else {
                break;
            };
            breaker.revert_to(start);
            let YieldData::LineBreak(again) = again else {
                break;
            };
            line = again;
            bottom = top + (line.line_y_end - line.line_y_start) as f32;
            let narrower = floats.room_to_break(top, bottom, full);
            if narrower.1 >= room - 0.01 {
                break;
            }
            (x, room) = narrower;
        }
        // Its content does not fit: its first piece is wider than the room
        // (less the line's indent, #2628).
        if line_overflows_room(line.reason, &line.metrics, room - line.metrics.indent)
            && room < full
            && let Some(below) = floats.next_change_below(top)
        {
            top = below;
            continue;
        }
        let state = breaker.state_mut();
        state.set_line_x(x);
        state.set_line_max_advance(room);
        return (room, top - from);
    }
    (full, top - from)
}

/// Whether a line parley broke with `reason` and `metrics` holds content
/// whose first piece is wider than the `room` it was broken in. parley breaks
/// such a line as an emergency, or keeps the piece whole past the room: when
/// it ends the paragraph, when a forced break follows it, and when a space
/// follows it, where parley ends the line `Regular` (#2360: a long word or
/// URL, `Supercalifragilistic word` beside a 250px float in 300px, stayed
/// beside the float). So the line's content less the white space that hangs
/// at its end ([`parley::layout::LineMetrics::hanging_advance`]) is compared
/// with the room, whatever ended the line.
///
/// **An emergency break is not an overflow by itself** (#2378). parley ends
/// a line `Emergency` in two cases: an inline box too wide for an empty line,
/// which it keeps whole (its advance is past the room, and the comparison
/// says so), and a word it broke at an opportunity `overflow-wrap: anywhere`
/// or `break-word` gives (`word-break: break-word` included), which fits.
/// CSS lets such a word break beside the float, and Chrome 158 breaks it
/// there rather than moving it below; reading every `Emergency` as an
/// overflow moved it below. `reason` is kept for the callers' shape.
pub(super) fn line_overflows_room(
    _reason: parley::layout::BreakReason,
    metrics: &parley::layout::LineMetrics,
    room: f32,
) -> bool {
    metrics.advance - metrics.hanging_advance > room + 0.01
}

/// Break again a line that ends in an inline box parley placed by its
/// emergency branch, so that the spaces and tabs after the box, or a newline
/// right after it, end the box's line (#1081). Returns the unit the next line
/// starts at, `None` when nothing of that kind follows the box (the line is
/// kept as it is), and `Err` when the unit table and the breaker disagree.
///
/// At the start of a line parley 0.11.1 consumes a box too wide for any line
/// and commits the line on the spot, so whatever follows starts the next
/// line. CSS puts a forced break on the line it ends (`x <ib><br>` is two
/// lines in Chrome 155, not three), and white space at a soft wrap hangs —
/// a collapsible space is removed there — so neither makes a line of its
/// own. The line is committed again by length: the box and either the run of
/// spaces and tabs after it ([`LineUnit::hangs`]: not an NBSP, not a `pre` or
/// `break-spaces` space) or a newline right after it. Spaces that a newline
/// follows are not folded: Chrome 155 puts them and the break on a line of
/// their own (`x <ib>  \n` is three lines there, the box's line ending at
/// the box). A word right after the box, or after the spaces, still starts
/// the next line.
pub(super) fn fold_after_overflowing_box(
    breaker: &mut parley::layout::BreakLines<'_, Brush>,
    units: &[LineUnit],
    cursor: usize,
    advance: f32,
    line_start: &parley::layout::BreakerState,
    max: f32,
) -> Result<Option<usize>, ()> {
    let end = line_end(
        units,
        cursor,
        advance - breaker.prior_line_hyphen(),
        prior_text_end(breaker),
    )
    .ok_or(())?;
    if end == cursor || !units[end - 1].inline_box {
        return Ok(None);
    }
    let spaces = units[end..].iter().take_while(|u| u.hangs).count();
    let ends_in_newline = units.get(end + spaces).is_some_and(|u| u.newline);
    // Spaces that a forced break follows do not hang after the box: Chrome 155
    // puts them, and the break, on a line of their own (`x <ib>  \n` is three
    // lines). Only a newline right after the box joins its line.
    if spaces > 0 && ends_in_newline {
        return Ok(None);
    }
    let newline = ends_in_newline;
    let take = end + spaces + usize::from(newline);
    if take == end {
        return Ok(None);
    }
    // The table's cursor can sit on the zero-width newline that ended the
    // line before; a newline is never the first unit of a line.
    let first = cursor + units[cursor..end].iter().take_while(|u| u.newline).count();
    let n = units[first..take]
        .iter()
        .map(|u| u.counted as usize)
        .sum::<usize>();
    breaker.revert_to(line_start.clone());
    breaker
        .break_next_with_length(u32::try_from(n).map_err(|_| ())?)
        .ok_or(())?;
    breaker.set_prior_line_width(max);
    Ok(Some(take))
}

/// Break again a line parley ended by hanging a no-break space (#1218), and
/// return the reason and advance of the line that replaces it.
///
/// U+00A0 is UAX #14 class GL: no break after it, and none before it but
/// after a space, tab or hyphen (LB12, LB12a). parley 0.11.1's breaker hangs an overflowing one like a space
/// (`is_space_or_nbsp` in its hang branch) and commits the line right after
/// it. The line, from `line_start` to `units[end]`, ends in a run of NBSPs
/// that starts `run_x` along it; CSS puts the break where parley would have
/// without that branch:
///
/// - **Right after an inline box or a hyphen** the run follows: Chrome 153
///   breaks between an atomic inline and an NBSP, where UAX #14 alone would
///   glue them, and LB12a allows a break after HY and BA.
/// - **At the last opportunity before the run.** Broken with room for all
///   but the unit before the run, that unit overflows and parley takes the
///   opportunity it last passed — the same one, since an NBSP offers none.
/// - **Right before the run**, when that is an `overflow-wrap` (emergency)
///   opportunity and there is no other: the run then starts the next line,
///   as in Chrome 153. parley says so by answering the first re-break with
///   an emergency break one unit early, and the line is committed by length.
/// - **At the first opportunity after the glued word**, when there is none
///   before the run: the word overflows, to the FIRST opportunity after it.
///   Found by a galloping search over the units after the run (see the
///   code): O(log d) breaks of a line d units long, plus one per NBSP in the
///   gap after the glued word — not one per glued word, which is quadratic
///   in a chain.
///
/// parley's `main` hangs no NBSP since linebender/parley#762 (merged
/// 2026-09-07, after 0.11.1): this can go with the release that carries it.
///
/// Every break it makes is counted in `rebreaks`. `None` when the unit table
/// and the breaker disagree.
#[allow(clippy::too_many_arguments)]
pub(super) fn unglue(
    breaker: &mut parley::layout::BreakLines<'_, Brush>,
    units: &[LineUnit],
    cursor: usize,
    end: usize,
    line_start: &parley::layout::BreakerState,
    (max, indent): (f32, f32),
    advance: f32,
    rebreaks: &std::cell::Cell<u32>,
) -> Option<(parley::layout::BreakReason, f32)> {
    use parley::layout::{BreakReason, YieldData};
    // No following word fits in this much room: it only decides which side
    // of a width boundary a unit falls.
    const ROOM: f32 = 0.01;
    let run = units[cursor..end]
        .iter()
        .rev()
        .take_while(|u| u.nbsp)
        .count();
    let run_start = end - run;
    let run_x = advance - units[run_start..end].iter().map(|u| u.advance).sum::<f32>();
    type Breaker<'b, 'l> = &'b mut parley::layout::BreakLines<'l, Brush>;
    let rebreak = |breaker: Breaker<'_, '_>, line_max: f32| -> Option<(BreakReason, f32)> {
        rebreaks.set(rebreaks.get() + 1);
        breaker.revert_to(line_start.clone());
        // `line_max` is what the line's content has: parley takes the
        // line's indent off what it is given (#2628).
        let state = breaker.state_mut();
        state.set_layout_max_advance(line_max + indent);
        state.set_line_max_advance(line_max + indent);
        match skip_float_boxes(breaker)? {
            YieldData::LineBreak(d) => Some((d.reason, d.metrics.advance)),
            _ => None,
        }
    };
    let ends_in_hung_nbsp = |(reason, adv): (BreakReason, f32), line_max: f32| {
        reason == BreakReason::Regular
            && adv > line_max
            && line_end(units, cursor, adv, None).is_some_and(|e| e > cursor && units[e - 1].nbsp)
    };
    // Commit the line up to the run, by length: the line breaker places no
    // break of its own right before an NBSP.
    let before_run =
        |breaker: Breaker<'_, '_>, reason: BreakReason| -> Option<(BreakReason, f32)> {
            // The table's cursor can sit on the zero-width newline that ended the
            // line before; a newline is never the first unit of a line.
            let first = cursor
                + units[cursor..run_start]
                    .iter()
                    .take_while(|u| u.newline)
                    .count();
            let before = &units[first..run_start];
            let width: f32 = before.iter().map(|u| u.advance).sum();
            if (width - run_x).abs() > 0.005 {
                return None;
            }
            let n = before.iter().map(|u| u.counted as usize).sum::<usize>();
            rebreaks.set(rebreaks.get() + 1);
            breaker.revert_to(line_start.clone());
            breaker.break_next_with_length(u32::try_from(n).ok()?)?;
            breaker.set_prior_line_width(max);
            Some((reason, run_x))
        };
    // Right after an inline box (Chrome 153 breaks between an atomic inline
    // and the NBSP after it, as parley does after any box) or a hyphen
    // (LB12a: no break before GL but after a space, BA or HY).
    if run_start > cursor && {
        let u = &units[run_start - 1];
        u.inline_box || u.breaks_before_glue
    } {
        return before_run(breaker, BreakReason::Regular);
    }
    if run_start > cursor && run_x > ROOM {
        let line_max = run_x - ROOM;
        let a = rebreak(breaker, line_max)?;
        match a.0 {
            // Text's emergency break (`overflow-wrap`), one unit early: the
            // last emergency opportunity is right before the run.
            BreakReason::Emergency if a.1 <= line_max => {
                return before_run(breaker, BreakReason::Emergency);
            }
            // A regular break, or a box too wide for any line placed alone at
            // the line's start: the last opportunity before the run.
            _ if !ends_in_hung_nbsp(a, line_max) => {
                breaker.set_prior_line_width(max);
                return Some(a);
            }
            // Hung again: there is none.
            _ => {}
        }
    }
    // No opportunity before the run: the glued word overflows, up to the
    // first opportunity after the run. Where that is, the breaker answers.
    // Broken with room for everything before a unit `u` (not an NBSP, space,
    // tab or newline, and with width), `u` is the first unit to overflow, and
    // parley breaks at the last opportunity at or before it — so the line
    // comes back fitting the room exactly when there is an opportunity between
    // the run and `u`. That is monotone in `u`: a galloping search finds the
    // first `u` that has one, in O(log d) breaks of a line d units long (a
    // probe can walk up to about twice the line, where the gallop overshoots)
    // — not one break per glued word, which is quadratic in a chain of them
    // (review of #1257). Where in the gap before that `u` the line breaks is
    // decided after the search, below.
    let first = cursor + units[cursor..end].iter().take_while(|u| u.newline).count();
    // (unit index, x where it starts) of every candidate after the run, up to
    // the forced break that ends the line anyway; extended as the search goes.
    let mut candidates: Vec<(usize, f32)> = Vec::new();
    let mut scan = first;
    let mut scan_x = 0.0f32;
    let mut more = |upto: usize, candidates: &mut Vec<(usize, f32)>| {
        while candidates.len() <= upto && scan < units.len() {
            let u = &units[scan];
            if u.newline && scan >= end {
                scan = units.len();
                break;
            }
            if scan >= end && !u.nbsp && !u.hangs && !u.unhung && u.advance > ROOM {
                candidates.push((scan, scan_x));
            }
            scan_x += u.advance;
            scan += 1;
        }
    };
    // Whether the line broken with room up to candidate `k` fits that room.
    let fits = |breaker: Breaker<'_, '_>, x: f32| -> Option<bool> {
        let room = x + ROOM;
        let c = rebreak(breaker, room)?;
        Some(!ends_in_hung_nbsp(c, room) && c.1 <= room + 0.005)
    };
    let (mut lo, mut hi) = (None::<usize>, None::<usize>);
    let mut k = 0usize;
    loop {
        more(k, &mut candidates);
        // Past the last candidate: the last one is the last to try.
        if k >= candidates.len() {
            match candidates.len().checked_sub(1) {
                Some(last) if lo.is_none_or(|l| last > l) => k = last,
                _ => break,
            }
        }
        let x = candidates[k].1;
        if fits(breaker, x)? {
            hi = Some(k);
            break;
        }
        lo = Some(k);
        k = 2 * k + 1;
    }
    // The search finds the first candidate `hi` with an opportunity before
    // it, but breaking with room up to `hi` would take the LAST opportunity
    // before it, and the gap between two candidates (spaces, NBSPs, zero-width
    // units) can hold several: CSS takes the first (review of #1257, round 2:
    // `aaaa~bbbbbb ~ cc` at 40px is `aaaa~bbbbbb ` / `~ cc` in Chrome 153).
    // There is none up to the candidate before `hi`, so with room up to where
    // it ends, the next unit overflows and parley commits at the first
    // opportunity — unless it hangs an NBSP of the gap, which takes one more
    // break per NBSP there.
    let before_hi = match hi {
        Some(mut hi) => {
            let mut lo = lo;
            while lo.map_or(0, |l| l + 1) < hi {
                let mid = (lo.map_or(0, |l| l + 1) + hi) / 2;
                if fits(breaker, candidates[mid].1)? {
                    hi = mid;
                } else {
                    lo = Some(mid);
                }
            }
            hi.checked_sub(1)
        }
        // None up to the forced break or the end of the text: start after the
        // last candidate.
        None => candidates.len().checked_sub(1),
    };
    let mut through = match before_hi {
        Some(k) => candidates[k].1 + units[candidates[k].0].advance,
        None => advance,
    };
    let result = loop {
        let c = rebreak(breaker, through + ROOM)?;
        // Nothing more taken in (a safety net: every round takes in at least
        // the NBSP it hung last time).
        if !ends_in_hung_nbsp(c, through + ROOM) || c.1 <= through {
            break c;
        }
        through = c.1;
    };
    breaker.set_prior_line_width(max);
    Some(result)
}

/// Break again a line parley ended past `max` in a run of `break-spaces`
/// spaces or tabs (#1043), and return the reason and advance of the line that
/// replaces it; `None` when the line is not one, or is right as it is.
///
/// parley 0.11.1 hangs an overflowing space whatever the `white-space`, and
/// commits the line after it. CSS Text 3 §4.1.3 hangs no `break-spaces`
/// space: one that does not fit starts the next line, and there is a break
/// opportunity after every one of them. There is none between a word and the
/// space after it (UAX #14 LB7), so the line, from `line_start` to
/// `units[end]`, ending in such a run, breaks:
///
/// - **after the last space of the run that fits**, when one does: the rest
///   start the next line (`abc` and ten spaces in 40px is `abc` and two, then
///   eight, in Chrome 155);
/// - **at the last opportunity before the word the run follows**, when not
///   even its first space fits and there is one: the word goes to the next
///   line with its space (`bullet text ` in 75px is `bullet ` / `text `);
/// - **after the run's first space**, when there is none: the word and that
///   space overflow, and the next line starts with the second space
///   (`abcdef  x` in 20px is `abcdef ` / ` x`). A run that starts the line is
///   broken after its first space the same way, however narrow the line.
///
/// A line committed here is committed by length, as [`unglue`] commits one:
/// the breaker has no opportunity of its own between two spaces.
pub(super) fn break_overflowing_spaces(
    breaker: &mut parley::layout::BreakLines<'_, Brush>,
    units: &[LineUnit],
    cursor: usize,
    end: usize,
    line_start: &parley::layout::BreakerState,
    (max, indent): (f32, f32),
) -> Option<(parley::layout::BreakReason, f32)> {
    use parley::layout::{BreakReason, YieldData};
    const TOL: f32 = 0.005;
    // No following word fits in this much room: it only decides which side
    // of a width boundary a unit falls.
    const ROOM: f32 = 0.01;
    // The table's cursor can sit on the zero-width newline that ended the
    // line before; a newline is never the first unit of a line.
    let first = cursor + units[cursor..end].iter().take_while(|u| u.newline).count();
    let run = units[first..end]
        .iter()
        .rev()
        .take_while(|u| u.breaks)
        .count();
    if run == 0 {
        return None;
    }
    let run_start = end - run;
    let x = |p: usize| -> f32 { units[cursor..p].iter().map(|u| u.advance).sum() };
    // What the line's content has, its indent taken off (#2628).
    let content_max = max - indent;
    let through = match (run_start + 1..=end)
        .rev()
        .find(|&p| x(p) <= content_max + TOL)
    {
        // It fits as it is.
        Some(p) if p == end => return None,
        Some(p) => p,
        None => {
            let word_x = x(run_start);
            let mut wraps_in_word = false;
            if run_start > first && word_x > ROOM {
                breaker.revert_to(line_start.clone());
                let room = word_x - ROOM;
                let state = breaker.state_mut();
                state.set_layout_max_advance(room + indent);
                state.set_line_max_advance(room + indent);
                if let Some(YieldData::LineBreak(d)) = skip_float_boxes(breaker) {
                    let hyphen = breaker.prior_line_hyphen();
                    // An opportunity `white-space` allows: parley breaks
                    // after an atomic inline that starts a line whatever its
                    // root's `white-space` (its wrap mode lags by an atom,
                    // and a line starts as wrapping), which the seams of a
                    // `nowrap` root rule out. #1238 corpus `p126`: `[B1][B2]
                    // [B3]q-r<span nowrap>[B4]dddd <span break-spaces> mm…`
                    // in a 55px `nowrap` root keeps `[B3]q-r` together.
                    let allowed = || {
                        line_end(units, cursor, d.metrics.advance - hyphen, None)
                            .is_none_or(|e| wrap_allowed_after(units, e))
                    };
                    if d.reason == BreakReason::Emergency {
                        wraps_in_word = true;
                    } else if d.metrics.advance <= room + TOL && allowed() {
                        breaker.set_prior_line_width(max);
                        return Some((d.reason, d.metrics.advance));
                    }
                }
            }
            if wraps_in_word {
                run_start
            } else {
                run_start + 1
            }
        }
    };
    let n = units[first..through]
        .iter()
        .map(|u| u.counted as usize)
        .sum::<usize>();
    breaker.revert_to(line_start.clone());
    breaker.break_next_with_length(u32::try_from(n).ok()?)?;
    breaker.set_prior_line_width(max);
    Some((BreakReason::Regular, x(through)))
}
