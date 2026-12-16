//! The passes over a text (its shadows, a stroke under its fill, the main pass)
//! and the entry points that draw a text with its shadows.

use peniko::Brush;
use peniko::color::{AlphaColor, Srgb};
use peniko::kurbo::Affine;

use super::decorations::{WavyBrush, paint_wavy_decorations};
use super::draw::draw_text;
use super::mask::TextMask;
use super::paint_text::{PaintText, TextEffects, WeightSynthesisOff, render_text};
use crate::computed_style::{TextPaintValue, TextShadowValue};
use crate::paint::painter::Painter;

/// Which pass over a text [`draw_text`] draws (#2719).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::paint) enum TextPass {
    /// The text itself: filled and outlined as its elements say.
    Main,
    /// A `text-shadow` copy: the glyphs' fill alone, in the pass's brush.
    Shadow,
    /// The mask a `background-clip: text` background is cut by: the fill
    /// and the stroke, in the pass's brush.
    Mask,
    /// The strokes `paint-order` puts under the fill, alone: drawn before
    /// the `text-shadow` passes. Chrome casts a shadow with the fill, so a
    /// shadow covers a stroke drawn before the fill
    /// ([`TextEffects::strokes_first`]).
    StrokesUnder,
    /// [`Self::Main`] less what [`Self::StrokesUnder`] drew.
    OverStrokes,
}

/// The passes that draw a text: `(under, main)`, the first drawn before its
/// `text-shadow`s (#2719). Without a stroke under a fill, the one pass.
pub(super) fn text_passes(text: &PaintText<'_>) -> (Option<TextPass>, TextPass) {
    if text
        .effects
        .as_ref()
        .is_some_and(TextEffects::strokes_first)
    {
        (Some(TextPass::StrokesUnder), TextPass::OverStrokes)
    } else {
        (None, TextPass::Main)
    }
}

/// The band `(top, bottom)` a straight decoration (an underline or a
/// line-through) of `size` covers around the centre line `y`, in the
/// coordinates `transform` maps to the device: at least one device pixel
/// thick, and, where `transform` only translates, a whole number of device
/// rows starting on a row, as Chrome draws it (#2373). A decoration placed
/// at its exact position is otherwise blended over two rows.
pub(in crate::paint) fn decoration_rows(y: f64, size: f64, transform: Affine) -> (f64, f64) {
    let size = size.max(1.0);
    let [a, b, c, d, _, ty] = transform.as_coeffs();
    if (a, b, c, d) != (1.0, 0.0, 0.0, 1.0) {
        return (y - size / 2.0, y + size / 2.0);
    }
    // A shadow pass snaps on the text's grid ([`DECORATION_SNAP_SHIFT`]).
    let ty = ty - DECORATION_SNAP_SHIFT.get();
    let rows = size.round();
    let top = (y + ty - rows / 2.0).round() - ty;
    (top, top + rows)
}

/// One copy of a shadow: [`draw_text`] and the wavy underlines, all in `brush`.
#[allow(clippy::too_many_arguments)]
pub(in crate::paint) fn draw_shadow_copy(
    painter: &mut dyn Painter,
    text: &PaintText<'_>,
    x: f64,
    y: f64,
    brush: &Brush,
    css_transform: Affine,
    scale: f64,
    mask: Option<&TextMask>,
    wavy: Option<&crate::node::InlineLayout>,
) {
    let transform = css_transform * Affine::translate((x, y));
    draw_text(
        painter,
        text,
        transform,
        scale,
        mask,
        Some(brush),
        Some(brush),
        wavy,
        None,
        TextPass::Shadow,
    );
    if let Some(inline_layout) = wavy
        && !inline_layout.decoration_spans.is_empty()
    {
        paint_wavy_decorations(
            painter,
            x,
            y,
            inline_layout,
            css_transform,
            scale,
            mask,
            WavyBrush::All(brush),
        );
    }
}

/// Render text with optional text-shadow effects.
///
/// Draws shadow passes (in reverse order so first shadow renders on top of later ones)
/// at the specified offsets, then draws the normal text on top. `mask` is
/// [`render_text`]'s, applied to every pass. `wavy` is the IFC whose wavy
/// underlines the shadows cast too (#981); the main pass's own wavy
/// underlines are the caller's, drawn after the text. `weight_synthesis` is
/// the element's `font-synthesis-weight` (`false` for `none`, #2296).
#[allow(clippy::too_many_arguments)]
pub(in crate::paint) fn render_text_with_shadow(
    painter: &mut dyn Painter,
    layout: &parley::layout::Layout<Brush>,
    x: f64,
    y: f64,
    text_shadows: &[TextShadowValue],
    css_transform: Affine,
    scale: f64,
    mask: Option<&TextMask>,
    color: Option<AlphaColor<Srgb>>,
    wavy: Option<&crate::node::InlineLayout>,
    weight_synthesis: bool,
) {
    render_painted_text_with_shadow(
        painter,
        layout,
        None,
        x,
        y,
        text_shadows,
        css_transform,
        scale,
        mask,
        color,
        wavy,
        weight_synthesis,
        TextPaintValue::PLAIN,
    );
}

/// [`render_text_with_shadow`] for text filled and outlined as `paint` says
/// (#2719): a text leaf's, in its parent's style. `line_dy` moves each line
/// that far below where the layout puts it, in layout units
/// ([`PaintText::set_line_dy`]): a text control's (#3800).
#[allow(clippy::too_many_arguments)]
pub(in crate::paint) fn render_painted_text_with_shadow(
    painter: &mut dyn Painter,
    layout: &parley::layout::Layout<Brush>,
    line_dy: Option<&[f64]>,
    x: f64,
    y: f64,
    text_shadows: &[TextShadowValue],
    css_transform: Affine,
    scale: f64,
    mask: Option<&TextMask>,
    color: Option<AlphaColor<Srgb>>,
    wavy: Option<&crate::node::InlineLayout>,
    weight_synthesis: bool,
    paint: TextPaintValue,
) {
    let mut text = PaintText::new(layout);
    text.set_line_dy(line_dy);
    text.set_weight_synthesis_off(WeightSynthesisOff::uniform(weight_synthesis));
    text.set_effects(TextEffects::uniform(paint));
    let (under, main) = text_passes(&text);
    let color_brush = color.map(Brush::Solid);
    let pass = |painter: &mut dyn Painter, pass: TextPass| {
        draw_text(
            painter,
            &text,
            css_transform * Affine::translate((x, y)),
            scale,
            mask,
            color_brush.as_ref(),
            None,
            wavy,
            None,
            pass,
        );
    };
    if let Some(under) = under {
        pass(painter, under);
    }
    render_text_shadows(
        painter,
        &text,
        x,
        y,
        text_shadows,
        css_transform,
        scale,
        mask,
        wavy,
    );

    // Render the main text on top
    if main == TextPass::Main {
        render_text(
            painter,
            &text,
            x,
            y,
            css_transform,
            scale,
            mask,
            color,
            wavy,
        );
    } else {
        pass(painter, main);
    }
}

/// The shadow passes of [`render_text_with_shadow`], without the text: every
/// shadow in `text_shadows`, the first on top, each through `mask`.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_text_shadows(
    painter: &mut dyn Painter,
    text: &PaintText<'_>,
    x: f64,
    y: f64,
    text_shadows: &[TextShadowValue],
    css_transform: Affine,
    scale: f64,
    mask: Option<&TextMask>,
    wavy: Option<&crate::node::InlineLayout>,
) {
    // Render shadows in reverse order (first shadow = topmost, drawn last before main text)
    for shadow in text_shadows.iter().rev() {
        let shadow_color = shadow.color.unwrap_or_else(|| {
            AlphaColor::<Srgb>::from_rgba8(0, 0, 0, 255) // default: black
        });
        // The offset and the blur are CSS px and `x`/`y` are physical: scale
        // them like every other length on its way to the painter (#409).
        let sx = x + shadow.offset_x as f64 * scale;
        let sy = y + shadow.offset_y as f64 * scale;
        // A straight decoration's shadow is the text's decoration, snapped
        // where the text's is, moved by the offset (#2373).
        let snap = DECORATION_SNAP_SHIFT.replace(sy - y);
        crate::paint::text_shadow::render_text_shadow_pass(
            painter,
            text,
            sx,
            sy,
            shadow_color,
            shadow.blur_radius.max(0.0) as f64 * scale,
            css_transform,
            scale,
            mask,
            wavy,
        );
        DECORATION_SNAP_SHIFT.set(snap);
    }
}

thread_local! {
    /// How far below the text's own place the pass being drawn is, in device
    /// px: a text shadow's vertical offset while its pass draws, else 0.
    /// [`decoration_rows`] snaps a decoration where the text's own would
    /// snap, so a hard shadow's underline is the text's moved by the offset,
    /// as Chrome draws a shadow of the snapped line (#2373).
    static DECORATION_SNAP_SHIFT: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}
