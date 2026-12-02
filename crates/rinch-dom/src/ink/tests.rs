//! Guards that `inkless_chars` asks the painters' own code (#3148).
//!
//! A checker that copies a painter's choice of glyph source drifts from it
//! (twice, on this issue). These pin that the software check rasterises
//! through the glyph atlas's `lookup`, the function both painters draw text
//! masks from, and that its verdict is what the tiny-skia painter actually
//! paints. Vello's half is pinned in the vello fork
//! (`glyph_source::tests`): `DrawGlyphs::draw` draws each glyph from the
//! source `GlyphSources::get`, which the checker asks, names.

mod colr_glyphs;

use skrifa::instance::LocationRef;
use skrifa::raw::TableProvider;
use skrifa::{FontRef, GlyphId};

use super::Face;
use super::painters::Painters;
use peniko::Brush;

use crate::paint::painter::{GlyphSynthesis, PaintGlyph, Painter};
use crate::paint::skia_painter::TinySkiaPainter;

const INK: &[u8] = include_bytes!("../../assets/fonts/ink-test/RinchInkTest.ttf");
const CBDT: &[u8] = include_bytes!("../../assets/fonts/ink-test/RinchInkTestCbdt.ttf");
/// The software COLR painter's fixture (#3151; `make_colr_font.py` lists
/// each glyph).
const COLR: &[u8] = include_bytes!("../../assets/fonts/colr-test/RinchColrTest.ttf");

const FACES: [&[u8]; 5] = [
    INK,
    CBDT,
    include_bytes!("../../assets/fonts/ink-test/RinchInkTestSbix.ttf"),
    include_bytes!("../../assets/fonts/NotoColorEmoji-U1F600.ttf"),
    COLR,
];

fn font_data(bytes: &'static [u8]) -> parley::FontData {
    parley::FontData::new(parley::fontique::Blob::new(std::sync::Arc::new(bytes)), 0)
}

/// `ch`'s glyph in `bytes`, which must map it.
fn gid(bytes: &[u8], ch: char) -> GlyphId {
    use skrifa::MetadataProvider;
    FontRef::new(bytes)
        .expect("a fixture face")
        .charmap()
        .map(ch)
        .expect("the fixture maps it")
}

fn face<'a>(bytes: &'a [u8], data: &'a parley::FontData) -> Face<'a> {
    Face {
        font: FontRef::new(bytes).expect("a fixture face"),
        location: LocationRef::default(),
        data,
        coords: &[],
    }
}

/// Whether the tiny-skia painter, drawing `glyph` alone at `size` on a
/// whole pixel, changes any pixel.
fn painted(data: &parley::FontData, glyph: u32, size: f32) -> bool {
    let side = (size * 3.0).ceil() as u32 + 8;
    let mut painter = TinySkiaPainter::new(side, side);
    painter.draw_glyphs(
        data,
        size,
        peniko::kurbo::Affine::IDENTITY,
        GlyphSynthesis::NONE,
        &Brush::Solid(peniko::color::palette::css::BLACK),
        true,
        &[],
        &[PaintGlyph {
            id: glyph,
            x: size,
            y: size * 2.0,
        }],
    );
    painter.pixels().iter().any(|b| *b != 0)
}

/// The software check rasterises through `GlyphAtlas::lookup`: the atlas it
/// asks counts the misses.
#[test]
fn the_software_check_rasterises_through_the_atlas_lookup() {
    let data = font_data(FACES[0]);
    let face = face(FACES[0], &data);
    let mut painters = Painters::new();
    assert_eq!(painters.software_misses(), 0);
    let a = face.glyph_for('A');
    assert!(painters.glyph_has_ink(&face, a));
    assert!(
        painters.software_misses() > 0,
        "the check did not rasterise through the atlas"
    );
}

/// For every glyph of the fixture faces (COLRv0 and v1 in the ink and the
/// COLR fixtures, CBDT PNG and mask strikes, sbix strikes and a `dupe`, the
/// emoji) at sizes on both sides of
/// each strike, the software check says "ink" exactly where the tiny-skia
/// painter paints a pixel. A check that modelled the painter rather than
/// asking it would disagree as soon as the two drift.
#[test]
fn the_software_verdict_is_what_the_software_painter_paints() {
    let mut painters = Painters::new();
    let mut seen = [0_usize; 2];
    for bytes in FACES {
        let data = font_data(bytes);
        let face = face(bytes, &data);
        let glyphs = face.font.maxp().expect("maxp").num_glyphs();
        for id in 0..u32::from(glyphs) {
            for size in [12.0, 16.0, 20.0, 40.0, 64.0, 90.0] {
                let checked = painters.software_draws_ink(&face, GlyphId::new(id), size);
                let drawn = painted(&data, id, size);
                assert_eq!(checked, drawn, "glyph {id} at {size}px");
                seen[usize::from(drawn)] += 1;
            }
        }
    }
    assert!(seen.iter().all(|n| *n > 0), "both verdicts seen: {seen:?}");
}

/// `rasterise` draws a colour strike's bitmap from the size alone and a COLR
/// glyph never hinted, so the software check asks the atlas once per size
/// for a bitmap, once per sub-pixel position for a COLR glyph, and in every
/// hinting and sub-pixel variant for an outline.
#[test]
fn the_software_check_asks_only_the_variants_rasterise_draws_apart() {
    let misses = |bytes: &'static [u8], ch: char| {
        let data = font_data(bytes);
        let face = face(bytes, &data);
        let mut painters = Painters::new();
        assert!(painters.software_draws_ink(&face, gid(bytes, ch), 20.0));
        painters.software_misses()
    };
    let buckets = u64::from(crate::paint::glyph_atlas::SUBPIXEL_BUCKETS);
    assert_eq!(misses(INK, 'A'), 2 * buckets, "an outline");
    assert_eq!(misses(COLR, '\u{E100}'), buckets, "a COLR glyph");
    assert_eq!(misses(CBDT, '\u{E010}'), 1, "a colour strike's bitmap");
}
