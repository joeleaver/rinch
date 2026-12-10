//! The COLR painter's guards against a hostile font (#3151 review): its
//! memory caps, collapsed transforms, and a graph skrifa stops mid-way.
//! The pixels of well-formed glyphs are tested through the real painter in
//! `tests/it/text_and_fonts/colr_glyph_3151_tests.rs`, over the same fixture.

use skrifa::color::{ColorPainter, CompositeMode};
use skrifa::raw::types::BoundingBox;
use skrifa::{FontRef, MetadataProvider};
use tiny_skia::Transform;

use super::raster::RasterPainter;
use super::{
    Colr, ColrSpec, MAX_LIVE_BYTES, MAX_PIXELS, Outlines, device_origin, inverse, rasterise,
};

/// `make_colr_font.py` lists each glyph.
const FACE: &[u8] = include_bytes!("../../../assets/fonts/colr-test/RinchColrTest.ttf");

fn gid(ch: char) -> u16 {
    let font = FontRef::new(FACE).expect("the fixture parses");
    let id = font.charmap().map(ch).expect("the fixture maps it");
    id.to_u32() as u16
}

fn draw(ch: char, size: f32) -> Colr {
    let spec = ColrSpec {
        size,
        coords: &[],
        skew: 0.0,
        x: 0.0,
        foreground: [0, 0, 0],
    };
    rasterise(FACE, 0, gid(ch), &spec)
}

fn image_area(c: &Colr) -> Option<u64> {
    match c {
        Colr::Image(i) => Some(i.width as u64 * i.height as u64),
        _ => None,
    }
}

const SOLID: char = '\u{E100}';
const NESTED: char = '\u{E116}';
/// Live layers `nested` holds at its deepest: two per composite level.
const NESTED_LAYERS: u64 = 60;

/// One raster may have at most `MAX_PIXELS`: `solid` (an 0.8 em square) at
/// 1000px is 800 x 800 and drawn; at 2000px it would be 1600 x 1600, and is
/// over the limit, never `Empty` (which would read as "no ink").
#[test]
fn a_raster_past_the_pixel_cap_is_over_limit() {
    let small = draw(SOLID, 1000.0);
    let area = image_area(&small).expect("drawn at 1000px");
    assert!(area <= MAX_PIXELS, "{area}");
    assert!(matches!(draw(SOLID, 2000.0), Colr::OverLimit));
    // A size no `f32` box can hold is over the limit too, not a panic.
    assert!(matches!(draw(SOLID, f32::MAX), Colr::OverLimit));
}

/// The layers and masks one glyph holds at once are bounded by
/// `MAX_LIVE_BYTES`: `nested` holds 60 layers, drawn at 100px (80 x 80 a
/// layer) and over the budget at 1000px, where its raster alone (800 x 800)
/// is well inside the pixel cap: the budget, not the cap, stops it.
#[test]
fn layers_past_the_byte_budget_are_over_limit() {
    assert!(matches!(draw(NESTED, 100.0), Colr::Image(_)));
    let area = image_area(&draw(SOLID, 1000.0)).expect("one layer fits at 1000px");
    assert!(area <= MAX_PIXELS);
    assert!(
        NESTED_LAYERS * area * 4 > MAX_LIVE_BYTES,
        "the fixture must pass the budget at 1000px"
    );
    assert!(matches!(draw(NESTED, 1000.0), Colr::OverLimit));
}

/// tiny-skia's `invert` hands a zero scale back as `Some` with infinite
/// entries (the reason [`inverse`] exists); `inverse` refuses it, and every
/// other collapsed or non-finite transform.
#[test]
fn inverse_refuses_what_collapses_the_plane() {
    let zero = Transform::from_scale(0.0, 0.0);
    assert!(
        zero.invert().is_none_or(|t| !t.is_finite()),
        "tiny-skia's own inverse; if it is fixed, this guard still holds"
    );
    assert!(inverse(zero).is_none());
    assert!(inverse(Transform::from_row(1.0, 2.0, 2.0, 4.0, 0.0, 0.0)).is_none());
    assert!(inverse(Transform::from_row(f32::INFINITY, 0.0, 0.0, 1.0, 0.0, 0.0)).is_none());
    assert!(inverse(Transform::from_scale(2.0, 0.5)).is_some());
}

/// A graph skrifa stops mid-way (a bad offset after a layer and a clip were
/// pushed) leaves both open; `finish` merges the layer through the clip it
/// was pushed under (none), not through the clip pushed inside it.
#[test]
fn an_aborted_graph_merges_each_layer_through_its_own_clip() {
    let font = FontRef::new(FACE).expect("the fixture parses");
    let outlines = Outlines {
        glyphs: font.outline_glyphs(),
        location: skrifa::instance::LocationRef::default(),
    };
    let palette = [skrifa::color::Color {
        red: 255,
        green: 0,
        blue: 0,
        alpha: 255,
    }];
    let mut p = RasterPainter::new(
        &outlines,
        &palette,
        [0, 0, 0],
        Transform::identity(),
        10,
        10,
        MAX_LIVE_BYTES,
    )
    .expect("a 10 x 10 painter");
    p.push_layer(CompositeMode::SrcOver);
    p.fill(skrifa::color::Brush::Solid {
        palette_index: 0,
        alpha: 1.0,
    });
    p.push_clip_box(BoundingBox {
        x_min: 0.0,
        y_min: 0.0,
        x_max: 2.0,
        y_max: 2.0,
    });
    let pixmap = p.finish().expect("within the budget");
    let inked = pixmap.pixels().iter().filter(|p| p.alpha() > 0).count();
    assert_eq!(inked, 100, "the whole layer, not the 2 x 2 clip inside it");
}

/// The pixel cap bounds a raster's size, not where it sits: an origin past
/// `i32`'s reach (a small clip at a huge font size) is refused, so negating it
/// cannot overflow.
#[test]
fn an_origin_past_i32_is_refused() {
    assert_eq!(device_origin(-12.0, 34.0), Some((-12, 34)));
    let far = 3.0e9;
    assert_eq!(device_origin(-far, 0.0), None);
    assert_eq!(device_origin(0.0, -far), None);
    assert_eq!(device_origin(far, 0.0), None);
    assert_eq!(device_origin(f64::NAN, 0.0), None);
}

/// A graph skrifa cannot paint (`cycle` and `cycle_blank`: a red layer,
/// then the glyph itself) is no colour glyph (#3155): the atlas draws its
/// outline, as Vello does and Chrome does. It used to be the red layer the
/// traversal reached before the error.
#[test]
fn a_graph_skrifa_cannot_paint_is_not_colour() {
    for ch in ['\u{E117}', '\u{E118}'] {
        assert!(matches!(draw(ch, 100.0), Colr::NotColour), "{ch:?}");
    }
}
