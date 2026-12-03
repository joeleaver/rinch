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

/// Forgetting a font file's bytes drops every run drawn in them, under each
/// blob that wraps them (an app's face is registered once per font context),
/// and lets the bytes go; a run in other bytes, even an identical copy, stays
/// (#2101: an app's owned faces must not outlive it in the thread's atlas).
#[test]
fn forgetting_font_bytes_drops_their_runs_under_every_blob() {
    let owned: std::sync::Arc<[u8]> = INTER.into();
    let blob =
        |b: &std::sync::Arc<[u8]>| FontData::new(Blob::new(std::sync::Arc::new(b.clone())), 0);
    let (one, two) = (blob(&owned), blob(&owned));
    assert_ne!(one.data.id(), two.data.id(), "two blobs over the bytes");
    let other = font(INTER);
    let a = glyph_id(INTER, 'a');
    let mut atlas = GlyphAtlas::default();
    let mut stats = AtlasStats::default();
    atlas.begin_frame();
    for f in [&one, &two, &other] {
        atlas.lookup(&spec(f, 13.0), &[(a, 0)], false, &mut stats, |_, _| {});
    }
    assert_eq!(atlas.run_keys().len(), 3);
    let other_bytes = {
        let mut alone = GlyphAtlas::default();
        alone.begin_frame();
        alone.lookup(&spec(&other, 13.0), &[(a, 0)], false, &mut stats, |_, _| {});
        alone.bytes()
    };
    drop((one, two));
    assert!(
        std::sync::Arc::strong_count(&owned) > 1,
        "the runs hold the bytes"
    );

    assert_eq!(atlas.forget_font_bytes(&owned), 2);
    assert_eq!(std::sync::Arc::strong_count(&owned), 1, "and let them go");
    assert_eq!(atlas.run_keys().len(), 1, "the copy's run stays");
    assert_eq!(
        atlas.bytes(),
        other_bytes,
        "the dropped runs' bytes are unaccounted"
    );
    assert_eq!(atlas.forget_font_bytes(&owned), 0, "nothing left to forget");
    assert!(atlas.holds(&spec(&other, 13.0), a, 0));
}
