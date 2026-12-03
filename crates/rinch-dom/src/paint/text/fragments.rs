//! The `text-shadow` lists an IFC's text casts: one group and the mask that keeps
//! its passes to the text casting it, or fragments in paint order.

use peniko::color::{AlphaColor, Srgb};
use peniko::kurbo::{Rect, Vec2};

use super::layered::InlineScope;
use super::mask::TextMask;
use super::{is_hidden, range_element};
use crate::computed_style::TextShadowValue;
use crate::node::NodeTree;

/// One `text-shadow` list an IFC's text casts, and the mask that keeps its
/// passes to the text that casts it (#1048).
///
/// `text-shadow` is inherited, so a run casts its own element's list — the
/// IFC root's unless an inline element on the way down declared another
/// (`none` included). Like `visibility` ([`TextMask`]), that is per element
/// and not per Parley run: text that differs only in its shadow shares one
/// glyph run, so the mask is made glyph by glyph. A group's mask also hides
/// what the visibility mask hides.
pub(super) struct ShadowGroup<'a> {
    pub(super) shadows: &'a [TextShadowValue],
    pub(super) mask: TextMask,
}

impl<'a> ShadowGroup<'a> {
    /// The non-empty lists `inline_layout`'s text casts, in the order their
    /// text first appears; `None` when every run casts `root_shadows` — the
    /// fast path, drawn exactly as before per-run shadows were consulted.
    /// Bytes no range covers cast the root's list. The "…" of a
    /// `text-overflow: ellipsis` cut is drawn apart and casts the root's
    /// list too (#1065, #1100).
    pub(super) fn for_ifc(
        tree: &'a NodeTree,
        inline_layout: &crate::node::InlineLayout,
        root_shadows: &'a [TextShadowValue],
        root_hidden: bool,
        scope: InlineScope<'_>,
    ) -> Option<Vec<Self>> {
        // Asked of every IFC on every paint: answer the common case without
        // allocating, and without walking the runs at all while no inline
        // element has ever cast a list of its own.
        if !tree.paint_features.inline_text_shadows
            || inline_layout
                .text_ranges
                .iter()
                .filter(|r| !r.is_br)
                .all(|r| {
                    range_element(tree, r)
                        .is_none_or(|e| e.computed_style.text_shadow.as_slice() == root_shadows)
                })
        {
            return None;
        }
        let ranges: Vec<(usize, usize, bool, &'a [TextShadowValue])> = inline_layout
            .text_ranges
            .iter()
            .filter(|r| !r.is_br)
            .map(|r| {
                let el = range_element(tree, r);
                (
                    r.flat_start,
                    r.flat_end,
                    el.map(is_hidden).unwrap_or(root_hidden) || !scope.shows(tree, r.node_id),
                    el.map_or(root_shadows, |e| e.computed_style.text_shadow.as_slice()),
                )
            })
            .collect();
        let mut lists: Vec<&'a [TextShadowValue]> = Vec::new();
        for list in ranges
            .iter()
            .map(|&(_, _, _, s)| s)
            .chain(std::iter::once(root_shadows))
        {
            if !list.is_empty() && !lists.contains(&list) {
                lists.push(list);
            }
        }
        Some(
            lists
                .into_iter()
                .map(|list| {
                    let mut mask_ranges: Vec<(usize, usize, bool)> = ranges
                        .iter()
                        .map(|&(s, e, hidden, shadows)| (s, e, hidden || shadows != list))
                        .collect();
                    mask_ranges.sort_by_key(|&(s, _, _)| s);
                    let default_hidden = root_hidden || root_shadows != list;
                    // Uncovered bytes shown: no narrower span to promise.
                    let shown_span = default_hidden.then(|| {
                        mask_ranges
                            .iter()
                            .filter(|&&(_, _, hidden)| !hidden)
                            .fold((usize::MAX, 0), |(s, e), &(rs, re, _)| {
                                (s.min(rs), e.max(re))
                            })
                    });
                    let mut mask = TextMask {
                        ranges: mask_ranges,
                        default_hidden,
                        shown_span,
                        limits: Vec::new(),
                    };
                    mask.cut(inline_layout);
                    Self {
                        shadows: list,
                        mask,
                    }
                })
                .collect(),
        )
    }
}

/// One text fragment — one text node's stretch of one line — with the
/// `text-shadow` list it casts and a mask that shows only its own text
/// (#1060).
///
/// Chrome paints an inline formatting context fragment by fragment, each
/// one's shadows and then its text, so a later fragment's shadow reaching back
/// is drawn over earlier text: a span's, and one line's over the line above
/// (Chrome 155, measured). Within one fragment every shadow is under the text.
/// Chrome also splits a fragment at a bidi boundary and orders a line's
/// fragments visually; these fragments do neither (#1675).
/// The one-pass order — every shadow, then all of the text — is kept unless a
/// later fragment's shadow can change a pixel of an earlier fragment's ink
/// (text or decorations), or (with shadows of more than one colour) of its
/// shadows, by more than [`crate::paint::text_shadow::ORDER_TOLERANCE_LEVELS`]. That
/// is about order only: the one-pass path blurs a list's fragments as one
/// mask, so where adjacent blurs overlap it differs from the per-fragment
/// composite by up to about 10 levels either way (as on main);
/// only then are the fragments drawn one by one, which costs a shadow pass
/// and a text pass per fragment (a glyph run two fragments share is drawn in
/// two calls, and a blurred shadow is a mask per fragment, as wide as the
/// fragment).
pub(super) struct TextFragment<'a> {
    pub(super) shadows: &'a [TextShadowValue],
    pub(super) mask: TextMask,
}

/// How many fragment pairs [`TextFragment::in_paint_order`] compares before
/// it stops looking and draws fragment by fragment, which is always right.
const FRAGMENT_PAIR_BUDGET: usize = 65_536;

/// A text range as [`TextFragment::in_paint_order`] reads it.
struct FragmentRange<'a> {
    start: usize,
    end: usize,
    hidden: bool,
    shadows: &'a [TextShadowValue],
    colour: AlphaColor<Srgb>,
}

/// One shown fragment: its bytes, its list, its text colour and the box of
/// its ink-bearing clusters.
struct Piece<'a> {
    start: usize,
    end: usize,
    shadows: &'a [TextShadowValue],
    colour: AlphaColor<Srgb>,
    /// Whether an underline, line-through or wavy underline is drawn across
    /// it: ink in a colour of its own, so a shadow over it is compared with
    /// every colour.
    decorated: bool,
    text: Option<Rect>,
}

/// [`crate::paint::text_shadow::visible_reach`] by `(blur, alpha)`, for one
/// [`TextFragment::in_paint_order`]: a page holds few distinct shadows and
/// colours, and the reach is a root search.
#[derive(Default)]
struct ReachMemo(std::cell::RefCell<Vec<(u64, u32, f64)>>);

impl ReachMemo {
    fn get(&self, blur: f64, alpha: f32) -> f64 {
        let key = (blur.to_bits(), alpha.to_bits());
        let mut memo = self.0.borrow_mut();
        if let Some(&(_, _, r)) = memo.iter().find(|m| (m.0, m.1) == key) {
            return r;
        }
        let r = crate::paint::text_shadow::visible_reach(blur, alpha);
        if memo.len() < 64 {
            memo.push((key.0, key.1, r));
        }
        r
    }
}

/// The colour a `text-shadow` is drawn in
/// ([`render_text_shadows`](super::passes::render_text_shadows)'s).
fn shadow_colour(s: &TextShadowValue) -> AlphaColor<Srgb> {
    s.color
        .unwrap_or_else(|| AlphaColor::<Srgb>::from_rgba8(0, 0, 0, 255))
}

/// The box within which shadow `s` of text boxed by `text` can change a
/// pixel of something in colour `over` (any colour when `None`) by more than
/// [`crate::paint::text_shadow::ORDER_TOLERANCE_LEVELS`]:
/// moved by its offset, grown by its visible reach. `None` when it can change
/// no pixel of that colour by more than that at all — the shadow painted over a pixel of colour
/// `over` or under it differs by at most its alpha times the colours'
/// largest channel difference.
fn shadow_rect(
    reaches: &ReachMemo,
    s: &TextShadowValue,
    text: Rect,
    over: Option<AlphaColor<Srgb>>,
) -> Option<Rect> {
    let c = shadow_colour(s);
    let diff = over.map_or(1.0, |o| {
        (0..3)
            .map(|k| (c.components[k] - o.components[k]).abs())
            .fold(0.0_f32, f32::max)
    });
    let alpha = c.components[3] * diff;
    if alpha as f64 * 255.0 <= crate::paint::text_shadow::ORDER_TOLERANCE_LEVELS {
        return None;
    }
    let reach = reaches.get(s.blur_radius.max(0.0) as f64, alpha);
    Some((text + Vec2::new(s.offset_x as f64, s.offset_y as f64)).inflate(reach, reach))
}

impl<'a> TextFragment<'a> {
    /// `inline_layout`'s shown text fragments in paint order — lines in order,
    /// each line's fragments in text order — or `None` when the one-pass order
    /// paints the same pixels: no shadow at all, a single fragment, or no
    /// fragment's shadow overlapping an earlier fragment's ink.
    ///
    /// The overlap is decided on boxes: a fragment's text is the advance
    /// extent of its ink-bearing clusters (a space only under a decoration)
    /// by its line's content box, which holds any glyph `vertical-align`
    /// moved (#1357); its shadow is that box moved by each offset and grown by the
    /// reach at which the blur can still change a pixel of the colour under it
    /// by more than the order tolerance ([`shadow_rect`]). Ink past a glyph's advance or below the
    /// descent (an italic overhang) is not in the box, so a
    /// shadow touching only that keeps the one-pass order.
    pub(super) fn in_paint_order(
        tree: &'a NodeTree,
        inline_layout: &crate::node::InlineLayout,
        root_shadows: &'a [TextShadowValue],
        root_hidden: bool,
        root_colour: AlphaColor<Srgb>,
        scope: InlineScope<'_>,
    ) -> Option<Vec<Self>> {
        // Asked of every IFC on every paint: answer the common cases without
        // allocating — no shadow anywhere, or one line holding one text node.
        if root_shadows.is_empty() && !tree.paint_features.inline_text_shadows {
            return None;
        }
        let layout = &inline_layout.layout;
        if layout.len() <= 1
            && inline_layout
                .text_ranges
                .iter()
                .filter(|r| !r.is_br)
                .count()
                <= 1
        {
            return None;
        }
        if root_shadows.is_empty()
            && inline_layout
                .text_ranges
                .iter()
                .filter(|r| !r.is_br)
                .all(|r| {
                    range_element(tree, r).is_none_or(|e| e.computed_style.text_shadow.is_empty())
                })
        {
            return None;
        }
        let mut ranges: Vec<FragmentRange<'a>> = inline_layout
            .text_ranges
            .iter()
            .filter(|r| !r.is_br)
            .map(|r| {
                let el = range_element(tree, r);
                FragmentRange {
                    start: r.flat_start,
                    end: r.flat_end,
                    hidden: el.map(is_hidden).unwrap_or(root_hidden)
                        || !scope.shows(tree, r.node_id),
                    shadows: el.map_or(root_shadows, |e| e.computed_style.text_shadow.as_slice()),
                    colour: crate::ifc::text_color(&tree.nodes, r.node_id),
                }
            })
            .collect();
        ranges.sort_by_key(|r| r.start);

        // Each shown fragment: its byte range, its list, its text box.
        let mut pieces: Vec<Piece<'a>> = Vec::new();
        let styles = layout.styles();
        // A space has ink only through a decoration drawn across it.
        let wavy = !inline_layout.decoration_spans.is_empty();
        let mut next = 0;
        for line in layout.lines() {
            let lr = line.text_range();
            let first = pieces.len();
            while next < ranges.len() && ranges[next].end <= lr.start {
                next += 1;
            }
            let mut push = |start: usize, end: usize, r: &FragmentRange<'a>| {
                if start < end && !r.hidden {
                    pieces.push(Piece {
                        start,
                        end,
                        shadows: r.shadows,
                        colour: r.colour,
                        decorated: false,
                        text: None,
                    });
                }
            };
            let root_range = FragmentRange {
                start: 0,
                end: 0,
                hidden: root_hidden,
                shadows: root_shadows,
                colour: root_colour,
            };
            let (mut at, mut i) = (lr.start, next);
            while at < lr.end {
                match ranges.get(i) {
                    Some(r) if r.start < lr.end => {
                        if r.start > at {
                            push(at, r.start, &root_range);
                        }
                        push(r.start.max(at), r.end.min(lr.end), r);
                        at = r.end.max(at);
                        i += 1;
                    }
                    _ => {
                        push(at, lr.end, &root_range);
                        at = lr.end;
                    }
                }
            }
            // One pass over the line's clusters gives every fragment on it
            // the extent of its ink-bearing clusters: a walk per fragment
            // re-walks a glyph run its fragments share, quadratic in spans
            // on one line.
            let line_pieces = &mut pieces[first..];
            if line_pieces.is_empty() {
                continue;
            }
            let m = line.metrics();
            let (top, bottom) = (
                m.content_block_min_coord as f64,
                m.content_block_max_coord as f64,
            );
            for run in line.runs() {
                let Some(mut x) = run
                    .visual_clusters()
                    .next()
                    .and_then(|c| crate::float_wrap::cluster_x(&c))
                else {
                    continue;
                };
                for cluster in run.visual_clusters() {
                    let byte = cluster.text_range().start;
                    let advance = cluster.advance() as f64;
                    let decorated = (cluster.glyphs().next().is_some()
                        && styles
                            .get(usize::from(cluster.style_index()))
                            .is_some_and(|st| {
                                st.underline.is_some() || st.strikethrough.is_some()
                            }))
                        || (wavy
                            && inline_layout
                                .decoration_spans
                                .iter()
                                .any(|d| d.start <= byte && byte < d.end));
                    let inked = !cluster.is_space_or_nbsp() || decorated;
                    let k = line_pieces.partition_point(|p| p.end <= byte);
                    if inked
                        && let Some(p) = line_pieces.get_mut(k)
                        && p.start <= byte
                    {
                        p.decorated |= decorated;
                        // A glyph `vertical-align` moved (#724) is inside
                        // its line's content box, which grows to hold it
                        // (#1357).
                        let r = Rect::new(x as f64, top, x as f64 + advance, bottom);
                        p.text = Some(p.text.map_or(r, |q| q.union(r)));
                    }
                    x += cluster.advance();
                }
            }
        }
        if pieces.len() <= 1 {
            return None;
        }

        let first = pieces
            .iter()
            .flat_map(|p| p.shadows)
            .next()
            .map(shadow_colour);
        let one_colour = pieces
            .iter()
            .flat_map(|p| p.shadows)
            .all(|s| Some(shadow_colour(s)) == first);
        let overlaps =
            |a: Rect, b: Rect| a.x0.max(b.x0) < a.x1.min(b.x1) && a.y0.max(b.y0) < a.y1.min(b.y1);
        let reaches = ReachMemo::default();
        // The most a fragment's shadows can reach: each one's box at the
        // reach where it can change a pixel of any colour.
        let shadow_max = |p: &Piece<'_>| {
            let text = p.text?;
            p.shadows
                .iter()
                .filter_map(|s| shadow_rect(&reaches, s, text, None))
                .reduce(|a, b| a.union(b))
        };
        let inks: Vec<(Option<Rect>, Option<Rect>)> =
            pieces.iter().map(|p| (p.text, shadow_max(p))).collect();
        // An earlier fragment can be hit only if its ink reaches below the
        // shadow's top: scanning back, stop where no earlier ink does.
        let mut reach_below = Vec::with_capacity(inks.len());
        let mut lowest = f64::NEG_INFINITY;
        for &(text, shadow) in &inks {
            for r in text.into_iter().chain(shadow.filter(|_| !one_colour)) {
                lowest = lowest.max(r.y1);
            }
            reach_below.push(lowest);
        }
        // Whether drawing `later`'s shadows over `earlier` changes a pixel:
        // over its text, the shadow painted over a glyph or under it differs
        // by at most the shadow's coverage times its alpha times the two
        // colours' difference; over its shadows, by the same against that
        // shadow's colour.
        let reaches_back = |later: &Piece<'_>, earlier: &Piece<'_>| {
            let (Some(text), Some(earlier_text)) = (later.text, earlier.text) else {
                return false;
            };
            later.shadows.iter().any(|s| {
                shadow_rect(
                    &reaches,
                    s,
                    text,
                    (!earlier.decorated).then_some(earlier.colour),
                )
                .is_some_and(|r| overlaps(r, earlier_text))
                    || (!one_colour
                        && earlier.shadows.iter().any(|e| {
                            shadow_rect(&reaches, s, text, Some(shadow_colour(e))).is_some_and(
                                |r| {
                                    shadow_rect(&reaches, e, earlier_text, None)
                                        .is_some_and(|er| overlaps(r, er))
                                },
                            )
                        }))
            })
        };
        let mut compared = 0usize;
        let changes_pixels = 'search: {
            for (j, &(_, shadow)) in inks.iter().enumerate() {
                let Some(shadow) = shadow else { continue };
                for i in (0..j).rev() {
                    if reach_below[i] <= shadow.y0 {
                        break;
                    }
                    let (text, earlier_shadow) = inks[i];
                    if !(text.is_some_and(|t| overlaps(shadow, t))
                        || (!one_colour && earlier_shadow.is_some_and(|s| overlaps(shadow, s))))
                    {
                        continue;
                    }
                    compared += 1;
                    if compared > FRAGMENT_PAIR_BUDGET || reaches_back(&pieces[j], &pieces[i]) {
                        break 'search true;
                    }
                }
            }
            false
        };
        changes_pixels.then(|| {
            pieces
                .into_iter()
                .map(|p| {
                    let mut mask = TextMask {
                        ranges: vec![(p.start, p.end, false)],
                        default_hidden: true,
                        shown_span: Some((p.start, p.end)),
                        limits: Vec::new(),
                    };
                    mask.cut(inline_layout);
                    Self {
                        shadows: p.shadows,
                        mask,
                    }
                })
                .collect()
        })
    }
}
