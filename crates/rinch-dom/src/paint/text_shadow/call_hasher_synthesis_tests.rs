//! The mask key holds a run's faux bold and faux italic (#2296): the same
//! glyphs at the same places, emboldened or slanted, are other pixels, and
//! would otherwise reuse the plain run's mask. (A page cannot easily witness
//! the skew: a faux-italic line's box, and so its mask's size, differs too.)

use super::*;
use crate::paint::painter::{GlyphSynthesis, PaintGlyph};
use peniko::color::AlphaColor;
use std::hash::Hasher;

fn key(font: &peniko::FontData, synthesis: GlyphSynthesis) -> u64 {
    let mut h = CallHasher::default();
    h.draw_glyphs(
        font,
        16.0,
        Affine::translate((3.0, 20.0)),
        synthesis,
        &Brush::Solid(AlphaColor::from_rgba8(0, 0, 0, 255)),
        true,
        &[],
        &[PaintGlyph {
            id: 5,
            x: 1.0,
            y: 0.0,
        }],
    );
    h.0.finish()
}

#[test]
fn the_key_holds_the_synthesis() {
    const INTER: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");
    // One blob: its id is in the key.
    let font = peniko::FontData::new(peniko::Blob::new(std::sync::Arc::new(INTER)), 0);
    let key = |s| key(&font, s);
    let plain = key(GlyphSynthesis::NONE);
    let bold = key(GlyphSynthesis {
        embolden: 0.3,
        skew: 0.0,
    });
    let italic = key(GlyphSynthesis {
        embolden: 0.0,
        skew: 0.25,
    });
    assert_ne!(plain, bold, "faux bold");
    assert_ne!(plain, italic, "faux italic");
    assert_ne!(bold, italic);
    assert_eq!(plain, key(GlyphSynthesis::NONE), "deterministic");
}
