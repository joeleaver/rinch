//! Faint ink is no ink (#3148): a glyph has ink only where some pixel
//! reaches `MIN_INK_ALPHA` (32/255) in every painter.
//!
//! The fixtures sit on both sides of that alpha (`make_fonts.py`): a CBDT
//! PNG and a COLRv0 layer at 31/255 (inkless) and 32/255 (inked), and an
//! outline a third of a pixel on a side at 16px, whose best coverage is
//! about a tenth of a pixel. Each painter's half is asked on its own, so a
//! half that went back to "any non-zero alpha" fails here even while the
//! other half still refuses the glyph.

use super::super::painters::{MIN_INK_ALPHA, Painters, Vello, vello_verdict};
use super::{CBDT, INK, face, font_data, gid};

/// `glyph_has_ink`, Vello's half at the glyph's sizes, and the software
/// painter's half at 16px, for `ch` in `bytes`.
fn halves(bytes: &'static [u8], ch: char) -> (bool, Option<Vello>, bool) {
    let data = font_data(bytes);
    let face = face(bytes, &data);
    let mut painters = Painters::new();
    let glyph = gid(bytes, ch);
    let sizes = painters.sizes_for(&face, glyph);
    (
        painters.glyph_has_ink(&face, glyph),
        vello_verdict(&face, glyph, &sizes),
        painters.software_draws_ink(&face, glyph, 16.0),
    )
}

#[test]
fn the_least_ink_is_one_eighth_opacity() {
    assert_eq!(MIN_INK_ALPHA, 32);
}

/// A CBDT PNG of alpha 31/255 is no ink in either painter; at 32/255 it is
/// ink in both.
#[test]
fn a_bitmap_just_under_the_least_alpha_is_inkless() {
    assert_eq!(halves(CBDT, '\u{E018}'), (false, None, false), "31/255");
    assert_eq!(
        halves(CBDT, '\u{E019}'),
        (true, Some(Vello::Inked), true),
        "32/255"
    );
}

/// A COLRv0 layer (a box) in a palette colour of alpha 31/255: the software
/// painter draws no pixel of ink, and Vello is not held to a brush that
/// faint. At 32/255 both ink it.
#[test]
fn a_colr_layer_just_under_the_least_alpha_is_inkless() {
    assert_eq!(halves(INK, '\u{E007}'), (false, None, false), "31/255");
    assert_eq!(
        halves(INK, '\u{E008}'),
        (true, Some(Vello::IfSoftwareInks), true),
        "32/255"
    );
}

/// An outline 0.32 px on a side at 16px covers no pixel past about a tenth:
/// Vello's bound and the software painter's pixels both say no ink. The
/// ordinary box beside it is ink in both.
#[test]
fn a_tiny_outline_of_faint_coverage_is_inkless_at_16px() {
    assert_eq!(halves(INK, '\u{E006}'), (false, None, false));
    assert_eq!(halves(INK, 'A'), (true, Some(Vello::Inked), true));
}
