//! CSS line units (`LineUnit`): where a break is allowed, pre seams, and building and committing
//! CSS lines.

use super::*;

/// One cluster or inline box of a paragraph, in logical order: what the line
/// breaker adds to a line's advance, and what the hang pass needs to know.
pub(super) struct LineUnit {
    pub(super) advance: f32,
    /// A space or tab that hangs at a soft wrap: one whose element wraps
    /// (not NBSP, and not a `pre` element's).
    pub(super) hangs: bool,
    /// A space or tab of a `pre` element (#1212): preserved, and CSS Text 3
    /// §4.1.3 hangs a preserved space only where the text wraps, so the hang
    /// pass does not widen a line for it and a line ending in it is aligned
    /// with it as content. (parley hangs the one that overflows right after
    /// wrapping spaces; such a paragraph takes the seams path, #1243.) A
    /// `break-spaces` space or tab is one too: it never hangs.
    pub(super) unhung: bool,
    /// A space or tab of a `break-spaces` element (#1043): it never hangs,
    /// one that does not fit starts the next line, and there is a break
    /// opportunity after it ([`break_overflowing_spaces`]).
    pub(super) breaks: bool,
    pub(super) newline: bool,
    /// A no-break space (U+00A0), which parley hangs and CSS glues (#1218).
    pub(super) nbsp: bool,
    /// A space or NBSP cluster (parley's `is_space_or_nbsp`). A preserved tab
    /// is one too: it is pushed to parley as a space (#1122).
    pub(super) space: bool,
    /// What [`parley::layout::BreakLines::break_next_with_length`] counts
    /// for it: a cluster's characters — parley 0.12's clusters are grapheme
    /// clusters, `ง่` is one cluster of two — an in-flow inline box 1, an
    /// out-of-flow box 0.
    pub(super) counted: u32,
    /// An in-flow inline box.
    pub(super) inline_box: bool,
    /// An out-of-flow box: a float's ([`FLOAT_BOX`]) or another box that
    /// takes no room on the line. It makes no break opportunity of its own:
    /// [`wrap_allowed_after`] looks past it to what precedes it (#2352).
    pub(super) out_of_flow: bool,
    /// A hyphen or another UAX #14 class HY/BA character that is not white
    /// space: LB12a allows a break between it and an NBSP after it.
    pub(super) breaks_before_glue: bool,
    /// An inline element's edge box (#1426): [`EDGE_START`] or [`EDGE_END`],
    /// else 0. Not an [`Self::inline_box`].
    pub(super) edge: u8,
    /// `white-space` allows a soft wrap after it: a cluster of text whose
    /// element wraps, and at the end of a text run or after an atomic
    /// inline what [`WrapSeams`] answers (#1238). Always for an edge box,
    /// whose run [`edge_break_allowed`] looks past.
    pub(super) wrap_after: bool,
    /// A cluster of text whose own element wraps (not in
    /// [`UnhungSpaces::nowrap`]); what decides a break after a space
    /// ([`wrap_allowed_after`]).
    pub(super) own_wrap: bool,
    /// The first space of a run of spaces that does not wrap but has a break
    /// opportunity before it ([`UnhungSpaces::space_breaks`]).
    pub(super) break_before: bool,
    /// [`Seam::closes_into_nowrap`] at the end of a text run or after an
    /// atomic inline.
    pub(super) closes_into_nowrap: bool,
    /// The last cluster of a text node, known only with [`WrapSeams`]
    /// ([`pre_seam`]).
    pub(super) text_end: bool,
    /// [`Seam::closes`] at the end of a text run.
    pub(super) closes: bool,
    /// A cluster of text whose element collapses its spaces, known only
    /// with [`UnhungSpaces::pre_seams`] ([`pre_seam`]).
    pub(super) collapsible: bool,
    /// A text node whose spaces collapsed away, in an element the text before
    /// it closes into, stands right before this cluster
    /// ([`UnhungSpaces::collapsed`], [`pre_seam`]).
    pub(super) after_collapsed: bool,
    /// The byte a cluster starts at, or a box stands at.
    pub(super) byte: usize,
    /// A cluster of no advance that is not a newline: a soft hyphen, a
    /// zero-width space, a bidi control. A line whose advance it follows may
    /// end before or after it, and its text says which ([`line_end`],
    /// #2604).
    pub(super) attaches: bool,
    /// A soft hyphen that draws a hyphen when a line ends at it: the
    /// hyphen's advance, which the line must fit (#2614); else 0. Not in
    /// [`Self::advance`], which is the soft hyphen's own, 0, whether or not
    /// the layout the table was read from ends a line at it.
    pub(super) hyphen: f32,
    /// A soft hyphen under `hyphens: none` (#2621): no break after it.
    pub(super) inert_soft_hyphen: bool,
    /// A cluster's style index in the layout; 0 for a box.
    pub(super) style: u16,
    /// A space or tab that hangs right after a soft hyphen of its own style,
    /// or after another such: a line broken after it still ends at the soft
    /// hyphen and draws its hyphen (#2654, Chrome 157: `Extra&shy; ordinary`
    /// is `Extra- ` / `ordinary`, under `hyphens: none` too; not when the
    /// space is another element's, `Extra&shy;<b> </b>ordinary`).
    pub(super) keeps_hyphen: bool,
    /// An edge box of an empty element after a break opportunity, which no
    /// element started since then is around (#3983, [`keep_staying`]): a line
    /// that ends there ends after it, and it is not measured against the
    /// line's room.
    pub(super) stays: bool,
}

/// Whether a line may end before `units[e]` as far as edge boxes go (#1426).
///
/// parley 0.11.1 allows a break after every in-flow inline box and before
/// one that does not fit, which is right for an atomic inline and wrong for
/// an edge box ([`EDGE_BOX`]): an element's start padding belongs with its
/// first content and its end padding with its last. So where edge boxes meet
/// the break, CSS's answer is asked instead: the break must fall after the
/// run's end boxes and before its start boxes, but for the empty elements that
/// stay with what precedes ([`LineUnit::stays`]), and there must be an
/// opportunity between what precedes and what follows the run — `white-space`
/// must allow one after what precedes ([`LineUnit::wrap_after`]), and then a
/// UAX #14 opportunity in the text, or an atomic inline on either side. With
/// no edge box next to the break, that is the whole question, which
/// [`css_line`] asks at every unit (#1238). With `emergency` (an
/// `overflow-wrap` break) only the side of the boxes is checked.
pub(super) fn edge_break_allowed(
    units: &[LineUnit],
    breaks: &TextBreaks<'_>,
    e: usize,
    emergency: bool,
    between_spaces: bool,
    pre_seams: bool,
) -> bool {
    if e == 0 {
        return false;
    }
    if e >= units.len() {
        return true;
    }
    // `hyphens: none` takes the soft hyphen's opportunity away (#2621).
    if !emergency && units[e - 1].inert_soft_hyphen {
        return false;
    }
    let mut i0 = e;
    while i0 > 0 && units[i0 - 1].edge != 0 {
        i0 -= 1;
    }
    let mut i1 = e;
    while i1 < units.len() && units[i1].edge != 0 {
        i1 += 1;
    }
    let split = i0
        + units[i0..i1]
            .iter()
            .take_while(|u| u.edge == EDGE_END || u.stays)
            .count();
    if i0 < i1 && e != split {
        return false;
    }
    if emergency {
        return true;
    }
    let Some(p) = i0.checked_sub(1).map(|i| &units[i]) else {
        return false;
    };
    let Some(n) = units.get(i1) else {
        return true;
    };
    // A run of spaces that does not wrap, where the items before it give it
    // an opportunity (`IfcText::last_wraps`, #2238: a wrapping element
    // closing right before it), breaks before the run (Chrome keeps a `pre`
    // run at the start of the next line), where UAX #14 has no break before
    // a space. A collapsible run is wrapping text to parley and here. Asked
    // before whether what precedes may wrap after it: the opportunity is
    // the items', not the leaves' (an empty wrapping span between gives it).
    if is_plain_space(n) && !n.own_wrap && !is_plain_space(p) && n.break_before {
        return true;
    }
    if !wrap_allowed_after(units, i0) {
        return false;
    }
    // With `between_spaces` ([`css_line`]'s scan), `break-spaces` offers an
    // opportunity after every space (css-text-3 §4.1.3), which UAX #14 does
    // not between two spaces: Chrome 155 puts trailing ones that overflow
    // before a forced break on a line of their own (not the forced break
    // itself, which ends the line the last one is on). A
    // break parley made there is still looked at again: its line has a
    // space that does not fit and does not hang (#1043).
    // Not before a space that hangs after a box and wraps: the opportunity
    // is after the space, which hangs at the end of the box's line (#2353:
    // Chrome 156 keeps the space after an overflowing `nowrap` run of boxes
    // on the run's line, and what follows starts the next line at its
    // start). A space that does not wrap has no opportunity after it, and
    // the box's own stays (#1238 `p294`: `[I2]<span nowrap> [B1]</span>`
    // breaks after `[I2]`).
    if p.inline_box && n.hangs && n.own_wrap {
        return false;
    }
    if p.newline || p.inline_box || n.inline_box || (between_spaces && p.breaks && !n.newline) {
        return true;
    }
    // A wrapping space then a `break-spaces` one: the first hangs, the
    // second starts the next line (Chrome 155: ` gggcccc ` / `        b`
    // for ` ggg<span normal>cccc  </span>        <span pre>b</span>` in a
    // 70px `break-spaces` root; #1243). Only in a paragraph that takes the
    // seams for `pre` spaces: elsewhere (the #1426 edge-box path) it is
    // left as it was.
    if between_spaces && pre_seams && is_plain_space(p) && p.own_wrap && n.breaks {
        return true;
    }
    // And a run of spaces that wraps then one that does not breaks between
    // them: the first hangs, the second starts the next line. Before a `pre`
    // element's spaces, [`css_line`] takes it as [`pre_seam`] says (#1243).
    if is_plain_space(n) && !n.own_wrap && is_plain_space(p) && p.own_wrap {
        return true;
    }
    breaks.at(n.byte)
}

/// How Chrome 155 takes the break between a run of spaces that wraps and a
/// `pre` element's spaces after it (#1243), which [`edge_break_allowed`]
/// allows; `None` for any other break. Chrome's line breaker finds it by
/// the text items (text nodes) the run of wrapping spaces lies in, measured
/// on `w  <span pre>  dd</span>` and its variants in a 50px box, with a
/// `w` that fits (`aaaa`) and one that overflows (`hhhhhhh`):
///
/// - the wrapping spaces' element closes there into one that does not wrap
///   ([`Seam::closes_into_nowrap`]: `<span pre-wrap>hhhhhhh  </span>` then a
///   `pre` root's spaces): an ordinary break;
/// - the run is the end of the text node of the word before it
///   (`hhhhhhh  <span pre>…`): only when what is before it fits
///   ([`PreSeam::RewindOnly`]) — Chrome rewinds to it from an overflow later
///   in the line, and does not stop at it when the word already overflows;
/// - the run is a text node of its own after the word (`hhhhhhh<span
///   pre-wrap>  </span><span pre>…`, or the word and the run split into
///   two text nodes of one element), whether the word wraps or not: only
///   when the line overflows before the `pre` spaces, in the word or in the
///   run ([`PreSeam::ForwardOnly`]); `aaaa<span pre-wrap>  </span><span
///   pre>  dd</span>` stays on one line, as does `<span pre>gggg</span><span
///   normal> </span><span pre> a</span>`;
/// - except that a run of *collapsible* spaces right after a wrapping
///   element that closes there ([`Seam::closes`]: `<span>dd</span> <span
///   pre>    dd</span>`
///   in a `normal` or `pre-line` root) is an ordinary break, taken whether
///   the word fits or overflows (review of #1897: of 100 such variants in
///   `normal` and `pre-line` roots Chrome lays out 79 as it lays out the
///   word unwrapped, and rinch now matches Chrome on 95, main on 60; a
///   preserved run, in a `pre-wrap` root, is the text node of its own
///   above);
/// - the run starts in the word's text node and goes on into another: an
///   ordinary break. A text node whose spaces collapsed away counts when it
///   is in an element the run's own element closes into
///   ([`UnhungSpaces::collapsed`]): `<span>…lvWa.   </span> <span pre>  bee…`
///   breaks before the `pre` spaces, `aaaa ` and ` ` as two text nodes of
///   one element do not (review of #1897).
///
/// A run after an inline box, or at the start of the paragraph, is an
/// ordinary break, as #1238 has it. Edge boxes at the break are looked
/// past, as [`edge_break_allowed`] looks past them. Not every case is
/// Chrome's (#1898).
pub(super) fn pre_seam(units: &[LineUnit], e: usize) -> Option<PreSeam> {
    let mut i0 = e.min(units.len());
    while i0 > 0 && units[i0 - 1].edge != 0 {
        i0 -= 1;
    }
    let mut i1 = e;
    while i1 < units.len() && units[i1].edge != 0 {
        i1 += 1;
    }
    let p = &units[i0.checked_sub(1)?];
    let n = units.get(i1)?;
    if !(is_plain_space(p) && p.own_wrap && is_plain_space(n) && !n.own_wrap && n.unhung) {
        return None;
    }
    let run = units[..i0]
        .iter()
        .rev()
        .take_while(|u| is_plain_space(u) && u.own_wrap)
        .count();
    let r0 = i0 - run;
    let w = r0
        .checked_sub(1)
        .map(|i| &units[i])
        .filter(|w| !w.inline_box && w.edge == 0 && !w.newline);
    if let Some(w) = w.filter(|w| w.text_end) {
        // A run of collapsible spaces right after an element that closes
        // there (`<span>dd</span> <span pre>…` in a `normal` root) breaks
        // both ways: when the word fits, and after it when it overflows.
        return Some(if w.closes && w.own_wrap && units[r0].collapsible {
            PreSeam::Ordinary
        } else {
            PreSeam::ForwardOnly
        });
    }
    if w.is_none() || p.closes_into_nowrap {
        return Some(PreSeam::Ordinary);
    }
    // A run whose element closes into a text node whose spaces collapsed
    // away (`<span>…lvWa.   </span> <span pre>…`: the root's space between)
    // goes on into another text node, as Chrome's items have it.
    Some(
        if n.after_collapsed || units[r0..i0 - 1].iter().any(|u| u.text_end) {
            PreSeam::Ordinary
        } else {
            PreSeam::RewindOnly
        },
    )
}

/// [`pre_seam`]'s answer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum PreSeam {
    /// Taken as any break is.
    Ordinary,
    /// Taken only when what is before it fits.
    RewindOnly,
    /// Taken only when the line, the run of spaces included, overflows
    /// before it.
    ForwardOnly,
}

/// Whether `white-space` allows a soft wrap after `units[..end]`, edge boxes
/// at its end looked past: the [`LineUnit::wrap_after`] of its last unit, or
/// after a newline. After a run of spaces (not `break-spaces` ones, which
/// offer an opportunity after each) it is the spaces' own `white-space`
/// ([`LineUnit::own_wrap`]), not the element they close into (review of
/// #1878, Chrome 155): `<span nowrap>abc def </span>[box]` in a `normal`
/// root has none. Spaces that do not wrap may have their opportunity before
/// the run instead, as the items before them say ([`LineUnit::break_before`],
/// [`edge_break_allowed`]): `aa<span normal>hello</span> ccc` in a `nowrap`
/// or `pre` root breaks after `hello` (a `pre` root keeps the space at the
/// start of the next line), but `<span normal>ccc<span nowrap> mm</span>`
/// does not break: the `nowrap` element opens there.
///
/// An out-of-flow box ([`LineUnit::out_of_flow`], a float's) is looked past
/// too: it gives no opportunity of its own, so the one after it is the
/// content's before it (#2352: a float inside a `nowrap` run after content of
/// the run let the line break right after the float; Chrome 156 keeps the
/// run on one line).
pub(super) fn wrap_allowed_after(units: &[LineUnit], end: usize) -> bool {
    let mut i = end.min(units.len());
    while i > 0 && (units[i - 1].edge != 0 || units[i - 1].out_of_flow) {
        i -= 1;
    }
    let Some(p) = i.checked_sub(1).map(|i| &units[i]) else {
        return true;
    };
    if is_plain_space(p) {
        return p.own_wrap;
    }
    p.newline || p.wrap_after
}

/// Where CSS ends the line that starts at `units[cursor]`, by the
/// opportunities [`edge_break_allowed`] allows (#1426, #1238): the unit one
/// past its end, and its advance.
///
/// That is the last allowed break whose content (its hanging spaces left
/// out) fits `max`, or, when none fits, the first allowed break — the
/// unbreakable stretch overflows, as in CSS — or a forced break, whichever
/// comes first.
pub(super) fn css_line(
    units: &[LineUnit],
    breaks: &TextBreaks<'_>,
    cursor: usize,
    max: f32,
    pre_seams: bool,
) -> (usize, f32) {
    // The table's cursor can sit on the zero-width newline that ended the
    // line before; a newline is never the first unit of a line.
    let first = cursor + units[cursor..].iter().take_while(|u| u.newline).count();
    let mut x = 0.0f32;
    // The run of hanging spaces the line would end in.
    let mut hanging = 0.0f32;
    let mut fit: Option<(usize, f32)> = None;
    let mut chosen = None;
    // Whether the line holds anything in flow yet. Out-of-flow boxes (a float
    // or an absolutely positioned box, `counted` 0) before it make no line
    // of their own: a break right after them would leave the line empty and
    // put what follows on a line of its own below it (#2331: `<float><span
    // nowrap>` 600px wide in 560 was two lines, Chrome 156 keeps one).
    let mut in_flow = false;
    for e in first + 1..=units.len() {
        let u = &units[e - 1];
        in_flow |= u.counted > 0;
        if u.newline {
            // The forced break ends the line, unless what is before it
            // overflows and an earlier break fits.
            chosen = Some(fit.filter(|_| x - hanging > max + 0.005).unwrap_or((e, x)));
            break;
        }
        x += u.advance;
        // An element's end edge box right after hanging spaces hangs with
        // them (review of #1878: Chrome 155 fits `<span padding:0 3px>[B]q-r
        // </span>` and a forced break in 71.5px, the content less the space
        // and the end padding, 71.18px; at 71px it breaks after `q-`).
        hanging = if u.hangs || u.stays || (u.edge == EDGE_END && hanging > 0.0) {
            hanging + u.advance
        } else {
            0.0
        };
        if !in_flow || !edge_break_allowed(units, breaks, e, false, true, pre_seams) {
            continue;
        }
        let seam = pre_seams.then(|| pre_seam(units, e)).flatten();
        if seam == Some(PreSeam::ForwardOnly) && x <= max + 0.005 {
            continue;
        }
        // A line that ends at a soft hyphen draws a hyphen, and must fit
        // with it (#2614); the last line draws none.
        let hyphen = ending_hyphen(units, e);
        if x - hanging + hyphen <= max + 0.005 {
            fit = Some((e, x + hyphen));
        } else if seam != Some(PreSeam::RewindOnly) {
            chosen = Some(fit.unwrap_or((e, x + hyphen)));
            break;
        }
    }
    chosen.or(fit).unwrap_or((units.len(), x))
}

/// Commit, in place of the line parley just ended, the line from
/// `units[cursor]` to `units[e]` (exclusive) whose advance is `advance`
/// ([`css_line`]), and return its reason and advance; `None` when the unit
/// table and the breaker disagree.
pub(super) fn commit_css_line(
    breaker: &mut parley::layout::BreakLines<'_, Brush>,
    units: &[LineUnit],
    cursor: usize,
    (e, advance): (usize, f32),
    line_start: &parley::layout::BreakerState,
    max: f32,
) -> Option<(parley::layout::BreakReason, f32)> {
    use parley::layout::BreakReason;
    let first = cursor + units[cursor..].iter().take_while(|u| u.newline).count();
    let n = units[first..e]
        .iter()
        .map(|u| u.counted as usize)
        .sum::<usize>();
    breaker.revert_to(line_start.clone());
    breaker.break_next_with_length(u32::try_from(n).ok()?)?;
    breaker.set_prior_line_width(max);
    let reason = if e >= units.len() {
        BreakReason::None
    } else if units[e - 1].newline {
        BreakReason::Explicit
    } else {
        BreakReason::Regular
    };
    Some((reason, advance))
}

/// The hyphen a line that ends before `units[end]` draws at its end, a soft
/// hyphen it ends at ([`LineUnit::hyphen`], #2614); 0 for the last line.
/// An inline element's end edge boxes right before the break are looked past:
/// the hyphen is drawn inside the element, before its end padding, border
/// and margin (Chrome 157: `Ex<span border-right:3px>tra&shy;</span>` ends
/// its line `Extra-` and then the border, 47.66 wide), and so are the spaces
/// that hang right after the soft hyphen ([`LineUnit::keeps_hyphen`], #2654).
pub(super) fn ending_hyphen(units: &[LineUnit], end: usize) -> f32 {
    if end >= units.len() {
        return 0.0;
    }
    let mut i = end;
    while i > 0 && (units[i - 1].edge == EDGE_END || units[i - 1].stays) {
        i -= 1;
    }
    // The spaces a line broken after them hangs, right after the soft hyphen
    // (#2654), whose `hyphens: none` then does not matter.
    let spaces = units[..i]
        .iter()
        .rev()
        .take_while(|u| u.keeps_hyphen)
        .count();
    let Some(u) = (i - spaces).checked_sub(1).map(|j| &units[j]) else {
        return 0.0;
    };
    if spaces == 0 && u.inert_soft_hyphen {
        return 0.0;
    }
    u.hyphen
}

/// Take [`LineUnit::stays`] from the edge boxes that no break opportunity is
/// before: they are measured with the word they follow, and go with it
/// (Chrome 159: `cr word<b></b> next` with a padded `<b>` that does not fit
/// after `word` takes both to the next line). The end of the paragraph is an
/// opportunity: with nothing after the `<b>` both stay.
pub(super) fn keep_staying(units: &mut [LineUnit], breaks: &TextBreaks<'_>, pre_seams: bool) {
    let mut from = 0;
    while let Some(n) = units[from..].iter().position(|u| u.stays) {
        let start = from + n;
        let end = start + units[start..].iter().take_while(|u| u.stays).count();
        let before = units[..start]
            .iter()
            .rfind(|u| u.edge == 0 && !u.out_of_flow);
        let after = units[end..].iter().find(|u| u.edge == 0);
        let opportunity = before.is_some_and(|p| match after {
            _ if p.newline => false,
            _ if p.hangs => true,
            None => p.wrap_after,
            Some(n) if n.newline => p.inline_box || (p.breaks_before_glue && p.wrap_after),
            Some(_) => edge_break_allowed(units, breaks, end, false, true, pre_seams),
        });
        if !opportunity {
            units[start..end].iter_mut().for_each(|u| u.stays = false);
        }
        from = end;
    }
}

/// Whether a line's content — its units less the spaces that hang at its
/// end, end edge boxes after them counted as content ([`css_line`]) — is
/// wider than `max`. With seams every soft wrap is looked at again
/// (#1243); this sends the last line and one before a forced break through
/// [`css_line`] too when it overflows.
pub(super) fn line_overflows(line: &[LineUnit], max: f32) -> bool {
    let advance: f32 = line.iter().map(|u| u.advance).sum();
    // The trailing run of hanging spaces and end edge boxes, from its
    // first space on (as [`css_line`] counts it).
    let run = line
        .iter()
        .rev()
        .take_while(|u| u.hangs || u.stays || u.edge == EDGE_END)
        .count();
    let hanging: f32 = line[line.len() - run..]
        .iter()
        .skip_while(|u| !u.hangs && !u.stays)
        .map(|u| u.advance)
        .sum();
    advance - hanging > max + 0.005
}

/// Whether a paragraph that holds a `pre` element's spaces takes the seams
/// for them (#1243), asked of its text and of the lines parley broke it
/// into: a `pre` element's text that starts with a space or tab right after
/// text that wraps (a run of wrapping spaces before it is a [`pre_seam`],
/// where parley has no break; a word of a wrapping element that closes
/// there has its break before the `pre` run, [`UnhungSpaces::space_breaks`]),
/// or a soft-wrapped line that parley ended in a `pre` space (it hung one,
/// breaking the `pre` run) or right before `pre` text (it went back to its
/// last break when the `pre` text overflowed, where CSS may hang the spaces
/// before it, or break later). None of these, and parley's breaks stand: a
/// paragraph whose `pre` spaces start it, or follow other text that does
/// not wrap, and whose lines parley does not end next to them, pays no pass
/// for them.
pub(super) fn pre_seams_needed(
    layout: &parley::Layout<Brush>,
    text: &str,
    unhung: &UnhungSpaces,
) -> bool {
    use parley::layout::BreakReason;
    let is_space = |b: usize| matches!(text.as_bytes().get(b), Some(b' ' | b'\t'));
    let pre_space = |b: usize| is_space(b) && in_ranges(&unhung.pre, b);
    let seam = unhung.pre.iter().any(|r| {
        r.start > 0
            && pre_space(r.start)
            && !in_ranges(&unhung.pre, r.start - 1)
            && (!in_ranges(&unhung.nowrap, r.start - 1)
                || unhung.space_breaks.binary_search(&r.start).is_ok())
    });
    // A wrapping space right before `break-spaces` ones: CSS breaks between
    // them (the first hangs, the run starts the next line, Chrome 155), and
    // UAX #14 has no break between two spaces, so parley ends the line after
    // the first `break-spaces` space instead (parley 0.11.1 hung that one
    // and broke there too, the hang pass then moving it).
    let breaking_space = |b: usize| is_space(b) && in_ranges(&unhung.breaking, b);
    let wrapping_space = |b: usize| {
        is_space(b)
            && !in_ranges(&unhung.breaking, b)
            && !in_ranges(&unhung.pre, b)
            && !in_ranges(&unhung.nowrap, b)
    };
    let after_wrapping_space = |e: usize| {
        let mut s = e;
        while s > 0 && breaking_space(s - 1) {
            s -= 1;
        }
        s < e && s > 0 && wrapping_space(s - 1)
    };
    seam || layout.lines().any(|line| {
        matches!(
            line.break_reason(),
            BreakReason::Regular | BreakReason::Emergency
        ) && {
            let e = line.text_range().end;
            (e > 0 && pre_space(e - 1))
                || (e < text.len() && in_ranges(&unhung.pre, e))
                || after_wrapping_space(e)
        }
    })
}

/// Where a paragraph's `pre` spaces are, for the cheap test that sends a
/// soft-wrapped line of it to [`css_line`] (#1243): only a line that can
/// reach a `pre` space — one on the line, or the next one after it within
/// the room — can end elsewhere for a [`pre_seam`] than where parley ended
/// it. Built once per pass.
pub(super) struct NearPre {
    /// The first `pre` space at or after each unit (`units.len()` for none).
    next: Vec<usize>,
    /// The advance of `units[..i]`.
    x: Vec<f32>,
}

impl NearPre {
    pub(super) fn new(units: &[LineUnit]) -> Self {
        let mut next = vec![units.len(); units.len() + 1];
        for i in (0..units.len()).rev() {
            next[i] = if units[i].unhung && !units[i].breaks {
                i
            } else {
                next[i + 1]
            };
        }
        let mut x = Vec::with_capacity(units.len() + 1);
        let mut acc = 0.0f32;
        x.push(acc);
        for u in units {
            acc += u.advance;
            x.push(acc);
        }
        Self { next, x }
    }

    /// Whether the line from `units[cursor]` to `units[end]` holds a `pre`
    /// space, or the first one after it is within `max` of the line's start,
    /// the hanging spaces right before it left out.
    pub(super) fn touches(&self, units: &[LineUnit], cursor: usize, end: usize, max: f32) -> bool {
        let p = self.next[cursor.min(units.len())];
        if p >= units.len() {
            return false;
        }
        if p <= end {
            return true;
        }
        let hanging: f32 = units[cursor..p]
            .iter()
            .rev()
            .take_while(|u| u.hangs)
            .map(|u| u.advance)
            .sum();
        self.x[p] - self.x[cursor] - hanging <= max + 0.005
    }
}

/// Whether a line ending before `units[a]` ends where one ending before
/// `units[b]` does: nothing but zero-width units (a newline, an out-of-flow
/// box) lies between them.
pub(super) fn same_end(units: &[LineUnit], a: usize, b: usize) -> bool {
    units[a.min(b)..a.max(b)].iter().all(|u| u.advance <= 0.005)
}

/// Whether some soft-wrapped line of `layout` begins or ends with an edge
/// box (#1426): the cheap test that sends a paragraph through [`hang_pass`]
/// for [`css_line`]. A break edge boxes are not next to is parley's
/// own, and a break next to one is always looked at again.
pub(super) fn any_line_split_at_edge(layout: &parley::Layout<Brush>) -> bool {
    use parley::PositionedLayoutItem;
    use parley::layout::BreakReason;
    let soft = |line: &parley::layout::Line<'_, Brush>| {
        matches!(
            line.break_reason(),
            BreakReason::Regular | BreakReason::Emergency
        )
    };
    if !layout.inline_boxes().any(|b| is_edge_box(b.id)) || !layout.lines().any(|l| soft(&l)) {
        return false;
    }
    // Items are in visual order, and an edge box is on its side of what its
    // element holds (#3870), so the item a line starts or ends with is found
    // by its place in the text: a box is before the text at its byte.
    let place: rustc_hash::FxHashMap<u64, (usize, usize)> = layout
        .inline_boxes()
        .enumerate()
        .map(|(n, b)| (b.id, (b.index, n)))
        .collect();
    let mut prev_soft = false;
    for line in layout.lines() {
        let soft = soft(&line);
        if prev_soft || soft {
            let items = || {
                line.items().map(|item| match item {
                    PositionedLayoutItem::GlyphRun(g) => {
                        ((g.run().text_range().start, usize::MAX), false)
                    }
                    PositionedLayoutItem::InlineBox(b) => (
                        place.get(&b.id).copied().unwrap_or_default(),
                        is_edge_box(b.id),
                    ),
                })
            };
            if [items().min(), items().max()].iter().flatten().any(|i| i.1) {
                return true;
            }
        }
        prev_soft = soft;
    }
    false
}
