//! The shaped lines of a text leaf (raw text in a flex or grid box), kept with
//! how far they draw.

use std::ops::Deref;

use parley::layout::{Layout, PositionedLayoutItem};
use peniko::Brush;

use super::InlineLayout;

/// A text leaf's shaped and aligned lines
/// ([`Node::cached_text_parley`](super::Node::cached_text_parley)). Reads as
/// the Parley layout it holds.
///
/// It gives that layout out by shared reference only, so where the lines reach
/// is measured once, when they are made (#3979): each frame's damage and paint
/// cull ask it of every leaf outside the damage.
pub struct LeafLines {
    layout: Layout<Brush>,
    reach: [f32; 4],
}

impl LeafLines {
    /// Keep `layout`, already aligned, which was shaped with `letter_spacing`.
    pub(crate) fn new(layout: Layout<Brush>, letter_spacing: f32) -> Self {
        let reach = reach_of(&layout, letter_spacing);
        Self { layout, reach }
    }

    /// Where the lines draw, in CSS px from the leaf's origin
    /// `[x0, y0, x1, y1]`: the line boxes, and the glyphs past them. Neither
    /// the leaf's box nor the scale factor is in it, nor what the parent's
    /// style adds without a reshape (`text-shadow`, stroke): a caller applies
    /// those as they are now.
    #[inline]
    pub(crate) fn reach(&self) -> [f32; 4] {
        self.reach
    }

    /// Whether measuring the lines now, with the parent's `letter_spacing`,
    /// gives [`Self::reach`]. Not so under `display: none`, where a new
    /// letter-spacing waits for the box to show before it reshapes the text.
    pub(crate) fn reach_is_current(&self, letter_spacing: f32) -> bool {
        self.reach == reach_of(&self.layout, letter_spacing)
    }
}

impl Deref for LeafLines {
    type Target = Layout<Brush>;

    #[inline]
    fn deref(&self) -> &Layout<Brush> {
        &self.layout
    }
}

/// The line boxes of `lines`, and its glyphs past them (a line indented or
/// aligned out of the box, a `line-height` less than the font's). Under a
/// negative `letter_spacing` a glyph draws past its own advance, and the pen
/// can go back, so each glyph is asked.
fn reach_of(lines: &Layout<Brush>, letter_spacing: f32) -> [f32; 4] {
    let (w, h) = (lines.width(), lines.height());
    let Some([x0, y0, x1, y1]) = InlineLayout::glyph_reach_of(lines) else {
        return [0.0, 0.0, w, h];
    };
    let mut reach = [x0.min(0.0), y0.min(0.0), x1.max(w), y1.max(h)];
    if letter_spacing < 0.0 {
        for item in lines.lines().flat_map(|l| l.items()) {
            if let PositionedLayoutItem::GlyphRun(run) = item {
                for g in run.positioned_glyphs() {
                    reach[0] = reach[0].min(g.x);
                    reach[2] = reach[2].max(g.x + g.advance - letter_spacing);
                }
            }
        }
    }
    reach
}
