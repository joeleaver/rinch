//! The smooth-scroll curve against Chromium's durations and Chrome's
//! samples (#2287, #2291).

use super::scroll_curve::*;

#[test]
fn durations_are_chromiums_inverse_delta() {
    assert!((segment_duration_ms(40.0) - 200.0).abs() < 1e-9);
    assert!((segment_duration_ms(120.0) - 200.0).abs() < 1e-9);
    assert!((segment_duration_ms(-300.0) - 150.0).abs() < 1e-9);
    assert!((segment_duration_ms(480.0) - 100.0).abs() < 1e-9);
    assert!((segment_duration_ms(5000.0) - 100.0).abs() < 1e-9);
}

/// A programmatic segment takes `sqrt(|delta|)` frames of 60 Hz, at most
/// 1.5 s (Chrome 158's measured figures).
#[test]
fn programmatic_durations_are_sqrt_frames_capped_at_one_and_a_half_seconds() {
    assert!((programmatic_duration_ms(400.0) - 1000.0 / 3.0).abs() < 1e-9);
    assert!((programmatic_duration_ms(-2500.0) - 2500.0 / 3.0).abs() < 1e-9);
    assert_eq!(programmatic_duration_ms(10_000.0), 1500.0);
    assert_eq!(programmatic_duration_ms(25_000.0), 1500.0);
}

/// The programmatic curve lies within 4% of the distance of every sample
/// Chrome 158 gave for a smooth `scrollTop` write of 400 px and 2500 px
/// (time from the write, ms : px), past its first frame. The widest is
/// 3.5%, 2500 px at 200 ms, where Chrome runs a little ahead.
#[test]
fn the_programmatic_curve_fits_chromes_samples() {
    let runs: [(f64, &[(f64, f64)]); 2] = [
        (
            400.0,
            &[
                (34.8, 12.0),
                (50.2, 34.0),
                (69.1, 82.0),
                (84.2, 163.0),
                (101.6, 230.0),
                (119.9, 274.0),
                (151.4, 327.0),
                (200.2, 369.0),
                (250.7, 390.0),
                (300.1, 399.0),
            ],
        ),
        (
            2500.0,
            &[
                (66.6, 43.0),
                (102.7, 115.0),
                (150.2, 362.0),
                (200.5, 914.0),
                (254.1, 1437.0),
                (300.2, 1754.0),
                (401.0, 2113.0),
                (499.9, 2307.0),
                (602.3, 2417.0),
                (749.9, 2491.0),
            ],
        ),
    ];
    for (delta, samples) in runs {
        let c = ScrollCurve::of_kind(CurveKind::Programmatic, 0.0, delta, 0.0);
        for &(ms, px) in samples {
            let got = c.value(ms);
            assert!(
                (got - px).abs() / delta < 0.04,
                "{delta} px at {ms} ms: {got:.1}, Chrome {px}"
            );
        }
    }
}

/// From rest the ease is CSS `ease-in-out`: symmetric, half way at half
/// time, and starting slowly (the 40 px notch Chrome measured is at 1 px
/// after a frame).
#[test]
fn from_rest_the_ease_is_ease_in_out() {
    let c = ScrollCurve::new(0.0, 40.0, 0.0);
    assert!((c.value(100.0) - 20.0).abs() < 1e-6);
    assert!((c.value(50.0) + c.value(150.0) - 40.0).abs() < 1e-6);
    let first = c.value(1000.0 / 60.0);
    assert!(first > 0.2 && first < 1.0, "{first}");
    assert_eq!(c.value(200.0), 40.0);
    assert!(c.is_finished(200.0) && !c.is_finished(199.0));
}

/// Chromium stops a retarget whose new segment would last under
/// `kEpsilon` *seconds* (10 ms): the curve is at its new target at once.
/// A fast glide nudged 2px on is such a one (the velocity bound is about
/// 0.5 ms).
#[test]
fn a_retarget_under_ten_ms_lands_at_once() {
    let mut c = ScrollCurve::new(0.0, 600.0, 0.0);
    let t = 50.0;
    let at = c.value(t);
    c.update_target(t, at + 2.0);
    assert_eq!(c.value(t), at + 2.0);
    assert!(c.is_finished(t));
}

/// A retarget keeps the position and the velocity continuous.
#[test]
fn a_retarget_keeps_position_and_velocity() {
    let mut c = ScrollCurve::new(0.0, 40.0, 0.0);
    let t = 90.0;
    let h = 0.01;
    let before = c.value(t);
    let v_before = (c.value(t) - c.value(t - h)) / h;
    c.update_target(t, 80.0);
    let after = c.value(t);
    let v_after = (c.value(t + h) - c.value(t)) / h;
    assert!((before - after).abs() < 1e-9, "{before} vs {after}");
    assert!(
        (v_before - v_after).abs() / v_before < 0.01,
        "velocity {v_before} → {v_after}"
    );
    assert_eq!(c.value(10_000.0), 80.0);
}
