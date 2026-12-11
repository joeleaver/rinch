//! #3316: a glyph placed by a whole-pixel translation is drawn through
//! `draw_pixmap`'s integer offset (tiny-skia's rect fill, no path and so no
//! allocation) instead of as a transform. The two must draw the same pixels,
//! over any background, through a clip mask, at any opacity, and clipped by
//! the pixmap's edges.

use tiny_skia::{FillRule, Mask, PathBuilder, Pixmap, PixmapPaint, PixmapRef, Transform};

use super::glyph_blit::draw_placed;

/// A deterministic byte stream (xorshift), so every texel, background pixel
/// and mask value differs from its neighbours.
fn bytes(seed: u32, n: usize) -> Vec<u8> {
    let mut x = seed.max(1);
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x >> 8) as u8
        })
        .collect()
}

/// `n` premultiplied RGBA pixels from `seed`.
fn premultiplied(seed: u32, n: usize) -> Vec<u8> {
    let mut v = bytes(seed, n * 4);
    for p in v.as_chunks_mut::<4>().0 {
        let a = p[3] as u16;
        for c in &mut p[..3] {
            *c = ((*c as u16 * a + 127) / 255) as u8;
        }
    }
    v
}

fn background(w: u32, h: u32, seed: u32) -> Pixmap {
    let mut p = Pixmap::new(w, h).unwrap();
    p.data_mut()
        .copy_from_slice(&premultiplied(seed, (w * h) as usize));
    p
}

/// An antialiased circle's mask, so the clip has every coverage value.
fn circle_mask(w: u32, h: u32) -> Mask {
    let mut m = Mask::new(w, h).unwrap();
    let path = PathBuilder::from_circle(w as f32 / 2.0, h as f32 / 2.0, w as f32 / 3.0).unwrap();
    m.fill_path(&path, FillRule::Winding, true, Transform::identity());
    m
}

#[test]
fn a_whole_pixel_placement_draws_what_the_transform_draws() {
    let (w, h) = (40, 30);
    let (gw, gh) = (9_u32, 7_u32);
    let glyph = premultiplied(7, (gw * gh) as usize);
    let src = PixmapRef::from_bytes(&glyph, gw, gh).unwrap();
    let mask = circle_mask(w, h);
    // Inside, across each edge, and wholly outside.
    let places = [
        (3, 4),
        (15, 11),
        (-4, 2),
        (35, -3),
        (36, 26),
        (-20, 5),
        (50, 50),
    ];
    for (x, y) in places {
        for clip in [None, Some(&mask)] {
            for opacity in [1.0, 0.5] {
                let paint = PixmapPaint {
                    opacity,
                    ..PixmapPaint::default()
                };
                let ts = Transform::from_translate(x as f32, y as f32);
                let mut general = background(w, h, 11);
                general.draw_pixmap(0, 0, src, &paint, ts, clip);
                let mut placed = background(w, h, 11);
                draw_placed(&mut placed, src, &paint, ts, clip);
                assert!(
                    general.data() == placed.data(),
                    "at ({x}, {y}), clip {}, opacity {opacity}: the offset draw differs",
                    clip.is_some()
                );
            }
        }
    }
}

/// A placement that is not a whole-pixel translation is still drawn as a
/// transform (the offset could not express it).
#[test]
fn a_fractional_or_scaled_placement_keeps_its_transform() {
    let (gw, gh) = (5_u32, 5_u32);
    let glyph = premultiplied(3, (gw * gh) as usize);
    let src = PixmapRef::from_bytes(&glyph, gw, gh).unwrap();
    for ts in [
        Transform::from_translate(3.5, 2.0),
        Transform::from_row(2.0, 0.0, 0.0, 2.0, 4.0, 4.0),
        Transform::from_row(1.0, 0.2, 0.0, 1.0, 4.0, 4.0),
    ] {
        let mut general = background(20, 20, 5);
        general.draw_pixmap(0, 0, src, &PixmapPaint::default(), ts, None);
        let mut placed = background(20, 20, 5);
        draw_placed(&mut placed, src, &PixmapPaint::default(), ts, None);
        assert!(general.data() == placed.data(), "{ts:?} drew differently");
    }
}
