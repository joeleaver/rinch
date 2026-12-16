use super::*;
use vello::Scene;

fn cost(id: usize, region: (u32, u32, u32, u32), textures: u32, upload: u64) -> SliceCost {
    SliceCost {
        surface_id: id,
        region,
        textures,
        upload,
    }
}

/// The record's worked case (D6): a full-window video with controls over
/// it holds the scratch target (rounded up to 128 px) and `above_in`,
/// about 2.07 windows; the cap is 4. Its uploaded frame is not counted
/// (second amendment), so a 4K frame in a 1080p window splits too.
#[test]
fn full_window_video_under_controls_fits_the_cap() {
    for (w, h) in [(1920u32, 1080u32), (3840, 2160)] {
        let window = u64::from(w) * u64::from(h) * 4;
        let mut s = slice(1, (0, 0, w, h), (w, h));
        s.above_in = Some(Scene::new());
        let c = SliceCost::of(&s);
        let scratch = u64::from(scratch_step(w)) * u64::from(scratch_step(h)) * 4;
        assert_eq!(c.upload, 0, "the frame is not counted");
        assert_eq!(split_bytes(&[c]), window + scratch);
        assert!(split_bytes(&[c]) <= split_memory_cap((w, h)));
    }
    // A 4K frame under its controls in a 1080p window.
    let mut s = slice(1, (0, 0, 1920, 1080), (3840, 2160));
    s.above_in = Some(Scene::new());
    let c = SliceCost::of(&s);
    assert_eq!(split_bytes(&[c]), 8_294_400 + 8_847_360);
    assert!(over_cap(&[], &[c], split_memory_cap((1920, 1080))).is_empty());
}

/// A video slice as paint makes one: straight alpha, rect coverage.
fn slice(id: usize, region: (u32, u32, u32, u32), extents: (u32, u32)) -> SurfaceSlice {
    SurfaceSlice {
        surface_id: id,
        region,
        above_in: None,
        above_out: None,
        own: SliceCoverage::Rect([0; 4]),
        ancestors: SliceCoverage::Rect([0; 4]),
        device_from_image: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        extents,
        straight_alpha: true,
        tainted: false,
        ink: peniko::kurbo::Rect::ZERO,
        base: None,
    }
}

/// Only a bigger window retries the cap's refusals.
#[test]
fn only_a_bigger_cap_retries_refusals() {
    assert!(cap_grew((800, 600), (801, 600)));
    assert!(!cap_grew((800, 600), (800, 600)));
    assert!(!cap_grew((800, 600), (799, 600)));
    assert!(!cap_grew((800, 600), (1600, 300)), "the same area");
}

/// The scratch target is counted once, reaching the far corner of every
/// rendered region; a slice with no rendered texture needs none.
#[test]
fn scratch_counted_once_to_the_far_corner() {
    let a = cost(1, (0, 0, 10, 10), 1, 0);
    let b = cost(2, (200, 0, 10, 300), 2, 0);
    let rect_only = cost(3, (900, 900, 10, 10), 0, 0);
    assert_eq!(split_bytes(&[a]), 400 + 128 * 128 * 4);
    assert_eq!(
        split_bytes(&[a, b, rect_only]),
        400 + 2 * 12_000 + 256 * 384 * 4
    );
    assert_eq!(split_bytes(&[rect_only]), 0);
    assert_eq!(split_bytes(&[cost(4, (0, 0, 0, 0), 0, 77)]), 77);
}

/// In paint order until one does not fit: it and every one after it,
/// even one that would fit alone.
#[test]
fn over_cap_refuses_the_first_that_does_not_fit_and_the_rest() {
    let up = |id, bytes| cost(id, (0, 0, 0, 0), 0, bytes);
    assert_eq!(
        over_cap(&[], &[up(1, 40), up(2, 61), up(3, 1)], 100),
        vec![2, 3]
    );
    assert_eq!(
        over_cap(&[], &[up(1, 40), up(2, 60)], 100),
        Vec::<usize>::new()
    );
    // What stays split from earlier frames comes first.
    assert_eq!(over_cap(&[up(9, 70)], &[up(1, 40)], 100), vec![1]);
    assert_eq!(over_cap(&[], &[up(1, 101)], 100), vec![1]);
}
