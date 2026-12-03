use super::*;
use peniko::ImageAlphaType;

/// The left edge column of the mask's ink: coverage summed per column,
/// as an x position in pixels relative to the glyph's whole-pixel origin
/// (the ink's centroid), so a quarter-pixel shift is visible.
fn ink_centroid(m: &GlyphMask) -> f64 {
    let (mut sum, mut wsum) = (0.0, 0.0);
    for y in 0..m.height {
        for x in 0..m.width {
            let c = m.data[(y * m.width + x) as usize] as f64;
            sum += c * (x as f64 + m.left as f64 + 0.5);
            wsum += c;
        }
    }
    sum / wsum
}

/// A miss rasterises and keeps; the same glyph and bucket again is a hit;
/// another bucket is another mask, its ink shifted by the bucket's
/// fraction of a pixel.
#[test]
fn buckets_are_separate_masks_shifted_by_their_fraction() {
    let f = font(INTER);
    let l = glyph_id(INTER, 'l');
    let mut atlas = GlyphAtlas::default();
    let mut stats = AtlasStats::default();
    let mut centroids = [0.0; 4];
    for b in 0..4u8 {
        atlas.lookup(&spec(&f, 13.0), &[(l, b)], false, &mut stats, |_, m| {
            centroids[b as usize] = ink_centroid(m.mask().expect("an inked glyph"));
        });
    }
    assert_eq!((stats.misses, stats.hits), (4, 0));
    atlas.lookup(
        &spec(&f, 13.0),
        &[(l, 2), (l, 2)],
        false,
        &mut stats,
        |_, _| {},
    );
    assert_eq!((stats.misses, stats.hits), (4, 2));
    for b in 1..4 {
        let shift = centroids[b] - centroids[0];
        assert!(
            (shift - b as f64 * 0.25).abs() < 0.12,
            "bucket {b}: ink moved {shift} px, not {}",
            b as f64 * 0.25
        );
    }
    // A space has no pixels: cached as empty, a hit the second time.
    let space = glyph_id(INTER, ' ');
    let mut seen = Vec::new();
    atlas.lookup(
        &spec(&f, 13.0),
        &[(space, 0), (space, 0)],
        false,
        &mut stats,
        |_, m| seen.push(m.mask().is_none()),
    );
    assert_eq!(seen, [true, true]);
    assert_eq!((stats.misses, stats.hits), (5, 3));
}

/// The GPU copy is made only when asked, once, with the coverage in all
/// four channels (premultiplied white: the shader reads the alpha), and
/// counted as an upload; its bytes are accounted.
#[test]
fn the_gpu_image_is_the_coverage_in_every_channel() {
    let f = font(INTER);
    let a = glyph_id(INTER, 'a');
    let mut atlas = GlyphAtlas::default();
    let mut stats = AtlasStats::default();
    atlas.lookup(&spec(&f, 13.0), &[(a, 1)], false, &mut stats, |_, m| {
        assert!(m.mask().unwrap().gpu_image().is_none());
    });
    let before = atlas.bytes();
    let mut checked = false;
    atlas.lookup(
        &spec(&f, 13.0),
        &[(a, 1), (a, 1)],
        true,
        &mut stats,
        |_, m| {
            let m = m.mask().unwrap();
            let img = m.gpu_image().expect("made for a GPU draw");
            assert_eq!((img.width, img.height), (m.width, m.height));
            assert_eq!(img.alpha_type, ImageAlphaType::AlphaPremultiplied);
            let px: &[u8] = img.data.as_ref();
            for (i, &c) in m.data.iter().enumerate() {
                assert_eq!(px[i * 4..i * 4 + 4], [c, c, c, c]);
            }
            checked = true;
        },
    );
    assert!(checked);
    assert_eq!(stats.uploads, 1, "one upload, not one per draw");
    assert_eq!(
        atlas.bytes() - before,
        atlas_mask_len(&mut atlas, &f, a) * 4
    );
}

fn atlas_mask_len(atlas: &mut GlyphAtlas, f: &FontData, id: u32) -> usize {
    let mut n = 0;
    atlas.lookup(
        &spec(f, 13.0),
        &[(id, 1)],
        false,
        &mut AtlasStats::default(),
        |_, m| n = m.mask().unwrap().data.len(),
    );
    n
}

/// A colour glyph (the bundled emoji face's CBDT strike) is a colour
/// mask, premultiplied, and gets no GPU copy: Vello draws colour glyphs
/// itself.
#[test]
fn a_colour_glyph_is_kept_as_colour() {
    let f = font(EMOJI);
    let id = glyph_id(EMOJI, '\u{1F600}');
    assert_ne!(id, 0);
    let mut atlas = GlyphAtlas::default();
    let mut stats = AtlasStats::default();
    let mut kind = None;
    atlas.lookup(&spec(&f, 20.0), &[(id, 0)], true, &mut stats, |_, m| {
        let m = m.mask().expect("an emoji has pixels");
        kind = Some(m.kind);
        assert!(m.gpu_image().is_none());
        assert_eq!(m.data.len(), (m.width * m.height * 4) as usize);
    });
    assert_eq!(
        kind,
        Some(MaskKind::Color {
            premultiplied: true
        })
    );
    assert_eq!(stats.uploads, 0);
}
