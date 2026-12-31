//! Line breaking passes: breaking up to a line, unwrapped and aligned text, and the hanging-space
//! pass.

use super::*;

/// Break `layout` at `max_width` as `break_all_lines` does, but commit only its
/// first `keep` lines — what [`phantom_last_line`] leaves.
pub(super) fn break_lines_up_to(
    layout: &mut parley::Layout<Brush>,
    max_width: Option<f32>,
    keep: usize,
) {
    use parley::layout::YieldData;
    let max = max_width.unwrap_or(f32::MAX);
    let mut breaker = layout.break_lines();
    let state = breaker.state_mut();
    state.set_layout_max_advance(max);
    state.set_line_max_advance(max);
    let mut committed = 0usize;
    while committed < keep {
        match skip_float_boxes(&mut breaker) {
            Some(YieldData::LineBreak(_)) => committed += 1,
            Some(_) => {}
            None => break,
        }
    }
    breaker.finish();
}

/// How close a box's unrounded width must be to its paragraph's own width
/// for [`break_unwrapped_aligned`] to take the box as sized from it. Most
/// such boxes carry the same `f32` through the measure and Taffy, so only
/// float noise separates them; an atomic inline resolved through its
/// max-content probe (`fit-content`, or an `auto` one pinned by percentage
/// content) is sized `max + 0.01` (`inline_block_measure`), so the margin
/// covers that pad and its noise.
const SIZED_FROM_TEXT_EPS: f32 = 0.02;

/// The width a paragraph that does not wrap, `own` wide (its widest line,
/// as a measure counts it), is aligned within: `align.width`, the rounded
/// content box, unless the box was sized from the paragraph's own width.
///
/// A box sized from the paragraph's own width is that width rounded to a
/// whole pixel, either way (`a\nbbb`, 29.39 wide, is a 29px inline-block;
/// `a\nbbbbbb`, 58.78, a 59px one), and its unrounded width (`up_to`,
/// `ifc_paint_max_width`) is that width exactly; it is aligned within `own`.
/// A box whose width came from anywhere else (declared, stretched) is aligned
/// within its own width (#3202: this used to read "within a pixel of an auto
/// box's width", which also caught a stretched block its text happened to
/// nearly fill). Asked by [`break_unwrapped_aligned`] and by
/// `WidthKeep::holds` (#3243), which must agree with it.
pub(super) fn aligned_within(own: f32, align: AlignWidth) -> f32 {
    if own != align.width && (own - align.up_to).abs() <= SIZED_FROM_TEXT_EPS {
        own
    } else {
        align.width
    }
}

/// [`break_lines_hanging_spaces`] for a paragraph none of whose text may
/// wrap, aligned within `align` (#1237): broken unconstrained, each line
/// given the content width as its alignment width ([`break_unwrapped`]).
/// When the paragraph's own width (its widest line, as a measure counts it:
/// [`crate::node::measured_width_of`]) is `align.up_to`, the box's unrounded
/// width — a shrink-to-fit box sized from it — the lines are aligned within
/// that width instead; and when parley left an empty line
/// after a final forced break ([`phantom_last_line`]): for either the
/// paragraph is broken once more, for both at once.
pub(super) fn break_unwrapped_aligned(
    layout: &mut parley::Layout<Brush>,
    text: &str,
    align: AlignWidth,
    preserves_spaces: bool,
    unhung: &UnhungSpaces,
    floats: Option<&FloatBands>,
) -> HangStats {
    break_unwrapped(layout, align.width, None, floats);
    let mut stats = HangStats::default();
    let own = crate::node::measured_width_of(
        layout,
        text,
        preserves_spaces,
        f32::INFINITY,
        &unhung.breaking,
    );
    let width = aligned_within(own, align);
    let widened = width != align.width;
    let keep = phantom_last_line(layout);
    if widened || keep.is_some() {
        break_unwrapped(layout, width, keep, floats);
        stats.passes = u32::from(widened);
        stats.phantom_rebreaks = u32::from(keep.is_some());
    }
    stats
}

/// Break `layout` unconstrained — only forced breaks end its lines — giving
/// each line `width` as its alignment width, so that `align` lines it up
/// within `width` and not within the widest line (#1237); with `limit`, only
/// that many lines are committed (see [`phantom_last_line`]).
pub(super) fn break_unwrapped(
    layout: &mut parley::Layout<Brush>,
    width: f32,
    limit: Option<usize>,
    floats: Option<&FloatBands>,
) {
    use parley::layout::YieldData;
    let mut breaker = layout.break_lines();
    let mut committed = 0usize;
    while limit != Some(committed) {
        // Beside a float a line starts after it, and is aligned within the
        // room the floats leave (where its top is: an unwrapped line is not
        // moved down to fit).
        let (x, width) = match floats {
            Some(floats) => {
                let top = breaker.committed_y() as f32;
                floats.room(top, top, width)
            }
            None => (0.0, width),
        };
        let state = breaker.state_mut();
        state.set_layout_max_advance(f32::MAX);
        state.set_line_max_advance(f32::MAX);
        state.set_line_x(x);
        let Some(yielded) = skip_float_boxes(&mut breaker) else {
            break;
        };
        let YieldData::LineBreak(_) = yielded else {
            continue;
        };
        committed += 1;
        breaker.set_prior_line_width(width);
    }
    breaker.finish();
}

/// The re-break of [`break_lines_hanging_spaces`], over a layout already
/// broken at `max`, committing at most `limit` lines when given one: lines
/// parley ends where CSS does not — next to an edge box (#1426), at a seam
/// (#1238, #1243), after an overflowing box (#1081), at an overflowing NBSP
/// ([`unglue`], #1218) or in overflowing `break-spaces` spaces (#1043) — are
/// committed again where CSS ends them, and lines beside floats are each
/// given the room the floats leave them. (Hanging spaces, trailing white
/// space in alignment and justification opportunities were also fixed up
/// here until parley 0.12 got them right itself.)
#[allow(clippy::too_many_arguments)]
pub(super) fn hang_pass<'p>(
    layout: &mut parley::Layout<Brush>,
    text: &str,
    full: f32,
    limit: Option<usize>,
    unhung: &UnhungSpaces,
    floats: Option<&FloatBands>,
    mut placer: Option<&mut (dyn PlaceFloats + 'p)>,
    float_drop: &mut f32,
) -> HangStats {
    use parley::layout::{BreakReason, YieldData};
    let mut stats = HangStats::default();
    *float_drop = 0.0;
    // The room beside the floats, which grows as this paragraph places its
    // own (`placer`), and the floats that did not fit beside the line they
    // stand in, placed at the next line's top.
    let mut bands: Option<FloatBands> = floats.cloned();
    let holds_floats = has_float_boxes(layout);
    let mut below_line: Vec<RawNodeId> = Vec::new();
    let mut units = logical_units(layout, text, unhung);
    let has_edges = units.iter().any(|u| u.edge != 0);
    // #1238: parley's breaks next to atomic inlines are not CSS's here.
    let seams = unhung.active_seams().is_some();
    let pre_seams = seams && unhung.pre_seams.get();
    let near_pre = pre_seams.then(|| NearPre::new(&units));
    // #2390: parley has no break after text that does not wrap, so it may
    // stop at an earlier opportunity than CSS's.
    let text_seams = seams && unhung.text_seams;
    let breaks = TextBreaks::new(text);
    keep_staying(&mut units, &breaks, pre_seams);
    stats.passes = 1;
    let mut breaker = layout.break_lines();
    // The first unit of the line being broken, and the state it starts from.
    let mut cursor = 0usize;
    let mut line_start = breaker.state().clone();
    let mut in_step = true;
    // Every turn of this loop leaves exactly one line committed: a line broken
    // again replaces itself.
    let mut committed = 0usize;
    loop {
        if limit == Some(committed) {
            break;
        }
        // Floats that did not fit beside the last line go at this one's top.
        if let Some(placer) = placer.as_deref_mut() {
            for float in below_line.drain(..) {
                let top = breaker.committed_y() as f32;
                if let Some(now) = placer.place(float, top) {
                    bands = Some(now);
                }
            }
        }
        // The room this line has: all of it, or what the floats beside it
        // leave. Every rebreak of the line below starts from `line_start`,
        // which carries the line's place.
        let mut max = match &bands {
            Some(floats) => {
                let (room, drop) = place_line_beside_floats(&mut breaker, floats, full);
                *float_drop += drop;
                line_start = breaker.state().clone();
                room
            }
            // Its own floats are still to come, or took no room: the room a
            // line has beside them, in measure and paint alike (#3922).
            None if holds_floats => full + fit_noise(full),
            None => full,
        };
        let state = breaker.state_mut();
        state.set_layout_max_advance(full);
        state.set_line_max_advance(max);
        // The line's `text-indent` (#2628): parley takes it off the room it
        // breaks the line in, and every judgement made here of what fits
        // takes it off too (`room`). `max` stays the line's whole width,
        // which its alignment width is.
        let indent = breaker.line_indent();
        // #2331: where this line starts, kept while floats may be beside it
        // (the paragraph's own, placed as it goes, or its context's), and
        // whether it placed a float of its own after content of its own.
        let begin = (placer.is_some() || bands.is_some()).then(|| breaker.state().clone());
        let mut placed_after_content = false;
        // A float's box: placed at this line's top when it fits beside what
        // the line holds so far, else at the next line's, and the line's room
        // narrowed by it (CSS 2.2 §9.5.1). Then on to the line's end.
        let yielded = loop {
            match breaker.break_next() {
                Some(YieldData::InlineBoxBreak(at)) => {
                    let float = float_box_node(at.inline_box_id);
                    let width = float.zip(placer.as_deref()).and_then(|(f, p)| p.width(f));
                    if let (Some(float), Some(width), Some(placer)) =
                        (float, width, placer.as_deref_mut())
                    {
                        let top = breaker.state().line_y() as f32;
                        // `max` has the allowance paint breaks the line with
                        // beside the float's band, and the float takes no
                        // more: placed on less room, it left the line's own
                        // text too wide for it there, and paint broke a
                        // second line in a box measured for one (#3925).
                        if width <= max - indent - at.advance {
                            if let Some(now) = placer.place(float, top) {
                                bands = Some(now);
                                placed_after_content |= at.advance > 0.01;
                            }
                            if let Some(bands) = &bands {
                                let (x, room) = bands.room_to_break(top, top, full);
                                max = room;
                                for state in [breaker.state_mut(), &mut line_start] {
                                    state.set_line_x(x);
                                    state.set_line_max_advance(room);
                                }
                            }
                        } else if !below_line.contains(&float) {
                            below_line.push(float);
                        }
                    } else if placer.is_none() && float.is_some() && bands.is_some() {
                        // Laid out again beside the floats the paragraph
                        // placed (its context has them): its own float
                        // after content of the line was placed beside the
                        // line by then (#2352: a `nowrap` run holding one
                        // stays where it is, overflowing).
                        placed_after_content |= at.advance > 0.01;
                    }
                    breaker
                        .state_mut()
                        .append_inline_box_to_line(at.advance, 0.0, 0.0);
                }
                other => break other,
            }
        };
        let Some(yielded) = yielded else {
            break;
        };
        // Only a committed line ends one; nothing else is yielded here.
        let YieldData::LineBreak(mut data) = yielded else {
            continue;
        };
        committed += 1;
        // What the line's content has, its indent taken off (#2628).
        let room = max - indent;
        if !in_step {
            continue;
        }
        // #1426: a break parley made next to an edge box where CSS does
        // not break is moved to where it does. #1238: with seams, so is
        // every soft wrap — parley breaks after every box whatever
        // `white-space` says, and misses the seams' own opportunities, so it
        // stops at an earlier one that fits (#1243) — and a line that
        // overflows — parley appends a box after text that does not wrap
        // even where CSS breaks before it — is ended where CSS ends it,
        // whatever ended it. Not an `overflow-wrap` line.
        let soft = matches!(data.reason, BreakReason::Regular | BreakReason::Emergency);
        let emergency = data.reason == BreakReason::Emergency;
        // Whether the line CSS ends below holds a stretch wider than its
        // room that has no break opportunity (#2331).
        let mut css_overflows = false;
        // Whether that line replaced parley's: its metrics are then
        // parley's line's, and only `css_overflows` speaks for it.
        let mut rebroken = false;
        if (has_edges && soft) || seams {
            let Some(end) = line_end(
                &units,
                cursor,
                data.metrics.advance - breaker.prior_line_hyphen(),
                prior_text_end(&breaker),
            ) else {
                in_step = false;
                continue;
            };
            let wrong = (has_edges
                && soft
                && !edge_break_allowed(&units, &breaks, end, emergency, false, pre_seams))
                || (seams
                    && !emergency
                    && ((soft
                        && (text_seams
                            || !wrap_allowed_after(&units, end)
                            || near_pre
                                .as_ref()
                                .is_some_and(|n| n.touches(&units, cursor, end, room))))
                        || line_overflows(&units[cursor..end], room - ending_hyphen(&units, end))))
                // parley's emergency break after a box too wide for the
                // line, where `white-space` glues what follows to it.
                || (seams
                    && emergency
                    && end > 0
                    && units[end - 1].inline_box
                    && !wrap_allowed_after(&units, end));
            let css = wrong
                .then(|| {
                    stats.css_scans += 1;
                    css_line(&units, &breaks, cursor, room, pre_seams)
                })
                .filter(|css| !same_end(&units, css.0, end));

            if let Some(css) = css {
                let Some((reason, advance)) =
                    commit_css_line(&mut breaker, &units, cursor, css, &line_start, max)
                else {
                    in_step = false;
                    continue;
                };
                stats.lines += 1;
                data.reason = reason;
                data.metrics.advance = advance;
                css_overflows =
                    line_overflows(&units[cursor..css.0], room - ending_hyphen(&units, css.0));
                rebroken = true;
            }
        }
        // #2331: a line beside a float that has too little room there for
        // its first piece of content, as CSS ends the line (after the rebreak
        // above, which glues a `nowrap` run parley broke), is moved down to
        // where the room changes and broken again from its start, and the
        // next turn places it there as it places any line
        // (`place_line_beside_floats`, whose trial break is parley's and does
        // not see the glue). The move counts in `float_drop`. A float the line
        // placed at its own start counts as beside it, and stays where it was
        // placed; one placed after content of the line's own does not. Chrome
        // 156: `<div 556><float 307x36><ib 311>` puts the line at 36 and the
        // div is 56 tall, not the line's 20; `<float 100x31><span
        // nowrap><ib 300><ib 303>` puts it at 31.
        if !placed_after_content
            && let (Some(begin), Some(floats)) = (&begin, &bands)
            && (css_overflows
                || (!rebroken && line_overflows_room(data.reason, &data.metrics, room)))
        {
            let top = begin.line_y() as f32;
            let bottom = top + (data.line_y_end - data.line_y_start) as f32;
            if floats.room(top, bottom, full).1 < full
                && let Some(below) = floats.next_change_below(top)
            {
                breaker.revert_to(begin.clone());
                breaker.state_mut().set_line_y(f64::from(below));
                *float_drop += below - top;
                committed -= 1;
                continue;
            }
        }
        // The last line is committed as it is (`BreakReason::None`; an empty
        // one after a final newline even copies the previous line's advance).
        if data.reason == BreakReason::None {
            continue;
        }
        // #1081: the white space or forced break after a box parley placed
        // by its emergency branch belongs on the box's line.
        if data.reason == BreakReason::Emergency {
            match fold_after_overflowing_box(
                &mut breaker,
                &units,
                cursor,
                data.metrics.advance,
                &line_start,
                max,
            ) {
                Ok(Some(end)) => {
                    stats.lines += 1;
                    cursor = end;
                    line_start = breaker.state().clone();
                    continue;
                }
                Ok(None) => {}
                Err(()) => {
                    in_step = false;
                    continue;
                }
            }
        }
        // A line that ends at the hang is broken again, from the state it
        // started from, with room for its content and every space and tab
        // after it. That can end at a hang again — an NBSP after the spaces
        // overflows too, and parley hangs NBSP itself — so until it does not.
        let (mut reason, mut advance) = (data.reason, data.metrics.advance);
        let mut line_max = room;
        let mut unglued = false;
        let mut spaces_broken = false;
        loop {
            let Some(end) = line_end(
                &units,
                cursor,
                advance - breaker.prior_line_hyphen(),
                prior_text_end(&breaker),
            ) else {
                in_step = false;
                break;
            };
            // #1218: parley hangs an overflowing NBSP as it hangs a space, and
            // commits the line after it, where there is no break opportunity.
            if !unglued
                && reason == BreakReason::Regular
                && advance > line_max
                && end > cursor
                && units[end - 1].nbsp
            {
                unglued = true;
                let rebreaks = std::cell::Cell::new(0);
                let again = unglue(
                    &mut breaker,
                    &units,
                    cursor,
                    end,
                    &line_start,
                    (max, indent),
                    advance,
                    &rebreaks,
                );
                stats.unglue_rebreaks += rebreaks.get();
                let Some(again) = again else {
                    in_step = false;
                    break;
                };
                stats.lines += 1;
                (reason, advance) = again;
                line_max = room;
                continue;
            }
            // #1043: `break-spaces` spaces never hang. A line parley ended
            // with such spaces past the room is broken where CSS breaks it.
            if !spaces_broken && reason == BreakReason::Regular && advance > room + 0.005 {
                spaces_broken = true;
                if let Some(again) = break_overflowing_spaces(
                    &mut breaker,
                    &units,
                    cursor,
                    end,
                    &line_start,
                    (max, indent),
                ) {
                    stats.lines += 1;
                    (reason, advance) = again;
                    line_max = room;
                    continue;
                }
            }
            cursor = end;
            line_start = breaker.state().clone();
            break;
        }
    }
    breaker.finish();
    stats
}
