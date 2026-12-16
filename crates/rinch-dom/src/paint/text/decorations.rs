//! Wavy underlines, and the marks (spelling squiggles) drawn under a layout's
//! text.

use peniko::Brush;
use peniko::kurbo::{Affine, Stroke};

use super::mask::{TextMask, visual_segments};
use crate::node::NodeTree;
use crate::paint::painter::Painter;

/// Paint the wavy underlines recorded as [`InlineDecorationSpan`]s.
///
/// Parley's decoration styles are a straight line of a given brush, offset and
/// size — there is no wavy variant — so `text-decoration-style: wavy` is carried
/// out of the cascade as a byte range (see
/// `RinchDocument::push_inline_spans`) and drawn here as a zigzag under the
/// run, the same way an inline background is drawn as a rectangle under one.
///
/// The wave is a polyline rather than a curve: at a ~1px amplitude over a ~5px
/// period the difference is below a pixel, and a polyline costs no curve
/// flattening in the software painter, where this runs on every repaint of a
/// document with squiggles in it. Geometry is in the same **scaled** space
/// [`render_text`](super::paint_text::render_text) draws glyphs in, so the
/// underline tracks the text on a HiDPI display.
///
/// `mask` cuts the wave under hidden text cluster by cluster, as
/// [`render_text`](super::paint_text::render_text) cuts the straight underline
/// under hidden glyphs (#829).
///
/// `brush` says whose colour the wave takes: each span's own element's, read
/// from the tree as it is now (#679), or one brush for all of them — a
/// `text-shadow` pass draws the wave in the shadow's colour (#981).
///
/// [`InlineDecorationSpan`]: crate::node::InlineDecorationSpan
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_wavy_decorations(
    painter: &mut dyn Painter,
    parent_x: f64,
    parent_y: f64,
    inline_layout: &crate::node::InlineLayout,
    css_transform: Affine,
    scale: f64,
    mask: Option<&TextMask>,
    brush: WavyBrush<'_>,
) {
    use peniko::kurbo::BezPath;

    let sf = scale as f32;
    let layout = &inline_layout.layout;
    let transform = css_transform * Affine::translate((parent_x, parent_y));

    for span in &inline_layout.decoration_spans {
        let brush = match brush {
            WavyBrush::All(brush) => brush.clone(),
            WavyBrush::Live(tree) => Brush::Solid(
                tree.get(span.owner)
                    .map(|o| crate::ifc::wavy_underline_color(&o.computed_style))
                    .unwrap_or(span.color),
            ),
        };
        for line in layout.lines() {
            let line_range = line.text_range();
            if line_range.end <= span.start
                || line_range.start >= span.end
                || mask.is_some_and(|m| !m.may_show(line_range.clone()))
            {
                continue;
            }
            let start = span.start.max(line_range.start);
            let end = span.end.min(line_range.end);
            let segments = visual_segments(&line, start, end, mask);
            if segments.is_empty() {
                continue;
            }
            let (mid, amp) = wavy_wave(&line, scale);
            let half = (PERIOD * scale) / 2.0;
            // Moved with its text by a relative inline element (#1425).
            let (mdx, mdy) = inline_layout.relative_offset_at(start);
            let mid = mid + (mdy * sf) as f64;

            let mut path = BezPath::new();
            for (x0, x1) in segments {
                let (x0, x1) = (((x0 + mdx) * sf) as f64, ((x1 + mdx) * sf) as f64);
                push_wave(&mut path, x0, x1, mid, amp, half);
            }
            painter.stroke(
                &Stroke::new(THICKNESS * scale),
                transform,
                &brush,
                &path.into(),
            );
        }
    }
}

/// One zigzag from `x0` to `x1` about `mid`, `amp` either side, a half
/// period `half` per stroke.
fn push_wave(path: &mut peniko::kurbo::BezPath, x0: f64, x1: f64, mid: f64, amp: f64, half: f64) {
    path.move_to((x0, mid + amp));
    let mut x = x0;
    let mut up = true;
    while x < x1 {
        x = (x + half).min(x1);
        path.line_to((x, if up { mid - amp } else { mid + amp }));
        up = !up;
    }
}

/// How a text control draws its spelling marks (#2862): the
/// `--rinch-spellcheck-style` custom property, `wavy` unless it says `solid`
/// or `none`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MarkLine {
    Wavy,
    Solid,
}

/// Paint a spelling mark under bytes `start..end` of `layout` (a text
/// control's [`crate::form_control::field_text_layout`], whose geometry is
/// already device px), its origin at `(x, y)`: the wave
/// [`paint_wavy_decorations`] draws for `text-decoration-style: wavy`, at the
/// same place under each line, or a straight line of its thickness. Line `i`
/// is drawn `line_dy[i]` device px below where the layout puts it, where
/// paint moved the control's lines (#3800).
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_layout_mark(
    painter: &mut dyn Painter,
    layout: &parley::layout::Layout<Brush>,
    x: f64,
    y: f64,
    transform: Affine,
    start: usize,
    end: usize,
    brush: &Brush,
    scale: f64,
    line_kind: MarkLine,
    line_dy: Option<&[f64]>,
) {
    use peniko::kurbo::BezPath;
    let transform = transform * Affine::translate((x, y));
    for (index, line) in layout.lines().enumerate() {
        let line_range = line.text_range();
        if line_range.end <= start || line_range.start >= end {
            continue;
        }
        let segments = visual_segments(
            &line,
            start.max(line_range.start),
            end.min(line_range.end),
            None,
        );
        if segments.is_empty() {
            continue;
        }
        // The layout is device px already: its metrics take no scale, the
        // wave's size does.
        let (mid, amp) = wavy_wave_in(&line, 1.0, scale);
        // A text control's line drawn off the layout's place (#3800).
        let mid = mid + line_dy.and_then(|d| d.get(index)).copied().unwrap_or(0.0);
        let mut path = BezPath::new();
        for (x0, x1) in segments {
            let (x0, x1) = (x0 as f64, x1 as f64);
            match line_kind {
                MarkLine::Wavy => push_wave(&mut path, x0, x1, mid, amp, (PERIOD * scale) / 2.0),
                MarkLine::Solid => {
                    path.move_to((x0, mid));
                    path.line_to((x1, mid));
                }
            }
        }
        painter.stroke(
            &Stroke::new(THICKNESS * scale),
            transform,
            brush,
            &path.into(),
        );
    }
}

// A wavy underline's geometry, in CSS px scaled with everything else.
const PERIOD: f64 = 5.0;
const AMPLITUDE: f64 = 1.0;
pub(super) const THICKNESS: f64 = 1.0;

/// Where [`paint_wavy_decorations`] draws a line's wave: its centre line and
/// its amplitude, in device px relative to the content origin. The stroke
/// reaches `amp` and half a [`THICKNESS`] either side of the centre.
pub(super) fn wavy_wave(line: &parley::layout::Line<'_, Brush>, scale: f64) -> (f64, f64) {
    wavy_wave_in(line, scale, scale)
}

/// [`wavy_wave`] for a layout whose metrics are scaled by `metric_scale`
/// and a wave sized by `scale` (a text control's layout is shaped at the
/// device size, so its metrics take 1).
fn wavy_wave_in(
    line: &parley::layout::Line<'_, Brush>,
    metric_scale: f64,
    scale: f64,
) -> (f64, f64) {
    let sf = metric_scale as f32;
    let metrics = line.metrics();
    let baseline = (metrics.baseline * sf) as f64;
    // Parley's `underline_offset` is measured **up** from the baseline (the
    // sign `render_text` subtracts with), and is per-run, so take it from the
    // line's first run and fall back to a fraction of the descent for a line
    // that somehow has none.
    let offset = line
        .runs()
        .next()
        .map(|r| r.font_metrics().underline_offset)
        .unwrap_or(-crate::ifc::line_descent(metrics) * 0.4);
    // Sit the *top* of the wave where a straight underline would be, so a
    // squiggle never rides up into the glyphs.
    let mid = baseline - (offset * sf) as f64 + AMPLITUDE * scale;
    (mid, AMPLITUDE * scale)
}

/// The colour [`paint_wavy_decorations`] draws in.
#[derive(Clone, Copy)]
pub(super) enum WavyBrush<'a> {
    /// Each span in its own element's current colour.
    Live(&'a NodeTree),
    /// Every span in this brush.
    All(&'a Brush),
}
