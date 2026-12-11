//! #2254 (the review gaps of #2251): each glyph blit helper on its own, at a
//! half pixel and under an uneven scale, where the glyph atlas's whole-pixel
//! origins do not reach it. Every texel of a glyph image must be drawn, and
//! drawn as often as every other.

use super::glyph_blit::{blit_alpha_mask_into, blit_color_glyph_into, blit_premultiplied_into};
use super::*;

/// A 4x3 glyph image whose texel `(x, y)` has red `40 * x + 20` and green
/// `60 * y + 30`, all opaque: each texel is told apart by its colour.
fn ramp() -> Vec<u8> {
    (0..3_u32)
        .flat_map(|y| (0..4_u32).map(move |x| [(40 * x + 20) as u8, (60 * y + 30) as u8, 9, 255]))
        .flatten()
        .collect()
}

/// How many device pixels each texel of [`ramp`] landed on.
fn counts(pixmap: &Pixmap) -> [[u32; 4]; 3] {
    let mut n = [[0_u32; 4]; 3];
    for p in pixmap.data().as_chunks::<4>().0 {
        if p[3] != 0 {
            let (x, y) = ((p[0] as usize - 20) / 40, (p[1] as usize - 30) / 60);
            n[y][x] += 1;
        }
    }
    n
}

/// `(gx, gy, transform)` placements and the pixels each texel must get.
fn placements() -> [(f32, f32, Transform, u32); 5] {
    [
        (10.0, 10.0, Transform::identity(), 1),
        (10.5, 10.0, Transform::identity(), 1),
        (10.0, 10.5, Transform::identity(), 1),
        (10.5, 10.5, Transform::identity(), 1),
        // Off the atlas's grid: an uneven scale, the glyph's corner at
        // device (21.5, 31.5).
        (
            10.25,
            10.5,
            Transform::from_row(2.0, 0.0, 0.0, 3.0, 1.0, 0.0),
            6,
        ),
    ]
}

#[test]
fn a_premultiplied_colour_glyph_on_a_half_pixel_keeps_every_texel() {
    let data = ramp();
    for (gx, gy, ts, want) in placements() {
        let mut pixmap = Pixmap::new(64, 64).unwrap();
        blit_premultiplied_into(&mut pixmap, None, &data, 4, 3, gx, gy, ts, 255);
        let n = counts(&pixmap);
        assert!(
            n.iter().flatten().all(|&c| c == want),
            "at ({gx}, {gy}) under {ts:?}: pixels per texel {n:?}"
        );
    }
}

#[test]
fn a_straight_colour_glyph_on_a_half_pixel_keeps_every_texel() {
    let data = ramp();
    let mut scratch = Vec::new();
    for (gx, gy, ts, want) in placements() {
        let mut pixmap = Pixmap::new(64, 64).unwrap();
        blit_color_glyph_into(&mut pixmap, None, &mut scratch, &data, 4, 3, gx, gy, ts);
        let n = counts(&pixmap);
        assert!(
            n.iter().flatten().all(|&c| c == want),
            "at ({gx}, {gy}) under {ts:?}: pixels per texel {n:?}"
        );
    }
}

#[test]
fn a_coverage_glyph_on_a_half_pixel_keeps_every_texel() {
    // Coverage `10 + 20 * x + 80 * y` per texel, drawn in opaque white: the
    // texel is read back from the pixel's alpha.
    let mask: Vec<u8> = (0..3_u32)
        .flat_map(|y| (0..4_u32).map(move |x| (10 + 20 * x + 80 * y) as u8))
        .collect();
    let mut scratch = Vec::new();
    for (gx, gy, ts, want) in placements() {
        let mut pixmap = Pixmap::new(64, 64).unwrap();
        blit_alpha_mask_into(
            &mut pixmap,
            None,
            &mut scratch,
            &mask,
            4,
            3,
            gx,
            gy,
            [255, 255, 255, 255],
            ts,
        );
        let mut n = [[0_u32; 4]; 3];
        for p in pixmap.data().as_chunks::<4>().0 {
            if p[3] != 0 {
                let v = p[3] as u32 - 10;
                n[(v / 80) as usize][((v % 80) / 20) as usize] += 1;
            }
        }
        assert!(
            n.iter().flatten().all(|&c| c == want),
            "at ({gx}, {gy}) under {ts:?}: pixels per texel {n:?}"
        );
    }
}
