use peniko::color::{AlphaColor, Srgb};

/// Which of the four sides is being painted. `top_left()` is the one bit
/// every formula below keys on: CSS always darkens top/left and lightens
/// bottom/right for `inset` (the reverse for `outset`), regardless of box
/// size or which side physically touches the content box.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

impl Side {
    fn top_left(self) -> bool {
        matches!(self, Side::Top | Side::Left)
    }
}

/// `nextafterf(256.0f, 0.0f)` — the largest `f32` strictly below 256,
/// used by Chromium's `QuantizeTo8Bit` so that a component of exactly
/// 1.0 quantizes to 255 rather than overflowing to 256.
fn quantize_scale() -> f32 {
    f32::from_bits(256.0f32.to_bits() - 1)
}

/// Chromium's `QuantizeTo8Bit`: round a `[0, 1]` component to the nearest
/// representable 8-bit sRGB value, expressed back as a `[0, 1]` float.
fn quantize_to_8bit(v: f32) -> f32 {
    ((v * quantize_scale()) as i32) as f32 / 255.0
}

/// `color_utils::Linearize` (sRGB -> linear), the IEC 61966-2-1 transfer
/// function with the 0.04045 breakpoint color_utils.cc uses (not the
/// 0.03928 the W3C formula's text uses — see that file's own comment).
fn linearize(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// `color_utils::GetRelativeLuminance4f`.
fn relative_luminance(c: AlphaColor<Srgb>) -> f32 {
    let [r, g, b, _] = c.components;
    0.2126 * linearize(r) + 0.7152 * linearize(g) + 0.0722 * linearize(b)
}

/// `blink::Color::Light()`.
fn light(c: AlphaColor<Srgb>) -> AlphaColor<Srgb> {
    let [r, g, b, a] = c.components;
    // Hardcoded fast path for opaque black, matching Chromium exactly.
    if r == 0.0 && g == 0.0 && b == 0.0 && a == 1.0 {
        return AlphaColor::new([84.0 / 255.0, 84.0 / 255.0, 84.0 / 255.0, 1.0]);
    }
    let v = r.max(g).max(b);
    if v == 0.0 {
        // Lightened black, alpha preserved.
        return AlphaColor::new([84.0 / 255.0, 84.0 / 255.0, 84.0 / 255.0, a]);
    }
    let multiplier = (v + 0.33).min(1.0) / v;
    AlphaColor::new([
        quantize_to_8bit(r * multiplier),
        quantize_to_8bit(g * multiplier),
        quantize_to_8bit(b * multiplier),
        a,
    ])
}

/// `blink::Color::Dark()`.
fn dark(c: AlphaColor<Srgb>) -> AlphaColor<Srgb> {
    let [r, g, b, a] = c.components;
    if r == 1.0 && g == 1.0 && b == 1.0 && a == 1.0 {
        return AlphaColor::new([171.0 / 255.0, 171.0 / 255.0, 171.0 / 255.0, 1.0]);
    }
    let v = r.max(g).max(b);
    let multiplier = if v == 0.0 {
        0.0
    } else {
        (v - 0.33).max(0.0) / v
    };
    AlphaColor::new([
        quantize_to_8bit(r * multiplier),
        quantize_to_8bit(g * multiplier),
        quantize_to_8bit(b * multiplier),
        a,
    ])
}

/// Luminance of `rgb(32, 32, 32)` — very dark colours get extra contrast
/// instead of darkening further into near-invisibility.
const BASE_DARK_LUMINANCE: f32 = 0.014443844;
/// Luminance of `rgb(235, 235, 235)` — very light colours are left alone
/// on their light side rather than clipped to white.
const BASE_LIGHT_LUMINANCE: f32 = 0.83077;

/// `blink::CalculateInsetOutsetColor`. `is_darken` is this side/half's own
/// `DarkenBoxSide` bit — true for the shadow side, false for the
/// highlight side.
fn inset_outset_color(is_darken: bool, color: AlphaColor<Srgb>) -> AlphaColor<Srgb> {
    let luminance = relative_luminance(color);
    if luminance <= BASE_DARK_LUMINANCE {
        return if is_darken {
            light(color)
        } else {
            light(light(color))
        };
    }
    if is_darken {
        return dark(color);
    }
    if luminance > BASE_LIGHT_LUMINANCE {
        color
    } else {
        light(color)
    }
}

/// The whole-edge colour for `border-style: inset` or `outset`.
pub(super) fn inset_or_outset(
    inset: bool,
    side: Side,
    color: AlphaColor<Srgb>,
) -> AlphaColor<Srgb> {
    // `DarkenBoxSide`: top/left darkens under `inset`, and the opposite
    // sides darken under `outset`.
    let darken = side.top_left() == inset;
    inset_outset_color(darken, color)
}

/// The `(outer, inner)` half-colours for `border-style: groove` or
/// `ridge`, where "outer" is the half nearer the box's own outer edge
/// and "inner" is the half nearer the padding/content box.
///
/// `groove`'s outer half takes `inset`'s shading and its inner half
/// takes `outset`'s (the reverse for `ridge`) — Chromium's
/// `DrawRidgeOrGrooveBoxSide` does this by literally recursing into the
/// solid-edge painter with `style` swapped to `Inset`/`Outset` per half;
/// this is that recursion collapsed to the two colours it produces.
pub(super) fn groove_or_ridge(
    groove: bool,
    side: Side,
    color: AlphaColor<Srgb>,
) -> (AlphaColor<Srgb>, AlphaColor<Srgb>) {
    let outer = inset_or_outset(groove, side, color);
    let inner = inset_or_outset(!groove, side, color);
    (outer, inner)
}
