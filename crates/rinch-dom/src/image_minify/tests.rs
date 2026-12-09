//! Tests of the minified copies and their filter.

use super::*;

#[test]
fn transparent_pixels_add_no_colour() {
    // A red opaque pixel beside a transparent *green* one, drawn to
    // 1x1 (bilinear: the other axis is not reduced): red at half alpha,
    // not a red-green blend.
    let src = [255, 0, 0, 255, 0, 255, 0, 0];
    assert_eq!(mip_downscale(&src, 2, 1, 1, 1), vec![255, 0, 0, 128]);
    // The same through the 2x2 path: opaque red, transparent green,
    // half-alpha blue (premultiplied 128) and transparent black sum to
    // (255, 0, 128, 383) >> 2 = (63, 0, 32, 95), unpremultiplied.
    let src = [255, 0, 0, 255, 0, 255, 0, 0, 0, 0, 255, 128, 0, 0, 0, 0];
    assert_eq!(mip_downscale(&src, 2, 2, 1, 1), vec![169, 0, 86, 95]);
}

/// Each level is the 2x2 sum shifted right by 2 (truncated, so 1+1+1+2
/// is 1, not 1.25 rounded), level by level; an odd side is 1-2-1; a
/// size no halving reaches is resampled bilinearly from the level.
#[test]
fn levels_truncate_like_skia() {
    let grey = |v: &[u8]| -> Vec<u8> { v.iter().flat_map(|&g| [g, g, g, 255]).collect() };
    let rows = |row: &[u8], n: usize| -> Vec<u8> { grey(&row.repeat(n)) };
    // 2x2 -> 1x1: (1 + 1 + 1 + 2) >> 2 = 1.
    assert_eq!(mip_downscale(&grey(&[1, 1, 1, 2]), 2, 2, 1, 1), grey(&[1]));
    // 4x4 -> 1x1 by two levels: (10+13+10+13)>>2 = 11, (20+27+20+27)>>2
    // = 23, then (11 + 23 + 11 + 23) >> 2 = 17; one average is 17.5.
    assert_eq!(
        mip_downscale(&rows(&[10, 13, 20, 27], 4), 4, 4, 1, 1),
        grey(&[17])
    );
    // 3x3 -> 1x1: 1-2-1 both ways, (0 + 200 + 255) * 4 >> 4 = 113.
    assert_eq!(
        mip_downscale(&rows(&[0, 100, 255], 3), 3, 3, 1, 1),
        grey(&[113])
    );
    // 5x5 -> 2x2: output i is 1-2-1 over 2i, 2i+1, 2i+2.
    assert_eq!(
        mip_downscale(&rows(&[0, 40, 80, 120, 160], 5), 5, 5, 2, 2),
        grey(&[40, 120, 40, 120])
    );
    // 5x5 -> 3x3 (level 1 of an odd side, `ceil(5 / 2)`): no halving
    // reaches it, so the picture is resampled bilinearly at centres
    // 1/3, 2 and 11/3: 13.3, 80, 146.7.
    assert_eq!(
        mip_downscale(&rows(&[0, 40, 80, 120, 160], 5), 5, 5, 3, 3),
        rows(&[13, 80, 147], 3)
    );
}

/// A copy not drawn for `MINIFY_IDLE_FRAMES` painted frames is let go,
/// and its bytes with it; one drawn in time is kept.
#[test]
fn idle_copies_are_let_go() {
    let img = DecodedImage::new(vec![255; 100 * 100 * 4], 100, 100);
    begin_frame();
    let held = held_bytes();
    assert!(minified(&img, Affine::scale(0.4)).is_some());
    assert_eq!(held_bytes(), held + 50 * 50 * 8);
    for _ in 0..MINIFY_IDLE_FRAMES {
        begin_frame();
    }
    assert_eq!(held_bytes(), held + 50 * 50 * 8, "kept until idle");
    let made_before = made();
    assert!(minified(&img, Affine::scale(0.4)).is_some());
    assert_eq!(made(), made_before, "a hit renews it");
    for _ in 0..=MINIFY_IDLE_FRAMES {
        begin_frame();
    }
    assert_eq!(held_bytes(), held, "let go");
    assert!(minified(&img, Affine::scale(0.4)).is_some());
    assert_eq!(made(), made_before + 1, "made again");
}

/// The budget refuses a copy past it within a frame, and starts again
/// with the next frame.
#[test]
fn the_work_budget_is_per_frame() {
    let _budget = test_work_budget(100 * 100);
    let a = DecodedImage::new(vec![255; 100 * 100 * 4], 100, 100);
    let b = DecodedImage::new(vec![255; 100 * 100 * 4], 100, 100);
    begin_frame();
    let (made0, refused0) = (made(), refusals());
    assert!(minified(&a, Affine::scale(0.4)).is_some());
    assert!(minified(&b, Affine::scale(0.4)).is_none(), "over budget");
    assert_eq!((made(), refusals()), (made0 + 1, refused0 + 1));
    // A copy already made costs nothing.
    assert!(minified(&a, Affine::scale(0.4)).is_some());
    begin_frame();
    assert!(minified(&b, Affine::scale(0.4)).is_some(), "the next frame");
    assert_eq!(made(), made0 + 2);
}

/// An image larger than the whole frame budget is made across frames
/// (#2747), a band of rows at a time, byte for byte what `mip_downscale`
/// makes in one go: even and odd sides, a level-1 draw of an odd side (no
/// halving, only the premultiplied picture resampled), deeper levels, a
/// 1px-wide picture, translucent and opaque. On a budget of 0 it still
/// makes a row each frame.
#[test]
fn a_picture_over_the_whole_budget_is_made_across_frames() {
    let picture = |w: u32, h: u32, translucent: bool| {
        let mut px = Vec::with_capacity(w as usize * h as usize * 4);
        for y in 0..h {
            for x in 0..w {
                let v = (x * 37 + y * 101) % 251;
                let a = if translucent {
                    (x * 13 + y * 7) % 256
                } else {
                    255
                };
                px.extend([v as u8, (v * 3 % 256) as u8, (255 - v) as u8, a as u8]);
            }
        }
        DecodedImage::new(px, w, h)
    };
    // The last field: the fewest frames it takes (a one-row level is
    // made in one).
    for (w, h, scale, translucent, budget, min_frames) in [
        (64, 48, 0.2, true, 300, 3),
        (61, 47, 0.5, true, 200, 3),
        (61, 47, 0.5, false, 200, 3),
        (61, 47, 0.13, true, 500, 3),
        (1, 90, 0.1, true, 10, 3),
        (90, 1, 0.1, false, 10, 1),
        (33, 35, 0.3, true, 0, 3),
    ] {
        let img = picture(w, h, translucent);
        let t = Affine::scale(scale);
        let (dw, dh) = target_size(&img, t).expect("minified");
        let want = mip_downscale(&img.data, w, h, dw, dh);
        let _budget = test_work_budget(budget);
        let (made0, refused0) = (made(), refusals());
        let mut frames = 0;
        let got = loop {
            begin_frame();
            frames += 1;
            assert!(frames < 400, "{w}x{h} at {scale}: no progress");
            if let Some(copy) = minified(&img, t) {
                break copy;
            }
        };
        assert!(frames >= min_frames, "{w}x{h}: made in {frames} frames");
        assert_eq!(made(), made0 + 1);
        assert_eq!(refusals(), refused0 + frames - 1, "refused until made");
        assert_eq!((got.width, got.height), (dw, dh));
        assert_eq!(&got.data[..], &want[..], "{w}x{h} at {scale} differs");
        assert!(
            CACHE.with_borrow(|c| c.jobs.is_empty()),
            "the job is let go"
        );
    }
}

/// The budget is shared: on a frame another image has already spent,
/// the big image's job makes no row (it is forced a row only on a frame
/// that has made nothing else), and makes rows on the next.
#[test]
fn a_job_makes_no_row_on_a_frame_another_image_spent() {
    let _budget = test_work_budget(100 * 100);
    let small = DecodedImage::new(vec![255; 100 * 100 * 4], 100, 100);
    let big = DecodedImage::new(vec![255; 200 * 200 * 4], 200, 200);
    let key = (big.id(), 50, 50);
    let rows = || CACHE.with_borrow(|c| c.jobs.get(&key).map(|j| (j.next_rows, j.level.is_some())));
    begin_frame();
    assert!(
        minified(&small, Affine::scale(0.4)).is_some(),
        "spends it all"
    );
    assert!(minified(&big, Affine::scale(0.2)).is_none());
    assert_eq!(rows(), Some((0, false)), "a row made past the budget");
    begin_frame();
    assert!(minified(&big, Affine::scale(0.2)).is_none());
    assert!(rows().is_some_and(|r| r != (0, false)), "no progress");
}

/// A level-1 draw of an odd side has no halving: the job only scans an
/// opaque picture and keeps nothing, borrowing it at the end as
/// `mip_downscale` does; a picture translucent only near the bottom keeps
/// rows from its first translucent band on, and is still byte for byte
/// `mip_downscale`'s.
#[test]
fn an_opaque_source_is_borrowed_not_copied() {
    let _budget = test_work_budget(61 * 10);
    let key_of = |img: &DecodedImage| (img.id(), 31, 24);
    let held = |key| CACHE.with_borrow(|c| c.jobs.get(&key).map(|j| j.next.len()));
    for translucent_from in [None, Some(40)] {
        let mut px = Vec::new();
        for y in 0..47u32 {
            for x in 0..61u32 {
                let a = match translucent_from {
                    Some(t) if y >= t => 100,
                    _ => 255,
                };
                px.extend([(x * 4) as u8, (y * 5) as u8, 90, a]);
            }
        }
        let img = DecodedImage::new(px, 61, 47);
        let t = Affine::scale(0.5);
        assert_eq!(target_size(&img, t), Some((31, 24)));
        let want = mip_downscale(&img.data, 61, 47, 31, 24);
        begin_frame();
        assert!(minified(&img, t).is_none());
        assert_eq!(held(key_of(&img)), Some(0), "an opaque band was copied");
        let got = loop {
            begin_frame();
            if let Some(copy) = minified(&img, t) {
                break copy;
            }
            if translucent_from.is_none() {
                assert_eq!(held(key_of(&img)), Some(0));
            }
        };
        assert_eq!(&got.data[..], &want[..], "{translucent_from:?}");
    }
}

/// A level in progress that stops being drawn is let go.
#[test]
fn an_abandoned_job_is_let_go() {
    let _budget = test_work_budget(100);
    let img = DecodedImage::new(vec![255; 40 * 40 * 4], 40, 40);
    begin_frame();
    assert!(minified(&img, Affine::scale(0.2)).is_none());
    assert_eq!(CACHE.with_borrow(|c| c.jobs.len()), 1);
    for _ in 0..=JOB_IDLE_FRAMES {
        begin_frame();
    }
    assert!(CACHE.with_borrow(|c| c.jobs.is_empty()));
}

#[test]
fn target_size_by_axis() {
    let img = DecodedImage::new(vec![0; 300 * 200 * 4], 300, 200);
    // Above 1/2: level 0, drawn from the image itself.
    assert_eq!(target_size(&img, Affine::scale(0.6)), None);
    assert_eq!(target_size(&img, Affine::scale(0.51)), None);
    // (1/4, 1/2]: level 1, the half-size image; (1/8, 1/4]: level 2.
    assert_eq!(target_size(&img, Affine::scale(0.5)), Some((150, 100)));
    assert_eq!(target_size(&img, Affine::scale(0.49)), Some((150, 100)));
    assert_eq!(
        target_size(&img, Affine::scale(1.0 / 3.0)),
        Some((150, 100))
    );
    assert_eq!(target_size(&img, Affine::scale(0.25)), Some((75, 50)));
    assert_eq!(target_size(&img, Affine::scale(0.2)), Some((75, 50)));
    // Each side halved rounding up (as Chrome sizes a level), never
    // below 1.
    assert_eq!(target_size(&img, Affine::scale(0.1)), Some((38, 25)));
    let odd = DecodedImage::new(vec![0; 599 * 597 * 4], 599, 597);
    // 299x298 of 599x597 is reached by level 1, 300x299.
    assert_eq!(
        target_size(
            &odd,
            Affine::scale_non_uniform(299.0 / 599.0, 298.0 / 597.0)
        ),
        Some((300, 299))
    );
    assert_eq!(target_size(&img, Affine::scale(0.001)), Some((1, 1)));
    // The level is the larger axis scale's, as Skia picks it: 0.6x by
    // 0.3x samples the image itself, 0.3x by 0.1x the half-size level.
    assert_eq!(target_size(&img, Affine::scale_non_uniform(0.6, 0.3)), None);
    assert_eq!(
        target_size(&img, Affine::scale_non_uniform(0.3, 0.1)),
        Some((150, 100))
    );
    assert_eq!(target_size(&img, Affine::scale_non_uniform(0.3, 2.0)), None);
    // A continuous zoom from 0.30x to 0.49x makes 1 level, not 20.
    let levels: std::collections::HashSet<_> = (0..20)
        .map(|i| target_size(&img, Affine::scale(0.30 + 0.01 * i as f64)))
        .collect();
    assert_eq!(levels.len(), 1, "{levels:?}");
    // A rotation does not change the scale.
    assert_eq!(
        target_size(&img, Affine::rotate(0.7) * Affine::scale(0.4)),
        Some((150, 100))
    );
    // Bilinear below 1x on either axis.
    assert!(smooth(Affine::scale(0.76)));
    assert!(smooth(Affine::scale_non_uniform(2.0, 0.6)));
    assert!(!smooth(Affine::scale(1.0)));
    assert!(!smooth(Affine::scale(1.5)));
}
