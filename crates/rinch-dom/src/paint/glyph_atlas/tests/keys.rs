use super::*;

/// The device size, the emboldening and the hinting are in the key.
#[test]
fn size_embolden_and_hinting_are_keys() {
    let f = font(INTER);
    let a = glyph_id(INTER, 'a');
    let mut atlas = GlyphAtlas::default();
    let mut stats = AtlasStats::default();
    let mut widths = Vec::new();
    for (size, embolden, hint) in [
        (13.0, 0.0, true),
        (26.0, 0.0, true),
        (13.0, 0.5, true),
        (13.0, 0.0, false),
    ] {
        let s = RunSpec {
            foreground: [0; 3],
            font: &f,
            size,
            hint,
            embolden,
            synthetic_bold: 0.0,
            skew: 0.0,
            coords: &[],
            lcd: None,
        };
        atlas.lookup(&s, &[(a, 0)], false, &mut stats, |_, m| {
            let m = m.mask().unwrap();
            widths.push((m.width, m.data.iter().map(|&c| c as u64).sum::<u64>()));
        });
    }
    assert_eq!(stats.misses, 4, "four runs, four masks");
    assert!(
        widths[1].0 > widths[0].0 * 3 / 2,
        "twice the size: {widths:?}"
    );
    assert!(
        widths[2].1 > widths[0].1,
        "emboldened has more ink: {widths:?}"
    );
}

/// A run's faux bold and faux italic are in the key (#2296): a faux-bold
/// or slanted mask never serves the regular run, nor a faux bold the run
/// only darkened by the same amount, though the two expansions are one
/// and rasterise the same pixels. Each run is looked up twice: a miss and
/// then a hit of its own.
#[test]
fn synthesis_is_in_the_key() {
    let f = font(INTER);
    let a = glyph_id(INTER, 'a');
    let mut atlas = GlyphAtlas::default();
    let runs = [
        // (darkening, faux bold, skew)
        (0.0, 0.0, 0.0),
        (0.0, 0.3, 0.0),
        (0.3, 0.0, 0.0),
        (0.0, 0.0, 0.25),
        (0.1, 0.2, 0.25),
    ];
    let mut masks = Vec::new();
    for (embolden, synthetic_bold, skew) in runs {
        let s = RunSpec {
            foreground: [0; 3],
            font: &f,
            size: 13.0,
            hint: true,
            embolden,
            synthetic_bold,
            skew,
            coords: &[],
            lcd: None,
        };
        for pass in 0..2 {
            let mut stats = AtlasStats::default();
            atlas.lookup(&s, &[(a, 1)], false, &mut stats, |_, m| {
                if pass == 0 {
                    let m = m.mask().unwrap();
                    masks.push((m.left, m.top, m.data.clone()));
                }
            });
            assert_eq!(
                (stats.misses, stats.hits),
                if pass == 0 { (1, 0) } else { (0, 1) },
                "{embolden} + {synthetic_bold}, skew {skew}, pass {pass}"
            );
        }
        assert!(atlas.holds(&s, a, 1));
    }
    assert_eq!(atlas.run_keys().len(), runs.len(), "a run each");
    assert_eq!(
        atlas.run_synthesis(),
        runs.iter().map(|r| (r.1, r.2)).collect::<Vec<_>>()
    );
    let ink = |m: &(i32, i32, Vec<u8>)| m.2.iter().map(|&c| c as u64).sum::<u64>();
    assert!(ink(&masks[1]) > ink(&masks[0]), "faux bold has more ink");
    assert_eq!(
        masks[1], masks[2],
        "faux bold and darkening are one expansion"
    );
    assert_ne!(masks[3].2, masks[0].2, "the skew slants the glyph");
}

/// A run holds its font file's blob, so the shared source cache hands the
/// file back under the same id while the atlas has masks for it
/// (`fonts::shared_source_cache`); evicted, it lets go. Red if the run keeps
/// only the id: the blob dies with the caller's last layout, and the face
/// comes back as a new font.
#[test]
fn a_run_holds_its_font_file_until_it_is_evicted() {
    let f = font(INTER);
    let weak = f.data.downgrade();
    let a = glyph_id(INTER, 'a');
    let mut atlas = GlyphAtlas::with_budget(1);
    let mut stats = AtlasStats::default();
    atlas.begin_frame();
    atlas.lookup(&spec(&f, 13.0), &[(a, 0)], false, &mut stats, |_, _| {});
    drop(f);
    assert!(weak.upgrade().is_some(), "the run holds the blob");
    // Two frames that draw nothing: the run is no longer protected, and the
    // atlas, over its budget, evicts it.
    atlas.begin_frame();
    atlas.begin_frame();
    assert!(atlas.is_empty(), "the run was evicted");
    assert!(weak.upgrade().is_none(), "and its blob let go");
}
