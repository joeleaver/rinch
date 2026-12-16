//! The measure answer of a replaced box: its content-box size from its
//! natural size, ratio and the sizes it is given.

use super::{DEFAULT_OBJECT_SIZE, image_natural_size};
use crate::computed_style::UsedRatio;
use crate::node::NodeContext;
use taffy::{MaybeResolve, ResolveOrZero};

/// The measure answer for [`NodeContext::Replaced`]: the **content-box** size
/// of a replaced element with natural size `natural` and aspect ratio `ratio`
/// (width / height, [`AspectRatioValue::used_ratio`](crate::computed_style::AspectRatioValue::used_ratio): the natural one unless
/// `aspect-ratio` declares one without `auto`, #1286; an unloaded image with a
/// mapped or declared ratio has one and a `(0, 0)` natural size; a `<ratio>`
/// without `auto` relates the `box-sizing` box's sizes, any other the content
/// box's), shared by the root compute and the atomic-inline
/// sizer. Taffy adds the padding and border, and keeps any dimension it
/// already knows.
///
/// Whether a box with measure context `context` takes its `auto` width from
/// a natural width, as a replaced element does (CSS 2.1 §10.3.2): a canvas,
/// video, iframe, `<svg>` or `<img>` whose natural width
/// ([`default_sized`](super::default_sized)) is not [`SVG_FILL_WIDTH`](super::SVG_FILL_WIDTH). Not an `<svg>` or SVG file
/// with only a ratio, which fills its containing block less its margins
/// (Chrome 157), nor an inline alt placeholder with no picture, an
/// inline-block of its alt text (#2309).
pub(crate) fn has_natural_width(context: Option<&NodeContext>) -> bool {
    match context {
        Some(NodeContext::Replaced(m)) => m.width.is_finite(),
        Some(NodeContext::Image(image)) => {
            !(image.natural.is_none() && image.alt.as_ref().is_some_and(|alt| alt.inline))
                && image_natural_size(image.natural, image.aspect)
                    .0
                    .0
                    .is_finite()
        }
        _ => false,
    }
}

/// A dimension known from `known` (Taffy's, border-box) or, when `inherent`,
/// from the style's `width`/`height` gives the other through the ratio — its
/// value **after** its own axis's `min-*`/`max-*` clamp, so `width: 100%;
/// max-width: 100px` in 300px is 100x75 for a 4:3 image, not 100x225; with
/// neither known the natural size is constrained by `min-*`/`max-*` as CSS
/// 2.1 §10.4's table does, the ratio carrying one axis's clamp to the other
/// (`max-width: 100px` gives a canvas 100x50, where Taffy's own clamp would
/// leave it 100x150). Percentages resolve against `parent`, a percentage
/// against an indefinite size being `auto`.
pub(crate) fn measure(
    natural: (f32, f32),
    ratio: Option<UsedRatio>,
    known: taffy::Size<Option<f32>>,
    style: &taffy::Style,
    parent: taffy::Size<Option<f32>>,
    inherent: bool,
) -> taffy::Size<f32> {
    let calc = |_: *const (), _: f32| 0.0;
    let pb = (style.padding.resolve_or_zero(parent.width, calc)
        + style.border.resolve_or_zero(parent.width, calc))
    .sum_axes();
    let border_box = style.box_sizing == taffy::BoxSizing::BorderBox;
    // A style length to a content-box length.
    let content = |v: f32, pb: f32| if border_box { (v - pb).max(0.0) } else { v };

    let (mut w, mut h) = (
        known.width.map(|v| (v - pb.width).max(0.0)),
        known.height.map(|v| (v - pb.height).max(0.0)),
    );
    if inherent {
        let size = style.size.maybe_resolve(parent, calc);
        w = w.or(size.width.map(|v| content(v, pb.width)));
        h = h.or(size.height.map(|v| content(v, pb.height)));
    }
    // The box's own `min-*`/`max-*` constrain its size in either mode: a
    // flex item's or an absolutely positioned box's content size (Taffy's
    // `ContentSize`, which leaves the clamps to the algorithm) is still the
    // natural size through CSS 2.1 §10.4's table, the ratio carrying one
    // axis's clamp to the other. Taffy clamps only the axis it is told
    // about, and knows no ratio: a `max-width: 100%` picture in a column
    // flex box or absolutely positioned kept its natural height (#2700).
    let (min, max) = {
        let min = style.min_size.maybe_resolve(parent, calc);
        let max = style.max_size.maybe_resolve(parent, calc);
        (
            taffy::Size {
                width: min.width.map(|v| content(v, pb.width)),
                height: min.height.map(|v| content(v, pb.height)),
            },
            taffy::Size {
                width: max.width.map(|v| content(v, pb.width)),
                height: max.height.map(|v| content(v, pb.height)),
            },
        )
    };
    let clamp = |v: f32, lo: Option<f32>, hi: Option<f32>| {
        let v = hi.map_or(v, |hi| v.min(hi));
        lo.map_or(v, |lo| v.max(lo))
    };
    let clamp_w = |v: f32| clamp(v, min.width, max.width);
    let clamp_h = |v: f32| clamp(v, min.height, max.height);

    let (nw, nh) = natural;
    // An `<svg>` with a ratio and no natural size fills its containing
    // block's width ([`SVG_FILL_WIDTH`]).
    let nw = if nw.is_infinite() {
        parent
            .width
            .map_or(DEFAULT_OBJECT_SIZE.0, |p| (p - pb.width).max(0.0))
    } else {
        nw
    };
    let (width, height) = if let Some(UsedRatio {
        value: r,
        box_sizing_box,
    }) = ratio
    {
        // A `<ratio>` without `auto` relates sizes of the `box-sizing` box
        // (css-sizing-4 §2), which with `border-box` is the content box grown
        // by `pb`; a natural ratio, or `auto <ratio>`'s, the content box's.
        let (ox, oy) = if box_sizing_box && border_box {
            (pb.width, pb.height)
        } else {
            (0.0, 0.0)
        };
        let h_of = |w: f32| ((w + ox) / r - oy).max(0.0);
        let w_of = |h: f32| ((h + oy) * r - ox).max(0.0);
        match (w, h) {
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) => (w, clamp_h(h_of(clamp_w(w)))),
            (None, Some(h)) => (clamp_w(w_of(clamp_h(h))), h),
            (None, None) => {
                let w = clamp_w(nw);
                let h = h_of(w);
                let hc = clamp_h(h);
                if hc != h {
                    (clamp_w(w_of(hc)), hc)
                } else {
                    (w, h)
                }
            }
        }
    } else {
        (
            w.unwrap_or_else(|| clamp_w(nw)),
            h.unwrap_or_else(|| clamp_h(nh)),
        )
    };
    taffy::Size { width, height }
}
