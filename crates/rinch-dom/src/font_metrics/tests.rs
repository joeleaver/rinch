//! Unit tests of the face metrics and their per-face caches.

use super::*;

const INTER: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");

/// Inter's OS/2 table: `sxHeight` 1118, `sCapHeight` 1490, `0` advance
/// 1292, 2048 units per em, no `水`; nothing to measure.
#[test]
fn inter_reads_its_os2_heights_and_zero_advance() {
    let blob = parley::fontique::Blob::new(Arc::new(INTER));
    let m = face_metrics(&blob, 0, &[]).unwrap();
    assert_eq!(m.x_height, Some(1118.0 / 2048.0));
    assert_eq!(m.cap_height, Some(1490.0 / 2048.0));
    assert!(m.measured.is_none());
    assert_eq!(m.zero_advance, Some(1292.0 / 2048.0));
    assert_eq!(m.ic_width, None);
}

/// `line-height: normal` rounds Inter's ascent (1984 units), descent (494)
/// and line gap (0) each to whole pixels, as Chrome 159 and parley's
/// quantized layout do: 19 + 5 at 20px, 13 + 3 at 13px, where the unrounded
/// sums are 24.2 and 15.73.
#[test]
fn normal_line_height_rounds_each_metric() {
    let blob = parley::fontique::Blob::new(Arc::new(INTER));
    let m = face_metrics(&blob, 0, &[]).unwrap();
    assert_eq!(
        (m.ascent, m.descent, m.line_gap),
        (1984.0 / 2048.0, 494.0 / 2048.0, 0.0)
    );
    let line = crate::computed_style::NormalLine {
        ascent: m.ascent,
        descent: m.descent,
        line_gap: m.line_gap,
    };
    assert_eq!(line.line_px(20.0), 24.0);
    assert_eq!(line.line_px(13.0), 16.0);
}

const AXIS: &[u8] = include_bytes!("../../assets/fonts/axis-test/RinchAxisTest.ttf");

/// The axis face under a bold's synthesis: its `wght` axis at 700, as
/// fontique synthesizes it for a bold query.
fn axis_face() -> ResolvedFace {
    use parley::fontique::{Attributes, QueryFamily};
    let blob = parley::fontique::Blob::new(Arc::new(AXIS));
    let mut font_cx = parley::FontContext::new();
    let family = font_cx.collection.register_fonts(blob.clone(), None)[0].0;
    let font_synthesis = {
        let mut query = font_cx.collection.query(&mut font_cx.source_cache);
        query.set_families([QueryFamily::Id(family)]);
        query.set_attributes(Attributes {
            weight: parley::style::FontWeight::BOLD,
            ..Attributes::default()
        });
        query.first_available_font().unwrap().synthesis
    };
    assert_eq!(
        font_synthesis.variation_settings(),
        [(Tag::new(b"wght"), 700.0)]
    );
    let default = face_metrics(&blob, 0, font_synthesis.variation_settings()).unwrap();
    ResolvedFace {
        blob,
        index: 0,
        font_synthesis,
        axes: vec![
            (Tag::new(b"wght"), 100.0, 900.0),
            (Tag::new(b"opsz"), 8.0, 72.0),
        ],
        default,
        at: Mutex::new(Lru::new(LOCATIONS_PER_FACE)),
        used: Mutex::new(Lru::new(USED_SIZES_PER_FACE)),
    }
}

/// `opsz` at `size` after the synthesis, as `location` builds it.
fn at_size(face: &ResolvedFace, size: f32) -> Vec<(Tag, f32)> {
    let mut settings = face.synthesis().to_vec();
    settings.push((Tag::new(b"opsz"), size));
    settings
}

fn opsz_key(size: f32) -> Vec<(u32, u32)> {
    vec![(u32::from_be_bytes(*b"opsz"), size.to_bits())]
}

/// A page with more sizes of an `opsz` face than it keeps locations for
/// keeps the one it uses between all the others, where the cache used to
/// be cleared whole and rebuilt in turn (#3466). Its keys carry only what
/// the location adds to the face's synthesis.
#[test]
fn locations_past_the_limit_drop_the_least_recently_used() {
    let face = axis_face();
    let hot = 16.0;
    face.metrics_at(&at_size(&face, hot));
    for i in 0..2 * LOCATIONS_PER_FACE {
        let size = 20.0 + i as f32 * 0.25;
        face.metrics_at(&at_size(&face, size));
        face.metrics_at(&at_size(&face, hot));
    }
    let at = face.at.lock().unwrap();
    assert_eq!(at.len(), LOCATIONS_PER_FACE, "full, not cleared");
    assert!(at.contains(&opsz_key(hot)), "the size in use is kept");
    let newest = 20.0 + (2 * LOCATIONS_PER_FACE - 1) as f32 * 0.25;
    assert!(
        at.contains(&opsz_key(newest)),
        "keyed without the synthesis"
    );
}

/// The axis face's ascent is its hhea ascender, 800 units, moved by the
/// `hasc` delta (0 to 100 along `opsz`) rounded to whole units, as its
/// x-height is (module docs). skrifa does both; this pins that it still
/// does.
#[test]
fn mvar_moved_ascent_and_x_height_are_rounded_to_whole_units() {
    let blob = parley::fontique::Blob::new(Arc::new(AXIS));
    let opsz = |v: f32| face_metrics(&blob, 0, &[(Tag::new(b"opsz"), v)]).unwrap();
    assert_eq!(opsz(8.0).ascent, 800.0 / 1000.0);
    assert_eq!(opsz(20.0).ascent, 819.0 / 1000.0, "818.75 rounds up");
    assert_eq!(opsz(30.0).ascent, 834.0 / 1000.0, "834.375 rounds down");
    assert_eq!(opsz(72.0).ascent, 900.0 / 1000.0);
    assert_eq!(opsz(30.0).x_height, Some(569.0 / 1000.0), "568.75");
}

/// An OS/2 height is its whole font units times the scale, unrounded. A
/// vertical query has no horizontal advances.
#[test]
fn scaling_keeps_os2_heights_unrounded() {
    let m = inter_like();
    let at = super::size_adjust::Used::Computed(16.0);
    let f = scale(&m, at, 1.0, false);
    assert_eq!(f.x_height, Some(Length::new(1118.0 * (16.0 / 2048.0))));
    assert_eq!(f.cap_height, Some(Length::new(1490.0 * (16.0 / 2048.0))));
    assert_eq!(scale(&m, at, 1.0, true).zero_advance_measure, None);
}

/// Inter's x-height, cap height and `0` advance, in ems.
fn inter_like() -> EmMetrics {
    EmMetrics {
        x_height: Some(1118.0 / 2048.0),
        cap_height: Some(1490.0 / 2048.0),
        has_x: true,
        measured: None,
        zero_advance: Some(1292.0 / 2048.0),
        ic_width: None,
        ascent: 1984.0 / 2048.0,
        units_per_em: 2048,
        descent: 494.0 / 2048.0,
        line_gap: 0.0,
    }
}

/// With no adjustment the units are read at Chrome's sizes too (#3847):
/// 10.11px is 10.10 in whole hundredths (`10.11 * 100` is 1010.99994 in
/// `f32`), the face set at 10.09375px. Chrome 159's `10ch` of Inter there is
/// 4075/64 px, `FreeType`'s linear advance (the hmtx fraction of 10.11px
/// gives 4081/64), and its `10ex` 4/64 px under the fraction of 10.11px.
#[test]
fn an_unadjusted_face_reads_its_units_at_chromes_sizes() {
    let m = inter_like();
    let f = scale(&m, super::size_adjust::Used::Computed(10.11), 1.0, false);
    assert_eq!(f.x_height, Some(Length::new(1118.0 * (10.1 / 2048.0))));
    assert_eq!(f.ascent, Length::new(1984.0 * (10.1 / 2048.0)));
    let ch = f.zero_advance_measure.unwrap().px();
    assert_eq!(ch, parley::style::freetype_advance(1292.0, 2048, 10.1));
    assert_eq!((f64::from(ch * 10.0) * 64.0).floor(), 4075.0);
}

/// Under a `font-size-adjust` the heights are read at the effective size
/// and the advances as `FreeType`'s linear advances at the 1/64 px size
/// (#3833): 0.5 em of the effective 25.95px is 12.975px, not the drawn
/// 25.9375px's 12.96875, and an advance of 1000 units of 2048 is `FreeType`'s
/// 830000 / 65536 (a 26.6 size of 1660, a 16.16 scale of 53120).
#[test]
fn an_adjusted_face_reads_heights_and_advances_at_chromes_sizes() {
    let m = EmMetrics {
        x_height: Some(0.5),
        cap_height: None,
        has_x: true,
        measured: None,
        zero_advance: Some(1000.0 / 2048.0),
        ic_width: None,
        ascent: 0.75,
        units_per_em: 2048,
        descent: 0.25,
        line_gap: 0.0,
    };
    let used = parley::style::UsedSize {
        size: 25.9375,
        effective: 25.95,
        optical_size: 25.953,
    };
    let f = scale(&m, super::size_adjust::Used::Adjusted(used), 1.0, false);
    assert_eq!(f.x_height, Some(Length::new(0.5 * 25.95)));
    assert_eq!(f.ascent, Length::new(0.75 * 25.95));
    assert_eq!(
        f.zero_advance_measure,
        Some(Length::new(830_000.0 / 65_536.0))
    );
}
