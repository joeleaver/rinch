//! Which of an IFC's laid-out text is not drawn: `visibility: hidden` text
//! (#829) and what an ellipsis cuts.

use peniko::Brush;

use super::layered::InlineScope;
use super::{is_hidden, range_element};
use crate::node::NodeTree;

/// Which bytes of an IFC's laid-out text belong to a `visibility: hidden`
/// element (#829).
///
/// A text node has no computed style of its own — it is drawn with its parent
/// element's — so each [`crate::node::IfcTextRange`] takes the visibility of
/// its text node's **DOM parent**. That is per element, not per Parley run: two
/// adjacent elements that differ only in visibility share one style, so Parley
/// shapes them into one glyph run, and the split has to be made glyph by glyph
/// (see [`PaintLine::glyph_bytes`](super::paint_text::PaintLine::glyph_bytes)).
/// Bytes no range covers take the IFC root's visibility. What a `text-overflow:
/// ellipsis` cut hides is hidden too ([`Self::cut`], #1100).
pub(in crate::paint) struct TextMask {
    /// `(start, end, hidden)` per text range, in layout byte offsets.
    pub(super) ranges: Vec<(usize, usize, bool)>,
    /// The answer for bytes no range covers.
    pub(super) default_hidden: bool,
    /// The byte span every shown byte lies in, when that is narrower than the
    /// whole text: a line outside it draws nothing and is not walked
    /// ([`Self::may_show`]). `None` means any line may.
    pub(super) shown_span: Option<(usize, usize)>,
    /// The lines an ellipsis cut hides everything of past an x
    /// ([`ellipsis_line_limits`]): a walk of their clusters stops there.
    pub(super) limits: Vec<(usize, f32)>,
}

impl TextMask {
    /// `None` when every byte is shown, which is the fast path: the painter
    /// then does exactly what it did before visibility was consulted.
    pub(in crate::paint) fn for_ifc(
        tree: &NodeTree,
        inline_layout: &crate::node::InlineLayout,
        root_hidden: bool,
        scope: InlineScope<'_>,
    ) -> Option<Self> {
        // A span's paint reads only the ranges in its window (#2819): the
        // ranges are in text order and do not overlap.
        let all = &inline_layout.text_ranges[..];
        let window = scope.window();
        let in_window = match window {
            Some((s, e)) => {
                let a = all.partition_point(|r| r.flat_end <= s);
                let b = a + all[a..].partition_point(|r| r.flat_start < e);
                &all[a..b]
            }
            None => all,
        };
        let mut ranges: Vec<(usize, usize, bool)> = in_window
            .iter()
            .filter(|r| !r.is_br)
            .map(|r| {
                let hidden = range_element(tree, r).map(is_hidden).unwrap_or(root_hidden)
                    || !scope.shows(tree, r.node_id);
                (r.flat_start, r.flat_end, hidden)
            })
            .collect::<Vec<_>>();
        if !root_hidden && inline_layout.ellipsis.is_none() && ranges.iter().all(|&(_, _, h)| !h) {
            return None;
        }
        // Already in text order; the sort is a linear pass that keeps
        // `hidden_at`'s binary search honest if that ever changes.
        ranges.sort_by_key(|&(s, _, _)| s);
        let mut mask = Self {
            ranges,
            default_hidden: root_hidden,
            shown_span: window,
            limits: Vec::new(),
        };
        mask.cut(inline_layout);
        Some(mask)
    }

    /// Show the bytes `start..end` alone (an inline element's text, #2719).
    pub(in crate::paint) fn only(start: usize, end: usize) -> Self {
        Self {
            ranges: vec![
                (0, start, true),
                (start, end, false),
                (end, usize::MAX, true),
            ],
            default_hidden: true,
            shown_span: Some((start, end)),
            limits: Vec::new(),
        }
    }

    /// Hide, as well, what `inline_layout`'s `text-overflow: ellipsis` cut
    /// hides (#1100): its bytes are split out of the ranges that hold them
    /// and marked hidden, and those no range holds are added hidden. Every
    /// mask an IFC paint draws through takes the cut, so each pass — text,
    /// decorations, shadows, wavy underlines — stops at it.
    pub(in crate::paint) fn cut(&mut self, inline_layout: &crate::node::InlineLayout) {
        let Some(cut) = inline_layout.ellipsis.as_ref() else {
            return;
        };
        self.limits = ellipsis_line_limits(inline_layout);
        if cut.hidden.is_empty() {
            return;
        }
        let mut out: Vec<(usize, usize, bool)> =
            Vec::with_capacity(self.ranges.len() + 2 * cut.hidden.len());
        // The ranges, split by the cut: both lists are sorted and disjoint.
        let mut c = 0;
        for &(s, e, h) in &self.ranges {
            while c < cut.hidden.len() && cut.hidden[c].end <= s {
                c += 1;
            }
            let mut at = s;
            let mut k = c;
            while at < e && k < cut.hidden.len() && cut.hidden[k].start < e {
                let r = &cut.hidden[k];
                if r.start > at {
                    out.push((at, r.start, h));
                }
                let end = r.end.min(e);
                out.push((r.start.max(at), end, true));
                at = end;
                if r.end <= e {
                    k += 1;
                } else {
                    break;
                }
            }
            if at < e {
                out.push((at, e, h));
            }
        }
        // The cut's bytes no range holds.
        let mut i = 0;
        for r in &cut.hidden {
            let mut at = r.start;
            while i < self.ranges.len() && self.ranges[i].1 <= at {
                i += 1;
            }
            let mut j = i;
            while at < r.end {
                match self.ranges.get(j) {
                    Some(&(s, e, _)) if s < r.end => {
                        if s > at {
                            out.push((at, s, true));
                        }
                        at = at.max(e);
                        j += 1;
                    }
                    _ => {
                        out.push((at, r.end, true));
                        at = r.end;
                    }
                }
            }
        }
        out.retain(|&(s, e, _)| s < e);
        out.sort_by_key(|&(s, _, _)| s);
        self.ranges = out;
    }

    /// Whether anything in the byte range `range` (a line's) may be shown.
    ///
    /// A shadow group's mask shows only its own text (#1048), so each group's
    /// pass skips the lines its text is not on. Without that, a paragraph of N
    /// spans with N distinct lists cost N passes over every line: 298 ms at N =
    /// 400 (review of #1063, before [`PaintText`](super::paint_text::PaintText)
    /// collected each line's items once per paint, #1066).
    pub(in crate::paint) fn may_show(&self, range: std::ops::Range<usize>) -> bool {
        self.shown_span
            .is_none_or(|(s, e)| range.start < e && range.end > s)
    }

    /// Whether the cluster starting at layout byte `byte` is hidden.
    ///
    /// A binary search: the ranges are pushed in text order by
    /// `walk_inline_children` (`flat_pos` only grows) and never overlap. A
    /// linear scan made a paint of one IFC quadratic in its spans (PR #844
    /// review, F2: 2000 spans, one hidden, 596 -> 1780 ms).
    /// Whether every byte of `range` is shown and lies in one recorded
    /// range: the whole of a glyph run a fragment's mask holds, measured
    /// without a walk of its clusters.
    pub(in crate::paint) fn shows_all(&self, range: std::ops::Range<usize>) -> bool {
        let i = self.ranges.partition_point(|&(_, e, _)| e <= range.start);
        matches!(self.ranges.get(i), Some(&(s, e, false)) if s <= range.start && range.end <= e)
    }

    pub(in crate::paint) fn hidden_at(&self, byte: usize) -> bool {
        let i = self.ranges.partition_point(|&(_, e, _)| e <= byte);
        match self.ranges.get(i) {
            Some(&(s, _, h)) if s <= byte => h,
            _ => self.default_hidden,
        }
    }
}

/// `(line index, x)` for each line of `inline_layout` an ellipsis cut hides
/// everything of past `x` in visual order (a cut at the line's right,
/// #1100), sorted by line. By index, not by byte: parley's line and run text
/// ranges wrap past 65,535 bytes (#1862's text).
pub(super) fn ellipsis_line_limits(inline_layout: &crate::node::InlineLayout) -> Vec<(usize, f32)> {
    inline_layout
        .ellipsis
        .as_ref()
        .map_or_else(Vec::new, |cut| {
            cut.marks
                .iter()
                .filter_map(|m| m.hidden_past.map(|x| (m.line, x)))
                .collect()
        })
}

/// The limit of [`ellipsis_line_limits`] for line `line`.
pub(super) fn limit_for_line(limits: &[(usize, f32)], line: usize) -> Option<f32> {
    limits
        .binary_search_by_key(&line, |&(l, _)| l)
        .ok()
        .map(|i| limits[i].1)
}

/// `run`'s clusters in visual order, up to the first that starts past
/// `limit` — everything from there on is hidden by an ellipsis cut, so a
/// paint does not walk it (review of #1860: walking it made a paint of long
/// cut lines grow with the hidden text).
pub(super) fn shown_clusters<'r>(
    run: &'r parley::layout::Run<'r, Brush>,
    limit: Option<f32>,
) -> impl Iterator<Item = parley::layout::Cluster<'r, Brush>> + 'r {
    let mut x = match limit {
        Some(_) => run
            .visual_clusters()
            .next()
            .and_then(|c| crate::float_wrap::cluster_x(&c))
            .unwrap_or(0.0),
        None => 0.0,
    };
    run.visual_clusters().take_while(move |c| {
        let x0 = x;
        x += c.advance();
        limit.is_none_or(|l| x0 <= l)
    })
}

/// The **visual** x extents, in unscaled layout px, of the clusters of `line`
/// whose text lies in the byte range `start..end` — one `(x0, x1)` per stretch
/// that is contiguous on screen, left to right.
///
/// A byte range is contiguous in *logical* order only. In right-to-left text its
/// first cluster is the rightmost, so reading x0 off the first cluster and x1 off
/// the last gives `x1 <= x0` and no wave at all; in mixed-direction text the
/// range can be split across runs laid out in the other order, so the two ends
/// span too little (review of #836, finding 5). Walking each run's clusters in
/// visual order and merging what touches answers both.
pub(super) fn visual_segments(
    line: &parley::layout::Line<'_, Brush>,
    start: usize,
    end: usize,
    mask: Option<&TextMask>,
) -> Vec<(f32, f32)> {
    let mut segments: Vec<(f32, f32)> = Vec::new();
    for run in line.runs() {
        let range = run.text_range();
        if range.end <= start || range.start >= end {
            continue;
        }
        // One O(line) offset lookup per run, then accumulate: `visual_offset`
        // per cluster would make a long line quadratic.
        let Some(mut x) = run
            .visual_clusters()
            .next()
            .and_then(|c| crate::float_wrap::cluster_x(&c))
        else {
            continue;
        };
        for cluster in run.visual_clusters() {
            let text = cluster.text_range();
            let advance = cluster.advance();
            // A hidden cluster takes no wave (#829); the stretch breaks there.
            if text.start < end
                && text.end > start
                && !mask.is_some_and(|m| m.hidden_at(text.start))
            {
                match segments.last_mut() {
                    Some(last) if (last.1 - x).abs() < 0.01 => last.1 = x + advance,
                    _ => segments.push((x, x + advance)),
                }
            }
            x += advance;
        }
    }
    segments.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut merged: Vec<(f32, f32)> = Vec::with_capacity(segments.len());
    for (x0, x1) in segments {
        match merged.last_mut() {
            Some(last) if x0 <= last.1 + 0.01 => last.1 = last.1.max(x1),
            _ => merged.push((x0, x1)),
        }
    }
    merged.retain(|&(x0, x1)| x1 > x0);
    merged
}
