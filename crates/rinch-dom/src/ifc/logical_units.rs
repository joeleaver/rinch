//! Logical line units of a laid-out line, line ends, and the hanging and glue rules they follow.

use super::*;

/// [`LineUnit::edge`] of an inline element's inline-start box.
pub(super) const EDGE_START: u8 = 1;
/// [`LineUnit::edge`] of an inline element's inline-end box.
pub(super) const EDGE_END: u8 = 2;

/// Whether `node`'s computed CSS `direction` is `ltr`: read from the nearest
/// node at or above it with a Stylo style (an anonymous block box has none
/// and inherits its container's). `ltr` when nothing has one.
pub(crate) fn css_direction_is_ltr(nodes: &crate::node_slab::NodeSlab, node: RawNodeId) -> bool {
    let mut at = Some(node);
    while let Some(id) = at {
        let Some(n) = nodes.get(id) else { break };
        let data = n.stylo_element_data.borrow();
        if let Some(primary) = data.as_ref().and_then(|d| d.styles.get_primary()) {
            return primary.writing_mode.is_bidi_ltr();
        }
        at = n.parent;
    }
    true
}

/// Take `byte` out of the sorted, disjoint `ranges`, splitting the one that
/// holds it.
pub(super) fn remove_byte(ranges: &mut Vec<std::ops::Range<usize>>, byte: usize) {
    let i = ranges.partition_point(|r| r.end <= byte);
    let Some(r) = ranges.get(i).filter(|r| r.contains(&byte)).cloned() else {
        return;
    };
    let mut keep = Vec::with_capacity(2);
    if r.start < byte {
        keep.push(r.start..byte);
    }
    if byte + 1 < r.end {
        keep.push(byte + 1..r.end);
    }
    ranges.splice(i..=i, keep);
}

/// Whether `byte` is in one of the sorted, disjoint `ranges`.
pub(super) fn in_ranges(ranges: &[std::ops::Range<usize>], byte: usize) -> bool {
    let i = ranges.partition_point(|r| r.end <= byte);
    ranges.get(i).is_some_and(|r| r.contains(&byte))
}

/// Every cluster and inline box of `layout`, in the logical order the line
/// breaker walks them. Read from an already broken layout: each cluster is on
/// exactly one line. A space in one of the `unhung` ranges is
/// [`LineUnit::unhung`], and in a `break-spaces` one [`LineUnit::breaks`] too.
pub(super) fn logical_units(
    layout: &parley::Layout<Brush>,
    text: &str,
    unhung: &UnhungSpaces,
) -> Vec<LineUnit> {
    // (byte, 0 = inline box / 1 = cluster, index within its kind) → unit.
    let mut keyed: Vec<((usize, u8, usize), LineUnit)> = Vec::new();
    for line in layout.lines() {
        for run in line.runs() {
            for c in run.clusters() {
                let range = c.text_range();
                let n = keyed.len();
                let space = is_hanging_space(text, &c);
                let pre = space && in_ranges(&unhung.pre, range.start);
                let breaks = space && in_ranges(&unhung.breaking, range.start);
                let own_wrap = !in_ranges(&unhung.nowrap, range.start);
                let seam = unhung.active_seams().and_then(|s| s.after_text(range.end));
                // A soft hyphen a line of the broken layout ends at draws its
                // hyphen, in its advance (#2614).
                let soft_hyphen = c.soft_hyphen();
                let advance =
                    c.advance() - soft_hyphen.filter(|h| h.drawn).map_or(0.0, |h| h.advance);
                let is_soft_hyphen = text.get(range.clone()) == Some("\u{ad}");
                keyed.push((
                    (range.start, 1, n),
                    LineUnit {
                        advance,
                        hangs: space && !pre && !breaks,
                        unhung: pre || breaks,
                        breaks,
                        newline: c.is_hard_line_break(),
                        nbsp: c.is_space_or_nbsp()
                            && text
                                .get(range.clone())
                                .is_some_and(|t| t.starts_with('\u{a0}')),
                        space: c.is_space_or_nbsp(),
                        counted: text
                            .get(range.clone())
                            .map_or(1, |t| t.chars().count() as u32),
                        inline_box: false,
                        out_of_flow: false,
                        breaks_before_glue: text
                            .get(range.clone())
                            .and_then(|t| t.chars().next_back())
                            .is_some_and(breaks_before_glue),
                        edge: 0,
                        wrap_after: seam.map_or(own_wrap, |s| s.wraps),
                        own_wrap,
                        break_before: unhung.space_breaks.binary_search(&range.start).is_ok(),
                        closes_into_nowrap: seam.is_some_and(|s| s.closes_into_nowrap),
                        text_end: seam.is_some(),
                        closes: seam.is_some_and(|s| s.closes),
                        collapsible: in_ranges(&unhung.collapsible, range.start),
                        after_collapsed: unhung.collapsed.binary_search(&range.start).is_ok(),
                        byte: range.start,
                        attaches: advance <= 0.005 && !c.is_hard_line_break(),
                        hyphen: soft_hyphen.map_or(0.0, |h| h.advance),
                        inert_soft_hyphen: is_soft_hyphen
                            && c.style().hyphens() == parley::style::Hyphens::None,
                        style: c.style_index(),
                        keeps_hyphen: false,
                        stays: false,
                    },
                ));
            }
        }
    }
    for (i, b) in layout.inline_boxes().enumerate() {
        let in_flow = matches!(b.kind, parley::InlineBoxKind::InFlow);
        let seam = unhung.active_seams().and_then(|s| s.after_box(b.id));
        let advance = if in_flow { b.width } else { 0.0 };
        keyed.push((
            (b.index, 0, i),
            LineUnit {
                advance,
                hangs: false,
                unhung: false,
                breaks: false,
                newline: false,
                nbsp: false,
                space: false,
                counted: u32::from(in_flow),
                inline_box: in_flow && !is_edge_box(b.id),
                out_of_flow: !in_flow,
                breaks_before_glue: false,
                edge: match edge_box_owner(b.id) {
                    Some((_, false)) => EDGE_START,
                    Some((_, true)) => EDGE_END,
                    // An empty element's place is no content: the end
                    // edges after it still belong with what is before it.
                    None if b.id == EMPTY_INLINE_BOX => EDGE_END,
                    None => 0,
                },
                wrap_after: seam.is_none_or(|s| s.wraps),
                own_wrap: true,
                break_before: false,
                closes_into_nowrap: seam.is_some_and(|s| s.closes_into_nowrap),
                text_end: false,
                closes: false,
                collapsible: false,
                after_collapsed: false,
                byte: b.index,
                attaches: false,
                hyphen: 0.0,
                inert_soft_hyphen: false,
                style: 0,
                keeps_hyphen: false,
                stays: in_ranges(&unhung.trailing_edges, i),
            },
        ));
    }
    // A box at byte `i` comes before the text at `i` (the builder splits the
    // run there).
    keyed.sort_unstable_by_key(|(k, _)| *k);
    let mut units: Vec<LineUnit> = keyed.into_iter().map(|(_, u)| u).collect();
    for i in 1..units.len() {
        let (before, after) = units.split_at_mut(i);
        let (p, u) = (&before[i - 1], &mut after[0]);
        u.keeps_hyphen = u.hangs
            && p.edge == 0
            && !p.inline_box
            && (p.hyphen > 0.0 || p.keeps_hyphen)
            && p.style == u.style;
    }
    // An end edge before the first start edge is the content's own.
    let mut started = false;
    for u in &mut units {
        started = u.stays && (started || u.edge == EDGE_START);
        u.stays = started;
    }
    units
}

/// Where a line that starts at `units[start]` and has `advance` ends: the index
/// one past its last unit. `None` when the table cannot account for the advance
/// (it overshoots, or runs out) — the table and the breaker disagree.
///
/// The first unit at which the running sum reaches the advance is taken. Zero
/// width units right after it — a newline, a box, but see the characters
/// below — may belong to this line or the next; either way they add nothing
/// to the next line's sum, and a line that hangs a space ends on that space,
/// which has width.
///
/// An edge box of a negative inline margin has a negative width (#2406), so
/// the sum can pass the advance and come back: past it, the edge boxes right
/// after are added too, and the line ends after the one that brings the sum
/// back to the advance. (`abc<span style="margin-left:-3px">def</span>`
/// broken after the box: the sum passed the line's advance at `c`, the line
/// was taken for one the table could not account for, and parley's break
/// inside the word stood. Review of #2450.)
///
/// Zero-width characters right after it ([`LineUnit::attaches`]) are this
/// line's when the line's text, which ends at `text_end`
/// ([`parley::layout::BreakLines::prior_line_text_range`]), holds them
/// ([`attached_end`]). parley ends a line broken at a soft hyphen or a
/// zero-width space after it, at the advance of the text before it; taken
/// for the next line's, the character was counted again by the line
/// [`commit_css_line`] counted from it, which ended one character early
/// (#2604: `Extra&shy;ordinary` came out as `Extra` / `o` / `rdinary`). The
/// advance cannot tell: after a space a soft hyphen has an opportunity on
/// each side, and the line takes the later when it fits and the earlier when
/// it overflows. With no `text_end` the line ends before them.
pub(super) fn line_end(
    units: &[LineUnit],
    start: usize,
    advance: f32,
    text_end: Option<usize>,
) -> Option<usize> {
    const TOL: f32 = 0.005;
    if advance <= TOL {
        return Some(attached_end(units, start, text_end));
    }
    let mut acc = 0.0f32;
    for (i, u) in units.iter().enumerate().skip(start) {
        acc += u.advance;
        if acc >= advance - TOL {
            if acc <= advance + TOL {
                return Some(attached_end(units, i + 1, text_end));
            }
            let mut back = acc;
            for (j, edge) in units.iter().enumerate().skip(i + 1) {
                if edge.edge == 0 {
                    break;
                }
                back += edge.advance;
                if (back - advance).abs() <= TOL {
                    return Some(attached_end(units, j + 1, text_end));
                }
            }
            return None;
        }
    }
    None
}

/// `end`, moved past the zero-width characters right after it
/// ([`LineUnit::attaches`]) that the line's text, ending at byte `text_end`,
/// holds.
fn attached_end(units: &[LineUnit], mut end: usize, text_end: Option<usize>) -> usize {
    let Some(text_end) = text_end else {
        return end;
    };
    while units
        .get(end)
        .is_some_and(|u| u.attaches && u.byte < text_end)
    {
        end += 1;
    }
    end
}

/// Where the text of the line `breaker` committed last ends
/// ([`line_end`]'s `text_end`).
pub(super) fn prior_text_end(breaker: &parley::layout::BreakLines<'_, Brush>) -> Option<usize> {
    breaker.prior_line_text_range().map(|r| r.end)
}

/// Spaces and tabs hang; NBSP does not (§4.1.3 hangs white space, and NBSP is
/// not white space for this rule — it glues).
fn is_hanging_space(text: &str, c: &parley::layout::Cluster<'_, Brush>) -> bool {
    c.is_space_or_nbsp() && matches!(text.get(c.text_range()), Some(" " | "\t"))
}

/// Whether `c` is of UAX #14 class HY or BA and not white space — after
/// which LB12a allows a break before a no-break space (the common members;
/// spaces and tabs hang instead).
fn breaks_before_glue(c: char) -> bool {
    matches!(
        c,
        '-' | '|'
            | '\u{ad}'
            | '\u{58a}'
            | '\u{5be}'
            | '\u{2010}'
            | '\u{2012}'
            | '\u{2013}'
            | '\u{2027}'
    )
}

/// Whether some line holds an inline box parley placed by its emergency
/// branch and the next line starts with a space, tab or newline (#1081): the
/// cheap test that sends a paragraph through [`hang_pass`] for
/// [`fold_after_overflowing_box`].
pub(super) fn any_emergency_box_line_before_white_space(
    layout: &parley::Layout<Brush>,
    text: &str,
) -> bool {
    use parley::PositionedLayoutItem;
    use parley::layout::BreakReason;
    let mut lines = layout.lines().peekable();
    while let Some(line) = lines.next() {
        if line.break_reason() != BreakReason::Emergency
            || !line.items().last().is_some_and(
                |item| matches!(item, PositionedLayoutItem::InlineBox(b) if !is_edge_box(b.id)),
            )
        {
            continue;
        }
        if let Some(next) = lines.peek()
            && text
                .get(next.text_range().start..)
                .and_then(|t| t.chars().next())
                .is_some_and(|c| matches!(c, ' ' | '\t' | '\n'))
        {
            return true;
        }
    }
    false
}
