use super::*;

/// Past the budget the entries drawn longest ago go first, down to three
/// quarters of it: of glyphs drawn in generations 1..=n, the newest stay.
/// Red against an eviction that drops newest-first or clears everything.
#[test]
fn eviction_drops_the_least_recently_drawn() {
    let f = font(INTER);
    let ids: Vec<u32> = "abcdefghijklmnop"
        .chars()
        .map(|c| glyph_id(INTER, c))
        .collect();
    let mut atlas = GlyphAtlas::default();
    let mut stats = AtlasStats::default();
    // One glyph a generation.
    for &id in &ids {
        stats.evictions += atlas.begin_frame();
        atlas.lookup(&spec(&f, 24.0), &[(id, 0)], false, &mut stats, |_, _| {});
    }
    let total = atlas.bytes();
    // Touch the oldest glyph again: it is now the newest.
    stats.evictions += atlas.begin_frame();
    atlas.lookup(
        &spec(&f, 24.0),
        &[(ids[0], 0)],
        false,
        &mut stats,
        |_, _| {},
    );
    assert_eq!(stats.evictions, 0);
    // Shrink the budget so about half must go, and trigger it with a hit.
    atlas.set_budget(total / 2);
    stats.evictions += atlas.begin_frame();
    atlas.lookup(
        &spec(&f, 24.0),
        &[(ids[0], 0)],
        false,
        &mut stats,
        |_, _| {},
    );
    assert!(
        atlas.bytes() <= total / 2 / 4 * 3,
        "{} > 3/4 of the budget",
        atlas.bytes()
    );
    assert!(stats.evictions > 0);
    // Which are left: ids[0] (just drawn) and a suffix of the rest.
    let kept: Vec<usize> = (0..ids.len())
        .filter(|&i| atlas.holds(&spec(&f, 24.0), ids[i], 0))
        .collect();
    assert!(kept.contains(&0), "the glyph drawn last stays: {kept:?}");
    let rest: Vec<usize> = kept.iter().copied().filter(|&i| i != 0).collect();
    assert!(!rest.is_empty(), "something besides ids[0] stays: {kept:?}");
    let first = rest[0];
    assert!(
        rest == (first..ids.len()).collect::<Vec<_>>(),
        "the newest survive, the oldest go: kept {kept:?}"
    );
    assert!(first > 1, "the oldest went: kept {kept:?}");
}

/// One frame drawing more than the whole budget still draws every glyph
/// (each `draw` sees its mask), and the atlas is back under budget after.
#[test]
fn a_frame_bigger_than_the_budget_still_draws() {
    let f = font(INTER);
    let ids: Vec<(u32, u8)> = "abcdefghijklmnopqrstuvwxyz"
        .chars()
        .map(|c| (glyph_id(INTER, c), 0))
        .collect();
    let mut atlas = GlyphAtlas::with_budget(4096);
    let mut stats = AtlasStats::default();
    let mut drawn = 0;
    let _ = atlas.lookup(&spec(&f, 40.0), &ids, false, &mut stats, |_, m| {
        drawn += m.mask().is_some() as usize
    });
    assert_eq!(drawn, ids.len());
    // The frame's own masks are kept, over budget (review of #2301): the
    // next frame of the same page draws them again from the atlas.
    let big = atlas.bytes();
    assert!(big > 3 * 4096, "{big}");
    assert_eq!(stats.evictions, 0);
    // Once no recent frame draws them, the next lookup past the budget
    // drops them, down to the working set of what is drawn now.
    let digit = [(glyph_id(INTER, '1'), 0)];
    for _ in 0..5 {
        stats.evictions += atlas.begin_frame();
        let _ = atlas.lookup(&spec(&f, 40.0), &digit, false, &mut stats, |_, _| {});
    }
    assert!(stats.evictions >= 20, "most letters went: {stats:?}");
    assert!(atlas.bytes() <= 4096, "{}", atlas.bytes());
    assert!(atlas.holds(&spec(&f, 40.0), digit[0].0, 0));
}
