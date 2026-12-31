//! A native `<input type=range>` as Chrome 159 draws it (#3774): an 8px
//! rounded track across the box, the part before the thumb in the accent
//! colour, and a round thumb where `form_control::range_track` says a
//! pointer finds it. Nothing under `appearance: none`. Every colour and
//! size here is measured in headless Chrome 159; `:hover` changes none.

use peniko::Fill;
use peniko::color::{AlphaColor, Srgb};
use peniko::kurbo::{Affine, Circle, Rect, RoundedRect, Stroke, Vec2};

use super::painter::{PaintShape, Painter};
use super::radii::BorderRadii;
use crate::computed_style::DisplayValue;
use crate::form_control::range_track::{RANGE_THUMB_SIZE, RangeTrack};
use crate::form_control::step::{StepRange, is_range_input};
use crate::node::{LayoutTree, Node, NodeTree};

type Color = AlphaColor<Srgb>;

/// The track's height, in CSS px, or the border box's where that is less. It
/// is centred on the border box, and inset [`TRACK_INSET`] from its sides.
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

/// Whether `node` is a range input that draws its own track and thumb. Its
/// author `background` and `border` are then not painted, as in Chrome, and
/// still take their space; shadows and the outline are, with the author's
/// `border-radius`.
pub(crate) fn is_native_range(node: &Node) -> bool {
    node.computed_style.control.native && is_range_input(node)
}

/// Where a native range draws its track and its thumb, from its border box's
/// corner. Paint and [`range_outsets`] both read it.
struct Parts {
    track: Rect,
    /// The thumb's square; the circle in it is [`THUMB_RADIUS`].
    thumb: Rect,
}

impl Parts {
    /// The parts at `fraction` of the track (from its left end), in device
    /// px, for a border box of `(w, h)` device px.
    fn at(content: &RangeTrack, fraction: f32, (w, h): (f64, f64), scale: f64) -> Self {
        let inset = TRACK_INSET * scale;
        let height = (TRACK_HEIGHT * scale).min(h);
        let top = (h - height) / 2.0;
        // The thumb is in the content box, where a press looks for it, its
        // square snapped to a whole CSS px sideways as Chrome's is.
        let left = (content.left + fraction * (content.width - RANGE_THUMB_SIZE)).round();
        let above = content.top + (content.height - RANGE_THUMB_SIZE) / 2.0;
        let (left, above) = (f64::from(left) * scale, f64::from(above) * scale);
        let side = f64::from(RANGE_THUMB_SIZE) * scale;
        Self {
            track: Rect::new(inset, top, w - inset, top + height),
            thumb: Rect::new(left, above, left + side, above + side),
        }
    }
}

/// How far a native range's thumb reaches past its border box, in CSS px
/// `[left, top, right, bottom]`, wherever on the track its value puts it;
/// `None` when the box holds it, or draws nothing past it: `display: none`,
/// or an axis the range clips (`overflow: hidden`). The half pixel the circle
/// stays inside its square covers the box's own snapping to device pixels.
pub(crate) fn range_outsets(taffy: &LayoutTree, node: &Node) -> Option<[f32; 4]> {
    if !is_native_range(node) || node.computed_style.display == DisplayValue::None {
        return None;
    }
    let content = RangeTrack::laid_out(taffy, node);
    let (w, h) = (f64::from(node.layout.width), f64::from(node.layout.height));
    let [a, b] = [0.0, 1.0].map(|end| Parts::at(&content, end, (w, h), 1.0).thumb);
    let thumb = a.union(b);
    let (clips_x, clips_y) = node.clip_axes();
    let on = |clipped: bool, side: f64| if clipped { 0.0 } else { side.max(0.0) as f32 };
    let past = [
        on(clips_x, -thumb.x0),
        on(clips_y, -thumb.y0),
        on(clips_x, thumb.x1 - w),
        on(clips_y, thumb.y1 - h),
    ];
    (past != [0.0; 4]).then_some(past)
}

/// [`range_outsets`], for the hit test's extents (`rinch`).
pub fn range_thumb_reach(tree: &NodeTree, node: &Node) -> Option<[f32; 4]> {
    range_outsets(&tree.taffy, node)
}

/// Whether `(x, y)`, from range `node`'s border box, is on its thumb where
/// paint draws it, which may be past the box: the hit test's part of what
/// [`range_outsets`] is for damage. Not the parts a clip of the range's own
/// takes away. Chrome hits the thumb there.
pub fn range_thumb_hit(tree: &NodeTree, node: &Node, x: f32, y: f32) -> bool {
    if !is_native_range(node) {
        return false;
    }
    let (clips_x, clips_y) = node.clip_axes();
    if clips_x && !(0.0..=node.layout.width).contains(&x)
        || clips_y && !(0.0..=node.layout.height).contains(&y)
    {
        return false;
    }
    let Some(range) = StepRange::of(node) else {
        return false;
    };
    let value = range.range_value(node.attributes().get("value"));
    RangeTrack::of(tree, node).thumb_contains(&range, value, x, y)
        && super::is_displayed(node, |id| tree.get(id))
}

/// Grow `ink`, which [`ink_outsets_in`](super::ink_outsets_in) answered for
/// `node`, by [`range_outsets`]. The node's `filter` spreads the thumb as it
/// does all the box draws, and `ink` holds that spread already, so the
/// thumb's reach has it added too (#3955).
pub(crate) fn grow_by_thumb(ink: &mut [f32; 4], taffy: &LayoutTree, node: &Node) {
    if let Some(thumb) = range_outsets(taffy, node) {
        let spread = super::filter::list_outsets(&node.computed_style.filter);
        for ((side, reach), spread) in ink.iter_mut().zip(thumb).zip(spread) {
            *side = side.max(reach + spread);
        }
    }
}

/// A native range as paint draws it.
pub(super) struct NativeRange {
    parts: Parts,
    colors: Colors,
    rtl: bool,
}

impl NativeRange {
    /// Range input `node` in its border box `(x, y, w, h)` (device px);
    /// `None` for anything [`is_native_range`] is not true of.
    pub(super) fn of(
        tree: &NodeTree,
        node: &Node,
        scale: f64,
        (x, y, w, h): (f64, f64, f64, f64),
    ) -> Option<Self> {
        if !is_native_range(node) {
            return None;
        }
        let range = StepRange::of(node)?;
        let style = node.computed_style.control;
        let dark = style.is_dark(tree.prefers_dark);
        let colors = colors(
            if dark {
                style.accent_dark
            } else {
                style.accent
            },
            dark,
            crate::node::node_is_disabled_in_tree(tree, node.id),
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
        let parts = Parts::at(&content, fraction, (w, h), scale);
        let by = Vec2::new(x, y);
        Some(Self {
            parts: Parts {
                track: parts.track + by,
                thumb: parts.thumb + by,
            },
            colors,
            rtl: content.rtl,
        })
    }

    /// The track: drawn where the box's background would be, so an inset
    /// shadow is over it, as in Chrome.
    pub(super) fn paint_track(&self, painter: &mut dyn Painter, scale: f64, transform: Affine) {
        let (track, colors) = (self.parts.track, &self.colors);
        let height = track.height();
        if track.width() <= 0.0 || height <= 0.0 {
            return;
        }
        // The fill stops short of the thumb's centre, under the thumb: seen
        // only where padding moves the thumb off the track.
        let cx = self.parts.thumb.center().x;
        let filled = if self.rtl {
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

    /// The thumb: content, under the outline, inside `clip` when the range
    /// has one (`overflow: hidden`), as in Chrome.
    pub(super) fn paint_thumb(
        &self,
        painter: &mut dyn Painter,
        scale: f64,
        transform: Affine,
        clip: Option<(Rect, BorderRadii)>,
    ) {
        let thumb = Circle::new(self.parts.thumb.center(), THUMB_RADIUS * scale);
        let clipped = clip.is_some();
        if let Some((rect, radii)) = clip {
            painter.push_clip(Fill::NonZero, transform, &radii.shape(rect));
        }
        painter.fill_color(Fill::NonZero, transform, self.colors.accent, &thumb.into());
        if clipped {
            painter.pop_layer();
        }
    }
}
