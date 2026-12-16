//! The kernel of copies: the Vello-only build's blurred shadow.

use peniko::Brush;
use peniko::color::{AlphaColor, Srgb};
use peniko::kurbo::{Affine, Rect};

use super::extent::text_extent;
use super::{TAP_GLYPH_BUDGET, TAP_GLYPHS, TAP_GLYPHS_PER_SHADOW};
use crate::paint::painter::{BlendMode, PaintShape, Painter};
use crate::paint::text::{PaintText, TextMask, draw_shadow_copy};

/// Draw the shadow as a small Gaussian kernel of copies — each in a
/// [`BlendMode::Plus`] layer at its weight, inside one isolated layer at the
/// shadow colour's alpha. The kernel is the full one, a 5-tap cross or none,
/// by the shadow's own glyph count against [`TAP_GLYPHS_PER_SHADOW`]; past
/// the per-paint crash guard [`TAP_GLYPH_BUDGET`] a shadow is drawn once,
/// unblurred.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_tapped(
    painter: &mut dyn Painter,
    text: &PaintText<'_>,
    x: f64,
    y: f64,
    color: AlphaColor<Srgb>,
    sigma: f64,
    css_transform: Affine,
    scale: f64,
    mask: Option<&TextMask>,
    wavy: Option<&crate::node::InlineLayout>,
) {
    // The kernel is a function of this shadow alone: the full kernel, a
    // cross, or none, by how many glyph copies each would draw.
    let glyphs = text.glyph_count().max(1);
    let full = shadow_kernel(sigma, false);
    let kernel = if glyphs * full.len() <= TAP_GLYPHS_PER_SHADOW {
        full
    } else {
        let cross = shadow_kernel(sigma, true);
        if glyphs * cross.len() <= TAP_GLYPHS_PER_SHADOW {
            cross
        } else {
            vec![(0.0, 0.0, 1.0)]
        }
    };
    let copies = glyphs * kernel.len();
    let within_budget = TAP_GLYPHS.with(|t| {
        let used = t.get() + copies;
        (used <= TAP_GLYPH_BUDGET).then(|| t.set(used)).is_some()
    });
    if kernel.len() <= 1 || !within_budget {
        let brush = Brush::Solid(color);
        draw_shadow_copy(
            painter,
            text,
            x,
            y,
            &brush,
            css_transform,
            scale,
            mask,
            wavy,
        );
        return;
    }

    // Everything a copy can draw, grown by the kernel's reach, in the
    // painter's space. Vello clips a layer to its bounds.
    let ext = text_extent(text, scale, mask, wavy);
    let reach = 3.0 * sigma;
    let bounds = PaintShape::Rect(Rect::new(
        x + ext.x0 - reach,
        y + ext.y0 - reach,
        x + ext.x1 + reach,
        y + ext.y1 + reach,
    ));
    let opaque = Brush::Solid(color.with_alpha(1.0));
    painter.push_isolated_layer(color.components[3], css_transform, &bounds);
    for &(dx, dy, weight) in &kernel {
        painter.push_layer(BlendMode::Plus, weight, css_transform, &bounds);
        draw_shadow_copy(
            painter,
            text,
            x + dx,
            y + dy,
            &opaque,
            css_transform,
            scale,
            mask,
            wavy,
        );
        painter.pop_layer();
    }
    painter.pop_layer();
}

/// The taps of a Gaussian of standard deviation `sigma` (physical px):
/// `(dx, dy, weight)` on a grid of at most 5 x 5 points out to `3 sigma`,
/// kept inside the disc — 13 taps at most. The step is `1.5 sigma`, or one
/// pixel for a small blur. The weights are quantised to multiples of 1/255
/// (the unit a layer's opacity reaches an 8-bit surface in) and sum to
/// exactly 1, so a solid interior stays solid; a tap whose weight rounds to
/// nothing is dropped, and what rounding leaves over goes to the centre.
///
/// `cross` keeps only the centre and the four taps one step out along the
/// axes (5 taps), for a shadow too long for the full kernel.
///
/// A `sigma` below a quarter pixel gives the single tap `(0, 0, 1.0)`.
pub(super) fn shadow_kernel(sigma: f64, cross: bool) -> Vec<(f64, f64, f32)> {
    if sigma.is_nan() || sigma < 0.25 || !sigma.is_finite() {
        return vec![(0.0, 0.0, 1.0)];
    }
    let radius = 3.0 * sigma;
    let step = (radius / 2.0).max(1.0);
    let n = ((radius / step).floor() as i32).min(if cross { 1 } else { 2 });
    let mut taps: Vec<(f64, f64, f64)> = Vec::new();
    for j in -n..=n {
        for i in -n..=n {
            if cross && i != 0 && j != 0 {
                continue;
            }
            let (dx, dy) = (i as f64 * step, j as f64 * step);
            let d2 = dx * dx + dy * dy;
            if d2 <= radius * radius + 1e-9 {
                taps.push((dx, dy, (-d2 / (2.0 * sigma * sigma)).exp()));
            }
        }
    }
    let total: f64 = taps.iter().map(|t| t.2).sum();
    let mut units: Vec<i64> = taps
        .iter()
        .map(|t| (t.2 / total * 255.0).round() as i64)
        .collect();
    let centre = taps
        .iter()
        .position(|t| t.0 == 0.0 && t.1 == 0.0)
        .expect("the grid holds its centre");
    let left_over = 255 - units.iter().sum::<i64>();
    units[centre] = (units[centre] + left_over).max(1);
    taps.iter()
        .zip(units)
        .filter(|&(_, u)| u > 0)
        .map(|(t, u)| (t.0, t.1, u as f32 / 255.0))
        .collect()
}
