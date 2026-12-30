//! A native `<input type=range>` as Chrome 159 draws it (#3774): an 8px
//! rounded track across the box, the part before the thumb in the accent
//! colour, and a round thumb where `form_control::range_track` says a
//! pointer finds it. Nothing under `appearance: none`. Every colour and
//! size here is measured in headless Chrome 159; `:hover` changes none.

use peniko::Fill;
use peniko::color::{AlphaColor, Srgb};
use peniko::kurbo::{Affine, Circle, Rect, RoundedRect, Stroke};

use super::painter::{PaintShape, Painter};
use crate::form_control::range_track::{RANGE_THUMB_SIZE, RangeTrack};
use crate::form_control::step::{StepRange, is_range_input};
use crate::node::{Node, NodeTree};

type Color = AlphaColor<Srgb>;

/// The track's height, in CSS px, or the border box's where that is less. It
/// is centred on the border box, and
/// inset [`TRACK_INSET`] from its sides.
const TRACK_HEIGHT: f64 = 8.0;
const TRACK_INSET: f64 = 1.0;
/// How far before the thumb's centre the accent ends, in CSS px.
const FILL_SHORT: f64 = 4.0;
/// Chrome draws the 16px thumb a half pixel inside its square.
const THUMB_RADIUS: f64 = RANGE_THUMB_SIZE as f64 / 2.0 - 0.5;

const fn rgb(v: u32) -> Color {
    let [_, r, g, b] = v.to_be_bytes();
    Color::new([r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0])
}

/// What one state of the control is drawn in.
#[derive(Debug, PartialEq)]
struct Colors {
    /// The thumb and the part of the track before it.
    accent: Color,
    track: Color,
    /// The track's border past the thumb, and before it.
    border: Color,
    filled_border: Color,
}

/// `a` halfway to `b`.
fn halfway(a: Color, b: Color) -> Color {
    let [r, g, bl, _] = a.components;
    let [r2, g2, b2, _] = b.components;
    Color::new([(r + r2) / 2.0, (g + g2) / 2.0, (bl + b2) / 2.0, 1.0])
}

fn luminance(c: Color) -> f32 {
    let linear = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let [r, g, b, _] = c.components;
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

fn contrast(a: Color, b: Color) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// `c` with its HSL lightness moved by `by`, as Chrome shades a pressed
/// control's accent.
fn shift_lightness(c: Color, by: f32) -> Color {
    let [r, g, b, _] = c.components;
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let light = (max + min) / 2.0;
    let span = 1.0 - (2.0 * light - 1.0).abs();
    // Saturation and hue stay: each channel keeps its place around the
    // lightness, scaled to the chroma the new lightness allows.
    let to = (light + by).clamp(0.0, 1.0);
    let k = if span > 0.0 {
        (1.0 - (2.0 * to - 1.0).abs()) / span
    } else {
        0.0
    };
    let channel = |v: f32| (to + (v - light) * k).clamp(0.0, 1.0);
    Color::new([channel(r), channel(g), channel(b), 1.0])
}

const LIGHT_TRACK: Color = rgb(0xefefef);
const DARK_TRACK: Color = rgb(0x3b3b3b);

fn colors(accent: Option<Color>, dark: bool, disabled: bool, pressed: bool) -> Colors {
    if disabled {
        // No accent while disabled.
        let (accent, track, border, filled_border) = if dark {
            (0x757575, 0x363636, 0x626262, 0x626262)
        } else {
            (0xcbcbcb, 0xfafafa, 0xd2d2d2, 0xb1b1b1)
        };
        return Colors {
            accent: rgb(accent),
            track: rgb(track),
            border: rgb(border),
            filled_border: rgb(filled_border),
        };
    }
    // A translucent accent is drawn opaque, over white.
    let accent = accent.map(|c| {
        let [r, g, b, a] = c.components;
        let over = |v: f32| v * a + (1.0 - a);
        Color::new([over(r), over(g), over(b), 1.0])
    });
    // An accent that hardly shows on the scheme's track takes the other
    // scheme's track, where it shows better.
    let dark = match accent {
        Some(c) => {
            let (own, other) = if dark {
                (DARK_TRACK, LIGHT_TRACK)
            } else {
                (LIGHT_TRACK, DARK_TRACK)
            };
            let on_own = contrast(c, own);
            dark != (on_own < 3.0 && contrast(c, other) > on_own)
        }
        None => dark,
    };
    let mut accent = accent.unwrap_or(rgb(if dark { 0x99c8ff } else { 0x0075ff }));
    if pressed {
        accent = shift_lightness(accent, if dark { -0.11 } else { 0.11 });
    }
    if dark {
        let border = rgb(if pressed { 0x6e6e6e } else { 0x858585 });
        Colors {
            accent,
            track: DARK_TRACK,
            border,
            filled_border: border,
        }
    } else {
        let (track, border, mix) = if pressed {
            (rgb(0xf5f5f5), 0xc1c1c1, 0x8e8e8e)
        } else {
            (LIGHT_TRACK, 0xb2b2b2, 0x767676)
        };
        Colors {
            accent,
            track,
            border: rgb(border),
            filled_border: halfway(accent, rgb(mix)),
        }
    }
}

/// How far a native range's thumb may reach past its border box, in CSS px:
/// `[left, top, right, bottom]`; `None` for a box that draws no thumb. The
/// thumb is centred in the content box, so it leaves the border box only by
/// less than half its size, except sideways in an input narrower than it,
/// whose travel is negative.
pub(super) fn range_outsets(node: &Node) -> Option<[f32; 4]> {
    if !node.computed_style.control.native || !is_range_input(node) {
        return None;
    }
    let half = RANGE_THUMB_SIZE / 2.0;
    let side = if node.layout.width < RANGE_THUMB_SIZE {
        RANGE_THUMB_SIZE
    } else {
        0.0
    };
    let edge = if node.layout.height < RANGE_THUMB_SIZE * 2.0 {
        half
    } else {
        0.0
    };
    Some([side, edge, side, edge])
}

/// Paint range input `node`'s track and thumb in its box `(x, y, w, h)`
/// (device px).
pub(super) fn paint_range(
    tree: &NodeTree,
    node: &Node,
    painter: &mut dyn Painter,
    scale: f64,
    (x, y, w, h): (f64, f64, f64, f64),
    transform: Affine,
) {
    let style = node.computed_style.control;
    if !style.native {
        return;
    }
    let Some(range) = StepRange::of(node) else {
        return;
    };
    let disabled = crate::node::node_is_disabled_in_tree(tree, node.id);
    let colors = colors(
        style.accent,
        style.is_dark(tree.prefers_dark),
        disabled,
        node.is_active,
    );

    let value = range.range_value(node.attributes().get("value"));
    let content = RangeTrack::of(tree, node);
    let fraction = range.range_fraction(value) as f32;
    let fraction = if content.rtl {
        1.0 - fraction
    } else {
        fraction
    };
    // The thumb's centre: in the content box, where a press looks for it,
    // its square snapped to a whole CSS px as Chrome's is.
    let left = (content.left + fraction * (content.width - RANGE_THUMB_SIZE)).round();
    let cx = x + f64::from(left + RANGE_THUMB_SIZE / 2.0) * scale;
    let cy = y + f64::from(content.top + content.height / 2.0) * scale;

    let inset = TRACK_INSET * scale;
    let height = (TRACK_HEIGHT * scale).min(h);
    let top = y + (h - height) / 2.0;
    let track = Rect::new(x + inset, top, x + w - inset, top + height);
    if track.width() > 0.0 && height > 0.0 {
        // The fill stops short of the thumb's centre, under the thumb: seen
        // only where padding moves the thumb off the track.
        let filled = if content.rtl {
            Rect::new(cx + FILL_SHORT * scale, track.y0, track.x1, track.y1)
        } else {
            Rect::new(track.x0, track.y0, cx - FILL_SHORT * scale, track.y1)
        };
        let shape: PaintShape = RoundedRect::from_rect(track, height / 2.0).into();
        let line: PaintShape =
            RoundedRect::from_rect(track.inset(-0.5 * scale), (height - scale).max(0.0) / 2.0)
                .into();
        let stroke = Stroke::new(scale);
        painter.fill_color(Fill::NonZero, transform, colors.track, &shape);
        painter.stroke_color(&stroke, transform, colors.border, &line);
        if filled.width() > 0.0 {
            painter.push_clip(Fill::NonZero, transform, &filled.into());
            painter.fill_color(Fill::NonZero, transform, colors.accent, &shape);
            painter.stroke_color(&stroke, transform, colors.filled_border, &line);
            painter.pop_layer();
        }
    }
    let thumb = Circle::new((cx, cy), THUMB_RADIUS * scale);
    painter.fill_color(Fill::NonZero, transform, colors.accent, &thumb.into());
}
