use super::*;
use crate::paint::text_rasterization::{LcdFilter, SubpixelOrder};

#[test]
fn kept_outline_masks_are_renders_masks() {
    const INTER: &[u8] = include_bytes!("../../../../assets/fonts/Inter-Regular.ttf");
    let f = FontData::new(Blob::new(std::sync::Arc::new(INTER)), 0);
    let face = swash::FontRef::from_index(INTER, 0).unwrap();
    let lcd = |order| {
        Some(LcdMode {
            order,
            filter: LcdFilter::Default,
        })
    };
    for (embolden, synthetic_bold, skew, lcd) in [
        (0.0, None),
        (6.0 / 64.0, None),
        // Stage 3: an LCD run stretches the kept outline as `Render`
        // stretches the one it scales.
        (0.0, lcd(SubpixelOrder::Rgb)),
        (6.0 / 64.0, lcd(SubpixelOrder::Rgb)),
        (6.0 / 64.0, lcd(SubpixelOrder::VBgr)),
    ]
    .into_iter()
    .map(|(e, l)| (e, 0.0, 0.0, l))
    // #2296: a faux bold on top of the darkening, and a faux italic's
    // shear, on each mask kind.
    .chain([
        (6.0 / 64.0, 0.27, 0.25, None),
        (0.0, 0.0, 0.25, None),
        (6.0 / 64.0, 0.27, 0.25, lcd(SubpixelOrder::Rgb)),
        (6.0 / 64.0, 0.27, 0.25, lcd(SubpixelOrder::VBgr)),
    ]) {
        let spec = RunSpec {
            foreground: [0; 3],
            font: &f,
            size: 13.0,
            hint: true,
            embolden,
            synthetic_bold,
            skew,
            coords: &[],
            lcd,
        };
        let mut atlas = GlyphAtlas::default();
        let mut n = 0;
        for ch in "aHg1 ".chars() {
            let id = face.charmap().map(ch) as u32;
            for b in 0..SUBPIXEL_BUCKETS {
                let want = atlas.rasterise_uncached(&spec, id, b);
                let _ = atlas.lookup(
                    &spec,
                    &[(id, b)],
                    false,
                    &mut AtlasStats::default(),
                    |_, m| {
                        let got = m.mask();
                        assert_eq!(want.is_some(), got.is_some(), "{ch} bucket {b}");
                        if let (Some(w), Some(g)) = (&want, got) {
                            assert_eq!(
                                (w.left, w.top, w.width, w.height),
                                (g.left, g.top, g.width, g.height),
                                "{ch} bucket {b} embolden {embolden}"
                            );
                            assert_eq!(w.data, g.data, "{ch} bucket {b} embolden {embolden}");
                            n += 1;
                        }
                    },
                );
            }
        }
        assert!(n >= 16, "four inked glyphs at four buckets: {n}");
    }
}
