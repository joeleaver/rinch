//! COLR glyphs, a raster the painter refuses, and a 0 ppem strike (#3148).
//!
//! A COLR glyph is judged by the software COLR painter's pixels; Vello's
//! drawing is not modelled, only held to those pixels where the graph lets
//! it be (`ink/colr.rs`). These pin the safe direction: every glyph below
//! that the table alone would call inked (a fill under a zero-area clip, a
//! `clear` or `dest_out` composite, a collapsed transform), or that Vello
//! does not draw as the software painter does (a graph too deep for
//! Vello's blend stack), is inkless, and a glyph a painter could
//! not rasterise is never inked. And the graphs Vello is held to (#3565:
//! sweeps, every blend mode, clip glyphs and clip boxes) are inked.

use skrifa::color::Brush;
use skrifa::raw::TableProvider;

use super::super::painters::software::Outcome;
use super::super::painters::{COLR_CAP_SIZE, Painters, Vello, vello_verdict};
use super::{CBDT, COLR, INK, face, font_data, gid};

/// `glyph_has_ink`, and the Vello half's verdict at the glyph's sizes, for
/// each of `chars` in `bytes`.
fn verdicts(bytes: &'static [u8], chars: &[char]) -> Vec<(char, bool, Option<Vello>)> {
    let data = font_data(bytes);
    let face = face(bytes, &data);
    let mut painters = Painters::new();
    chars
        .iter()
        .map(|&ch| {
            let glyph = gid(bytes, ch);
            let sizes = painters.sizes_for(&face, glyph);
            let vello = vello_verdict(&face, glyph, &sizes);
            (ch, painters.glyph_has_ink(&face, glyph), vello)
        })
        .collect()
}

/// What the software painter alone says of `ch` at `size`.
fn software(bytes: &'static [u8], ch: char, size: f32) -> bool {
    let data = font_data(bytes);
    let face = face(bytes, &data);
    Painters::new().software_draws_ink(&face, gid(bytes, ch), size)
}

/// Glyphs whose table holds a visible fill inside clips that each have
/// area, yet that draw nothing: a `clear` composite (of a box over a box,
/// and of two boxes that overlap in part), a `PaintScale(0, 0)`, a
/// clip box that misses the clip glyph, and a brush under a collapsed
/// transform; and a `dest_out` of a box with itself, which leaves only its
/// anti-aliased edge (`a * (1 - a)`) in the software painter. A model reading
/// the table (each fill's alpha, each clip's own area) called every one
/// inked; the Vello half now never says "inked" for a COLR glyph by itself,
/// and none is inked.
#[test]
fn a_colr_glyph_that_draws_nothing_is_inkless() {
    let blank = [
        '\u{E101}', '\u{E103}', '\u{E104}', '\u{E111}', '\u{E112}', '\u{E113}', '\u{E114}',
        '\u{E115}', '\u{E137}',
    ];
    for &ch in &blank {
        assert!(
            !software(COLR, ch, 16.0),
            "{ch:?}: the software painter draws it blank"
        );
    }
    for (ch, inked, vello) in verdicts(COLR, &[blank.as_slice(), &['\u{E102}']].concat()) {
        assert!(!inked, "{ch:?} reported inked");
        assert_ne!(
            vello,
            Some(Vello::Inked),
            "{ch:?}: Vello's half alone said inked"
        );
    }
}

/// A glyph the software painter inks but whose graph the ink model does not
/// hold Vello to: `nested`, 61 clips and layers deep, past what Vello's
/// blend stack holds (the frame is not drawn). Inkless: not inked unless
/// both painters agree.
#[test]
fn a_colr_glyph_vello_cannot_be_held_to_is_inkless() {
    for (ch, inked, vello) in verdicts(COLR, &['\u{E116}']) {
        assert!(
            software(COLR, ch, 16.0),
            "{ch:?}: the software painter inks it"
        );
        assert_eq!(vello, None, "{ch:?}: Vello's half vouched for it");
        assert!(!inked, "{ch:?} reported inked");
    }
}

/// Glyphs drawn as plain fills (solid, linear and nested radial gradients,
/// a partly transparent palette colour, the foreground, a translated fill,
/// COLRv0 layers), which Vello draws as the software painter does: inked,
/// with Vello's half deferring to the software painter's pixels.
#[test]
fn a_colr_glyph_of_plain_fills_is_inked_where_the_software_painter_inks_it() {
    let plain = [
        '\u{E100}', '\u{E105}', '\u{E106}', '\u{E108}', '\u{E109}', '\u{E10A}', '\u{E10B}',
        '\u{E10C}', '\u{E110}',
    ];
    assert_vouched_and_inked(&plain);
}

/// The graphs #3565 vouches for, which `gpu_colr_glyphs_3153` holds the GPU
/// to the software painter on: sweeps (through `fill_glyph` and a bare
/// `fill`, under a brush transform, from a start angle, repeated and
/// reflected, and with coinciding angles, which Vello drew as nothing until
/// #3593), composites in every blend mode and in the Porter-Duff modes that
/// keep ink (#3600), and clip glyphs and clip boxes (`clip_fill`, a box
/// inside its clip glyph, nested with and without a box of the outer
/// glyph's own, a composite with no box). Before #3565 every one was
/// inkless, and `sweep_flat` was until #3593.
#[test]
fn a_colr_glyph_of_sweeps_blends_and_clips_is_inked_where_the_software_painter_inks_it() {
    let sweeps = [
        '\u{E107}', '\u{E11A}', '\u{E11B}', '\u{E11C}', '\u{E11D}', '\u{E11E}', '\u{E12F}',
    ];
    let blends: Vec<char> = ['\u{E10D}', '\u{E10E}']
        .into_iter()
        .chain('\u{E120}'..='\u{E12C}')
        .collect();
    let clips = ['\u{E119}', '\u{E130}', '\u{E11F}', '\u{E12D}', '\u{E12E}'];
    // `src`, `dest`, `src_atop`, `dest_atop`, `plus` and `dest_over` over a
    // backdrop that overlaps the source in part (`pd_clear`, U+E137, is
    // blank).
    let porter_duff: Vec<char> = ('\u{E131}'..='\u{E136}').collect();
    assert_vouched_and_inked(&sweeps);
    assert_eq!(blends.len(), 15, "every blend mode");
    assert_vouched_and_inked(&blends);
    assert_vouched_and_inked(&porter_duff);
    assert_vouched_and_inked(&clips);
}

fn assert_vouched_and_inked(chars: &[char]) {
    for (ch, inked, vello) in verdicts(COLR, chars) {
        assert_eq!(vello, Some(Vello::IfSoftwareInks), "{ch:?}");
        assert!(inked, "{ch:?} reported inkless");
    }
}

/// The composite modes the model holds Vello to are those whose result has
/// ink wherever its source or backdrop has, keeps one of them, or clears
/// both. The rest multiply or subtract alphas, so two visible pictures can
/// compose to an invisible one: `dest_out` of a box with itself is
/// `a_colr_glyph_that_draws_nothing_is_inkless`'s U+E102, the others have
/// no glyph in the face.
#[test]
fn only_composite_modes_that_keep_ink_are_vouched_for() {
    use super::super::colr::keeps_ink;
    use skrifa::color::CompositeMode as M;
    let keep = [
        M::Clear,
        M::Src,
        M::Dest,
        M::SrcOver,
        M::DestOver,
        M::SrcAtop,
        M::DestAtop,
        M::Plus,
        M::Screen,
        M::Overlay,
        M::Darken,
        M::Lighten,
        M::ColorDodge,
        M::ColorBurn,
        M::HardLight,
        M::SoftLight,
        M::Difference,
        M::Exclusion,
        M::Multiply,
        M::HslHue,
        M::HslSaturation,
        M::HslColor,
        M::HslLuminosity,
    ];
    let refuse = [
        M::SrcIn,
        M::DestIn,
        M::SrcOut,
        M::DestOut,
        M::Xor,
        M::Unknown,
    ];
    for mode in keep {
        assert!(keeps_ink(mode), "{mode:?} keeps ink");
    }
    for mode in refuse {
        assert!(!keeps_ink(mode), "{mode:?} can take ink away");
    }
}

/// A COLR glyph skrifa cannot paint (#3155) is drawn from its outline by
/// both painters, so it is judged by its outline: `cycle`, whose outline is
/// a box, is inked, with Vello's half saying so by itself (it draws the
/// outline, no COLR graph to hold to the software painter's pixels);
/// `cycle_blank`, whose outline is empty, is inkless. Before, the software
/// painter drew the red layer reached before the error and Vello panicked.
#[test]
fn a_colr_glyph_skrifa_cannot_paint_is_judged_by_its_outline() {
    let verdicts = verdicts(COLR, &['\u{E117}', '\u{E118}']);
    assert_eq!(
        verdicts,
        [
            ('\u{E117}', true, Some(Vello::Inked)),
            ('\u{E118}', false, None)
        ]
    );
}

/// The software COLR painter refuses a raster past its pixel cap
/// (`Colr::OverLimit`), and the atlas hands that on as
/// [`Looked::Failed`](crate::paint::glyph_atlas::Looked::Failed): "could not
/// rasterise", which the check reads as no ink. `solid` at 2000px and
/// `nested` (60 live layers, past the byte budget) at 1000px.
#[test]
fn a_colr_raster_the_painter_refuses_is_not_ink() {
    let data = font_data(COLR);
    let face = face(COLR, &data);
    let mut painters = Painters::new();
    for (ch, size) in [('\u{E100}', 2000.0), ('\u{E116}', 1000.0)] {
        let glyph = gid(COLR, ch);
        assert_eq!(
            painters.software_looked(&face, glyph, size),
            Outcome::Failed,
            "{ch:?} at {size}px"
        );
        assert!(!painters.software_draws_ink(&face, glyph, size), "{ch:?}");
        // Drawn at an ordinary size, it is ink.
        assert!(painters.software_draws_ink(&face, glyph, 100.0), "{ch:?}");
    }
}

/// A query does not know the size drawn at, and the COLR painter's caps grow
/// with it, so a COLR glyph is asked at [`COLR_CAP_SIZE`] too. U+E005, a 3 em
/// square, is ink at 16px and past the pixel cap at 512px: inkless.
#[test]
fn a_colr_glyph_past_the_painters_caps_at_a_large_size_is_inkless() {
    let data = font_data(INK);
    let face = face(INK, &data);
    let mut painters = Painters::new();
    let glyph = gid(INK, '\u{E005}');
    assert!(painters.sizes_for(&face, glyph).contains(&COLR_CAP_SIZE));
    assert!(painters.software_draws_ink(&face, glyph, 16.0));
    assert_eq!(
        painters.software_looked(&face, glyph, COLR_CAP_SIZE),
        Outcome::Failed
    );
    assert!(!painters.glyph_has_ink(&face, glyph));
    // U+E004 (a 0.7 em box) stays inside the caps there.
    assert!(painters.glyph_has_ink(&face, gid(INK, '\u{E004}')));
}

/// A CBDT strike that claims 0 ppem, the only one holding U+E017's opaque
/// bitmap: Vello takes that bitmap and scales it by `font_size / 0`, so it
/// is held to no ink, though the software painter (which skips a 0 ppem
/// strike) draws the box outline.
#[test]
fn a_bitmap_from_a_0_ppem_strike_is_not_vello_ink() {
    let data = font_data(CBDT);
    let face = face(CBDT, &data);
    let glyph = gid(CBDT, '\u{E017}');
    let source = vello::GlyphSources::new(&face.font).get(glyph, 16.0);
    let vello::GlyphSource::Bitmap(bitmap) = source else {
        panic!("Vello draws U+E017 from its bitmap");
    };
    assert_eq!(bitmap.ppem_y, 0.0);
    assert!(
        vello::bitmap_image(&bitmap).is_some(),
        "the bitmap itself decodes, with ink"
    );
    let mut painters = Painters::new();
    let sizes = painters.sizes_for(&face, glyph);
    assert_eq!(vello_verdict(&face, glyph, &sizes), None);
    assert!(painters.software_draws_ink(&face, glyph, 16.0));
    assert!(!painters.glyph_has_ink(&face, glyph));
    // The face's units per em are not 0: the strike alone is the cause.
    assert_ne!(face.font.head().expect("head").units_per_em(), 0);
}

/// Composite layers nest at most two composites deep (4 layers, Vello's
/// `BLEND_STACK_SPLIT`): a third composite would make every tile of the
/// glyph's clip box (for a glyph with none, the whole window) spill Vello's
/// blend stack, past the buffer's cap at 1080p, and the frame would not be
/// drawn. Clips count towards the looser cap of 8 with the layers, as they
/// spill only along their edges.
#[test]
fn composites_and_clips_are_vouched_for_only_as_deep_as_vellos_blend_stack_holds() {
    use super::super::colr::vouches_for_calls;
    use skrifa::color::{ColorPainter, CompositeMode};
    let data = font_data(COLR);
    let face = face(COLR, &data);
    let solid = Brush::Solid {
        palette_index: 0,
        alpha: 1.0,
    };
    let composites = |n: usize| {
        let solid = solid.clone();
        move |p: &mut dyn ColorPainter| {
            for _ in 0..n {
                p.push_layer(CompositeMode::SrcOver);
                p.push_layer(CompositeMode::Multiply);
            }
            p.fill(solid);
            for _ in 0..2 * n {
                p.pop_layer();
            }
        }
    };
    assert!(vouches_for_calls(&face, composites(2)), "two composites");
    assert!(!vouches_for_calls(&face, composites(3)), "three composites");
    // Two composites one after the other are never more than 2 layers deep.
    let in_turn = |p: &mut dyn ColorPainter| {
        for _ in 0..4 {
            composites(1)(p);
        }
    };
    assert!(vouches_for_calls(&face, in_turn), "composites in turn");
    let clip = gid(COLR, '\u{E100}');
    let box_glyph = clip_outline(&face, clip);
    let clips = |n: usize| {
        let solid = solid.clone();
        move |p: &mut dyn ColorPainter| {
            for _ in 0..n {
                p.push_clip_glyph(box_glyph);
            }
            p.push_layer(CompositeMode::SrcOver);
            p.push_layer(CompositeMode::SrcOver);
            p.fill(solid);
            p.pop_layer();
            p.pop_layer();
            for _ in 0..n {
                p.pop_clip();
            }
        }
    };
    assert!(vouches_for_calls(&face, clips(6)), "6 clips and 2 layers");
    assert!(!vouches_for_calls(&face, clips(7)), "7 clips and 2 layers");
}

/// A clip glyph is vouched for only with an outline both painters draw; a
/// sweep with finite angles, either way round or coinciding (both painters
/// draw that as Skia does since #3593), and not with an angle that is not
/// a number.
#[test]
fn a_clip_glyph_needs_an_outline_and_a_sweep_finite_angles() {
    use super::super::colr::vouches_for_calls;
    use skrifa::color::{ColorPainter, ColorStop, Extend};
    use skrifa::raw::types::Point;
    let data = font_data(COLR);
    let face = face(COLR, &data);
    let solid = Brush::Solid {
        palette_index: 0,
        alpha: 1.0,
    };
    let under = |glyph: skrifa::GlyphId| {
        let solid = solid.clone();
        move |p: &mut dyn ColorPainter| {
            p.push_clip_glyph(glyph);
            p.fill(solid);
            p.pop_clip();
        }
    };
    let drawable = clip_outline(&face, gid(COLR, '\u{E100}'));
    assert!(vouches_for_calls(&face, under(drawable)), "a box outline");
    let missing = skrifa::GlyphId::new(u32::from(face.font.maxp().expect("maxp").num_glyphs()));
    assert!(!vouches_for_calls(&face, under(missing)), "no such glyph");
    let stops = [
        ColorStop {
            offset: 0.0,
            palette_index: 0,
            alpha: 1.0,
        },
        ColorStop {
            offset: 1.0,
            palette_index: 0,
            alpha: 1.0,
        },
    ];
    let sweep = |start_angle: f32, end_angle: f32| {
        let stops = &stops;
        move |p: &mut dyn ColorPainter| {
            p.push_clip_glyph(drawable);
            p.fill(Brush::SweepGradient {
                c0: Point::new(500.0, 400.0),
                start_angle,
                end_angle,
                color_stops: stops,
                extend: Extend::Pad,
            });
            p.pop_clip();
        }
    };
    assert!(vouches_for_calls(&face, sweep(0.0, 360.0)), "a full turn");
    assert!(
        vouches_for_calls(&face, sweep(360.0, 0.0)),
        "a turn the other way"
    );
    assert!(
        vouches_for_calls(&face, sweep(90.0, 90.0)),
        "coinciding angles"
    );
    assert!(
        !vouches_for_calls(&face, sweep(90.0, f32::NAN)),
        "an angle that is not a number"
    );
}

/// The glyph `glyph`'s paint clips to: the first `push_clip_glyph` skrifa
/// makes for it.
fn clip_outline(face: &super::super::Face<'_>, glyph: skrifa::GlyphId) -> skrifa::GlyphId {
    use skrifa::MetadataProvider;
    use skrifa::color::{ColorPainter, CompositeMode, Transform};
    use skrifa::raw::types::BoundingBox;
    #[derive(Default)]
    struct First(Option<skrifa::GlyphId>);
    impl ColorPainter for First {
        fn push_transform(&mut self, _: Transform) {}
        fn pop_transform(&mut self) {}
        fn push_clip_glyph(&mut self, g: skrifa::GlyphId) {
            self.0.get_or_insert(g);
        }
        fn push_clip_box(&mut self, _: BoundingBox<f32>) {}
        fn pop_clip(&mut self) {}
        fn fill(&mut self, _: Brush<'_>) {}
        fn push_layer(&mut self, _: CompositeMode) {}
    }
    let mut first = First::default();
    face.font
        .color_glyphs()
        .get(glyph)
        .expect("a colour glyph")
        .paint(face.location, &mut first)
        .expect("it paints");
    first.0.expect("it clips to a glyph")
}
